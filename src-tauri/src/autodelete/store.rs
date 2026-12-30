//! The tables of Auto-Delete: the lists and the times of each account, how its runs went, and the
//! log of what was moved. Migration 0022.

use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde_json::{json, Value};

use crate::carry::items::whole_number;
use crate::db::DbError;

use super::pattern::normalise;
use super::schedule::{Schedule, SHORTEST, TRIES};
use super::service::AutoDeleteEntry;
use super::turns::Mark;

/// Mail of the last day, at seven in the morning and nine in the evening.
const USUAL_HOURS: i64 = 24;
const USUAL_TIMES: [i64; 2] = [420, 1260];

/// When mail is cleared, and how old it may be. The item `autodelete/<address>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Times {
    /// `None`: mail of any age.
    pub hours: Option<i64>,
    pub schedule: Schedule,
}

impl Default for Times {
    fn default() -> Self {
        Self {
            hours: Some(USUAL_HOURS),
            schedule: Schedule {
                times: USUAL_TIMES.to_vec(),
                every: None,
            },
        }
    }
}

impl Times {
    /// `None` for what is no answer to when mail is to go. `hours` left out altogether is a mistake
    /// and means the usual day; taken for "any age", it would clear a whole mailbox.
    pub fn read(value: &Value) -> Option<Self> {
        let fields = value.as_object()?;

        let hours = match fields.get("hours") {
            None => Some(USUAL_HOURS),
            Some(Value::Null) => None,
            Some(hours) => Some(whole_number(hours).filter(|hours| *hours > 0)?),
        };
        let every = match fields.get("every") {
            None | Some(Value::Null) => None,
            Some(every) => Some(whole_number(every).filter(|every| *every > 0)?),
        };
        let times = match fields.get("times") {
            None | Some(Value::Null) => Vec::new(),
            Some(times) => times
                .as_array()?
                .iter()
                .map(whole_number)
                .collect::<Option<Vec<_>>>()?,
        };

        Some(Self::of(hours, times, every))
    }

    pub fn of(hours: Option<i64>, mut times: Vec<i64>, every: Option<i64>) -> Self {
        times.retain(|time| (0..24 * 60).contains(time));
        times.sort_unstable();
        times.dedup();

        Self {
            hours: hours.map(|hours| hours.max(1)),
            schedule: Schedule {
                times,
                every: every.map(|every| every.max(SHORTEST)),
            },
        }
    }

    fn write(&self) -> Value {
        json!({
            "hours": self.hours,
            "times": self.schedule.times,
            "every": self.schedule.every,
        })
    }
}

/// One line of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sender {
    pub pattern: String,
    /// Its mail goes even with a word in the subject that keeps mail.
    pub ignores_kept: bool,
}

/// Everything about one account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub account_id: i64,
    pub address: String,
    pub enabled: bool,
    pub switched_on_at: Option<i64>,
    pub times: Times,
    pub changed_at: Option<i64>,
    pub senders: Vec<Sender>,
    pub keep: Vec<String>,
    pub last_run_at: Option<i64>,
    pub last_moved: i64,
    pub tried_at: Option<i64>,
    pub failures: i64,
    pub trouble: Option<String>,
}

