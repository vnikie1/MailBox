//! The settings of this computer: reading them as items, and putting items in place.
//! docs/settings-format.md, "Keys" and "Putting them in place".
//!
//! What arrives was written by one of the user's own computers and locked with their code, and is
//! checked all the same: a value of the wrong shape, a colour that is not one, a rule with a part
//! this version has never heard of. Such an item is not used here. It is still kept, and handed on.
//!
//! Three things never happen in this module, whatever an item says: an account is not added, an
//! account is not removed, and the servers of an account are not changed. A password is sent to
//! those servers.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde_json::{json, Map, Value};

use crate::accounts::provider::Provider;
use crate::accounts::store;
use crate::autodelete;
use crate::db::DbError;
use crate::platform::notify;
use crate::rules::engine::{is_flag_colour, Action};
use crate::rules::predicate::Predicate;
use crate::rules::vip;
use crate::sync::folders::{self, FolderError, CHOOSABLE_ROLES};
use crate::sync::mailboxes::Role;

use super::items::{canonical, whole_number, Key};

/// Theme, density, transparency and accent, as the window keeps them. See `ipc::window`.
pub const DISPLAY: &str = "display.preferences";

/// Preview lines, photos and the sort order. The window hands these over; see `ipc::carry`.
pub const LAYOUT: &str = "layout.preferences";

const REMOTE_IMAGES: &str = "reader.loadRemoteImages";
const UNDO_SECONDS: &str = "compose.undoSeconds";
const JUNK_ONLY_MARKS: &str = "junk.trainingMode";

/// This computer, as the others see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Computer {
    /// A random UUID, made once for each installation.
    pub id: String,
    pub name: String,
}

/// What only the ledger can say about what is here.
#[derive(Debug, Default)]
pub struct Known {
    /// The key of each rule, by its number on this computer.
    pub rules: BTreeMap<i64, String>,
    pub smart: BTreeMap<i64, String>,
    /// The preferences somebody has chosen, here or elsewhere. Going back to the default is a
    /// choice for these, and nothing at all for the others.
    pub prefs: BTreeSet<String>,
}

/// Why something is not among what is here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Missing {
    /// It would be here if there were one.
    Deleted,
    /// Its account is not on this computer, which says nothing about the others.
    Away,
    /// It is here, or may be, and cannot be put into words: a sort order the format does not
    /// have, a rule that files into a mailbox that is gone.
    Unsaid,
}

/// Every setting of this computer the format has a word for.
#[derive(Debug, Default)]
pub struct Here {
    pub values: BTreeMap<Key, Value>,
    /// The number of each rule and smart mailbox.
    pub numbers: BTreeMap<Key, i64>,
    unsaid: BTreeSet<Key>,
    accounts: BTreeSet<String>,
}

impl Here {
    pub fn missing(&self, key: &Key) -> Missing {
        if self.unsaid.contains(key) {
            return Missing::Unsaid;
        }

        let of_account = |address: &String, otherwise| {
            if self.accounts.contains(address) {
                otherwise
            } else {
                Missing::Away
            }
        };

        match key {
            Key::Account(address) | Key::Notify(address) | Key::AutoDelete(address) => {
                of_account(address, Missing::Unsaid)
            }
            Key::Signature(address)
            | Key::Role { address, .. }
            | Key::Favourite { address, .. }
            | Key::Sender { address, .. }
            | Key::Keep { address, .. } => of_account(address, Missing::Deleted),
            Key::Builtin(_) | Key::Pref(_) | Key::Device(_) => Missing::Unsaid,
            Key::Vip(_) | Key::Blocked(_) | Key::Flag(_) | Key::Smart(_) | Key::Rule(_) => {
                Missing::Deleted
            }
        }
    }

    pub fn read(conn: &Connection, known: &Known, me: &Computer) -> Result<Self, DbError> {
        let mut here = Self::default();

        here.read_accounts(conn)?;
        here.read_mailboxes(conn)?;
        here.read_people(conn)?;
        here.read_smart(conn, known)?;
        here.read_rules(conn, known)?;
        here.read_prefs(conn, known)?;

        let cleans = here.read_auto_delete(conn)?;
        here.values.insert(
            Key::Device(me.id.clone()),
            json!({ "name": me.name, "platform": "windows", "cleans": cleans }),
        );

        Ok(here)
    }

    /// Imported archives are left out: they are on this disk and nowhere else.
    fn read_accounts(&mut self, conn: &Connection) -> Result<(), DbError> {
        struct Row {
            id: i64,
            address: String,
            value: Value,
            signature: Option<String>,
            below: bool,
        }

        let mut statement = conn.prepare(
            "SELECT id, email, display_name, color, sort_order, provider, auth_kind,
                    imap_host, imap_port, imap_security, smtp_host, smtp_port, smtp_security,
                    signature_html, signature_placement
               FROM account WHERE imap_host IS NOT NULL",
        )?;

        let server = |row: &rusqlite::Row<'_>, at: usize| -> rusqlite::Result<Value> {
            let host: Option<String> = row.get(at)?;
            let port: Option<i64> = row.get(at + 1)?;
            let security: Option<String> = row.get(at + 2)?;

            Ok(match (host, port) {
                (Some(host), Some(port)) => json!({
                    "host": host,
                    "port": port,
                    "security": if security.as_deref() == Some("starttls") { "starttls" } else { "tls" },
                }),
                _ => Value::Null,
            })
        };

