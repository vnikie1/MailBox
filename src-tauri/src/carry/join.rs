//! Joining: this computer has settings of its own, and so has the place it is let into.
//! docs/settings-format.md, "When Halcyon is in use on both computers already".
//!
//! Not the merging of `items`. There the later change is right, because each computer had heard
//! of what it changed. Here the two never knew of each other, and which one happened to be set up
//! last says nothing about which one the user wants. So nothing is lost that only one side has,
//! and where both have set the same thing differently the user says which side counts.
//!
//! [`compare`] is what they are asked with. It changes nothing.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Connection, Transaction};
use serde_json::{json, Value};

use crate::db::DbError;

use super::here::{predicate_in, Computer, Here};
use super::items::{self, canonical, whole_number, Item, Items, Key};
use super::ledger::{self, Looked, Lost, Row, Rows};

/// Whose settings count where the two differ.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Theirs,
    Ours,
}

/// Something both sides have set, and not to the same.
#[derive(Debug, Clone, PartialEq)]
pub struct Difference {
    pub key: Key,
    pub theirs: Value,
    pub ours: Value,
}

/// Takes this computer in among the others. `now` is in milliseconds, and `copies` is what each copy
/// there says.
pub fn join(
    tx: &Transaction<'_>,
    me: &Computer,
    now: i64,
    copies: &[Items],
    side: Side,
) -> Result<Looked, DbError> {
    let theirs = &items::together(copies);
    let before = ledger::load(tx)?;
    let mut rows = ours(tx, &before, me, now, theirs)?;
    after_theirs(&mut rows, theirs, me, now);

    let opposed = opposed(&rows, theirs);
    let names: BTreeSet<String> = rows.keys().chain(theirs.keys()).cloned().collect();
    let mut changed = BTreeSet::new();

    let mut lost = Lost::default();
    for (name, item) in copies.iter().flatten() {
        lost.gave_way(name, item);
    }
    for (name, row) in &rows {
        lost.gave_way(name, &row.item);
    }

    for name in names {
        let key = Key::read(&name);
        let mine = rows.get(&name).map(|row| &row.item);

        let person = match &key {
            Some(Key::Vip(address) | Key::Blocked(address)) => opposed.get(address),
            _ => None,
        };
        let item = match person {
            Some(sides) => {
                let is_vip = matches!(key, Some(Key::Vip(_)));
                sides
                    .of(side)
                    .agreed(is_vip, mine, theirs.get(&name), now, me)
            }
            None => between(&name, mine, theirs.get(&name), side, now, me),
        };
        let Some(item) = item else {
            continue;
        };

        match rows.get_mut(&name) {
            Some(row) => {
                if !row.item.says_the_same(&item) {
                    changed.insert(name);
                }
                row.item = item;
            }
            None => {
                rows.insert(name.clone(), Row::heard(item));
                changed.insert(name);
            }
        }
    }

    lost.put_back(&mut rows, me, now);
    ledger::settle(tx, me, now, &before, rows, &changed)
}

/// What the user has to be asked about. Empty on a new computer.
pub fn compare(
    conn: &Connection,
    me: &Computer,
    theirs: &Items,
) -> Result<Vec<Difference>, DbError> {
    let rows = ours(conn, &ledger::load(conn)?, me, 0, theirs)?;
    let mut differences = Vec::new();

    for (address, sides) in opposed(&rows, theirs) {
        differences.push(Difference {
            key: Key::Vip(address),
            theirs: sides.theirs.said(),
            ours: sides.ours.said(),
        });
    }

    for (name, row) in &rows {
        let (Some(key), Some(ours), Some(theirs)) = (
            Key::read(name),
            row.item.value.as_ref(),
            theirs.get(name).and_then(|item| item.value.as_ref()),
        ) else {
            continue;
        };

        if to_be_asked(&key, ours, theirs) {
            differences.push(Difference {
                key,
                theirs: theirs.clone(),
                ours: ours.clone(),
            });
        }
    }

    Ok(differences)
}

