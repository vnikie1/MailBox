//! Messages moved here that never got a number from the server.
//!
//! A message moved here is *parked*: its row is in the mailbox it was moved to, under a negative
//! UID, until that mailbox is read and `persist::write_batch` finds the message there. What has left
//! a mailbox is found by UID. So a message that was gone again before the mailbox was read, taken
//! back on a phone or erased with the whole Bin, kept its row there for good: never numbered, and
//! never missed. It was in the Bin here and in the Inbox as well, and no later sync, nor Rebuild,
//! made it go (seen in the trial of Auto-Delete with two real apps, 2026-12-30; any move did it).
//!
//! After a mailbox has been read, the rows that were parked in it before are asked about:
//!
//! * the server has the message there: the row takes its number;
//! * it does not, and still has it where it came from, because the move was never made: the row goes
//!   back there. Nothing else would show the message, as the mailbox it is in is not read again;
//! * it has it in neither: the row goes. Where the message is now, it has a row of its own.
//!
//! **An answer that is not one removes nothing.** A refusal, a mailbox that says it holds messages
//! and lists none, a search that does not find what is known to be there: the row stays, and the next
//! sync asks again.

use std::collections::{HashMap, HashSet};

use rusqlite::{params, Connection, Transaction};

use crate::db::{Db, DbError};

use super::fetch::{self, Fetched, Flags};
use super::ops;
use super::persist;
use super::session::{Caps, ImapSession, SyncError};

/// How many messages without a row here are looked through, one by one, for the parked ones. With
/// more than that the server is asked for each by its `Message-ID`.
const MOST_READ: usize = 200;

/// How many are asked for by `Message-ID` in one pass. The rest are asked for in the next.
const MOST_ASKED: usize = 50;

/// A parked row, and what its message is known by.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Parked {
    id: i64,
    message_id: Option<String>,
    from_addr: Option<String>,
    subject: Option<String>,
    date_sent: i64,
    size: i64,
    /// Where it was moved from, and its UID there if that was known.
    origin: Option<(i64, Option<u32>)>,
}

impl Parked {
    /// The same in everything the server cannot have changed.
    fn is_exactly(&self, message: &Fetched) -> bool {
        self.is_called_like(message)
            && self.from_addr == message.envelope.from_addr()
            && self.subject.as_deref().unwrap_or_default() == message.envelope.subject
            && self.date_sent == message.envelope.date_sent
            && self.size == i64::from(message.size)
    }

    /// The same as `write_batch` sees it: by `Message-ID`, and without one by everything else.
    fn is(&self, message: &Fetched) -> bool {
        self.is_exactly(message) || (self.message_id.is_some() && self.is_called_like(message))
    }

    fn is_called_like(&self, message: &Fetched) -> bool {
        self.message_id.as_deref() == named(message.envelope.message_id.as_deref())
    }
}

fn named(message_id: Option<&str>) -> Option<&str> {
    message_id.map(str::trim).filter(|id| !id.is_empty())
}

/// What the server said about a parked row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Answer {
    /// It has the message in this mailbox, under this number.
    Here {
        mailbox_id: i64,
        uid: u32,
        flags: Flags,
    },
    /// It has it neither where the row is nor where the row came from.
    Nowhere,
}

/// Where a mailbox is, for selecting it.
#[derive(Debug, Clone)]
struct Place {
    path: String,
    validity: Option<u32>,
    /// The UIDs that have a row here.
    held: HashSet<u32>,
    /// One of them, with its `Message-ID`: what a search that works must find.
    known: Option<(u32, String)>,
}

/// The rows parked in a mailbox whose move the server has been told of: nothing that names the
/// mailbox is waiting to be sent. **Asked before the mailbox is read**, so that a message moved
/// while it is being read is not among them.
pub(super) async fn told(
    db: &Db,
    account_id: i64,
    mailbox_id: i64,
    path: &str,
) -> Result<Vec<i64>, SyncError> {
    let parked = db.read(move |conn| parked_in(conn, mailbox_id)).await?;
    if parked.is_empty() {
        return Ok(parked);
    }

    let path = path.to_string();
    let is_waiting = db
        .write(move |tx| ops::names_mailbox(tx, account_id, &path))
        .await?;
    Ok(if is_waiting { Vec::new() } else { parked })
}