        let rows = statement
            .query_map([], |row| {
                let color: Option<String> = row.get(3)?;
                let provider: String = row.get(5)?;
                let auth: String = row.get(6)?;

                Ok(Row {
                    id: row.get(0)?,
                    address: row.get(1)?,
                    value: json!({
                        "name": row.get::<_, String>(2)?,
                        "color": color.filter(|color| is_flag_colour(color)),
                        "order": row.get::<_, i64>(4)?,
                        "provider": provider_name(&provider),
                        "auth": if auth == "oauth2" { "oauth2" } else { "password" },
                        "imap": server(row, 7)?,
                        "smtp": server(row, 10)?,
                    }),
                    signature: row.get(13)?,
                    below: row.get::<_, String>(14)? == "below",
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        for row in rows {
            if let Some(html) = row.signature.filter(|html| !html.trim().is_empty()) {
                self.values.insert(
                    Key::Signature(row.address.clone()),
                    json!({ "html": html, "belowQuote": row.below }),
                );
            }

            // Only once somebody has been to that page of Settings.
            let chosen: i64 = conn.query_row(
                "SELECT COUNT(*) FROM setting WHERE key IN (?1, ?2, ?3)",
                params![
                    format!("notify.{}.enabled", row.id),
                    format!("notify.{}.vipOnly", row.id),
                    format!("notify.{}.sound", row.id),
                ],
                |count| count.get(0),
            )?;
            if chosen > 0 {
                let prefs = notify::prefs_for(conn, row.id)?;
                self.values.insert(
                    Key::Notify(row.address.clone()),
                    json!({ "enabled": prefs.enabled, "vipOnly": prefs.vip_only, "sound": prefs.sound }),
                );
            }

            self.values
                .insert(Key::Account(row.address.clone()), row.value);
            self.accounts.insert(row.address);
        }

        Ok(())
    }

    /// The mailboxes the user gave a use of their own, and Favourites.
    fn read_mailboxes(&mut self, conn: &Connection) -> Result<(), DbError> {
        let mut statement = conn.prepare(
            "SELECT account.email, chosen.role, mailbox.remote_path
               FROM mailbox_role AS chosen
               JOIN mailbox ON mailbox.id = chosen.mailbox_id
               JOIN account ON account.id = chosen.account_id
              WHERE account.imap_host IS NOT NULL",
        )?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let (address, role) = (row.get(0)?, row.get(1)?);
            let path: String = row.get(2)?;
            self.values
                .insert(Key::Role { address, role }, json!({ "path": path }));
        }

        let mut statement = conn.prepare(
            "SELECT favourite.builtin, account.email, mailbox.remote_path, favourite.position
               FROM favourite
               LEFT JOIN mailbox ON mailbox.id = favourite.mailbox_id
               LEFT JOIN account ON account.id = mailbox.account_id
              WHERE favourite.builtin IS NOT NULL OR account.imap_host IS NOT NULL",
        )?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let builtin: Option<String> = row.get(0)?;
            let position: i64 = row.get(3)?;
            let key = match builtin {
                Some(name) => Key::Builtin(name),
                None => Key::Favourite {
                    address: row.get(1)?,
                    path: row.get(2)?,
                },
            };
            self.values.insert(key, json!({ "position": position }));
        }

        Ok(())
    }

    fn read_people(&mut self, conn: &Connection) -> Result<(), DbError> {
        for person in vip::vip_list(conn)? {
            self.values.insert(Key::Vip(person.address), json!(true));
        }
        for address in vip::blocked_list(conn)? {
            self.values.insert(Key::Blocked(address), json!(true));
        }

        let mut statement = conn.prepare("SELECT color, name FROM flag_name")?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let name: String = row.get(1)?;
            self.values.insert(Key::Flag(row.get(0)?), name.into());
        }

        Ok(())
    }

    /// The lists and times of Auto-Delete, and for which accounts it is on here.
    fn read_auto_delete(&mut self, conn: &Connection) -> Result<Vec<String>, DbError> {
        let shared = autodelete::store::to_share(conn)?;

        for (address, schedule) in shared.schedules {
            self.values.insert(Key::AutoDelete(address), schedule);
        }
        for (address, pattern, ignores_kept) in shared.senders {
            self.values.insert(
                Key::Sender { address, pattern },
                json!({ "ignoresKept": ignores_kept }),
            );
        }
        for (address, word) in shared.keep {
            self.values.insert(Key::Keep { address, word }, json!(true));
        }

        Ok(shared.cleans)
    }

