//! The ledger: what this computer knows of the items, against what is set here.
//!
//! [`look`] is all there is to it, and does everything in one transaction: it notices what was
//! changed here since the last look, takes in what was heard from the others, puts that in
//! place, and notes what is here now. Stopped anywhere, nothing of it has happened.
//!
//! No setting tells the ledger that it has changed. What is here is compared with what was here
//! (`carried.local_json`), so a way of changing a setting that is added next year is covered too.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{params, Connection, Transaction};
use serde_json::Value;

use crate::autodelete::{store::Times, turns};
use crate::db::DbError;

use super::here::{put, Computer, Here, Known, Missing, Placed, Touched};
use super::items::{canonical, Item, Items, Key};

/// One row of `carried`.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Row {
    pub(super) item: Item,
    /// What was here at the last look, as canonical JSON. `None` when it is not here.
    local: Option<String>,
    pub(super) waiting: bool,
    number: Option<i64>,
}

impl Row {
    /// One that was heard of and is not here yet.
    pub(super) fn heard(item: Item) -> Self {
        Self {
            item,
            local: None,
            waiting: false,
            number: None,
        }
    }
}

pub(super) type Rows = BTreeMap<String, Row>;

/// What a look came to.
#[derive(Debug)]
pub struct Looked {
    /// Every item, for the place it is kept in.
    pub items: Items,
    /// Whether something was changed on this computer since the last look.
    pub changed_here: bool,
    pub touched: Touched,
}

/// How often what is set here is compared with what was set at the last look, in milliseconds.
pub const TICK: i64 = 30_000;

/// When something was changed that is noticed `now`, by the first look after the app was closed or
/// the computer slept. `last_look` is the one before that.
///
/// While the app runs it looks every [`TICK`], and nobody can change a setting while it does not. So
/// the change was made right after the last look, and not in the gap. Stamped with the time it was
/// noticed, a change from before the weekend would win over everything newer done elsewhere since.
///
/// Only for a look that comes **before anybody can have touched the computer again**. One that comes
/// later may have found what the user has done just now, and that is the newest of all: for such a
/// look there is no `last_look`.
pub fn changed_at(now: i64, last_look: Option<i64>) -> i64 {
    last_look.map_or(now, |last| now.min(last.saturating_add(TICK)))
}

/// The time of a `cleaned` item in which only the list of what was moved has grown: right after the
/// one it replaces, so that it never overrules a later run.
pub const ONLY_MORE: i64 = 1;

/// Notices, takes in, puts in place. `now` is in milliseconds, and `heard` is what each copy says.
pub fn look(
    tx: &Transaction<'_>,
    me: &Computer,
    now: i64,
    heard: &[Items],
) -> Result<Looked, DbError> {
    look_since(tx, me, now, None, heard)
}

/// [`look`], first thing after a gap. See [`changed_at`].
pub fn look_since(
    tx: &Transaction<'_>,
    me: &Computer,
    now: i64,
    last_look: Option<i64>,
    heard: &[Items],
) -> Result<Looked, DbError> {
    let before = load(tx)?;
    let mut rows = before.clone();

    let here = Here::read(tx, &known(&rows), me)?;
    let changed_here = notice(&mut rows, &here, me, changed_at(now, last_look));
    let mut lost = Lost::default();
    let mut changed = BTreeSet::new();
    for copy in heard {
        changed.extend(take_in(&mut rows, copy, &mut lost));
    }
    lost.put_back(&mut rows, me, now);

    let looked = settle(tx, me, now, &before, rows, &changed)?;
    Ok(Looked {
        changed_here,
        ..looked
    })
}