/// Settles those of `told` that reading the mailbox has not numbered. Returns the mailboxes whose
/// messages changed.
pub(super) async fn settle(
    db: &Db,
    session: &mut ImapSession,
    caps: Caps,
    account_id: i64,
    mailbox_id: i64,
    told: Vec<i64>,
) -> Result<Vec<i64>, SyncError> {
    let left = db
        .read(move |conn| still_parked(conn, mailbox_id, &told))
        .await?;
    if left.is_empty() {
        return Ok(Vec::new());
    }
    let asked = left.len();

    let answers = match ask(db, session, caps, mailbox_id, left).await {
        Ok(answers) => answers,
        Err(error) if ops::is_refusal(&error) => {
            tracing::debug!(mailbox_id, %error, "parked messages: refused; asked again next time");
            return Ok(Vec::new());
        }
        // Renumbered since it was read. The next sync drops it and reads it again.
        Err(SyncError::UidValidityChanged { .. }) => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };

    let answered = answers.len();
    let changed = db
        .write(move |tx| apply(tx, account_id, mailbox_id, &answers))
        .await?;
    tracing::info!(
        mailbox_id,
        asked,
        answered,
        "messages moved here and never numbered were asked about"
    );
    Ok(changed)
}

/// Asks the server about each. One that is not in the answer is not known.
async fn ask(
    db: &Db,
    session: &mut ImapSession,
    caps: Caps,
    mailbox_id: i64,
    left: Vec<Parked>,
) -> Result<Vec<(i64, Answer)>, SyncError> {
    let mut answers = Vec::new();
    let Some(place) = db.read(move |conn| place_of(conn, mailbox_id)).await? else {
        return Ok(answers);
    };

    let found = look(session, caps, &place, &left).await?;
    // Not here. Those that came from the same mailbox are asked about together.
    let mut elsewhere: HashMap<i64, Vec<(Parked, Option<u32>)>> = HashMap::new();
    for parked in left {
        match found.get(&parked.id) {
            Some(Some((uid, flags))) => answers.push((
                parked.id,
                Answer::Here {
                    mailbox_id,
                    uid: *uid,
                    flags: *flags,
                },
            )),
            Some(None) => match parked.origin {
                Some((origin, uid)) if origin != mailbox_id => {
                    elsewhere.entry(origin).or_default().push((parked, uid));
                }
                _ => answers.push((parked.id, Answer::Nowhere)),
            },
            None => {}
        }
    }

    for (origin, asked) in elsewhere {
        let Some(place) = db.read(move |conn| place_of(conn, origin)).await? else {
            // The mailbox it came from is gone, and the message was not left in it.
            answers.extend(asked.iter().map(|(parked, _)| (parked.id, Answer::Nowhere)));
            continue;
        };
        let found = match look_at_home(session, caps, &place, &asked).await {
            Ok(found) => found,
            Err(error) if ops::is_refusal(&error) => continue,
            Err(SyncError::UidValidityChanged { .. }) => continue,
            Err(error) => return Err(error),
        };
        for (id, there) in found {
            answers.push((
                id,
                match there {
                    Some((uid, flags)) => Answer::Here {
                        mailbox_id: origin,
                        uid,
                        flags,
                    },
                    None => Answer::Nowhere,
                },
            ));
        }
    }

    Ok(answers)
}

/// Where each was found, `None` if the mailbox does not have it. What could not be found out is left
/// out.
type Found = HashMap<i64, Option<(u32, Flags)>>;

/// Looks for messages in a mailbox, among those that have no row of their own.
async fn look(
    session: &mut ImapSession,
    caps: Caps,
    place: &Place,
    asked: &[Parked],
) -> Result<Found, SyncError> {
    let selected = fetch::select(session, &place.path, place.validity, caps).await?;
    let caps = caps.for_mailbox(selected.highest_modseq);
    if selected.exists == 0 {
        return Ok(asked.iter().map(|parked| (parked.id, None)).collect());
    }

    let present = fetch::all_uids(session).await?;
    if present.is_empty() {
        tracing::warn!(
            path = %place.path,
            "the server reported messages but listed no UIDs; parked messages left"
        );
        return Ok(Found::new());
    }
    let unheld: Vec<u32> = present
        .iter()
        .copied()
        .filter(|uid| !place.held.contains(uid))
        .collect();

    if unheld.len() <= MOST_READ {
        let messages = read(session, caps, &unheld).await?;
        return Ok(match_up(asked, &messages));
    }

    // Too many to look through. By `Message-ID`, if the server can be asked that way at all: one that
    // does not find a message known to be there is not believed about the others.
    let Some((uid, known)) = place
        .known
        .as_ref()
        .filter(|(uid, _)| present.contains(uid))
    else {
        return Ok(Found::new());
    };
    if !ops::called(session, known).await?.contains(uid) {
        tracing::debug!(path = %place.path, "no search by Message-ID; parked messages left");
        return Ok(Found::new());
    }

    let mut answerable: Vec<Parked> = Vec::new();
    let mut called: HashMap<i64, Vec<u32>> = HashMap::new();
    let with_id = asked
        .iter()
        .filter_map(|parked| Some((parked, parked.message_id.as_deref()?)));
    for (parked, message_id) in with_id.take(MOST_ASKED) {
        let mut uids = ops::called(session, message_id).await?;
        uids.retain(|uid| !place.held.contains(uid));
        called.insert(parked.id, uids);
        answerable.push(parked.clone());
    }

    let candidates: Vec<u32> = called.values().flatten().copied().collect();
    let messages = read(session, caps, &candidates).await?;
    let mut found = match_up(&answerable, &messages);
    settle_doubts(&mut found, &called);
    Ok(found)
}