    fn read_smart(&mut self, conn: &Connection, known: &Known) -> Result<(), DbError> {
        let mut statement =
            conn.prepare("SELECT id, name, icon, predicate_json, sort_order FROM smart_mailbox")?;
        let mut rows = statement.query([])?;

        while let Some(row) = rows.next()? {
            let number: i64 = row.get(0)?;
            let key = Key::Smart(known.smart.get(&number).cloned().unwrap_or_else(new_id));
            self.numbers.insert(key.clone(), number);

            let when: String = row.get(3)?;
            match serde_json::from_str::<Value>(&when) {
                Ok(when) => {
                    let value = json!({
                        "name": row.get::<_, String>(1)?,
                        "icon": row.get::<_, Option<String>>(2)?,
                        "order": row.get::<_, i64>(4)?,
                        "when": when,
                    });
                    self.values.insert(key, value);
                }
                Err(_) => {
                    self.unsaid.insert(key);
                }
            }
        }

        Ok(())
    }

    fn read_rules(&mut self, conn: &Connection, known: &Known) -> Result<(), DbError> {
        let mut statement = conn.prepare(
            "SELECT id, name, enabled, predicate_json, actions_json, sort_order FROM rule",
        )?;
        let mut rows = statement.query([])?;

        while let Some(row) = rows.next()? {
            let number: i64 = row.get(0)?;
            let key = Key::Rule(known.rules.get(&number).cloned().unwrap_or_else(new_id));
            self.numbers.insert(key.clone(), number);

            let when = serde_json::from_str::<Value>(&row.get::<_, String>(3)?).ok();
            let actions = actions_out(conn, &row.get::<_, String>(4)?)?;

            match (when, actions) {
                (Some(when), Some(actions)) => {
                    let value = json!({
                        "name": row.get::<_, String>(1)?,
                        "enabled": row.get::<_, i64>(2)? != 0,
                        "order": row.get::<_, i64>(5)?,
                        "when": when,
                        "do": actions,
                    });
                    self.values.insert(key, value);
                }
                _ => {
                    self.unsaid.insert(key);
                }
            }
        }

        Ok(())
    }

    fn read_prefs(&mut self, conn: &Connection, known: &Known) -> Result<(), DbError> {
        let mut say = |name: &str, value: Value| {
            self.values.insert(Key::Pref(name.into()), value);
        };

        // The window writes all of a group as soon as one of it is changed, so a default in there
        // may be a choice or may be nothing. It is taken for one if somebody has made it before.
        let chosen =
            |name: &str, value: &Value, usual: Value| *value != usual || known.prefs.contains(name);

        let display = object(conn, DISPLAY)?;
        for (name, usual) in [("theme", "system"), ("density", "default")] {
            if let Some(value) = display.get(name).filter(|value| value.is_string()) {
                if chosen(name, value, usual.into()) {
                    say(name, value.clone());
                }
            }
        }

        let layout = object(conn, LAYOUT)?;
        if let Some(lines) = layout.get("previewLines").and_then(whole_number) {
            if chosen("previewLines", &lines.into(), 2.into()) {
                say("previewLines", lines.into());
            }
        }
        if let Some(photos) = layout.get("showPhotos").and_then(Value::as_bool) {
            if chosen("photos", &photos.into(), true.into()) {
                say("photos", photos.into());
            }
        }
        // Windows can sort in ways the format has no name for. Nothing is said of those.
        if let Some(order) = sort_order_out(&layout) {
            if chosen("sortOrder", &order.into(), "newestFirst".into()) {
                say("sortOrder", order.into());
            }
        }

        // These have a row only once they have been chosen.
        for (name, key) in [
            ("remoteImages", REMOTE_IMAGES),
            ("junkOnlyMarks", JUNK_ONLY_MARKS),
        ] {
            if let Some(value) = setting(conn, key)? {
                say(
                    name,
                    (value == "1" || value.eq_ignore_ascii_case("true")).into(),
                );
            }
        }
        if let Some(seconds) =
            setting(conn, UNDO_SECONDS)?.and_then(|text| text.parse::<i64>().ok())
        {
            say("undoSeconds", seconds.into());
        }

        Ok(())
    }
}

/* ----------------------------------------------------------------------- putting in place */

/// What became of an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placed {
    /// In place, with its number if it is a rule or a smart mailbox.
    Done(Option<i64>),
    /// For an account or a mailbox that is not here yet.
    Waits,
    /// Not for this computer: something it does not know, or will not do.
    NotUsed,
}

/// What a window has to be told, once it is all in place.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Touched {
    pub display: bool,
    pub layout: bool,
    pub accounts: bool,
    pub mailboxes: bool,
    pub organise: bool,
    pub auto_delete: bool,
}