/// Puts in place what has `changed` and what waits, and writes the ledger down.
pub(super) fn settle(
    tx: &Transaction<'_>,
    me: &Computer,
    now: i64,
    before: &Rows,
    mut rows: Rows,
    changed: &BTreeSet<String>,
) -> Result<Looked, DbError> {
    // Another computer may have taken this one off the list, or it left and has come back. It is
    // looking, so it is in use.
    let device = Key::Device(me.id.clone());
    if let Some(row) = rows.get_mut(&device.to_string()) {
        if row.item.is_deleted() {
            let value = Here::read(tx, &known(before), me)?.values.remove(&device);
            row.item = Item::stamped(value, now, &me.id, Some(&row.item));
        }
    }

    let mut touched = Touched::default();
    for name in to_put(&rows, changed) {
        put_one(tx, &mut rows, &name, now, &mut touched)?;
    }

    // Read back rather than assumed: this computer keeps to its own limits, and what it stored
    // may not be letter for letter what came. That difference is not a change somebody made.
    let here = Here::read(tx, &known(&rows), me)?;
    note(&mut rows, &here);

    for (name, row) in &rows {
        if before.get(name) != Some(row) {
            save(tx, name, row)?;
        }
    }
    for name in before.keys().filter(|name| !rows.contains_key(*name)) {
        tx.execute("DELETE FROM carried WHERE key = ?1", params![name])?;
    }

    Ok(Looked {
        items: rows
            .into_iter()
            .map(|(name, row)| (name, row.item))
            .collect(),
        changed_here: false,
        touched,
    })
}

/// Stamps what is not as it was at the last look.
pub(super) fn notice(rows: &mut Rows, here: &Here, me: &Computer, now: i64) -> bool {
    let mut changed = false;

    for (key, value) in &here.values {
        let local = Some(canonical(value));
        let number = here.numbers.get(key).copied();

        match rows.get_mut(&key.to_string()) {
            Some(row) if row.local == local => {}

            // Waiting to be put in place, and never yet here: an account that has only just been
            // added has a name and an order of its own, and nobody has chosen those.
            Some(row) if row.waiting && row.local.is_none() => {}

            Some(row) => {
                let value = over(row.item.value.as_ref(), value);
                row.item = Item::stamped(Some(value), now, &me.id, Some(&row.item));
                row.local = local;
                row.waiting = false;
                row.number = number;
                changed = true;
            }

            None => {
                rows.insert(
                    key.to_string(),
                    Row {
                        item: Item::stamped(Some(value.clone()), now, &me.id, None),
                        local,
                        waiting: false,
                        number,
                    },
                );
                changed = true;
            }
        }
    }

    for (name, row) in rows.iter_mut().filter(|(_, row)| row.local.is_some()) {
        let Some(key) = Key::read(name).filter(|key| !here.values.contains_key(key)) else {
            continue;
        };

        match here.missing(&key) {
            Missing::Deleted => {
                row.item = Item::stamped(None, now, &me.id, Some(&row.item));
                row.local = None;
                row.waiting = false;
                row.number = None;
                changed = true;
            }
            // Put in place again if the account comes back.
            Missing::Away => {
                row.local = None;
                row.waiting = !row.item.is_deleted();
            }
            Missing::Unsaid => {}
        }
    }

    changed
}

/// The `cleaned` items that were not right, for the one part of them that is right all the same. See
/// `turns::with_what_others_moved`.
#[derive(Debug, Default)]
pub(super) struct Lost(BTreeMap<String, Vec<Value>>);

impl Lost {
    /// Of two items under the same key, the one that gave way.
    pub(super) fn gave_way(&mut self, name: &str, item: &Item) {
        if !name.starts_with("cleaned/") {
            return;
        }
        if let Some(value) = &item.value {
            self.0
                .entry(name.to_string())
                .or_default()
                .push(value.clone());
        }
    }

    /// Once everything was heard, so that what is added goes along with the same exchange.
    pub(super) fn put_back(self, rows: &mut Rows, me: &Computer, now: i64) {
        for (name, others) in self.0 {
            let hours = hours_of(rows, name.trim_start_matches("cleaned/"));
            let Some(row) = rows.get_mut(&name) else {
                continue;
            };
            let Some(right) = &row.item.value else {
                continue;
            };
            if let Some(value) = turns::with_what_others_moved(right, &others, hours, now) {
                let value = over(Some(right), &value);
                row.item = Item::stamped(Some(value), ONLY_MORE, &me.id, Some(&row.item));
            }
        }
    }
}

