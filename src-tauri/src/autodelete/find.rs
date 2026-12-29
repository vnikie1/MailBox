//! What a run would move, and what it would leave and why. docs/settings-format.md, "What it
//! clears".
//!
//! Looked for in the store, which has just been brought up to date, and not on the server: a search
//! there answers differently from provider to provider. The server is asked once more, about what
//! was found, before anything goes; see `run`.

use std::collections::{HashMap, HashSet};

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use ts_rs::TS;

use crate::db::DbError;
use crate::sync::mailboxes::{role_from_name, Role};

use super::pattern::{domain_of, fits, keep_word, normalise};
use super::store::{self, Entry, Sender, Settings};
use super::turns::{Cleaned, Mark, Moved};

/// Why a message from a listed sender stays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub enum Stays {
    Flagged,
    /// A word in its subject keeps it.
    KeepWord,
    /// The user has taken it back out of the Bin.
    TakenBack,
    /// The user wants to be reminded of it.
    Reminder,
}

/// A message from a listed sender, new enough to go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// The row in `message`.
    pub id: i64,
    pub mailbox_id: i64,
    pub entry: Entry,
    /// `None`: it goes.
    pub stays: Option<Stays>,
}

/// The mailbox everything is moved to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bin {
    pub mailbox_id: i64,
    pub path: String,
}

pub fn bin(conn: &Connection, account_id: i64) -> Result<Option<Bin>, DbError> {
    Ok(conn
        .query_row(
            "SELECT id, remote_path FROM mailbox WHERE account_id = ?1 AND role = 'trash'",
            [account_id],
            |row| {
                Ok(Bin {
                    mailbox_id: row.get(0)?,
                    path: row.get(1)?,
                })
            },
        )
        .optional()?)
}

struct Place {
    path: String,
    validity: Option<u32>,
    is_inbox: bool,
}

/// The mailboxes that are looked in: all but the ones that are for something else, a second one of
/// those included, which has only the name.
fn places(conn: &Connection, account_id: i64) -> Result<HashMap<i64, Place>, DbError> {
    let is_other = |role: Role| {
        matches!(
            role,
            Role::Sent | Role::Drafts | Role::Junk | Role::Trash | Role::All
        )
    };

    let mut statement = conn.prepare(
        "SELECT id, remote_path, role, uid_validity, delimiter FROM mailbox WHERE account_id = ?1",
    )?;
    let mut rows = statement.query([account_id])?;
    let mut places = HashMap::new();

    while let Some(row) = rows.next()? {
        let (path, role): (String, Option<String>) = (row.get(1)?, row.get(2)?);
        let delimiter: Option<String> = row.get(4)?;
        let role = match role.as_deref().and_then(Role::parse) {
            Some(role) => Some(role),
            None => role_from_name(&path, delimiter.as_deref()),
        };
        if role.is_some_and(is_other) {
            continue;
        }

        let validity: Option<i64> = row.get(3)?;
        places.insert(
            row.get(0)?,
            Place {
                path,
                validity: validity.and_then(|validity| u32::try_from(validity).ok()),
                is_inbox: role == Some(Role::Inbox),
            },
        );
    }

    Ok(places)
}

/// The senders of an account, asked about one address after the other.
pub struct Senders<'a> {
    senders: &'a [Sender],
    own: String,
}

impl<'a> Senders<'a> {
    pub fn new(settings: &'a Settings) -> Self {
        Self {
            senders: &settings.senders,
            own: normalise(&settings.address),
        }
    }

    /// Whether mail from `address` goes, and if so whether it goes in spite of a keep word.
    pub fn meant(&self, address: &str) -> Option<bool> {
        let address = normalise(address);
        // A domain does not mean oneself.
        let is_own = address == self.own;

        let mut meant = None;
        for sender in self.senders {
            if (is_own && sender.pattern != address) || !fits(&sender.pattern, &address) {
                continue;
            }
            // Listed twice, the one that says more counts.
            meant = Some(meant.unwrap_or(false) || sender.ignores_kept);
        }
        meant
    }
}