impl Touched {
    fn note(&mut self, key: &Key) {
        match key {
            Key::Account(_) | Key::Signature(_) | Key::Notify(_) => self.accounts = true,
            Key::Role { .. } | Key::Favourite { .. } | Key::Builtin(_) => self.mailboxes = true,
            Key::Vip(_) | Key::Blocked(_) | Key::Flag(_) | Key::Smart(_) | Key::Rule(_) => {
                self.organise = true;
            }
            Key::Pref(name) if name == "theme" || name == "density" => self.display = true,
            Key::Pref(_) => self.layout = true,
            Key::AutoDelete(_) | Key::Sender { .. } | Key::Keep { .. } => self.auto_delete = true,
            Key::Device(_) => {}
        }
    }

    pub fn anything(self) -> bool {
        self != Self::default()
    }
}

/// Makes this computer say what an item says. `None` is a deletion.
pub fn put(
    tx: &Transaction<'_>,
    key: &Key,
    value: Option<&Value>,
    number: Option<i64>,
    now: i64,
    touched: &mut Touched,
) -> Result<Placed, DbError> {
    let placed = match key {
        Key::Account(address) => put_account(tx, address, value)?,
        Key::Signature(address) => put_signature(tx, address, value)?,
        Key::Notify(address) => put_notify(tx, address, value)?,
        Key::Role { address, role } => put_role(tx, address, role, value)?,
        Key::Favourite { address, path } => put_favourite(tx, address, path, value)?,
        Key::Builtin(name) => put_builtin(tx, name, value)?,
        Key::Vip(address) | Key::Blocked(address) => put_person(tx, key, address, value, now)?,
        Key::Flag(colour) => put_flag(tx, colour, value)?,
        Key::Smart(_) => put_smart(tx, value, number)?,
        Key::Rule(_) => put_rule(tx, value, number)?,
        Key::Pref(name) => put_pref(tx, name, value)?,
        Key::AutoDelete(address) => put_auto_delete(tx, address, value, now)?,
        Key::Sender { address, pattern } => put_sender(tx, address, pattern, value)?,
        Key::Keep { address, word } => put_keep(tx, address, word, value)?,
        // Only to be read, in the list of computers.
        Key::Device(_) => Placed::NotUsed,
    };

    if matches!(placed, Placed::Done(_)) {
        touched.note(key);
    }

    Ok(placed)
}

fn put_account(
    tx: &Transaction<'_>,
    address: &str,
    value: Option<&Value>,
) -> Result<Placed, DbError> {
    // An account that was removed elsewhere stays here.
    let Some(value) = value else {
        return Ok(Placed::NotUsed);
    };
    let Some(id) = account_id(tx, address)? else {
        return Ok(Placed::Waits);
    };

    let color = match value.get("color") {
        Some(Value::Null) => Some(None),
        Some(Value::String(color)) if is_flag_colour(color) => Some(Some(color.as_str())),
        _ => None,
    };
    store::update(
        tx,
        id,
        value.get("name").and_then(Value::as_str),
        color,
        None,
    )?;

    if let Some(order) = value.get("order").and_then(whole_number) {
        tx.execute(
            "UPDATE account SET sort_order = ?2 WHERE id = ?1",
            params![id, order],
        )?;
    }

    Ok(Placed::Done(None))
}

fn put_signature(
    tx: &Transaction<'_>,
    address: &str,
    value: Option<&Value>,
) -> Result<Placed, DbError> {
    let Some(id) = account_id(tx, address)? else {
        return Ok(Placed::Waits);
    };

    let (html, below) = match value {
        None => (None, false),
        Some(value) => {
            let Some(html) = value.get("html").and_then(Value::as_str) else {
                return Ok(Placed::NotUsed);
            };
            // It goes into every message the user sends, so it is made safe like one.
            let safe = crate::mail::render::sanitise_for_enumeration(html);
            let below = value.get("belowQuote").and_then(Value::as_bool);
            (Some(safe), below.unwrap_or(false))
        }
    };

    tx.execute(
        "UPDATE account SET signature_html = ?2, signature_placement = ?3 WHERE id = ?1",
        params![id, html, if below { "below" } else { "above" }],
    )?;

    Ok(Placed::Done(None))
}

fn put_notify(
    tx: &Transaction<'_>,
    address: &str,
    value: Option<&Value>,
) -> Result<Placed, DbError> {
    let Some(value) = value else {
        return Ok(Placed::NotUsed);
    };
    let Some(id) = account_id(tx, address)? else {
        return Ok(Placed::Waits);
    };

    let now = notify::prefs_for(tx, id)?;
    let said = |name: &str, otherwise| {
        value
            .get(name)
            .and_then(Value::as_bool)
            .unwrap_or(otherwise)
    };
    notify::set_prefs(
        tx,
        id,
        notify::NotifyPrefs {
            enabled: said("enabled", now.enabled),
            vip_only: said("vipOnly", now.vip_only),
            sound: said("sound", now.sound),
        },
    )?;

    Ok(Placed::Done(None))
}