/// How old mail may be that is cleared, by the settings and not by an account: there may be none for
/// this address here. Where nobody has set it, it is as the app comes.
fn hours_of(rows: &Rows, address: &str) -> Option<i64> {
    rows.iter()
        .find(|(name, _)| {
            name.strip_prefix("autodelete/")
                .is_some_and(|other| other.eq_ignore_ascii_case(address))
        })
        .and_then(|(_, row)| Times::read(row.item.value.as_ref()?))
        .unwrap_or_default()
        .hours
}

/// Takes in what is right of what was heard, and says which items that was.
fn take_in(rows: &mut Rows, heard: &Items, lost: &mut Lost) -> BTreeSet<String> {
    let mut changed = BTreeSet::new();

    for (name, theirs) in heard {
        match rows.get_mut(name) {
            Some(row) if !row.item.gives_way_to(theirs) => {
                lost.gave_way(name, theirs);
                continue;
            }
            Some(row) => {
                lost.gave_way(name, &row.item);
                row.item = theirs.clone();
            }
            None => {
                rows.insert(name.clone(), Row::heard(theirs.clone()));
            }
        }
        changed.insert(name.clone());
    }

    changed
}

fn to_put(rows: &Rows, changed: &BTreeSet<String>) -> Vec<String> {
    rows.iter()
        .filter(|(name, row)| row.waiting || changed.contains(*name))
        .map(|(name, _)| name.clone())
        .collect()
}

/// Puts one item in place, by itself: whatever goes wrong with it undoes it and nothing else.
fn put_one(
    tx: &Transaction<'_>,
    rows: &mut Rows,
    name: &str,
    now: i64,
    touched: &mut Touched,
) -> Result<(), DbError> {
    let Some(row) = rows.get_mut(name) else {
        return Ok(());
    };
    // Nothing this version knows. Kept, and handed on.
    let Some(key) = Key::read(name) else {
        row.waiting = false;
        return Ok(());
    };

    tx.execute_batch("SAVEPOINT carried_item")?;
    let mut would_touch = *touched;
    let placed = put(
        tx,
        &key,
        row.item.value.as_ref(),
        row.number,
        now,
        &mut would_touch,
    );

    match placed {
        Ok(placed) => {
            tx.execute_batch("RELEASE carried_item")?;
            *touched = would_touch;

            // There is nothing to wait for before not having something.
            row.waiting = placed == Placed::Waits && !row.item.is_deleted();
            if let Placed::Done(number) = placed {
                row.number = number;
            }
        }
        Err(error) => {
            tx.execute_batch("ROLLBACK TO carried_item; RELEASE carried_item")?;

            // The kind and nothing more: the rest of the key is somebody's address.
            let kind = name.split('/').next().unwrap_or_default();
            tracing::warn!(kind, %error, "a carried setting could not be put in place");
            row.waiting = true;
        }
    }

    Ok(())
}

/// Notes what is here now, for the next look to compare with.
fn note(rows: &mut Rows, here: &Here) {
    for (name, row) in rows.iter_mut() {
        let Some(key) = Key::read(name) else {
            continue;
        };

        match here.values.get(&key) {
            Some(value) => row.local = Some(canonical(value)),
            None if here.missing(&key) == Missing::Unsaid && here.numbers.contains_key(&key) => {}
            None => row.local = None,
        }
    }
}