/// Order and colour are not worth a question, and nor is what nobody has chosen.
fn to_be_asked(key: &Key, ours: &Value, theirs: &Value) -> bool {
    let different = || meaning(key, ours) != meaning(key, theirs);

    match key {
        Key::Account(address) => match (name_of(ours), name_of(theirs)) {
            (Some(ours), Some(theirs)) => ours != theirs && ours != address && theirs != address,
            _ => false,
        },
        // Only where both have set it: what nobody has set overrules nothing.
        Key::Signature(_) | Key::Notify(_) | Key::AutoDelete(_) => {
            let name = key.to_string();
            !as_it_comes(&name, ours) && !as_it_comes(&name, theirs) && different()
        }
        Key::Role { .. } | Key::Flag(_) | Key::Pref(_) => different(),
        Key::Rule(_) | Key::Smart(_) => different() || ours.get("enabled") != theirs.get("enabled"),
        Key::Favourite { .. }
        | Key::Builtin(_)
        | Key::Vip(_)
        | Key::Blocked(_)
        | Key::Sender { .. }
        | Key::Keep { .. }
        | Key::Device(_) => false,
    }
}

/// The ledger as it is with what was changed here since the last look, and with the rules and
/// smart mailboxes that both sides made by hand under the key the others know them by.
fn ours(
    conn: &Connection,
    before: &Rows,
    me: &Computer,
    now: i64,
    theirs: &Items,
) -> Result<Rows, DbError> {
    let mut rows = before.clone();
    let here = Here::read(conn, &ledger::known(&rows), me)?;
    ledger::notice(&mut rows, &here, me, now);

    let live = |items: &Items, name: &str| items.get(name).is_some_and(|item| !item.is_deleted());

    let mut free: Vec<(&String, Key, String)> = theirs
        .iter()
        .filter(|(name, _)| rows.get(*name).is_none_or(|row| row.item.is_deleted()))
        .filter_map(|(name, item)| {
            let key = made_by_hand(name)?;
            let meaning = meaning(&key, item.value.as_ref()?);
            Some((name, key, meaning))
        })
        .collect();

    for name in in_order(&rows, |name| !live(theirs, name)) {
        let Some((key, value)) = made_by_hand(&name).zip(rows[&name].item.value.as_ref()) else {
            continue;
        };
        let ours = meaning(&key, value);
        let Some(at) = free.iter().position(|(_, theirs, meaning)| {
            std::mem::discriminant(theirs) == std::mem::discriminant(&key) && *meaning == ours
        }) else {
            continue;
        };

        let (known_as, ..) = free.remove(at);
        if let Some(row) = rows.remove(&name) {
            // Another computer may have heard of it under the old key.
            if before.contains_key(&name) {
                let gone = Item::stamped(None, now, &me.id, Some(&row.item));
                rows.insert(name, Row::heard(gone));
            }
            rows.insert(known_as.clone(), row);
        }
    }

    Ok(rows)
}

/// The rules and smart mailboxes that only this computer has come after the last of theirs.
fn after_theirs(rows: &mut Rows, theirs: &Items, me: &Computer, now: i64) {
    for is_rule in [true, false] {
        let this_kind = |name: &str| {
            made_by_hand(name).is_some_and(|key| matches!(key, Key::Rule(_)) == is_rule)
        };

        let last = theirs
            .iter()
            .filter(|(name, _)| this_kind(name))
            .filter_map(|(_, item)| order_of(item.value.as_ref()?))
            .max();
        let Some(last) = last else {
            continue;
        };

        let only_ours = in_order(rows, |name| {
            this_kind(name) && theirs.get(name).is_none_or(Item::is_deleted)
        });
        for (name, order) in only_ours.into_iter().zip(last.saturating_add(1)..) {
            let Some(row) = rows.get_mut(&name) else {
                continue;
            };
            let Some(mut value) = row.item.value.clone() else {
                continue;
            };
            value["order"] = order.into();
            row.item = Item::stamped(Some(value), now, &me.id, Some(&row.item));
            // Its number on this computer is another now, and that has to be put in place.
            row.waiting = true;
        }
    }
}