fn put_role(
    tx: &Transaction<'_>,
    address: &str,
    role: &str,
    value: Option<&Value>,
) -> Result<Placed, DbError> {
    let Some(role) = Role::parse(role).filter(|role| CHOOSABLE_ROLES.contains(role)) else {
        return Ok(Placed::NotUsed);
    };
    let Some(account) = account_id(tx, address)? else {
        return Ok(Placed::Waits);
    };

    let Some(value) = value else {
        // The mailbox gets back whatever the server calls it at the next sync.
        tx.execute(
            "DELETE FROM mailbox_role WHERE account_id = ?1 AND role = ?2",
            params![account, role.as_str()],
        )?;
        return Ok(Placed::Done(None));
    };

    let Some(path) = value.get("path").and_then(Value::as_str) else {
        return Ok(Placed::NotUsed);
    };
    let Some(mailbox) = mailbox_id(tx, address, path)? else {
        return Ok(Placed::Waits);
    };

    match folders::use_as(tx, mailbox, role) {
        Ok(_) => Ok(Placed::Done(None)),
        // Gmail, or the Inbox. It will not be allowed later either.
        Err(FolderError::Invalid(_)) => Ok(Placed::NotUsed),
        Err(FolderError::Gone) => Ok(Placed::Waits),
        Err(FolderError::Db(error)) => Err(error),
    }
}

fn put_favourite(
    tx: &Transaction<'_>,
    address: &str,
    path: &str,
    value: Option<&Value>,
) -> Result<Placed, DbError> {
    let Some(mailbox) = mailbox_id(tx, address, path)? else {
        return Ok(Placed::Waits);
    };

    let Some(value) = value else {
        tx.execute(
            "DELETE FROM favourite WHERE mailbox_id = ?1",
            params![mailbox],
        )?;
        return Ok(Placed::Done(None));
    };

    let Some(position) = value.get("position").and_then(whole_number) else {
        return Ok(Placed::NotUsed);
    };
    tx.execute(
        "INSERT INTO favourite (position, mailbox_id) VALUES (?1, ?2)
         ON CONFLICT(mailbox_id) DO UPDATE SET position = excluded.position",
        params![position, mailbox],
    )?;

    Ok(Placed::Done(None))
}

/// The rows every sidebar has. They are moved, and never made or taken away.
fn put_builtin(tx: &Transaction<'_>, name: &str, value: Option<&Value>) -> Result<Placed, DbError> {
    let Some(position) = value
        .and_then(|value| value.get("position"))
        .and_then(whole_number)
    else {
        return Ok(Placed::NotUsed);
    };

    let moved = tx.execute(
        "UPDATE favourite SET position = ?2 WHERE builtin = ?1",
        params![name, position],
    )?;

    Ok(if moved == 0 {
        Placed::NotUsed
    } else {
        Placed::Done(None)
    })
}

fn put_person(
    tx: &Transaction<'_>,
    key: &Key,
    address: &str,
    value: Option<&Value>,
    now: i64,
) -> Result<Placed, DbError> {
    let seconds = now / 1000;
    let is_vip = matches!(key, Key::Vip(_));

    match value {
        None if is_vip => vip::vip_remove(tx, address)?,
        None => vip::unblock_sender(tx, address)?,

        // Stored as another address than the key has, it would come back as a second item.
        Some(Value::Bool(true)) if vip::normalise(address) == address => {
            if is_vip {
                // Full, or not an address.
                if vip::vip_add(tx, address, seconds)?.is_err() {
                    return Ok(Placed::NotUsed);
                }
            } else {
                vip::block_sender(tx, address, seconds)?;
            }
        }

        Some(_) => return Ok(Placed::NotUsed),
    }

    Ok(Placed::Done(None))
}

/// When it runs, and never whether: that is for each computer to be told.
fn put_auto_delete(
    tx: &Transaction<'_>,
    address: &str,
    value: Option<&Value>,
    now: i64,
) -> Result<Placed, DbError> {
    let Some(value) = value else {
        return Ok(Placed::NotUsed);
    };
    let Some(id) = account_id(tx, address)? else {
        return Ok(Placed::Waits);
    };
    let Some(times) = autodelete::store::Times::read(value) else {
        return Ok(Placed::NotUsed);
    };

    autodelete::store::set_times(tx, id, &times, now)?;
    Ok(Placed::Done(None))
}

fn put_sender(
    tx: &Transaction<'_>,
    address: &str,
    pattern: &str,
    value: Option<&Value>,
) -> Result<Placed, DbError> {
    let Some(id) = account_id(tx, address)? else {
        return Ok(Placed::Waits);
    };

    match value {
        None => autodelete::store::remove_sender(tx, id, pattern)?,
        // Looked at as if it had been typed here: one that takes in everybody is not used, wherever
        // it comes from.
        Some(value) if autodelete::pattern::is_usable(pattern) => {
            let ignores_kept = value.get("ignoresKept").and_then(Value::as_bool);
            autodelete::store::put_sender(tx, id, pattern, ignores_kept.unwrap_or(false))?;
        }
        Some(_) => return Ok(Placed::NotUsed),
    }

    Ok(Placed::Done(None))
}