/// Takes out what is not known: a message found by its `Message-ID` and then not recognised. One
/// whose every find is some other row's message is known not to be there.
fn settle_doubts(found: &mut Found, called: &HashMap<i64, Vec<u32>>) {
    let taken: HashSet<u32> = found
        .values()
        .filter_map(|there| there.map(|(uid, _)| uid))
        .collect();
    found.retain(|id, there| {
        there.is_some()
            || called
                .get(id)
                .is_some_and(|uids| uids.iter().all(|uid| taken.contains(uid)))
    });
}

/// Looks where they were moved from: under the UID each had there, and for those moved on before it
/// was known, as [`look`] does.
async fn look_at_home(
    session: &mut ImapSession,
    caps: Caps,
    place: &Place,
    asked: &[(Parked, Option<u32>)],
) -> Result<Found, SyncError> {
    let mut found = Found::new();

    let numbered: Vec<(&Parked, u32)> = asked
        .iter()
        .filter_map(|(parked, uid)| uid.map(|uid| (parked, uid)))
        .collect();
    if !numbered.is_empty() {
        let selected = fetch::select(session, &place.path, place.validity, caps).await?;
        let caps = caps.for_mailbox(selected.highest_modseq);
        let uids: Vec<u32> = numbered.iter().map(|(_, uid)| *uid).collect();
        let messages = if selected.exists == 0 {
            Vec::new()
        } else {
            read(session, caps, &uids).await?
        };
        for (parked, uid) in numbered {
            // A number means another message if the mailbox was renumbered since.
            let there = messages
                .iter()
                .find(|message| message.uid == uid && parked.is(message))
                .map(|message| (uid, message.flags));
            found.insert(parked.id, there);
        }
    }

    let unnumbered: Vec<Parked> = asked
        .iter()
        .filter(|(_, uid)| uid.is_none())
        .map(|(parked, _)| parked.clone())
        .collect();
    if !unnumbered.is_empty() {
        found.extend(look(session, caps, place, &unnumbered).await?);
    }
    Ok(found)
}

async fn read(
    session: &mut ImapSession,
    caps: Caps,
    uids: &[u32],
) -> Result<Vec<Fetched>, SyncError> {
    let mut messages = Vec::new();
    for set in ops::sequence_sets(uids) {
        messages.extend(fetch::envelopes(session, &set, caps).await?);
    }
    Ok(messages)
}

/// Which message is which. **No message is two rows, and no row two messages**: the same mail can
/// come twice with one `Message-ID`, straight and through a list, and if only one of the two is still
/// there, it is the row that is like it in everything else that stays.
fn match_up(asked: &[Parked], messages: &[Fetched]) -> Found {
    let mut found: Found = asked.iter().map(|parked| (parked.id, None)).collect();
    let mut taken: HashSet<u32> = HashSet::new();

    let same: [fn(&Parked, &Fetched) -> bool; 2] = [Parked::is_exactly, Parked::is];
    for is_same in same {
        for parked in asked {
            if found.get(&parked.id).is_some_and(Option::is_some) {
                continue;
            }
            let there = messages
                .iter()
                .filter(|message| !taken.contains(&message.uid) && is_same(parked, message))
                // The newest, as `MoveByMessageId` takes: it is the one the move put there.
                .max_by_key(|message| message.uid);
            if let Some(message) = there {
                taken.insert(message.uid);
                found.insert(parked.id, Some((message.uid, message.flags)));
            }
        }
    }
    found
}