/// The keys of the rules and smart mailboxes here that `wanted` lets through, first to last.
fn in_order(rows: &Rows, wanted: impl Fn(&str) -> bool) -> Vec<String> {
    let mut names: Vec<(i64, String, String)> = rows
        .iter()
        .filter(|(name, _)| made_by_hand(name).is_some() && wanted(name))
        .filter_map(|(key, row)| {
            let value = row.item.value.as_ref()?;
            let name = name_of(value).unwrap_or_default().to_string();
            Some((order_of(value).unwrap_or(i64::MAX), name, key.clone()))
        })
        .collect();
    names.sort();
    names.into_iter().map(|(.., key)| key).collect()
}

/// One row of the table in the format.
fn between(
    name: &str,
    ours: Option<&Item>,
    theirs: Option<&Item>,
    side: Side,
    now: i64,
    me: &Computer,
) -> Option<Item> {
    let (ours, theirs) = match (ours, theirs) {
        (Some(ours), Some(theirs)) => (ours, theirs),
        (one, None) | (None, one) => return one.cloned(),
    };
    let later = if ours.gives_way_to(theirs) {
        theirs
    } else {
        ours
    };

    // By the clock, as usual: which computers there are, when Auto-Delete last ran, and the senders
    // whose mail it clears. One of those that came back would delete mail.
    if ["sender/", "device/", "cleaned/"]
        .iter()
        .any(|kind| name.starts_with(kind))
    {
        return Some(later.clone());
    }
    let key = Key::read(name);
    let key = key.as_ref();

    let value = match (&ours.value, &theirs.value) {
        (None, None) => return Some(later.clone()),
        (Some(value), None) | (None, Some(value)) => value.clone(),
        (Some(mine), Some(other)) => {
            let same = canonical(mine) == canonical(other)
                || matches!(key, Some(key @ Key::Signature(_)) if meaning(key, mine) == meaning(key, other));
            if same {
                return Some(theirs.clone());
            }

            // What nobody has set overrules nothing, whichever side was chosen.
            let side = match (as_it_comes(name, mine), as_it_comes(name, other)) {
                (true, false) => Side::Theirs,
                (false, true) => Side::Ours,
                _ => side,
            };
            match side {
                Side::Theirs => named(key, other, mine),
                // With whatever a newer version has added to theirs.
                Side::Ours => named(key, &ledger::over(Some(other), mine), other),
            }
        }
    };

    Some(Item::stamped(Some(value), now, &me.id, Some(later)))
}

/// An account that is only called by its address has not been given a name. The other side's
/// counts then, whichever side was chosen.
fn named(key: Option<&Key>, wins: &Value, loses: &Value) -> Value {
    let mut value = wins.clone();
    if let Some(Key::Account(address)) = key {
        if name_of(wins) == Some(address) {
            if let Some(name) = name_of(loses) {
                value["name"] = name.into();
            }
        }
    }
    value
}

/* ------------------------------------------------------------------------ VIP or blocked */

/// What one side says of somebody.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Standing {
    vip: bool,
    blocked: bool,
}

impl Standing {
    fn said(self) -> Value {
        match self {
            Standing {
                vip: true,
                blocked: false,
            } => "vip".into(),
            Standing { vip: false, .. } => "blocked".into(),
            Standing { .. } => "both".into(),
        }
    }