/// `None` for an account that is on no server, or is gone.
pub fn settings(conn: &Connection, account_id: i64) -> Result<Option<Settings>, DbError> {
    let found = conn
        .query_row(
            "SELECT account.email, COALESCE(a.enabled, 0), a.switched_on_at, a.hours, a.times_json,
                    a.every, a.changed_at, a.last_run_at, COALESCE(a.last_moved, 0), a.tried_at,
                    COALESCE(a.failures, 0), a.trouble, a.account_id IS NULL
               FROM account LEFT JOIN autodelete AS a ON a.account_id = account.id
              WHERE account.id = ?1 AND account.imap_host IS NOT NULL",
            [account_id],
            |row| {
                let is_new: bool = row.get(12)?;
                let times = if is_new {
                    Times::default()
                } else {
                    let times: String = row.get(4)?;
                    Times::of(
                        row.get(3)?,
                        serde_json::from_str(&times).unwrap_or_default(),
                        row.get(5)?,
                    )
                };

                Ok(Settings {
                    account_id,
                    address: row.get(0)?,
                    enabled: row.get(1)?,
                    switched_on_at: row.get(2)?,
                    times,
                    changed_at: row.get(6)?,
                    senders: Vec::new(),
                    keep: Vec::new(),
                    last_run_at: row.get(7)?,
                    last_moved: row.get(8)?,
                    tried_at: row.get(9)?,
                    failures: row.get(10)?,
                    trouble: row.get(11)?,
                })
            },
        )
        .optional()?;

    let Some(mut settings) = found else {
        return Ok(None);
    };
    settings.senders = conn
        .prepare(
            "SELECT pattern, ignores_kept FROM autodelete_sender
              WHERE account_id = ?1 ORDER BY pattern",
        )?
        .query_map([account_id], |row| {
            Ok(Sender {
                pattern: row.get(0)?,
                ignores_kept: row.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    settings.keep = conn
        .prepare("SELECT word FROM autodelete_keep WHERE account_id = ?1 ORDER BY word")?
        .query_map([account_id], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;

    Ok(Some(settings))
}

/// Every account that is looked at for mail at all, whether it is on or not: a run can be asked for
/// where it is off, and the other computers have to hear what that moved.
pub fn all(conn: &Connection) -> Result<Vec<Settings>, DbError> {
    let ids: Vec<i64> = conn
        .prepare(
            "SELECT id FROM account WHERE sync_enabled = 1 AND imap_host IS NOT NULL
              ORDER BY sort_order, id",
        )?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;

    let mut all = Vec::new();
    for id in ids {
        all.extend(settings(conn, id)?);
    }
    Ok(all)
}

/* ------------------------------------------------------------------------- the user's part */

fn row_for(tx: &Transaction<'_>, account_id: i64) -> Result<(), DbError> {
    tx.execute(
        "INSERT OR IGNORE INTO autodelete (account_id) VALUES (?1)",
        [account_id],
    )?;
    Ok(())
}

/// `now` is in milliseconds, here and everywhere below.
pub fn set_enabled(
    tx: &Transaction<'_>,
    account_id: i64,
    enabled: bool,
    now: i64,
) -> Result<(), DbError> {
    row_for(tx, account_id)?;
    // Switched on again while it is on, it does not start anew.
    tx.execute(
        "UPDATE autodelete
            SET switched_on_at = CASE WHEN ?2 AND NOT enabled THEN ?3 ELSE switched_on_at END,
                failures = 0, tried_at = NULL, trouble = NULL,
                enabled = ?2
          WHERE account_id = ?1",
        params![account_id, enabled, now],
    )?;
    Ok(())
}

pub fn set_times(
    tx: &Transaction<'_>,
    account_id: i64,
    times: &Times,
    now: i64,
) -> Result<(), DbError> {
    row_for(tx, account_id)?;

    let written = serde_json::to_string(&times.schedule.times).unwrap_or_else(|_| "[]".into());
    // How old mail may be is no question of when, and does not put the next run off.
    tx.execute(
        "UPDATE autodelete
            SET changed_at = CASE WHEN times_json = ?3 AND every IS ?4 THEN changed_at ELSE ?5 END,
                hours = ?2, times_json = ?3, every = ?4, chosen = 1
          WHERE account_id = ?1",
        params![account_id, times.hours, written, times.schedule.every, now],
    )?;
    Ok(())
}

pub fn put_sender(
    tx: &Transaction<'_>,
    account_id: i64,
    pattern: &str,
    ignores_kept: bool,
) -> Result<(), DbError> {
    tx.execute(
        "INSERT INTO autodelete_sender (account_id, pattern, ignores_kept) VALUES (?1, ?2, ?3)
         ON CONFLICT(account_id, pattern) DO UPDATE SET ignores_kept = excluded.ignores_kept",
        params![account_id, pattern, ignores_kept],
    )?;
    Ok(())
}

/// Whether it was not there before. One that is keeps what was said about it.
pub fn add_sender(tx: &Transaction<'_>, account_id: i64, pattern: &str) -> Result<bool, DbError> {
    Ok(tx.execute(
        "INSERT OR IGNORE INTO autodelete_sender (account_id, pattern) VALUES (?1, ?2)",
        params![account_id, pattern],
    )? > 0)
}

pub fn remove_sender(tx: &Transaction<'_>, account_id: i64, pattern: &str) -> Result<(), DbError> {
    tx.execute(
        "DELETE FROM autodelete_sender WHERE account_id = ?1 AND pattern = ?2",
        params![account_id, pattern],
    )?;
    Ok(())
}

pub fn put_keep(tx: &Transaction<'_>, account_id: i64, word: &str) -> Result<(), DbError> {
    tx.execute(
        "INSERT OR IGNORE INTO autodelete_keep (account_id, word) VALUES (?1, ?2)",
        params![account_id, word],
    )?;
    Ok(())
}

pub fn remove_keep(tx: &Transaction<'_>, account_id: i64, word: &str) -> Result<(), DbError> {
    tx.execute(
        "DELETE FROM autodelete_keep WHERE account_id = ?1 AND word = ?2",
        params![account_id, word],
    )?;
    Ok(())
}

/* ------------------------------------------------------------------------ how a run went */

/// A run that got to its end. What the server would not move is no failure of the run, and is said.
pub fn ran(
    tx: &Transaction<'_>,
    account_id: i64,
    began: i64,
    moved: usize,
    refused: usize,
) -> Result<(), DbError> {
    row_for(tx, account_id)?;
    let trouble = match refused {
        0 => None,
        1 => Some("The mail server would not move one message. It is tried again.".to_string()),
        many => Some(format!(
            "The mail server would not move {many} messages. They are tried again."
        )),
    };
    tx.execute(
        "UPDATE autodelete
            SET last_run_at = ?2, last_moved = ?3, tried_at = NULL, failures = 0, trouble = ?4
          WHERE account_id = ?1",
        params![
            account_id,
            began,
            i64::try_from(moved).unwrap_or(i64::MAX),
            trouble
        ],
    )?;
    Ok(())
}

pub fn failed(tx: &Transaction<'_>, account_id: i64, now: i64, why: &str) -> Result<(), DbError> {
    row_for(tx, account_id)?;
    tx.execute(
        // The next one that is due has tries of its own.
        "UPDATE autodelete
            SET tried_at = ?2, trouble = ?3,
                failures = CASE WHEN failures >= ?4 THEN 1 ELSE failures + 1 END
          WHERE account_id = ?1",
        params![account_id, now, why, TRIES],
    )?;
    Ok(())
}

/* ------------------------------------------------------------------------------- the log */

/// What became of a message the server was asked to move.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// It has not answered yet, or the answer was lost.
    Moving,
    Moved,
    /// It would not, and the message is where it was.
    Refused,
    /// Never asked for: the user was reminded of this one, and it stays.
    Reminded,
}

impl State {
    fn as_str(self) -> &'static str {
        match self {
            State::Moving => "moving",
            State::Moved => "moved",
            State::Refused => "refused",
            State::Reminded => "reminded",
        }
    }
}

/// A message as the log has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub message_id: Option<String>,
    pub from_name: Option<String>,
    pub from: String,
    pub subject: String,
    pub received_at: i64,
    pub mailbox: String,
    pub uid: u32,
    pub uid_validity: Option<u32>,
}

impl Entry {
    pub fn mark(&self) -> Mark {
        Mark::of(
            self.message_id.as_deref(),
            &normalise(&self.from),
            &self.subject,
            self.received_at,
        )
    }
}

/// Notes what is about to be moved, and returns the number of each.
pub fn note(
    tx: &Transaction<'_>,
    account_id: i64,
    now: i64,
    entries: &[Entry],
) -> Result<Vec<i64>, DbError> {
    let mut statement = tx.prepare(
        "INSERT INTO autodelete_log
             (account_id, moved_at, message_id, from_name, from_addr, subject, received_at,
              mailbox, uid, uid_validity, state)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 'moving')",
    )?;

    let mut numbers = Vec::with_capacity(entries.len());
    for entry in entries {
        // Refused before, and asked for again: one line for one message.
        tx.execute(
            "DELETE FROM autodelete_log
              WHERE account_id = ?1 AND state = 'refused' AND mailbox = ?2 AND uid = ?3
                AND uid_validity IS ?4",
            params![account_id, entry.mailbox, entry.uid, entry.uid_validity],
        )?;
        statement.execute(params![
            account_id,
            now,
            entry.message_id,
            entry.from_name,
            entry.from,
            entry.subject,
            entry.received_at,
            entry.mailbox,
            entry.uid,
            entry.uid_validity,
        ])?;
        numbers.push(tx.last_insert_rowid());
    }
    Ok(numbers)
}

pub fn became(tx: &Transaction<'_>, numbers: &[i64], state: State) -> Result<(), DbError> {
    let mut statement = tx.prepare("UPDATE autodelete_log SET state = ?2 WHERE id = ?1")?;
    for number in numbers {
        statement.execute(params![number, state.as_str()])?;
    }
    Ok(())
}

/// Notes that these have come back as reminders. The reminder is gone from the message then, and a
/// message somebody asked to see again at three must not be in the Bin by four.
pub fn reminded(tx: &Transaction<'_>, message_ids: &[i64], now: i64) -> Result<(), DbError> {
    let mut statement = tx.prepare(
        "INSERT INTO autodelete_log
             (account_id, moved_at, message_id, from_name, from_addr, subject, received_at,
              mailbox, uid, uid_validity, state)
         SELECT message.account_id, ?2, message.message_id, message.from_name, message.from_addr,
                COALESCE(message.subject, ''), message.date_received, mailbox.remote_path,
                message.uid, mailbox.uid_validity, 'reminded'
           FROM message
           JOIN mailbox ON mailbox.id = message.mailbox_id
           JOIN account ON account.id = message.account_id
          WHERE message.id = ?1 AND message.from_addr IS NOT NULL
            AND account.imap_host IS NOT NULL",
    )?;
    for id in message_ids {
        statement.execute(params![id, now])?;
    }
    Ok(())
}

pub fn has_unsettled(conn: &Connection, account_id: i64) -> Result<bool, DbError> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM autodelete_log WHERE account_id = ?1 AND state = 'moving')",
        [account_id],
        |row| row.get(0),
    )?)
}