fn put_keep(
    tx: &Transaction<'_>,
    address: &str,
    word: &str,
    value: Option<&Value>,
) -> Result<Placed, DbError> {
    let Some(id) = account_id(tx, address)? else {
        return Ok(Placed::Waits);
    };

    match value {
        None => autodelete::store::remove_keep(tx, id, word)?,
        Some(Value::Bool(true))
            if autodelete::pattern::typed_keep_word(word).as_deref() == Some(word) =>
        {
            autodelete::store::put_keep(tx, id, word)?;
        }
        Some(_) => return Ok(Placed::NotUsed),
    }

    Ok(Placed::Done(None))
}

fn put_flag(tx: &Transaction<'_>, colour: &str, value: Option<&Value>) -> Result<Placed, DbError> {
    let name = match value {
        None => "",
        Some(Value::String(name)) if !name.trim().is_empty() => name.as_str(),
        Some(_) => return Ok(Placed::NotUsed),
    };

    Ok(match vip::rename_flag(tx, colour, name)? {
        Ok(()) => Placed::Done(None),
        Err(_) => Placed::NotUsed,
    })
}

fn put_smart(
    tx: &Transaction<'_>,
    value: Option<&Value>,
    number: Option<i64>,
) -> Result<Placed, DbError> {
    let Some(value) = value else {
        if let Some(number) = number {
            crate::rules::engine::smart_delete(tx, number)?;
        }
        return Ok(Placed::Done(None));
    };

    let Some(fields) = only_these(value, &["name", "icon", "order", "when"]) else {
        return Ok(Placed::NotUsed);
    };
    let (Some(name), Some(order), Some(when)) = (
        fields.get("name").and_then(Value::as_str),
        fields.get("order").and_then(whole_number),
        fields.get("when").and_then(predicate_in),
    ) else {
        return Ok(Placed::NotUsed);
    };
    let icon = fields.get("icon").and_then(Value::as_str);

    if let Some(number) = number {
        let updated = tx.execute(
            "UPDATE smart_mailbox SET name = ?2, icon = ?3, predicate_json = ?4, sort_order = ?5
              WHERE id = ?1",
            params![number, name, icon, when, order],
        )?;
        if updated > 0 {
            return Ok(Placed::Done(Some(number)));
        }
    }

    tx.execute(
        "INSERT INTO smart_mailbox (name, icon, match_all, predicate_json, sort_order)
         VALUES (?1, ?2, 1, ?3, ?4)",
        params![name, icon, when, order],
    )?;
    Ok(Placed::Done(Some(tx.last_insert_rowid())))
}

fn put_rule(
    tx: &Transaction<'_>,
    value: Option<&Value>,
    number: Option<i64>,
) -> Result<Placed, DbError> {
    let Some(value) = value else {
        if let Some(number) = number {
            crate::rules::engine::rule_delete(tx, number)?;
        }
        return Ok(Placed::Done(None));
    };

    let Some(fields) = only_these(value, &["name", "enabled", "order", "when", "do"]) else {
        return Ok(Placed::NotUsed);
    };
    let (Some(name), Some(enabled), Some(order), Some(when), Some(actions)) = (
        fields.get("name").and_then(Value::as_str),
        fields.get("enabled").and_then(Value::as_bool),
        fields.get("order").and_then(whole_number),
        fields.get("when").and_then(predicate_in),
        fields.get("do").and_then(Value::as_array),
    ) else {
        return Ok(Placed::NotUsed);
    };

    let actions = match actions_in(tx, actions)? {
        Actions::Understood(json) => json,
        Actions::Wait => return Ok(Placed::Waits),
        Actions::Unknown => return Ok(Placed::NotUsed),
    };

    if let Some(number) = number {
        let updated = tx.execute(
            "UPDATE rule
                SET name = ?2, enabled = ?3, predicate_json = ?4, actions_json = ?5, sort_order = ?6
              WHERE id = ?1",
            params![number, name, i64::from(enabled), when, actions, order],
        )?;
        if updated > 0 {
            return Ok(Placed::Done(Some(number)));
        }
    }

    tx.execute(
        "INSERT INTO rule (name, enabled, match_all, predicate_json, actions_json, sort_order)
         VALUES (?1, ?2, 1, ?3, ?4, ?5)",
        params![name, i64::from(enabled), when, actions, order],
    )?;
    Ok(Placed::Done(Some(tx.last_insert_rowid())))
}