/// Does what the answers say, unless something about the mailbox was changed here meanwhile: then it
/// is for the next sync. Returns the mailboxes that changed.
fn apply(
    tx: &Transaction<'_>,
    account_id: i64,
    mailbox_id: i64,
    answers: &[(i64, Answer)],
) -> Result<Vec<i64>, DbError> {
    let path = ops::mailbox_path(tx, mailbox_id)?;
    let Some(path) = path.filter(|_| !answers.is_empty()) else {
        return Ok(Vec::new());
    };
    if ops::names_mailbox(tx, account_id, &path)? {
        return Ok(Vec::new());
    }

    let mut changed: Vec<i64> = Vec::new();
    for (id, answer) in answers {
        if let Answer::Here {
            mailbox_id: there,
            uid,
            flags,
        } = answer
        {
            let is_there = tx.execute(
                // Not if another row has the number: that is the message, and this one is a second.
                "UPDATE message
                    SET mailbox_id = ?3, uid = ?4, flag_seen = ?5, flag_answered = ?6,
                        flag_flagged = ?7, flag_draft = ?8, flag_deleted = ?9,
                        origin_mailbox_id = NULL, origin_uid = NULL
                  WHERE id = ?1 AND mailbox_id = ?2 AND uid < 0
                    AND NOT EXISTS (SELECT 1 FROM message AS other
                                     WHERE other.mailbox_id = ?3 AND other.uid = ?4)",
                params![
                    id,
                    mailbox_id,
                    there,
                    uid,
                    flags.seen,
                    flags.answered,
                    flags.flagged,
                    flags.draft,
                    flags.deleted,
                ],
            )? > 0;
            if is_there {
                changed.extend([mailbox_id, *there]);
                continue;
            }
        }
        let is_gone = tx.execute(
            "DELETE FROM message WHERE id = ?1 AND mailbox_id = ?2 AND uid < 0",
            params![id, mailbox_id],
        )? > 0;
        if is_gone {
            changed.push(mailbox_id);
        }
    }

    changed.sort_unstable();
    changed.dedup();
    for mailbox_id in &changed {
        persist::recount(tx, *mailbox_id)?;
    }
    Ok(changed)
}

fn parked_in(conn: &Connection, mailbox_id: i64) -> Result<Vec<i64>, DbError> {
    Ok(conn
        .prepare("SELECT id FROM message WHERE mailbox_id = ?1 AND uid < 0")?
        .query_map([mailbox_id], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// Those of `told` that have no number yet, the newest first.
fn still_parked(conn: &Connection, mailbox_id: i64, told: &[i64]) -> Result<Vec<Parked>, DbError> {
    let told: HashSet<i64> = told.iter().copied().collect();
    let rows: Vec<Parked> = conn
        .prepare(
            "SELECT id, message_id, from_addr, subject, date_sent, size, origin_mailbox_id,
                    origin_uid
               FROM message WHERE mailbox_id = ?1 AND uid < 0 ORDER BY id DESC",
        )?
        .query_map([mailbox_id], |row| {
            let message_id: Option<String> = row.get(1)?;
            let uid: Option<i64> = row.get(7)?;
            let uid = uid.and_then(|uid| u32::try_from(uid).ok());
            Ok(Parked {
                id: row.get(0)?,
                message_id: named(message_id.as_deref()).map(ToString::to_string),
                from_addr: row.get(2)?,
                subject: row.get(3)?,
                date_sent: row.get(4)?,
                size: row.get(5)?,
                origin: row
                    .get::<_, Option<i64>>(6)?
                    .map(|origin| (origin, uid.filter(|uid| *uid > 0))),
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows
        .into_iter()
        .filter(|parked| told.contains(&parked.id))
        .collect())
}

fn place_of(conn: &Connection, mailbox_id: i64) -> Result<Option<Place>, DbError> {
    use rusqlite::OptionalExtension;

    let found: Option<(String, Option<i64>)> = conn
        .query_row(
            "SELECT remote_path, uid_validity FROM mailbox WHERE id = ?1",
            [mailbox_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((path, validity)) = found else {
        return Ok(None);
    };

    let known = conn
        .query_row(
            "SELECT uid, message_id FROM message
              WHERE mailbox_id = ?1 AND uid > 0 AND TRIM(COALESCE(message_id, '')) <> ''
              ORDER BY uid DESC LIMIT 1",
            [mailbox_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    Ok(Some(Place {
        path,
        validity: validity.and_then(|validity| u32::try_from(validity).ok()),
        held: persist::held_uids(conn, mailbox_id)?.into_iter().collect(),
        known,
    }))
}

#[cfg(test)]
#[path = "parked_tests.rs"]
mod tests;