/// Finds out what became of those whose answer was lost. Only right after the account was read
/// from the server: a message that is still where it was, under the same number, was not moved.
///
/// Taking them all for moved would have those that were not left alone for ever, as if the user
/// had taken them back.
pub fn settle(tx: &Transaction<'_>, account_id: i64) -> Result<(), DbError> {
    tx.execute(
        "UPDATE autodelete_log
            SET state = CASE WHEN EXISTS (
                    SELECT 1 FROM message
                      JOIN mailbox ON mailbox.id = message.mailbox_id
                     WHERE mailbox.account_id = autodelete_log.account_id
                       AND mailbox.remote_path = autodelete_log.mailbox
                       AND mailbox.uid_validity IS autodelete_log.uid_validity
                       AND message.uid = autodelete_log.uid
                ) THEN 'refused' ELSE 'moved' END
          WHERE account_id = ?1 AND state = 'moving'",
        [account_id],
    )?;
    Ok(())
}

/// What the server has moved, for knowing it again. With `since`, in milliseconds, only mail that
/// is no older.
pub fn moved(conn: &Connection, account_id: i64, since: Option<i64>) -> Result<Vec<Mark>, DbError> {
    marks(conn, account_id, State::Moved, since)
}

/// What it would not move: to be tried again, however old it has become.
pub fn refused(conn: &Connection, account_id: i64) -> Result<Vec<Mark>, DbError> {
    marks(conn, account_id, State::Refused, None)
}