/// What is said here, with the parts of the old value this version does not know.
///
/// A newer version may have given an account one field more. Renaming the account on this
/// computer must not take that away from the others.
pub(super) fn over(old: Option<&Value>, new: &Value) -> Value {
    match (old, new) {
        (Some(Value::Object(old)), Value::Object(new)) => {
            let mut all = old.clone();
            all.extend(
                new.iter()
                    .map(|(name, value)| (name.clone(), value.clone())),
            );
            Value::Object(all)
        }
        _ => new.clone(),
    }
}

pub(super) fn known(rows: &Rows) -> Known {
    let mut known = Known::default();

    for (name, row) in rows {
        match (Key::read(name), row.number) {
            (Some(Key::Rule(id)), Some(number)) => {
                known.rules.insert(number, id);
            }
            (Some(Key::Smart(id)), Some(number)) => {
                known.smart.insert(number, id);
            }
            (Some(Key::Pref(pref)), _) if !row.item.is_deleted() => {
                known.prefs.insert(pref);
            }
            _ => {}
        }
    }

    known
}

/// Deletes an item that is nothing here, so that every computer hears of it.
pub fn delete(tx: &Transaction<'_>, me: &Computer, now: i64, key: &Key) -> Result<(), DbError> {
    let name = key.to_string();
    if let Some(mut row) = load(tx)?.remove(&name) {
        row.item = Item::stamped(None, now, &me.id, Some(&row.item));
        row.waiting = false;
        save(tx, &name, &row)?;
    }
    Ok(())
}

/// Writes down an item that is not a setting, and that the look at the settings passes over. It goes
/// to the others with the next exchange. What a newer version has added to it stays.
///
/// `time` is when what it tells of has happened, and **not now**: told late, after a crash or a night
/// without a network, it would overrule what others have said since. It is stamped after the item it
/// replaces in any case.
pub fn say(
    tx: &Transaction<'_>,
    me: &Computer,
    time: i64,
    name: &str,
    value: Value,
) -> Result<(), DbError> {
    let old = load(tx)?.remove(name).map(|row| row.item);
    let value = over(old.as_ref().and_then(|item| item.value.as_ref()), &value);
    let row = Row::heard(Item::stamped(Some(value), time, &me.id, old.as_ref()));
    save(tx, name, &row)
}

/// What has not been deleted: its key, its value, and whether it is still to be put in place.
pub fn live_items(conn: &Connection) -> Result<Vec<(String, Value, bool)>, DbError> {
    Ok(load(conn)?
        .into_iter()
        .filter_map(|(name, row)| Some((name, row.item.value?, row.waiting)))
        .collect())
}

/* ------------------------------------------------------------------------------ the table */

pub(super) fn load(conn: &Connection) -> Result<Rows, DbError> {
    let mut statement = conn.prepare(
        "SELECT key, value_json, changed_at, changed_by, local_json, waiting, local_id
           FROM carried",
    )?;

    let rows = statement
        .query_map([], |row| {
            let value: Option<String> = row.get(1)?;

            Ok((
                row.get(0)?,
                Row {
                    item: Item {
                        value: value.and_then(|text| serde_json::from_str(&text).ok()),
                        changed: row.get(2)?,
                        by: row.get(3)?,
                    },
                    local: row.get(4)?,
                    waiting: row.get(5)?,
                    number: row.get(6)?,
                },
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;

    Ok(rows)
}

fn save(conn: &Connection, name: &str, row: &Row) -> Result<(), DbError> {
    conn.execute(
        "INSERT INTO carried
             (key, value_json, changed_at, changed_by, local_json, waiting, local_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(key) DO UPDATE SET
             value_json = excluded.value_json,
             changed_at = excluded.changed_at,
             changed_by = excluded.changed_by,
             local_json = excluded.local_json,
             waiting    = excluded.waiting,
             local_id   = excluded.local_id",
        params![
            name,
            row.item.value.as_ref().map(canonical),
            row.item.changed,
            row.item.by,
            row.local,
            row.waiting,
            row.number,
        ],
    )?;

    Ok(())
}

#[cfg(test)]
#[path = "ledger_tests.rs"]
mod tests;