/// Everything from a listed sender that is newer than `cut_off`, newest first. In milliseconds;
/// `None` is mail of any age.
pub fn find(
    conn: &Connection,
    settings: &Settings,
    cleaned: Option<&Cleaned>,
    cut_off: Option<i64>,
) -> Result<Vec<Found>, DbError> {
    if settings.senders.is_empty() {
        return Ok(Vec::new());
    }

    let account_id = settings.account_id;
    let places = places(conn, account_id)?;
    let senders = Senders::new(settings);

    let own = store::moved(conn, account_id, None)?;
    let theirs = cleaned
        .map(|cleaned| cleaned.moved.clone())
        .unwrap_or_default();
    let taken_back = Moved::new(own.into_iter().chain(theirs));
    let refused: HashSet<Mark> = store::refused(conn, account_id)?.into_iter().collect();
    let reminded = store::already_reminded(conn, account_id, None)?;
    let reminded = Moved::new(reminded.into_iter().map(|(_, mark)| mark));

    // Gmail lists one message under each of its labels. Flagged is flagged, whichever copy of it
    // somebody has flagged.
    let flagged: HashSet<String> = conn
        .prepare(
            "SELECT DISTINCT gm_msgid FROM message
              WHERE account_id = ?1 AND flag_flagged = 1 AND gm_msgid IS NOT NULL",
        )?
        .query_map([account_id], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;

    // Mail that is not on the server under a number of its own is on its way somewhere: the user
    // has just moved it. And what the server refused is tried again however old it is by now.
    let since = cut_off
        .filter(|_| refused.is_empty())
        .map(|at| at.div_euclid(1_000));
    let mut statement = conn.prepare(
        "SELECT id, mailbox_id, uid, message_id, from_name, from_addr, COALESCE(subject, ''),
                date_received, flag_flagged, snooze_until, gm_msgid
           FROM message
          WHERE account_id = ?1 AND uid > 0 AND flag_draft = 0 AND flag_deleted = 0
            AND from_addr IS NOT NULL AND date_received >= COALESCE(?2, date_received)
          ORDER BY date_received DESC, id DESC",
    )?;
    let mut rows = statement.query(params![account_id, since])?;

    let mut found: Vec<Found> = Vec::new();
    let mut copies: HashMap<String, usize> = HashMap::new();
    // Most senders are asked about many times over.
    let mut known: HashMap<String, Option<bool>> = HashMap::new();

    while let Some(row) = rows.next()? {
        let mailbox_id: i64 = row.get(1)?;
        let Some(place) = places.get(&mailbox_id) else {
            continue;
        };
        let from: String = row.get(5)?;
        let meant = *known
            .entry(from)
            .or_insert_with_key(|from| senders.meant(from));
        let Some(ignores_kept) = meant else {
            continue;
        };

        let uid: i64 = row.get(2)?;
        let Ok(uid) = u32::try_from(uid) else {
            continue;
        };
        let entry = Entry {
            message_id: row.get(3)?,
            from_name: row.get(4)?,
            from: row.get(5)?,
            subject: row.get(6)?,
            received_at: row.get(7)?,
            mailbox: place.path.clone(),
            uid,
            uid_validity: place.validity,
        };
        let mark = entry.mark();
        let is_new = cut_off.is_none_or(|at| entry.received_at.saturating_mul(1_000) >= at);
        if !is_new && !refused.contains(&mark) {
            continue;
        }

        let gm_msgid: Option<String> = row.get(10)?;
        let is_flagged: bool = row.get(8)?;
        let snoozed: Option<i64> = row.get(9)?;
        let subject = keep_word(&entry.subject);
        let stays = if is_flagged || gm_msgid.as_ref().is_some_and(|id| flagged.contains(id)) {
            Some(Stays::Flagged)
        } else if snoozed.is_some() || reminded.has(&mark) {
            Some(Stays::Reminder)
        } else if taken_back.has(&mark) {
            Some(Stays::TakenBack)
        } else if !ignores_kept
            && settings
                .keep
                .iter()
                .any(|word| subject.contains(word.as_str()))
        {
            Some(Stays::KeepWord)
        } else {
            None
        };

        let this = Found {
            id: row.get(0)?,
            mailbox_id,
            entry,
            stays,
        };
        // One message under several labels goes once, out of the Inbox if it is there.
        if let Some(gm_msgid) = gm_msgid {
            if let Some(at) = copies.get(&gm_msgid) {
                if place.is_inbox {
                    // A reminder is set on one copy, and is about the message.
                    let stays = found[*at].stays.or(this.stays);
                    found[*at] = Found { stays, ..this };
                } else {
                    found[*at].stays = found[*at].stays.or(this.stays);
                }
                continue;
            }
            copies.insert(gm_msgid, found.len());
        }
        found.push(this);
    }

    Ok(found)
}

/// Mail from listed senders that has a reminder, or has come back as one. The reminder is known on
/// this computer alone, and the others would clear the message.
pub fn reminders(
    conn: &Connection,
    settings: &Settings,
    since: Option<i64>,
) -> Result<Vec<Mark>, DbError> {
    let senders = Senders::new(settings);
    let mut marks: Vec<Mark> = store::already_reminded(conn, settings.account_id, since)?
        .into_iter()
        .filter(|(from, _)| senders.meant(from).is_some())
        .map(|(_, mark)| mark)
        .collect();

    let mut statement = conn.prepare(
        "SELECT message_id, from_addr, COALESCE(subject, ''), date_received FROM message
          WHERE account_id = ?1 AND snooze_until IS NOT NULL AND from_addr IS NOT NULL
            AND date_received >= COALESCE(?2, date_received)",
    )?;
    let since = since.map(|at| at.div_euclid(1_000));
    let mut rows = statement.query(params![settings.account_id, since])?;
    while let Some(row) = rows.next()? {
        let (message_id, from): (Option<String>, String) = (row.get(0)?, row.get(1)?);
        let subject: String = row.get(2)?;
        if senders.meant(&from).is_some() {
            marks.push(Mark::of(
                message_id.as_deref(),
                &normalise(&from),
                &subject,
                row.get(3)?,
            ));
        }
    }
    Ok(marks)
}

/// The domain of an address, for offering to list everybody there.
pub fn domain(address: &str) -> Option<String> {
    let address = normalise(address);
    address
        .contains('@')
        .then(|| domain_of(&address).to_string())
        .filter(|domain| !domain.is_empty())
}

#[cfg(test)]
#[path = "find_tests.rs"]
mod tests;