fn put_pref(tx: &Transaction<'_>, name: &str, value: Option<&Value>) -> Result<Placed, DbError> {
    let Some(value) = value else {
        return Ok(Placed::NotUsed);
    };

    let one_of = |allowed: &[&str]| value.as_str().is_some_and(|text| allowed.contains(&text));
    let flag = |on: bool| if on { "1" } else { "0" };

    match name {
        "theme" if one_of(&["system", "light", "dark"]) => {
            set_fields(tx, DISPLAY, display_defaults(), &[("theme", value.clone())])?;
        }
        "density" if one_of(&["compact", "default", "comfortable"]) => {
            set_fields(
                tx,
                DISPLAY,
                display_defaults(),
                &[("density", value.clone())],
            )?;
        }
        "previewLines" => match whole_number(value).filter(|lines| (0..=5).contains(lines)) {
            Some(lines) => set_fields(tx, LAYOUT, Map::new(), &[("previewLines", lines.into())])?,
            None => return Ok(Placed::NotUsed),
        },
        "photos" if value.is_boolean() => {
            set_fields(tx, LAYOUT, Map::new(), &[("showPhotos", value.clone())])?;
        }
        "sortOrder" => match value.as_str().and_then(sort_order_in) {
            Some((field, ascending)) => set_fields(
                tx,
                LAYOUT,
                Map::new(),
                &[
                    ("sortField", field.into()),
                    ("sortAscending", ascending.into()),
                ],
            )?,
            None => return Ok(Placed::NotUsed),
        },
        "remoteImages" | "junkOnlyMarks" => match value.as_bool() {
            Some(on) if name == "remoteImages" => set_setting(tx, REMOTE_IMAGES, flag(on))?,
            Some(on) => set_setting(tx, JUNK_ONLY_MARKS, flag(on))?,
            None => return Ok(Placed::NotUsed),
        },
        "undoSeconds" => match whole_number(value) {
            Some(seconds) => {
                set_setting(tx, UNDO_SECONDS, &seconds.clamp(0, 60).to_string())?;
            }
            None => return Ok(Placed::NotUsed),
        },
        // `menuBar`, which Windows has none of, and whatever a newer version has.
        _ => return Ok(Placed::NotUsed),
    }

    Ok(Placed::Done(None))
}

/* -------------------------------------------------------------------- rules, there and back */

/// A stored rule's actions with its mailboxes named, or `None` when one of them is gone.
fn actions_out(conn: &Connection, json: &str) -> Result<Option<Value>, DbError> {
    let Ok(Value::Array(actions)) = serde_json::from_str::<Value>(json) else {
        return Ok(None);
    };

    let mut out = Vec::with_capacity(actions.len());
    for action in actions {
        if action.get("type").and_then(Value::as_str) != Some("moveTo") {
            out.push(action);
            continue;
        }

        let Some(mailbox) = action.get("value").and_then(whole_number) else {
            return Ok(None);
        };
        let named: Option<(String, String)> = conn
            .query_row(
                "SELECT account.email, mailbox.remote_path
                   FROM mailbox JOIN account ON account.id = mailbox.account_id
                  WHERE mailbox.id = ?1 AND account.imap_host IS NOT NULL",
                params![mailbox],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((account, path)) = named else {
            return Ok(None);
        };

        out.push(json!({ "type": "moveTo", "account": account, "path": path }));
    }

    Ok(Some(Value::Array(out)))
}

enum Actions {
    /// As `actions_json` has them.
    Understood(String),
    Wait,
    Unknown,
}

fn actions_in(tx: &Transaction<'_>, actions: &[Value]) -> Result<Actions, DbError> {
    let mut read = Vec::with_capacity(actions.len());
    let mut waits = false;

    for action in actions {
        if action.get("type").and_then(Value::as_str) == Some("moveTo") {
            let named = only_these(action, &["type", "account", "path"]).and_then(|fields| {
                Some((
                    fields.get("account")?.as_str()?,
                    fields.get("path")?.as_str()?,
                ))
            });
            let Some((account, path)) = named else {
                return Ok(Actions::Unknown);
            };
            match mailbox_id(tx, account, path)? {
                Some(mailbox) => read.push(Action::MoveTo(mailbox)),
                // Not returned at once: an action after it may be one that never can be used.
                None => waits = true,
            }
            continue;
        }

        match understood::<Action>(action) {
            Some(Action::SetColour(colour)) if !is_flag_colour(&colour) => {
                return Ok(Actions::Unknown);
            }
            Some(action) => read.push(action),
            None => return Ok(Actions::Unknown),
        }
    }

    if waits {
        return Ok(Actions::Wait);
    }

    Ok(serde_json::to_string(&read).map_or(Actions::Unknown, Actions::Understood))
}

/// A predicate as `predicate_json` has it, if every part of it is understood.
pub(super) fn predicate_in(when: &Value) -> Option<String> {
    let predicate: Predicate = understood(&with_values(when))?;
    serde_json::to_string(&predicate).ok()
}

/// Reads a value into a type of ours, and refuses it if anything was lost on the way.
///
/// `serde` passes over a field it does not know. In a rule that field may be a "not", and the
/// rule without it would file or delete the wrong mail.
fn understood<T: serde::de::DeserializeOwned + serde::Serialize>(value: &Value) -> Option<T> {
    let read: T = serde_json::from_value(value.clone()).ok()?;
    let again = serde_json::to_value(&read).ok()?;
    (canonical(&again) == canonical(value)).then_some(read)
}

/// The conditions with an empty `value` where none is written, which is allowed for a yes or no.
fn with_values(when: &Value) -> Value {
    match when {
        Value::Array(parts) => Value::Array(parts.iter().map(with_values).collect()),
        Value::Object(fields) => {
            let mut fields: Map<String, Value> = fields
                .iter()
                .map(|(name, value)| (name.clone(), with_values(value)))
                .collect();
            if fields.contains_key("field") && fields.contains_key("op") {
                fields
                    .entry("value")
                    .or_insert_with(|| Value::String(String::new()));
            }
            Value::Object(fields)
        }
        other => other.clone(),
    }
}

/* --------------------------------------------------------------------------- small things */

/// The fields of an object that has no others than these.
fn only_these<'a>(value: &'a Value, names: &[&str]) -> Option<&'a Map<String, Value>> {
    value
        .as_object()
        .filter(|fields| fields.keys().all(|name| names.contains(&name.as_str())))
}