    /// The item for one of the two keys, when this side is right.
    fn agreed(
        self,
        is_vip: bool,
        ours: Option<&Item>,
        theirs: Option<&Item>,
        now: i64,
        me: &Computer,
    ) -> Option<Item> {
        let wanted = if is_vip { self.vip } else { self.blocked };
        let later = match (ours, theirs) {
            (Some(ours), Some(theirs)) if ours.gives_way_to(theirs) => theirs,
            (Some(ours), _) => ours,
            (None, theirs) => theirs?,
        };

        Some(Item::stamped(
            wanted.then_some(Value::Bool(true)),
            now,
            &me.id,
            Some(later),
        ))
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct Sides {
    theirs: Standing,
    ours: Standing,
}

impl Sides {
    fn of(self, side: Side) -> Standing {
        match side {
            Side::Theirs => self.theirs,
            Side::Ours => self.ours,
        }
    }
}

/// Everybody who is a VIP on one side and blocked on the other.
fn opposed(rows: &Rows, theirs: &Items) -> BTreeMap<String, Sides> {
    fn hear(name: &str, item: &Item, sides: &mut BTreeMap<String, Sides>, is_ours: bool) {
        let (address, is_vip) = match Key::read(name) {
            Some(Key::Vip(address)) => (address, true),
            Some(Key::Blocked(address)) => (address, false),
            _ => return,
        };
        if item.is_deleted() {
            return;
        }

        let sides = sides.entry(address).or_default();
        let said = if is_ours {
            &mut sides.ours
        } else {
            &mut sides.theirs
        };
        if is_vip {
            said.vip = true;
        } else {
            said.blocked = true;
        }
    }

    let mut sides = BTreeMap::new();
    for (name, row) in rows {
        hear(name, &row.item, &mut sides, true);
    }
    for (name, item) in theirs {
        hear(name, item, &mut sides, false);
    }

    sides.retain(|_, Sides { theirs, ours }| {
        let nobody = Standing::default();
        *theirs != nobody
            && *ours != nobody
            && theirs != ours
            && (theirs.vip || ours.vip)
            && (theirs.blocked || ours.blocked)
    });
    sides
}

/* --------------------------------------------------------------------------- small things */

/// Whether an item is as the app comes, so that nobody has set it. The name of an account is a
/// case of its own; see `named`.
fn as_it_comes(name: &str, value: &Value) -> bool {
    match name.split_once('/').map(|(kind, _)| kind) {
        Some("signature") => value
            .get("html")
            .and_then(Value::as_str)
            .is_none_or(|html| html.trim().is_empty()),
        Some("notify") => {
            canonical(value)
                == canonical(&json!({ "enabled": true, "vipOnly": false, "sound": false }))
        }
        Some("autodelete") => {
            canonical(value)
                == canonical(&json!({ "hours": 24, "times": [420, 1260], "every": null }))
        }
        _ => false,
    }
}

fn made_by_hand(name: &str) -> Option<Key> {
    Key::read(name).filter(|key| matches!(key, Key::Rule(_) | Key::Smart(_)))
}

fn name_of(value: &Value) -> Option<&str> {
    value.get("name").and_then(Value::as_str)
}

fn order_of(value: &Value) -> Option<i64> {
    value.get("order").and_then(whole_number)
}

/// What a value comes to, for telling whether two are the same however each was written.
///
/// A rule or a smart mailbox without its order and whether it is on; a signature as it would be
/// stored here.
fn meaning(key: &Key, value: &Value) -> String {
    let mut value = value.clone();

    match (key, value.as_object_mut()) {
        (Key::Rule(_) | Key::Smart(_), Some(fields)) => {
            fields.remove("order");
            fields.remove("enabled");
            let when = fields.get("when").and_then(predicate_in);
            if let Some(when) = when.and_then(|when| serde_json::from_str(&when).ok()) {
                fields.insert("when".into(), when);
            }
        }
        (Key::Signature(_), Some(fields)) => {
            if let Some(html) = fields.get("html").and_then(Value::as_str) {
                let safe = crate::mail::render::sanitise_for_enumeration(html);
                fields.insert("html".into(), safe.into());
            }
        }
        _ => {}
    }

    canonical(&value)
}

#[cfg(test)]
#[path = "join_tests.rs"]
mod tests;