/// Of the ones the user has been reminded of: from whom, and how to know it again.
pub fn already_reminded(
    conn: &Connection,
    account_id: i64,
    since: Option<i64>,
) -> Result<Vec<(String, Mark)>, DbError> {
    log(conn, account_id, State::Reminded, since)
}

fn marks(
    conn: &Connection,
    account_id: i64,
    state: State,
    since: Option<i64>,
) -> Result<Vec<Mark>, DbError> {
    let log = log(conn, account_id, state, since)?;
    Ok(log.into_iter().map(|(_, mark)| mark).collect())
}

fn log(
    conn: &Connection,
    account_id: i64,
    state: State,
    since: Option<i64>,
) -> Result<Vec<(String, Mark)>, DbError> {
    let since = since.map(|at| at.div_euclid(1_000));
    Ok(conn
        .prepare(
            "SELECT message_id, from_addr, subject, received_at FROM autodelete_log
              WHERE account_id = ?1 AND state = ?2
                AND received_at >= COALESCE(?3, received_at)
              ORDER BY id DESC",
        )?
        .query_map(params![account_id, state.as_str(), since], |row| {
            let message_id: Option<String> = row.get(0)?;
            let (from, subject): (String, String) = (row.get(1)?, row.get(2)?);
            let mark = Mark::of(
                message_id.as_deref(),
                &normalise(&from),
                &subject,
                row.get(3)?,
            );
            Ok((from, mark))
        })?
        .collect::<rusqlite::Result<_>>()?)
}

