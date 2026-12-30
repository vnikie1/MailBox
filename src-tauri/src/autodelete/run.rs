//! One run: read the account, look at what the others have done, find what goes, ask the server once
//! more, move it.
//!
//! **The server first, and the store after its yes.** Everything else the user does here is the
//! other way about, because they are looking at it. Nobody is looking at this, and a move the
//! server refuses would leave a message that is back in its mailbox, which is what one looks like
//! that the user has taken out of the Bin.

use std::collections::{BTreeMap, HashSet};

use rusqlite::{params, OptionalExtension, Transaction};
use serde_json::json;

use crate::clock;
use crate::db::{query, write, Db, DbError};
use crate::sync::engine::{self, SyncEngine};
use crate::sync::events::Events;
use crate::sync::ops::{self, Op};
use crate::sync::session::{self, ImapSession, SyncError};

use super::find::{self, Bin, Found};
use super::schedule::cut_off;
use super::store::{self, Entry, State};
use super::turns::Cleaned;

/// How many messages are moved with one command.
const BATCH: usize = 500;

#[derive(Debug, thiserror::Error)]
pub enum Failed {
    #[error(transparent)]
    Sync(#[from] SyncError),
    #[error(transparent)]
    Db(#[from] DbError),
    #[error("This account has no Bin.")]
    NoBin,
    #[error("The mail server has numbered its messages anew. Halcyon will look again.")]
    Renumbered,
}

impl Failed {
    /// For the user.
    pub fn sentence(&self) -> String {
        match self {
            Failed::Sync(error) => engine::describe(error),
            Failed::Db(_) => "The mail on this PC could not be read.".into(),
            other => other.to_string(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// It was due. It stops when Auto-Delete is switched off meanwhile.
    Due,
    /// The user has asked for it, whether it is on or not.
    Asked,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Outcome {
    pub moved: usize,
    /// What the server would not move.
    pub refused: usize,
}

/// What a run has to know that the settings of the account do not say.
#[derive(Debug, Clone)]
pub struct Job {
    pub account_id: i64,
    pub why: Why,
    /// When it began, in milliseconds.
    pub began: i64,
    /// The last good run on any computer.
    pub last_run: Option<i64>,
    pub cleaned: Option<Cleaned>,
}

/// Messages of one mailbox, for one command.
#[derive(Debug, Clone)]
struct Batch {
    path: String,
    validity: Option<u32>,
    messages: Vec<Found>,
}

/// The first half: reads the account. What is new is most of what goes, and somebody may have flagged
/// or taken back something elsewhere.
///
/// Apart from [`clear`], because this can take long. A server that does not answer is tried for minutes,
/// and a computer may sleep in the middle of it. What the others have done has to be looked at
/// after that, and right before anything is moved.
pub async fn read(
    engine: &SyncEngine,
    events: &dyn Events,
    db: &Db,
    account_id: i64,
) -> Result<(), Failed> {
    engine.sync_account(events, db, account_id).await?;
    db.write(move |tx| store::settle(tx, account_id)).await?;
    Ok(())
}

/// The second half: moves what goes.
pub async fn clear(
    engine: &SyncEngine,
    events: &dyn Events,
    db: &Db,
    job: &Job,
) -> Result<Outcome, Failed> {
    let account_id = job.account_id;
    let wanted = job.clone();
    let (bin, batches) = db
        .write(move |tx| Ok((find::bin(tx, account_id)?, batches(tx, &wanted)?)))
        .await?;
    let bin = bin.ok_or(Failed::NoBin)?;
    if batches.is_empty() {
        return Ok(Outcome::default());
    }

    // Not beside a sync of the same account, which would read a mailbox half cleared.
    let _alone = engine.alone(account_id).await;
    let account = db
        .read(move |conn| crate::accounts::store::get(conn, account_id))
        .await?
        .ok_or(SyncError::ShuttingDown)?;
    let imap = account
        .imap
        .clone()
        .ok_or_else(|| SyncError::NotConfigured {
            email: account.email.clone(),
        })?;
    let credential = engine::credential_for(db, &account).await?;
    let (mut session, caps) = session::connect(&imap, &account.email, &credential).await?;

    let mut outcome = Outcome::default();
    let mut result = Ok(());
    for batch in batches {
        let moved = move_batch(
            &mut session,
            events,
            db,
            job,
            &bin,
            batch,
            caps.move_command,
        );
        match moved.await {
            Ok(done) => {
                outcome.moved += done.moved;
                outcome.refused += done.refused;
            }
            Err(error) => {
                result = Err(error);
                break;
            }
        }
    }
    let _ = session.logout().await;

    result.map(|()| outcome)
}

/// What goes, mailbox by mailbox.
fn batches(tx: &Transaction<'_>, job: &Job) -> Result<Vec<Batch>, DbError> {
    let Some(settings) = store::settings(tx, job.account_id)? else {
        return Ok(Vec::new());
    };
    if job.why == Why::Due && !settings.enabled {
        return Ok(Vec::new());
    }

    let since = cut_off(
        settings.times.hours,
        settings.switched_on_at.filter(|_| settings.enabled),
        job.last_run,
        job.began,
    );
    let mut mailboxes: BTreeMap<i64, Vec<Found>> = BTreeMap::new();
    for found in find::find(tx, &settings, job.cleaned.as_ref(), since)? {
        if found.stays.is_none() {
            mailboxes.entry(found.mailbox_id).or_default().push(found);
        }
    }

    Ok(mailboxes
        .into_values()
        .flat_map(|messages| {
            messages
                .chunks(BATCH)
                .map(|chunk| Batch {
                    path: chunk[0].entry.mailbox.clone(),
                    validity: chunk[0].entry.uid_validity,
                    messages: chunk.to_vec(),
                })
                .collect::<Vec<_>>()
        })
        .collect())
}

async fn move_batch(
    session: &mut ImapSession,
    events: &dyn Events,
    db: &Db,
    job: &Job,
    bin: &Bin,
    batch: Batch,
    has_move: bool,
) -> Result<Outcome, Failed> {
    let selected = session.select(&batch.path).await.map_err(SyncError::from)?;
    if ops::stale(batch.validity, selected.uid_validity) {
        return Err(Failed::Renumbered);
    }

    // Flagged a moment ago in another mail app, or gone from here: the server knows, and the store
    // may not. What it does not name stays, so no answer at all is a run that moves nothing.
    let uids: Vec<u32> = batch.messages.iter().map(|found| found.entry.uid).collect();
    let free = not_flagged(session, &uids).await?;

    let (account_id, why) = (job.account_id, job.why);
    let now = clock::millis();
    let going = db
        .write(move |tx| {
            let is_wanted = why == Why::Asked
                || store::settings(tx, account_id)?.is_some_and(|settings| settings.enabled);
            if !is_wanted {
                return Ok(Vec::new());
            }

            let mut going = Vec::new();
            for found in batch.messages {
                if free.contains(&found.entry.uid) && is_untouched(tx, &found)? {
                    going.push(found);
                }
            }
            let entries: Vec<Entry> = going.iter().map(|found| found.entry.clone()).collect();
            let numbers = store::note(tx, account_id, now, &entries)?;
            Ok(numbers.into_iter().zip(going).collect::<Vec<_>>())
        })
        .await?;
    if going.is_empty() {
        return Ok(Outcome::default());
    }

    let uids: Vec<u32> = going.iter().map(|(_, found)| found.entry.uid).collect();
    let numbers: Vec<i64> = going.iter().map(|(number, _)| *number).collect();
    match ops::move_selected(session, &uids, &bin.path, has_move).await {
        Ok(()) => {
            let moved = going.len();
            let bin = bin.clone();
            let messages: Vec<Found> = going.into_iter().map(|(_, found)| found).collect();
            let touched = db
                .write(move |tx| {
                    store::became(tx, &numbers, State::Moved)?;
                    moved_here(tx, account_id, &bin, &messages)
                })
                .await?;
            announce(events, db, touched).await;
            Ok(Outcome { moved, refused: 0 })
        }
        Err(error) if ops::is_refusal(&error) => {
            tracing::warn!(account_id, %error, "auto-delete: the server would not move the mail");
            let refused = numbers.len();
            db.write(move |tx| store::became(tx, &numbers, State::Refused))
                .await?;
            Ok(Outcome { moved: 0, refused })
        }
        // Whether they went is not known. `settle` finds out once the account has been read again.
        Err(error) => Err(error.into()),
    }
}

/// Which of these the server still has here, and without a flag.
async fn not_flagged(session: &mut ImapSession, uids: &[u32]) -> Result<HashSet<u32>, SyncError> {
    use futures::StreamExt;

    let mut free = HashSet::new();
    for set in ops::sequence_sets(uids) {
        let mut stream = session.uid_fetch(&set, "(UID FLAGS)").await?;
        while let Some(item) = stream.next().await {
            let message = item?;
            let is_flagged = message
                .flags()
                .any(|flag| matches!(flag, async_imap::types::Flag::Flagged));
            if let Some(uid) = message.uid {
                if is_flagged {
                    free.remove(&uid);
                } else {
                    free.insert(uid);
                }
            }
        }
    }
    Ok(free)
}

/// Whether the user has left it alone since it was found: not moved, not flagged.
fn is_untouched(tx: &Transaction<'_>, found: &Found) -> Result<bool, DbError> {
    Ok(tx
        .query_row(
            "SELECT 1 FROM message
              WHERE id = ?1 AND mailbox_id = ?2 AND uid = ?3 AND flag_flagged = 0
                AND snooze_until IS NULL",
            params![found.id, found.mailbox_id, found.entry.uid],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

/// Does here what the server has done. Returns the mailboxes that changed, and the messages.
fn moved_here(
    tx: &Transaction<'_>,
    account_id: i64,
    bin: &Bin,
    messages: &[Found],
) -> Result<(Vec<i64>, Vec<i64>), DbError> {
    let mut here = Vec::new();

    for found in messages {
        let is_there: bool = tx.query_row(
            "SELECT COUNT(*) FROM message WHERE id = ?1 AND mailbox_id = ?2 AND uid = ?3",
            params![found.id, found.mailbox_id, found.entry.uid],
            |row| row.get(0),
        )?;
        if is_there {
            here.push(found.id);
            continue;
        }

        // Moved by the user while the server was moving it to the Bin. Their move names a message
        // that is not there any more, so it is sent on from where it is.
        let to: Option<String> = tx
            .query_row(
                "SELECT mailbox.remote_path FROM message
                   JOIN mailbox ON mailbox.id = message.mailbox_id
                  WHERE message.id = ?1 AND message.uid < 0",
                [found.id],
                |row| row.get(0),
            )
            .optional()?;
        if let Some((to, message_id)) = to.zip(found.entry.message_id.clone()) {
            ops::enqueue(
                tx,
                account_id,
                &Op::MoveByMessageId {
                    from: bin.path.clone(),
                    to,
                    message_id,
                },
            )?;
        }
    }

    let mut mailboxes = write::mailboxes_of(tx, &here)?;
    write::move_to(tx, &here, bin.mailbox_id)?;
    if !mailboxes.contains(&bin.mailbox_id) {
        mailboxes.push(bin.mailbox_id);
    }
    Ok((mailboxes, here))
}

/// The same two events a deletion by hand raises. See `ipc::mail::announce`.
async fn announce(events: &dyn Events, db: &Db, (mailboxes, messages): (Vec<i64>, Vec<i64>)) {
    events.emit("messages:updated", json!(messages));

    let asked = mailboxes.clone();
    let counts = db
        .read(move |conn| query::mailbox_counts(conn, &asked))
        .await
        .unwrap_or_default();
    for mailbox_id in mailboxes {
        // One with nothing left in it has no count.
        let (unread, total) = counts
            .iter()
            .find(|entry| entry.mailbox_id == mailbox_id)
            .map_or((0, 0), |entry| (entry.unread, entry.total));
        events.emit(
            "mailbox:changed",
            json!({ "mailboxId": mailbox_id, "unread": unread, "total": total }),
        );
    }
}