/// The provider as the format names it. An old store may have one of the older names.
fn provider_name(id: &str) -> &'static str {
    match id {
        "gmail" => "google",
        "outlook" => "microsoft",
        id => Provider::from_id(id).unwrap_or(Provider::Other).id(),
    }
}

fn account_id(conn: &Connection, address: &str) -> Result<Option<i64>, DbError> {
    Ok(conn
        .query_row(
            "SELECT id FROM account WHERE email = ?1 AND imap_host IS NOT NULL",
            params![address],
            |row| row.get(0),
        )
        .optional()?)
}

fn mailbox_id(conn: &Connection, address: &str, path: &str) -> Result<Option<i64>, DbError> {
    Ok(conn
        .query_row(
            "SELECT mailbox.id FROM mailbox JOIN account ON account.id = mailbox.account_id
              WHERE account.email = ?1 AND account.imap_host IS NOT NULL
                AND mailbox.remote_path = ?2",
            params![address, path],
            |row| row.get(0),
        )
        .optional()?)
}

pub fn setting(conn: &Connection, key: &str) -> Result<Option<String>, DbError> {
    Ok(conn
        .query_row(
            "SELECT value FROM setting WHERE key = ?1",
            params![key],
            |row| row.get(0),
        )
        .optional()?)
}

pub fn set_setting(conn: &Connection, key: &str, value: &str) -> Result<(), DbError> {
    conn.execute(
        "INSERT INTO setting (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

/// A setting that holds an object. One that cannot be read is an empty one.
fn object(conn: &Connection, key: &str) -> Result<Map<String, Value>, DbError> {
    Ok(setting(conn, key)?
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default())
}

fn set_fields(
    conn: &Connection,
    key: &str,
    usual: Map<String, Value>,
    fields: &[(&str, Value)],
) -> Result<(), DbError> {
    let mut all = usual;
    all.extend(object(conn, key)?);
    for (name, value) in fields {
        all.insert((*name).into(), value.clone());
    }
    set_setting(conn, key, &canonical(&Value::Object(all)))
}

/// `DEFAULT_PREFERENCES` in src/lib/appearance.ts: the window expects all four to be there.
fn display_defaults() -> Map<String, Value> {
    [
        ("theme", "system"),
        ("density", "default"),
        ("transparency", "system"),
        ("accent", "system"),
    ]
    .into_iter()
    .map(|(name, value)| (name.to_string(), value.into()))
    .collect()
}

/// The sort order's name in the format, the window's field, and whether it ascends.
const SORT_ORDERS: [(&str, &str, bool); 5] = [
    ("newestFirst", "date", false),
    ("oldestFirst", "date", true),
    ("sender", "from", true),
    ("subject", "subject", true),
    ("size", "size", false),
];

fn sort_order_out(layout: &Map<String, Value>) -> Option<&'static str> {
    let field = layout.get("sortField")?.as_str()?;
    let ascending = layout.get("sortAscending")?.as_bool()?;

    SORT_ORDERS
        .iter()
        .find(|(_, name, up)| *name == field && *up == ascending)
        .map(|(order, ..)| *order)
}

fn sort_order_in(order: &str) -> Option<(&'static str, bool)> {
    SORT_ORDERS
        .iter()
        .find(|(name, ..)| *name == order)
        .map(|(_, field, ascending)| (*field, *ascending))
}

/// A random UUID, version 4.
pub fn new_id() -> String {
    use rand::RngCore;

    let mut bytes = [0u8; 16];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;

    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}