/// The last of what was moved and what was refused, newest first, for the page.
pub fn activity(
    conn: &Connection,
    account_id: i64,
    most: i64,
) -> Result<Vec<AutoDeleteEntry>, DbError> {
    Ok(conn
        .prepare(
            "SELECT id, moved_at, from_name, from_addr, subject, state FROM autodelete_log
              WHERE account_id = ?1 AND state IN ('moved', 'refused')
              ORDER BY moved_at DESC, id DESC LIMIT ?2",
        )?
        .query_map([account_id, most], |row| {
            let name: Option<String> = row.get(2)?;
            let address: String = row.get(3)?;
            let state: String = row.get(5)?;
            Ok(AutoDeleteEntry {
                id: row.get(0)?,
                moved_at: row.get(1)?,
                from: name
                    .filter(|name| !name.trim().is_empty())
                    .unwrap_or(address),
                subject: row.get(4)?,
                was_refused: state == State::Refused.as_str(),
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

/* ----------------------------------------------------------------- for the other computers */

/// What there is to share, by address.
#[derive(Debug, Default)]
pub struct Shared {
    /// The accounts it is on for, on this computer.
    pub cleans: Vec<String>,
    pub schedules: Vec<(String, Value)>,
    pub senders: Vec<(String, String, bool)>,
    pub keep: Vec<(String, String)>,
}

pub fn to_share(conn: &Connection) -> Result<Shared, DbError> {
    let mut shared = Shared::default();

    let mut statement = conn.prepare(
        "SELECT account.id, a.enabled, a.chosen FROM account
           JOIN autodelete AS a ON a.account_id = account.id
          WHERE account.imap_host IS NOT NULL ORDER BY account.email",
    )?;
    let rows: Vec<(i64, bool, bool)> = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, enabled, chosen) in rows {
        let Some(settings) = settings(conn, id)? else {
            continue;
        };
        if chosen {
            shared
                .schedules
                .push((settings.address.clone(), settings.times.write()));
        }
        if enabled {
            shared.cleans.push(settings.address);
        }
    }

    shared.senders = conn
        .prepare(
            "SELECT account.email, s.pattern, s.ignores_kept FROM autodelete_sender AS s
               JOIN account ON account.id = s.account_id WHERE account.imap_host IS NOT NULL",
        )?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    shared.keep = conn
        .prepare(
            "SELECT account.email, k.word FROM autodelete_keep AS k
               JOIN account ON account.id = k.account_id WHERE account.imap_host IS NOT NULL",
        )?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;

    Ok(shared)
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;
