//! Writing fetched messages into the local store, and threading them.
//!
//! Everything here runs inside one transaction on the writer actor, because a half-written
//! batch is worse than no batch: the list would show messages whose thread rows do not exist,
//! and the cached mailbox counts would disagree with the rows they count.
//!
//! The upsert key is `(mailbox_id, uid)`, which is the schema's own uniqueness constraint.
//! That is what makes a re-run of an interrupted sync idempotent — the exit gate's *killing
//! the network mid-sync recovers without duplicates* is this one decision.

use rusqlite::{params, Transaction};

use crate::db::DbError;

use super::fetch::Fetched;
use super::threading::{thread_messages, Threadable};

/// What one batch did, for progress reporting and for the caller's logs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Written {
    pub inserted: usize,
    pub updated: usize,
    /// The lowest UID in the batch, so backfill knows where to continue from.
    pub lowest_uid: u32,
    /// Row ids of the messages this batch newly inserted.
    ///
    /// Carried so the caller can run rules over exactly what just arrived. Deriving the set
    /// afterwards is not possible without a marker column, and the obvious substitute — "every
    /// message with no verdict yet" — would run every rule over all fifty thousand messages of
    /// an initial sync. A rule that files mail would empty the user's Inbox on first launch.
    pub inserted_ids: Vec<i64>,
}

/// How a batch treats the messages it already has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refresh {
    /// Only the flags can have changed. An ordinary sync.
    Flags,
    /// Everything the server said is written again, envelope included. Rebuild, which exists
    /// for the copy that has gone wrong.
    Everything,
}

/// Inserts or updates a batch of fetched messages.
///
/// Idempotent by `(mailbox_id, uid)`: running the same batch twice writes the same rows and
/// changes no counts. That is the property the "kill the network mid-sync" gate tests.
pub fn write_batch(
    tx: &Transaction<'_>,
    account_id: i64,
    mailbox_id: i64,
    fetched: &[Fetched],
) -> Result<Written, DbError> {
    write_batch_as(tx, account_id, mailbox_id, fetched, Refresh::Flags)
}

/// `write_batch`, saying how much of a message already here is written again.
pub fn write_batch_as(
    tx: &Transaction<'_>,
    account_id: i64,
    mailbox_id: i64,
    fetched: &[Fetched],
    refresh: Refresh,
) -> Result<Written, DbError> {
    if fetched.is_empty() {
        return Ok(Written::default());
    }

    let mut written = Written {
        lowest_uid: u32::MAX,
        ..Written::default()
    };

    // Flags the user changed here that are still on their way to the server. See
    // `ops::unsent_flags`; the server's copy of those is older than ours.
    let unsent = super::ops::unsent_flags_in(tx, mailbox_id)?;

    // And messages the user moved or deleted here, which the server has not heard about yet and
    // so still lists. See `ops::unsent_removals`.
    let removed = super::ops::unsent_removals_in(tx, mailbox_id)?;

    for message in fetched {
        written.lowest_uid = written.lowest_uid.min(message.uid);

        let existing: Option<i64> = tx
            .query_row(
                "SELECT id FROM message WHERE mailbox_id = ?1 AND uid = ?2",
                params![mailbox_id, message.uid],
                |row| row.get(0),
            )
            .ok();

        if existing.is_none()
            && removed.contains_message(message.uid, message.envelope.message_id.as_deref())
        {
            continue;
        }

        let envelope = &message.envelope;

        // A message this app moved here itself, now coming back with the UID the server gave
        // it. `move_to` parks a moved row at a negative UID because a UID means nothing outside
        // the mailbox it came from, and this is where that row rejoins the server's numbering.
        //
        // Adopted rather than inserted alongside. Inserting would leave two rows for one
        // message — the placeholder is invisible to `remove_missing`, which ignores `uid <= 0`
        // — and would also break undo, which holds the row id of the message it has to put back.
        //
        // Not every message has a `Message-ID`. One without was inserted alongside, so a message
        // without one was in the list twice after every move and every deletion, for good. It is
        // known by what the server cannot have changed: who sent it, when, its subject and its size.
        let adopted: Option<i64> = match envelope
            .message_id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty())
        {
            Some(message_id) if existing.is_none() => tx
                .query_row(
                    // The same mail can come twice, straight and through a list, with one
                    // `Message-ID` and not quite the same in size: each takes its own number.
                    "SELECT id FROM message
                      WHERE mailbox_id = ?1 AND uid <= 0 AND message_id = ?2
                      ORDER BY size = ?3 AND date_sent = ?4 DESC, id
                      LIMIT 1",
                    params![
                        mailbox_id,
                        message_id,
                        i64::from(message.size),
                        envelope.date_sent
                    ],
                    |row| row.get(0),
                )
                .ok(),
            None if existing.is_none() => tx
                .query_row(
                    "SELECT id FROM message
                      WHERE mailbox_id = ?1 AND uid <= 0
                        AND (message_id IS NULL OR TRIM(message_id) = '')
                        AND from_addr IS ?2 AND subject IS ?3 AND date_sent = ?4 AND size = ?5
                      LIMIT 1",
                    params![
                        mailbox_id,
                        envelope.from_addr(),
                        envelope.subject,
                        envelope.date_sent,
                        i64::from(message.size),
                    ],
                    |row| row.get(0),
                )
                .ok(),
            _ => None,
        };

        if let Some(id) = adopted {
            tx.execute(
                // The origin goes when the row rejoins the server's numbering: the move it
                // described is done, and a stale origin would send the next command against a
                // mailbox and UID the message has already left. A non-null `origin_uid` means
                // exactly "this row has an unfinished move", and that has to stop being true
                // at the same moment it stops being true.
                "UPDATE message
                    SET uid = ?2, flag_seen = ?3, flag_answered = ?4, flag_flagged = ?5,
                        flag_draft = ?6, flag_deleted = ?7,
                        origin_mailbox_id = NULL, origin_uid = NULL
                  WHERE id = ?1",
                params![
                    id,
                    i64::from(message.uid),
                    i64::from(message.flags.seen),
                    i64::from(message.flags.answered),
                    i64::from(message.flags.flagged),
                    i64::from(message.flags.draft),
                    i64::from(message.flags.deleted),
                ],
            )?;

            written.updated += 1;
            continue;
        }
        let references = message.references.join(" ");

        // INTERNALDATE for ordering, falling back to the Date header only when the server
        // gave none. The header is the *sender's* clock: sorting by it puts a message from a
        // machine with a wrong date permanently at the top of the mailbox.
        let date_received = if message.internal_date > 0 {
            message.internal_date
        } else {
            envelope.date_sent
        };

        if let Some(id) = existing {
            // A message already here: only its mutable parts can have changed. Rewriting the
            // envelope would churn the FTS index for nothing on every incremental sync.
            let keep = unsent.get(&message.uid).copied().unwrap_or_default();
            tx.execute(
                "UPDATE message
                    SET flag_seen    = CASE WHEN ?7 THEN flag_seen ELSE ?2 END,
                        flag_answered = ?3,
                        flag_flagged = CASE WHEN ?8 THEN flag_flagged ELSE ?4 END,
                        flag_draft = ?5, flag_deleted = ?6
                  WHERE id = ?1",
                params![
                    id,
                    i64::from(message.flags.seen),
                    i64::from(message.flags.answered),
                    i64::from(message.flags.flagged),
                    i64::from(message.flags.draft),
                    i64::from(message.flags.deleted),
                    keep.seen,
                    keep.flagged,
                ],
            )?;

            // Rebuild writes the rest again too: the copy it is replacing is the one in doubt.
            // What only this computer knows — a flag colour, a snooze, a junk verdict, the
            // cached body — is in other columns, and stays.
            if refresh == Refresh::Everything {
                tx.execute(
                    "UPDATE message
                        SET message_id = ?2, in_reply_to = ?3, references_ = ?4, gm_msgid = ?5,
                            gm_thrid = ?6, subject = ?7, subject_base = ?8, from_name = ?9,
                            from_addr = ?10, to_json = ?11, cc_json = ?12, reply_to_json = ?13,
                            date_sent = ?14, date_received = ?15, size = ?16, from_all = ?17,
                            to_all = ?18
                      WHERE id = ?1",
                    params![
                        id,
                        envelope.message_id,
                        envelope.in_reply_to,
                        if references.is_empty() {
                            None
                        } else {
                            Some(references)
                        },
                        message.gm_msgid,
                        message.gm_thrid,
                        envelope.subject,
                        envelope.subject_base,
                        envelope.from_name(),
                        envelope.from_addr(),
                        addresses_json(&envelope.to),
                        addresses_json(&envelope.cc),
                        addresses_json(&envelope.reply_to),
                        envelope.date_sent,
                        date_received,
                        message.size as i64,
                        envelope.from_all(),
                        envelope.to_all(),
                    ],
                )?;
            }

            written.updated += 1;
            continue;
        }

        tx.execute(
            "INSERT INTO message (
                 account_id, mailbox_id, uid, message_id, in_reply_to, references_, gm_msgid,
                 gm_thrid,
                 subject, subject_base, from_name, from_addr, to_json, cc_json, reply_to_json,
                 date_sent, date_received, size,
                 flag_seen, flag_answered, flag_flagged, flag_draft, flag_deleted,
                 has_attachment, body_state, from_all, to_all
             ) VALUES (
                 ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?24, ?8, ?9, ?10, ?11, ?12, ?13, ?25,
                 ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, 0, 'none', ?22, ?23
             )",
            params![
                account_id,
                mailbox_id,
                message.uid,
                envelope.message_id,
                envelope.in_reply_to,
                if references.is_empty() {
                    None
                } else {
                    Some(references)
                },
                message.gm_msgid,
                envelope.subject,
                envelope.subject_base,
                envelope.from_name(),
                envelope.from_addr(),
                addresses_json(&envelope.to),
                addresses_json(&envelope.cc),
                envelope.date_sent,
                date_received,
                message.size as i64,
                i64::from(message.flags.seen),
                i64::from(message.flags.answered),
                i64::from(message.flags.flagged),
                i64::from(message.flags.draft),
                i64::from(message.flags.deleted),
                envelope.from_all(),
                envelope.to_all(),
                message.gm_thrid,
                // Reply-To. Parsed since Phase 5 and stored by nobody: the column existed, the
                // envelope carried the value, and the INSERT skipped it -- so `reply::recipients`
                // read an always-empty list and every reply to a mailing list went to whoever
                // happened to send that copy instead of to the list. docs/06 Phase 7 asks for
                // this explicitly.
                addresses_json(&envelope.reply_to),
            ],
        )?;

        written.inserted += 1;
        written.inserted_ids.push(tx.last_insert_rowid());
    }

    if written.lowest_uid == u32::MAX {
        written.lowest_uid = 0;
    }

    // The people this batch was from, for search suggestions.
    record_contacts(tx, &written.inserted_ids)?;

    Ok(written)
}

/// Adds the senders of these messages to the contact index.
///
/// `search::suggest` reads the `contact` table to offer people for `from:` and `to:`, and
/// **nothing had ever written it** -- the table was created in the first migration, the query
/// selects from it, and its only `INSERT` in the whole repository was inside a test. So the
/// People group of the suggestion list could not appear, ever, for anybody.
///
/// The comment beside that query records an earlier bug in the same feature: the column name
/// was wrong and the error was swallowed, so "person suggestions silently never appeared while
/// every test still passed". Fixing the name did not help, because there was nothing to select.
///
/// Written here rather than on a timer or per keystroke. Suggestions have a 30ms budget and
/// scanning the message table per keystroke is what the index exists to avoid; doing it from the
/// rows just inserted costs one grouped statement per batch and covers the initial sync, the
/// backfill and every later arrival without any of them having to remember.
fn record_contacts(tx: &Transaction<'_>, inserted: &[i64]) -> Result<(), DbError> {
    if inserted.is_empty() {
        return Ok(());
    }

    // In pieces past SQLite's parameter limit (M7). See `db::write::CHUNK`.
    if inserted.len() > crate::db::write::CHUNK {
        for chunk in inserted.chunks(crate::db::write::CHUNK) {
            record_contacts(tx, chunk)?;
        }
        return Ok(());
    }

    let placeholders = (0..inserted.len())
        .map(|index| format!("?{}", index + 1))
        .collect::<Vec<_>>()
        .join(", ");

    // `seen_count` accumulates rather than being replaced, because this only ever sees one
    // batch and the total is what orders the suggestions.
    let sql = format!(
        "INSERT INTO contact (addr, name, seen_count, last_seen)
         SELECT LOWER(TRIM(from_addr)),
                NULLIF(TRIM(COALESCE(from_name, '')), ''),
                COUNT(*),
                MAX(date_received)
           FROM message
          WHERE id IN ({placeholders})
            AND from_addr IS NOT NULL
            AND TRIM(from_addr) <> ''
          GROUP BY LOWER(TRIM(from_addr))
         ON CONFLICT(addr) DO UPDATE SET
                name = COALESCE(excluded.name, contact.name),
                seen_count = contact.seen_count + excluded.seen_count,
                last_seen = MAX(COALESCE(contact.last_seen, 0), excluded.last_seen)"
    );

    let params: Vec<&dyn rusqlite::ToSql> = inserted
        .iter()
        .map(|id| id as &dyn rusqlite::ToSql)
        .collect();

    tx.execute(&sql, params.as_slice())?;

    Ok(())
}

/// Serialises an address list for the `to_json` / `cc_json` columns.
fn addresses_json(addresses: &[super::envelope::Address]) -> String {
    let entries: Vec<serde_json::Value> = addresses
        .iter()
        .map(|address| serde_json::json!({ "name": address.name, "email": address.email }))
        .collect();

    serde_json::Value::Array(entries).to_string()
}

/// Recomputes threads for an account and writes `thread_id` onto every message.
///
/// Runs over the whole account rather than the batch just written, because threading is not
/// local: a message arriving today can bridge two conversations from last year, and docs/03
/// §5 requires that merge. Bounded by `limit` so a first sync of a very large mailbox does
/// not hold the writer for a minute.
pub fn rethread(tx: &Transaction<'_>, account_id: i64, limit: usize) -> Result<usize, DbError> {
    let mut statement = tx.prepare(
        "SELECT id, message_id, in_reply_to, references_, subject, date_received, gm_thrid,
                thread_id
           FROM message
          WHERE account_id = ?1
          ORDER BY date_received DESC
          LIMIT ?2",
    )?;

    let rows = statement.query_map(params![account_id, limit as i64], |row| {
        let references: Option<String> = row.get(3)?;

        Ok(Threadable {
            id: row.get(0)?,
            message_id: row.get(1)?,
            in_reply_to: row.get(2)?,
            references: references
                .map(|joined| {
                    joined
                        .split_whitespace()
                        .map(str::to_string)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default(),
            subject: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
            date: row.get(5)?,
            // `X-GM-THRID`, which names a conversation. This used to read `gm_msgid`, which
            // names a *message* and is unique to it -- and because a Gmail thread id overrides
            // the reference chain entirely, that gave every message a thread of its own and
            // turned threading off for Gmail accounts without failing anything.
            gm_thrid: row.get(6)?,
            // The key this message already has, so a windowed pass cannot re-key a
            // conversation whose older half it cannot see.
            thread_id: row.get(7)?,
        })
    })?;

    let messages: Vec<Threadable> = rows.collect::<rusqlite::Result<Vec<_>>>()?;

    if messages.is_empty() {
        return Ok(0);
    }

    let assignments = thread_messages(&messages);

    // One `thread` row per distinct key, created before any message points at it — the
    // foreign key on `message.thread_id` refuses the other order, which is the schema
    // catching a mistake rather than allowing a dangling reference.
    let mut thread_ids: std::collections::HashMap<i64, i64> = std::collections::HashMap::new();

    for assignment in &assignments {
        if thread_ids.contains_key(&assignment.thread_key) {
            continue;
        }

        let subject_base: Option<String> = tx
            .query_row(
                "SELECT subject_base FROM message WHERE id = ?1",
                params![assignment.thread_key],
                |row| row.get(0),
            )
            .ok()
            .flatten();

        // Keyed on the smallest message id in the thread, so re-running produces the same
        // row rather than a new one every sync.
        tx.execute(
            "INSERT INTO thread (id, account_id, subject_base, last_date, message_count)
             VALUES (?1, ?2, ?3, 0, 0)
             ON CONFLICT(id) DO UPDATE SET subject_base = excluded.subject_base",
            params![assignment.thread_key, account_id, subject_base],
        )?;

        thread_ids.insert(assignment.thread_key, assignment.thread_key);
    }

    // Which messages currently sit in a muted conversation, read before anything moves.
    //
    // Muting is a property of the `thread` row, and a merge moves messages onto a different
    // thread id — so a muted conversation that absorbed a new message, or merged into another,
    // quietly stopped being muted. The user had said "not now" and the app resumed announcing
    // it, which is the one outcome muting exists to prevent.
    let muted_before: std::collections::HashSet<i64> = tx
        .prepare(
            "SELECT message.id
               FROM message
               JOIN thread ON thread.id = message.thread_id
              WHERE message.account_id = ?1 AND thread.muted = 1",
        )?
        .query_map(params![account_id], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;

    // Only the rows whose thread changed. Writing every row examined, the same value back onto
    // nearly all of them, rewrote up to the whole account on every pass, and each write also
    // re-indexed that message's full text until migration 19 (M19, 2026-11-14 audit).
    for assignment in &assignments {
        tx.execute(
            "UPDATE message SET thread_id = ?2 WHERE id = ?1 AND thread_id IS NOT ?2",
            params![assignment.message_id, assignment.thread_key],
        )?;
    }

    // Mute follows the messages. Once, per destination thread, rather than per message.
    let mut carried: std::collections::HashSet<i64> = std::collections::HashSet::new();
    for assignment in &assignments {
        if !muted_before.contains(&assignment.message_id) {
            continue;
        }
        if !carried.insert(assignment.thread_key) {
            continue;
        }

        tx.execute(
            "UPDATE thread SET muted = 1 WHERE id = ?1",
            params![assignment.thread_key],
        )?;
    }

    // Roll the per-thread aggregates up in one statement rather than per message.
    tx.execute(
        "UPDATE thread
            SET last_date = COALESCE((
                    SELECT MAX(date_received) FROM message WHERE message.thread_id = thread.id
                ), 0),
                message_count = (
                    SELECT COUNT(*) FROM message WHERE message.thread_id = thread.id
                ),
                unread_count = (
                    SELECT COUNT(*) FROM message
                     WHERE message.thread_id = thread.id AND message.flag_seen = 0
                )
          WHERE account_id = ?1",
        params![account_id],
    )?;

    Ok(assignments.len())
}

/// Recomputes the cached badge counts for a mailbox.
///
/// `write_batch` deliberately does not do this itself: a backfill writes a batch every few
/// hundred milliseconds and recounting a 50,000-message mailbox each time would dominate the
/// sync. It is called once per batch by the engine, which knows when a batch has landed.
///
/// Leaving it out entirely is what the first real sync did, and the symptom was stark: the
/// mail was all there, and the sidebar and the list header both said zero. The rows are the
/// truth; these columns are a cache, and a cache nobody refreshes is just a wrong number.
pub fn recount(tx: &Transaction<'_>, mailbox_id: i64) -> Result<(), DbError> {
    // Snoozed messages are excluded from the unread count, because they are excluded from the
    // list -- `query::messages_page` filters on `snooze_until IS NULL OR snooze_until <= now`.
    // Counting them here meant the sidebar showed unread mail that the list refused to show,
    // and a badge that cannot be cleared by reading anything is worse than no badge: the only
    // way to make it go away is to stop believing it.
    //
    // `upkeep::tick` recounts when a reminder wakes, or this number would stay behind until
    // something else happened to that mailbox.
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or(0);

    tx.execute(
        "UPDATE mailbox
            SET total_count = (
                    SELECT COUNT(*) FROM message WHERE message.mailbox_id = mailbox.id
                ),
                unread_count = (
                    SELECT COUNT(*) FROM message
                     WHERE message.mailbox_id = mailbox.id
                       AND message.flag_seen = 0
                       AND (message.snooze_until IS NULL OR message.snooze_until <= ?2)
                )
          WHERE id = ?1",
        params![mailbox_id, stamp],
    )?;

    Ok(())
}

/// Records where a mailbox has got to, so the next sync resumes instead of restarting.
pub fn record_mailbox_state(
    tx: &Transaction<'_>,
    mailbox_id: i64,
    uid_validity: u32,
    uid_next: u32,
    highest_modseq: Option<u64>,
) -> Result<(), DbError> {
    tx.execute(
        "UPDATE mailbox
            SET uid_validity = ?2, uid_next = ?3, highest_modseq = COALESCE(?4, highest_modseq)
          WHERE id = ?1",
        params![
            mailbox_id,
            uid_validity,
            uid_next,
            highest_modseq.map(|value| value as i64),
        ],
    )?;

    Ok(())
}

/// How many of an account's messages have never been given a thread.
///
/// Cheap enough to ask on every sync, and the answer decides whether the expensive full pass
/// needs to run at all. On a steady-state mailbox it is zero and the pass is skipped, which
/// matters: a full re-thread of a 50,000-message account costs about thirty seconds, and
/// paying that on every incremental sync would undo the point of having one.
pub fn unthreaded_count(tx: &Transaction<'_>, account_id: i64) -> Result<i64, DbError> {
    Ok(tx.query_row(
        "SELECT COUNT(*) FROM message WHERE account_id = ?1 AND thread_id IS NULL",
        params![account_id],
        |row| row.get(0),
    )?)
}

/// Applies server-side flag changes to messages already stored.
///
/// Envelopes are deliberately untouched: a flag change is the only thing CONDSTORE reported,
/// and rewriting the envelope would fire the FTS triggers for every message whose read state
/// changed — turning "someone read three hundred messages on their phone" into three hundred
/// search-index rewrites.
///
/// A UID we do not hold is skipped rather than inserted. It means the message exists on the
/// server and has not been fetched yet, and inserting a row with flags and no envelope would
/// put a blank line in the message list.
pub fn apply_flag_changes(
    tx: &Transaction<'_>,
    mailbox_id: i64,
    changes: &[crate::sync::fetch::FlagChange],
) -> Result<usize, DbError> {
    if changes.is_empty() {
        return Ok(0);
    }

    // A flag the user changed here and has not yet sent is newer than the server's report of
    // it. See `ops::unsent_flags`.
    let unsent = super::ops::unsent_flags_in(tx, mailbox_id)?;

    let mut statement = tx.prepare(
        "UPDATE message
            SET flag_seen    = CASE WHEN ?8 THEN flag_seen ELSE ?3 END,
                flag_answered = ?4,
                flag_flagged = CASE WHEN ?9 THEN flag_flagged ELSE ?5 END,
                flag_draft = ?6, flag_deleted = ?7
          WHERE mailbox_id = ?1 AND uid = ?2",
    )?;

    let mut updated = 0;

    for change in changes {
        let keep = unsent.get(&change.uid).copied().unwrap_or_default();
        updated += statement.execute(params![
            mailbox_id,
            change.uid,
            change.flags.seen,
            change.flags.answered,
            change.flags.flagged,
            change.flags.draft,
            change.flags.deleted,
            keep.seen,
            keep.flagged,
        ])?;
    }

    Ok(updated)
}

/// Records how far down the UID space the backfill has walked.
///
/// Written after every batch rather than once at the end, because the interesting case is
/// the run that does not reach the end: an app closed mid-backfill, a dropped connection, a
/// mailbox whose sync errored. Without a per-batch checkpoint each of those restarts the
/// whole walk, which is the behaviour this column exists to stop.
///
/// `lowest_uid` of 1 means finished — there is nothing below UID 1.
pub fn record_backfill_progress(
    tx: &Transaction<'_>,
    mailbox_id: i64,
    lowest_uid: u32,
) -> Result<(), DbError> {
    tx.execute(
        // Never moves backwards. A later sync fetching the newest page must not reset a
        // completed backfill to the top of the UID space.
        "UPDATE mailbox
            SET backfill_uid = MIN(COALESCE(backfill_uid, ?2), ?2)
          WHERE id = ?1",
        params![mailbox_id, lowest_uid],
    )?;

    Ok(())
}

/// Removes local rows whose UID the server no longer lists. docs/03 §5.
///
/// `present` is the complete set of UIDs the server reports for this mailbox. Anything held
/// locally and not in that set has been expunged, moved or archived somewhere else, and keeping
/// it is what fills an Inbox with mail the user has already dealt with on their phone.
///
/// **This deletes the user's mail, so it is deliberately narrow.** It only ever considers rows
/// in this one mailbox, only rows with a real UID, and it does nothing at all when handed an
/// empty set — a server that answers a `UID SEARCH` with nothing is far more likely to be
/// having a bad moment than to have emptied the mailbox, and the cost of being wrong in that
/// direction is the whole local copy.
pub fn remove_missing(
    tx: &Transaction<'_>,
    mailbox_id: i64,
    present: &[u32],
) -> Result<usize, DbError> {
    if present.is_empty() {
        return Ok(0);
    }

    let present: std::collections::HashSet<i64> =
        present.iter().map(|uid| i64::from(*uid)).collect();

    let held = {
        let mut statement =
            tx.prepare("SELECT id, uid FROM message WHERE mailbox_id = ?1 AND uid > 0")?;

        let rows = statement
            .query_map(params![mailbox_id], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        rows
    };

    let gone: Vec<i64> = held
        .into_iter()
        .filter(|(_, uid)| !present.contains(uid))
        .map(|(id, _)| id)
        .collect();

    // Row by row rather than one bulk delete, so the FTS5 triggers fire. A bulk delete leaves
    // the removed messages searchable with nothing behind them — the same trap
    // `drop_mailbox_contents` records.
    let mut removed = 0usize;
    for id in gone {
        removed += tx.execute("DELETE FROM message WHERE id = ?1", params![id])?;
    }

    if removed > 0 {
        recount(tx, mailbox_id)?;
    }

    Ok(removed)
}

/// Removes every message the server numbered, for a mailbox the server says is empty.
///
/// `remove_missing` will not act on an empty list, rightly — a `UID SEARCH` that returns
/// nothing is more often a fault than an answer. An `EXISTS` of zero from the `SELECT` is an
/// answer. Without this, a Bin emptied in webmail kept every message here for good.
///
/// Placeholders (`uid <= 0`, a move on its way) are left, as `remove_missing` leaves them.
pub fn remove_all_numbered(tx: &Transaction<'_>, mailbox_id: i64) -> Result<usize, DbError> {
    let ids: Vec<i64> = {
        let mut statement =
            tx.prepare("SELECT id FROM message WHERE mailbox_id = ?1 AND uid > 0")?;
        let rows = statement.query_map(params![mailbox_id], |row| row.get(0))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()?
    };

    // Row by row, for the FTS5 triggers — see `drop_mailbox_contents`.
    let mut removed = 0usize;
    for id in ids {
        removed += tx.execute("DELETE FROM message WHERE id = ?1", params![id])?;
    }

    if removed > 0 {
        recount(tx, mailbox_id)?;
    }

    Ok(removed)
}

/// Whether the user asked for this mailbox to be rebuilt.
pub fn rebuild_requested(conn: &rusqlite::Connection, mailbox_id: i64) -> Result<bool, DbError> {
    Ok(conn
        .query_row(
            "SELECT rebuild_requested FROM mailbox WHERE id = ?1",
            params![mailbox_id],
            |row| row.get::<_, bool>(0),
        )
        .unwrap_or(false))
}

/// The start of a rebuild: forgets how far the mailbox had been read, so this sync reads it all.
///
/// `uid_validity` stays, so a server that renumbered meanwhile is still caught, and so does
/// `uid_next`, which is what tells mail that arrived since the last sync from mail that was
/// already here — rules and notifications must not run again over the whole mailbox.
pub fn begin_rebuild(tx: &Transaction<'_>, mailbox_id: i64) -> Result<(), DbError> {
    tx.execute(
        "UPDATE mailbox SET highest_modseq = NULL, backfill_uid = NULL WHERE id = ?1",
        params![mailbox_id],
    )?;
    Ok(())
}

/// The end of a rebuild. Returns how many messages the mailbox holds now.
pub fn finish_rebuild(tx: &Transaction<'_>, mailbox_id: i64) -> Result<i64, DbError> {
    recount(tx, mailbox_id)?;
    tx.execute(
        "UPDATE mailbox SET rebuild_requested = 0 WHERE id = ?1",
        params![mailbox_id],
    )?;

    Ok(tx
        .query_row(
            "SELECT total_count FROM mailbox WHERE id = ?1",
            params![mailbox_id],
            |row| row.get(0),
        )
        .unwrap_or(0))
}

/// The messages whose source is cached, by row and UID: what a rebuild downloads again.
pub fn cached_bodies(
    conn: &rusqlite::Connection,
    mailbox_id: i64,
) -> Result<Vec<(i64, u32)>, DbError> {
    let mut statement = conn.prepare(
        "SELECT id, uid FROM message
          WHERE mailbox_id = ?1 AND body_state = 'full' AND uid > 0
          ORDER BY uid DESC",
    )?;
    let rows = statement.query_map(params![mailbox_id], |row| {
        Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)? as u32))
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// The UIDs held for a mailbox, newest first: what a rebuild of a folder reads again beyond its
/// newest page.
pub fn held_uids(conn: &rusqlite::Connection, mailbox_id: i64) -> Result<Vec<u32>, DbError> {
    let mut statement = conn
        .prepare("SELECT uid FROM message WHERE mailbox_id = ?1 AND uid > 0 ORDER BY uid DESC")?;
    let rows = statement.query_map(params![mailbox_id], |row| Ok(row.get::<_, i64>(0)? as u32))?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// Drops every message in a mailbox. docs/03 §5's `UIDVALIDITY` recovery.
///
/// *Drop and re-sync that mailbox. Do not try to be clever.* Row by row rather than by a
/// bulk delete on the parent so the FTS5 triggers fire — a cascade would leave the removed
/// messages searchable with nothing behind them, which Phase 4 hit in the account path.
pub fn drop_mailbox_contents(tx: &Transaction<'_>, mailbox_id: i64) -> Result<usize, DbError> {
    let removed = tx.execute(
        "DELETE FROM message WHERE mailbox_id = ?1",
        params![mailbox_id],
    )?;

    tx.execute(
        // `backfill_uid` resets with the rest. The UIDs it recorded refer to a numbering the
        // server has thrown away, so "already walked down to 40000" is now meaningless — and
        // keeping it would leave everything below that permanently unfetched.
        "UPDATE mailbox
            SET uid_validity = NULL, uid_next = NULL, highest_modseq = NULL,
                backfill_uid = NULL, unread_count = 0, total_count = 0
          WHERE id = ?1",
        params![mailbox_id],
    )?;

    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::migrate;
    use crate::sync::envelope::{Address, Envelope};
    use crate::sync::fetch::Flags;

    fn store() -> rusqlite::Connection {
        let mut conn = rusqlite::Connection::open_in_memory().expect("open");
        conn.execute_batch("PRAGMA foreign_keys = ON;")
            .expect("pragma");
        migrate::run(&mut conn).expect("migrate");

        conn.execute(
            "INSERT INTO account (id, display_name, email, provider, auth_kind, cred_ref)
             VALUES (1, 'Test', 'ada@example.test', 'other', 'password', 'halcyon:ada')",
            [],
        )
        .expect("account");

        conn.execute(
            "INSERT INTO mailbox (id, account_id, remote_path, display_name, role)
             VALUES (1, 1, 'INBOX', 'Inbox', 'inbox')",
            [],
        )
        .expect("mailbox");

        conn
    }

    fn fetched(uid: u32, message_id: &str, subject: &str) -> Fetched {
        Fetched {
            uid,
            envelope: Envelope {
                message_id: Some(message_id.to_string()),
                subject: subject.to_string(),
                subject_base: subject.to_lowercase(),
                from: vec![Address {
                    name: Some("Ada".into()),
                    email: "ada@example.test".into(),
                }],
                date_sent: 1_000_000 + i64::from(uid),
                ..Envelope::default()
            },
            flags: Flags::default(),
            size: 1024,
            internal_date: 2_000_000 + i64::from(uid),
            modseq: None,
            gm_thrid: None,
            gm_msgid: None,
            references: Vec::new(),
        }
    }

    fn flags_of(tx: &rusqlite::Transaction<'_>, uid: u32) -> (bool, bool, bool) {
        tx.query_row(
            "SELECT flag_seen, flag_flagged, flag_answered FROM message
              WHERE mailbox_id = 1 AND uid = ?1",
            params![uid],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("row")
    }

    /// A change the user made during a sync is not overwritten by the flags that sync fetched.
    ///
    /// Found driving the built app: Mark All Messages as Read while the account was syncing, and
    /// the pass that was already running wrote the server's older "unread" back over three of the
    /// six — which then stayed unread until the next sync.
    #[test]
    fn a_flag_still_on_its_way_to_the_server_is_not_overwritten_by_it() {
        let mut conn = store();
        let tx = conn.transaction().expect("tx");

        write_batch(
            &tx,
            1,
            1,
            &[fetched(1, "<a@x>", "one"), fetched(2, "<b@x>", "two")],
        )
        .expect("write");

        // The user reads both and flags the first; only the reading is still queued for 1, and
        // nothing is queued for 2 — its change has already been sent.
        tx.execute("UPDATE message SET flag_seen = 1", [])
            .expect("read");
        tx.execute("UPDATE message SET flag_flagged = 1 WHERE uid = 1", [])
            .expect("flag");
        crate::sync::ops::enqueue(
            &tx,
            1,
            &crate::sync::ops::Op::Flag {
                mailbox: "INBOX".into(),
                uids: vec![1],
                seen: Some(true),
                flagged: None,
            },
        )
        .expect("queue");

        // The server still says unread and unflagged, and has marked 1 answered meanwhile.
        let mut stale_one = fetched(1, "<a@x>", "one");
        stale_one.flags.answered = true;
        write_batch(&tx, 1, 1, &[stale_one, fetched(2, "<b@x>", "two")]).expect("write");

        // 1: the queued read survives; the flag, not queued, and the answer take the server's.
        assert_eq!(flags_of(&tx, 1), (true, false, true));
        // 2: nothing queued, so the server's word stands.
        assert_eq!(flags_of(&tx, 2), (false, false, false));

        // The same through the CONDSTORE path.
        tx.execute("UPDATE message SET flag_seen = 1", [])
            .expect("read");
        let changes = [
            crate::sync::fetch::FlagChange {
                uid: 1,
                flags: Flags::default(),
            },
            crate::sync::fetch::FlagChange {
                uid: 2,
                flags: Flags::default(),
            },
        ];
        apply_flag_changes(&tx, 1, &changes).expect("apply");

        assert!(flags_of(&tx, 1).0, "the queued read was undone");
        assert!(!flags_of(&tx, 2).0);
    }

    fn inbox_uids(tx: &rusqlite::Transaction<'_>) -> Vec<i64> {
        tx.prepare("SELECT uid FROM message WHERE mailbox_id = 1 ORDER BY uid")
            .expect("prepare")
            .query_map([], |row| row.get(0))
            .expect("query")
            .collect::<Result<_, _>>()
            .expect("rows")
    }

    /// A message moved or deleted here is not read back while the server still lists it.
    ///
    /// Before, the next sync wrote it back as a new row: a deleted message returned, and a moved
    /// one showed in both folders, until the change reached the server and a later sync tidied
    /// up. Rebuild, which reads the whole mailbox again, made it plain.
    #[test]
    fn a_message_removed_here_is_not_read_back_before_the_server_has_heard() {
        use crate::sync::ops::{enqueue, Op};

        let mut conn = store();
        conn.execute(
            "INSERT INTO mailbox (id, account_id, remote_path, display_name, role)
             VALUES (2, 1, 'Archive', 'Archive', 'archive')",
            [],
        )
        .expect("archive");
        let tx = conn.transaction().expect("tx");

        let three = || {
            vec![
                fetched(1, "<a@x>", "one"),
                fetched(2, "<b@x>", "two"),
                fetched(3, "<c@x>", "three"),
            ]
        };
        write_batch(&tx, 1, 1, &three()).expect("write");

        // 1 moved to the Archive and 2 deleted, here only.
        tx.execute(
            "UPDATE message SET mailbox_id = 2, uid = -1, origin_mailbox_id = 1, origin_uid = 1
              WHERE uid = 1",
            [],
        )
        .expect("park");
        tx.execute("DELETE FROM message WHERE uid = 2", [])
            .expect("delete");
        enqueue(
            &tx,
            1,
            &Op::Move {
                from: "INBOX".into(),
                to: "Archive".into(),
                uids: vec![1],
            },
        )
        .expect("queue");
        enqueue(
            &tx,
            1,
            &Op::Delete {
                mailbox: "INBOX".into(),
                uids: vec![2],
            },
        )
        .expect("queue");

        // The server still lists all three.
        let written = write_batch(&tx, 1, 1, &three()).expect("write");
        assert_eq!(written.inserted, 0);
        assert_eq!(inbox_uids(&tx), vec![3]);

        // An erase on its way keeps out everything the mailbox had.
        enqueue(
            &tx,
            1,
            &Op::EraseMailbox {
                mailbox: "INBOX".into(),
            },
        )
        .expect("queue");
        tx.execute("DELETE FROM message WHERE mailbox_id = 1", [])
            .expect("erase here");
        let written = write_batch(&tx, 1, 1, &three()).expect("write");
        assert_eq!(written.inserted, 0);
        assert!(inbox_uids(&tx).is_empty());

        // Once the server has been told, a listed message is a message again.
        tx.execute("DELETE FROM pending_op", []).expect("sent");
        let written = write_batch(&tx, 1, 1, &[fetched(4, "<d@x>", "four")]).expect("write");
        assert_eq!(written.inserted, 1);
    }

    /// Seen in the trial of Auto-Delete with two real apps: every message without a `Message-ID` was in
    /// the Bin twice on the computer that had moved it.
    #[test]
    fn a_message_without_an_id_comes_back_as_itself_after_a_move() {
        let mut conn = store();
        conn.execute(
            "INSERT INTO mailbox (id, account_id, remote_path, display_name, role)
             VALUES (2, 1, 'Trash', 'Trash', 'trash')",
            [],
        )
        .expect("bin");
        let tx = conn.transaction().expect("tx");

        let without = |uid: u32, subject: &str, date_sent: i64| {
            let mut message = fetched(uid, "", subject);
            message.envelope.message_id = None;
            message.envelope.date_sent = date_sent;
            message
        };
        // Two that are the same in everything, as a mailing gone wrong sends them.
        let three = [
            without(1, "Offer", 500),
            without(2, "Offer", 500),
            without(3, "Another", 500),
        ];
        write_batch(&tx, 1, 1, &three).expect("write");
        tx.execute(
            "UPDATE message SET mailbox_id = 2, origin_mailbox_id = 1, origin_uid = uid, uid = -id",
            [],
        )
        .expect("moved here");

        // The Bin is read, which has one more that was never here.
        let bin = [
            without(11, "Offer", 500),
            without(12, "Offer", 500),
            without(13, "Another", 500),
            without(14, "Offer", 501),
        ];
        let written = write_batch(&tx, 1, 2, &bin).expect("write");
        assert_eq!((written.inserted, written.updated), (1, 3));

        let left: Vec<(i64, i64)> = tx
            .prepare("SELECT mailbox_id, uid FROM message ORDER BY uid")
            .expect("prepare")
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .expect("query")
            .collect::<rusqlite::Result<_>>()
            .expect("rows");
        assert_eq!(left, [(2, 11), (2, 12), (2, 13), (2, 14)]);
    }

    /// One mail that came twice, straight and through a list: one `Message-ID`, two messages.
    #[test]
    fn of_two_with_one_id_each_takes_its_own_number() {
        let mut conn = store();
        conn.execute(
            "INSERT INTO mailbox (id, account_id, remote_path, display_name, role)
             VALUES (2, 1, 'Trash', 'Trash', 'trash')",
            [],
        )
        .expect("bin");
        let tx = conn.transaction().expect("tx");
        let sized = |uid: u32, size: u32| {
            let mut message = fetched(uid, "<same@x>", "Offer");
            message.envelope.date_sent = 500;
            message.size = size;
            message
        };
        write_batch(&tx, 1, 1, &[sized(1, 1000), sized(2, 1200)]).expect("write");
        tx.execute(
            "UPDATE message SET mailbox_id = 2, origin_mailbox_id = 1, origin_uid = uid, uid = -id",
            [],
        )
        .expect("moved here");

        // Only the first is still in the Bin when it is read.
        write_batch(&tx, 1, 2, &[sized(12, 1000)]).expect("write");
        let numbered: Vec<i64> = tx
            .prepare("SELECT size FROM message WHERE uid = 12")
            .expect("prepare")
            .query_map([], |row| row.get(0))
            .expect("query")
            .collect::<rusqlite::Result<_>>()
            .expect("rows");
        assert_eq!(numbered, [1000]);
    }

    /// The same, for a move back that can only name the message by its `Message-ID` — Undo after
    /// an archive has reached the server (H7, 2026-11-14 audit). Until it runs, the Archive still
    /// lists the message under a UID nothing here knows, and a sync wrote it back as a second
    /// copy beside the one Undo had put in the Inbox.
    #[test]
    fn a_message_on_its_way_back_by_message_id_is_not_read_back_meanwhile() {
        use crate::sync::ops::{enqueue, Op};

        let mut conn = store();
        conn.execute(
            "INSERT INTO mailbox (id, account_id, remote_path, display_name, role)
             VALUES (2, 1, 'Archive', 'Archive', 'archive')",
            [],
        )
        .expect("archive");
        let tx = conn.transaction().expect("tx");

        // Undone into the Inbox: parked there, the server's copy still in the Archive.
        write_batch(&tx, 1, 1, &[fetched(5, "back@x", "back")]).expect("write");
        tx.execute(
            "UPDATE message SET uid = -1, origin_mailbox_id = 2, origin_uid = NULL WHERE uid = 5",
            [],
        )
        .expect("park");
        enqueue(
            &tx,
            1,
            &Op::MoveByMessageId {
                from: "Archive".into(),
                to: "INBOX".into(),
                message_id: "back@x".into(),
            },
        )
        .expect("queue");

        let written = write_batch(&tx, 1, 2, &[fetched(40, "back@x", "back")]).expect("write");
        assert_eq!(
            written.inserted, 0,
            "written back into the Archive meanwhile"
        );

        // Once it has run, the Inbox's sync finds it under its new UID and adopts the row.
        tx.execute("DELETE FROM pending_op", []).expect("sent");
        let written = write_batch(&tx, 1, 1, &[fetched(77, "back@x", "back")]).expect("write");
        assert_eq!((written.inserted, written.updated), (0, 1));
        assert_eq!(inbox_uids(&tx), vec![77]);
    }

    #[test]
    fn a_rebuild_writes_the_whole_message_again_and_keeps_what_only_this_computer_knows() {
        let mut conn = store();
        let tx = conn.transaction().expect("tx");

        write_batch(&tx, 1, 1, &[fetched(1, "<a@x>", "Wrong subject")]).expect("write");
        tx.execute(
            "UPDATE message SET flag_color = 'blue', snooze_until = 99, junk_by_user = 1,
                                body_state = 'full', body_text = 'kept'",
            [],
        )
        .expect("what only this computer knows");

        let subject = |tx: &rusqlite::Transaction<'_>| -> String {
            tx.query_row("SELECT subject FROM message WHERE uid = 1", [], |row| {
                row.get(0)
            })
            .expect("subject")
        };

        // An ordinary sync leaves the envelope alone.
        write_batch(&tx, 1, 1, &[fetched(1, "<a@x>", "Right subject")]).expect("write");
        assert_eq!(subject(&tx), "Wrong subject");

        let written = write_batch_as(
            &tx,
            1,
            1,
            &[fetched(1, "<a@x>", "Right subject")],
            Refresh::Everything,
        )
        .expect("rebuild");
        assert_eq!((written.inserted, written.updated), (0, 1));
        assert_eq!(subject(&tx), "Right subject");

        let kept: (Option<String>, Option<i64>, bool, String, Option<String>) = tx
            .query_row(
                "SELECT flag_color, snooze_until, junk_by_user, body_state, body_text
                   FROM message WHERE uid = 1",
                [],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                    ))
                },
            )
            .expect("row");
        assert_eq!(
            kept,
            (
                Some("blue".to_string()),
                Some(99),
                true,
                "full".to_string(),
                Some("kept".to_string())
            )
        );

        // The search index follows the subject it now has.
        let hits = |term: &str| -> i64 {
            tx.query_row(
                "SELECT COUNT(*) FROM message_fts WHERE message_fts MATCH ?1",
                [term],
                |row| row.get(0),
            )
            .expect("match")
        };
        assert_eq!(hits("right"), 1);
        assert_eq!(hits("wrong"), 0);
    }

    #[test]
    fn a_mailbox_the_server_says_is_empty_is_emptied_here_but_for_moves_on_their_way() {
        let mut conn = store();
        let tx = conn.transaction().expect("tx");

        write_batch(
            &tx,
            1,
            1,
            &[fetched(1, "<a@x>", "one"), fetched(2, "<b@x>", "two")],
        )
        .expect("write");
        // A message moved in a moment ago, which the server has not placed yet.
        tx.execute(
            "INSERT INTO message (account_id, mailbox_id, uid, subject, date_sent, date_received,
                                  from_all, to_all)
             VALUES (1, 1, -5, 'moving in', 0, 0, '', '')",
            [],
        )
        .expect("placeholder");

        assert_eq!(remove_all_numbered(&tx, 1).expect("remove"), 2);
        assert_eq!(inbox_uids(&tx), vec![-5]);

        let total: i64 = tx
            .query_row("SELECT total_count FROM mailbox WHERE id = 1", [], |row| {
                row.get(0)
            })
            .expect("count");
        assert_eq!(total, 1);
    }

    #[test]
    fn a_rebuild_starts_from_the_top_and_keeps_what_tells_new_mail_from_old() {
        let mut conn = store();
        let tx = conn.transaction().expect("tx");

        tx.execute(
            "UPDATE mailbox SET rebuild_requested = 1, highest_modseq = 7, backfill_uid = 1,
                                uid_validity = 3, uid_next = 10
              WHERE id = 1",
            [],
        )
        .expect("state");

        assert!(rebuild_requested(&tx, 1).expect("asked"));
        begin_rebuild(&tx, 1).expect("begin");

        let state: (Option<i64>, Option<i64>, Option<i64>, Option<i64>, bool) = tx
            .query_row(
                "SELECT highest_modseq, backfill_uid, uid_validity, uid_next, rebuild_requested
                   FROM mailbox WHERE id = 1",
                [],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                    ))
                },
            )
            .expect("row");
        assert_eq!(state, (None, None, Some(3), Some(10), true));

        write_batch(&tx, 1, 1, &[fetched(1, "<a@x>", "one")]).expect("write");
        tx.execute("UPDATE message SET body_state = 'full'", [])
            .expect("cached");
        assert_eq!(cached_bodies(&tx, 1).expect("cached"), vec![(1, 1)]);
        assert_eq!(held_uids(&tx, 1).expect("held"), vec![1]);

        assert_eq!(finish_rebuild(&tx, 1).expect("finish"), 1);
        assert!(!rebuild_requested(&tx, 1).expect("asked"));
        assert!(!rebuild_requested(&tx, 99).expect("a mailbox that has gone"));
    }

    /// Two messages Gmail says are one conversation, with nothing else linking them.
    #[test]
    fn a_gmail_conversation_threads_on_its_thread_id() {
        let mut conn = store();
        let tx = conn.transaction().expect("tx");

        // No References, no In-Reply-To, different subjects: the reference chain cannot join
        // these. The only thing saying they belong together is the Gmail thread id, which is
        // exactly the case docs/03 §5 says is authoritative.
        let mut first = fetched(1, "<a@example.test>", "Lunch");
        first.gm_thrid = Some(500);
        first.gm_msgid = Some("9001".into());

        let mut second = fetched(2, "<b@example.test>", "Somewhere else entirely");
        second.gm_thrid = Some(500);
        second.gm_msgid = Some("9002".into());

        write_batch(&tx, 1, 1, &[first, second]).expect("write");
        rethread(&tx, 1, 100).expect("rethread");

        let threads: i64 = tx
            .query_row("SELECT COUNT(DISTINCT thread_id) FROM message", [], |row| {
                row.get(0)
            })
            .expect("count");

        assert_eq!(
            threads, 1,
            "two messages sharing a Gmail thread id landed in different threads"
        );
    }

    /// The mistake this replaced: `gm_msgid` used where `gm_thrid` belonged.
    #[test]
    fn the_gmail_message_id_is_not_treated_as_a_thread_id() {
        let mut conn = store();
        let tx = conn.transaction().expect("tx");

        // Same conversation by every ordinary measure -- the second is a reply to the first --
        // but their Gmail *message* ids differ, as they always do. Reading the message id as a
        // thread id put each in a thread of its own and silently disabled threading for every
        // Gmail account: 1,584 messages across 1,483 threads on the account where it was found.
        let mut parent = fetched(1, "<parent@example.test>", "Re: the plan");
        parent.gm_msgid = Some("11111".into());
        parent.gm_thrid = Some(77);

        let mut reply = fetched(2, "<reply@example.test>", "Re: the plan");
        reply.gm_msgid = Some("22222".into());
        reply.gm_thrid = Some(77);
        reply.envelope.in_reply_to = Some("<parent@example.test>".into());
        reply.references = vec!["<parent@example.test>".into()];

        write_batch(&tx, 1, 1, &[parent, reply]).expect("write");
        rethread(&tx, 1, 100).expect("rethread");

        let threads: i64 = tx
            .query_row("SELECT COUNT(DISTINCT thread_id) FROM message", [], |row| {
                row.get(0)
            })
            .expect("count");

        assert_eq!(
            threads, 1,
            "a reply and its parent were split apart, which is what reading gm_msgid as a              thread id did to every Gmail conversation"
        );
    }

    #[test]
    fn a_batch_is_written_once() {
        let mut conn = store();
        let tx = conn.transaction().expect("tx");

        let written = write_batch(
            &tx,
            1,
            1,
            &[fetched(1, "a@x", "one"), fetched(2, "b@x", "two")],
        )
        .expect("write");

        assert_eq!(written.inserted, 2);
        assert_eq!(written.updated, 0);
        assert_eq!(written.lowest_uid, 1);
    }

    #[test]
    fn writing_the_same_batch_twice_creates_no_duplicates() {
        // The exit gate: *killing the network mid-sync recovers without duplicates or loss*.
        // A resumed sync refetches the batch it was in the middle of, and this is what makes
        // that harmless.
        let mut conn = store();
        let batch = vec![fetched(1, "a@x", "one"), fetched(2, "b@x", "two")];

        {
            let tx = conn.transaction().expect("tx");
            write_batch(&tx, 1, 1, &batch).expect("first");
            tx.commit().expect("commit");
        }

        let second = {
            let tx = conn.transaction().expect("tx");
            let written = write_batch(&tx, 1, 1, &batch).expect("second");
            tx.commit().expect("commit");
            written
        };

        assert_eq!(second.inserted, 0, "nothing new on a replay");
        assert_eq!(second.updated, 2);

        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM message", [], |row| row.get(0))
            .expect("count");
        assert_eq!(count, 2);
    }

    #[test]
    fn a_replay_updates_flags_without_rewriting_the_envelope() {
        // Flags change constantly; envelopes never do. Rewriting the subject on every
        // incremental sync would churn the FTS index for the whole mailbox.
        let mut conn = store();

        {
            let tx = conn.transaction().expect("tx");
            write_batch(&tx, 1, 1, &[fetched(1, "a@x", "original subject")]).expect("write");
            tx.commit().expect("commit");
        }

        {
            let tx = conn.transaction().expect("tx");
            let mut changed = fetched(1, "a@x", "a different subject");
            changed.flags.seen = true;
            changed.flags.flagged = true;
            write_batch(&tx, 1, 1, &[changed]).expect("write");
            tx.commit().expect("commit");
        }

        let (subject, seen, flagged): (String, i64, i64) = conn
            .query_row(
                "SELECT subject, flag_seen, flag_flagged FROM message WHERE uid = 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .expect("row");

        assert_eq!(subject, "original subject", "the envelope is immutable");
        assert_eq!(seen, 1);
        assert_eq!(flagged, 1);
    }

    #[test]
    fn the_list_orders_by_the_servers_clock_not_the_senders() {
        // A machine with a wrong date sends a message dated 2087. Sorting by the Date header
        // would pin it to the top of the mailbox forever.
        let mut conn = store();
        let tx = conn.transaction().expect("tx");

        let mut liar = fetched(1, "a@x", "from the future");
        liar.envelope.date_sent = 4_000_000_000;
        liar.internal_date = 1_700_000_000;

        write_batch(&tx, 1, 1, &[liar]).expect("write");

        let received: i64 = tx
            .query_row(
                "SELECT date_received FROM message WHERE uid = 1",
                [],
                |row| row.get(0),
            )
            .expect("row");

        assert_eq!(received, 1_700_000_000);
    }

    #[test]
    fn a_message_with_no_internal_date_falls_back_to_its_header() {
        // Degrade visibly rather than filing it at the epoch.
        let mut conn = store();
        let tx = conn.transaction().expect("tx");

        let mut no_internal = fetched(1, "a@x", "no internaldate");
        no_internal.internal_date = 0;
        no_internal.envelope.date_sent = 1_650_000_000;

        write_batch(&tx, 1, 1, &[no_internal]).expect("write");

        let received: i64 = tx
            .query_row(
                "SELECT date_received FROM message WHERE uid = 1",
                [],
                |row| row.get(0),
            )
            .expect("row");

        assert_eq!(received, 1_650_000_000);
    }

    #[test]
    fn threading_assigns_every_message_a_thread_row() {
        let mut conn = store();

        {
            let tx = conn.transaction().expect("tx");

            let mut reply = fetched(2, "b@x", "Re: one");
            reply.envelope.in_reply_to = Some("a@x".into());
            reply.references = vec!["a@x".into()];

            write_batch(&tx, 1, 1, &[fetched(1, "a@x", "one"), reply]).expect("write");
            rethread(&tx, 1, 1000).expect("rethread");
            tx.commit().expect("commit");
        }

        let threads: i64 = conn
            .query_row("SELECT COUNT(DISTINCT thread_id) FROM message", [], |row| {
                row.get(0)
            })
            .expect("count");
        assert_eq!(threads, 1, "a reply shares its parent's thread");

        let unthreaded: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM message WHERE thread_id IS NULL",
                [],
                |row| row.get(0),
            )
            .expect("count");
        assert_eq!(unthreaded, 0, "every message must have a thread");
    }

    #[test]
    fn rethreading_twice_produces_the_same_thread_ids() {
        // `thread_id` is persisted and the UI keys off it. A key that churned would rebuild
        // every conversation on every sync and invalidate every cached query.
        let mut conn = store();

        let read_ids = |conn: &rusqlite::Connection| -> Vec<(i64, Option<i64>)> {
            let mut statement = conn
                .prepare("SELECT id, thread_id FROM message ORDER BY id")
                .expect("prepare");
            let rows = statement
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                .expect("query");
            rows.collect::<rusqlite::Result<Vec<_>>>().expect("rows")
        };

        {
            let tx = conn.transaction().expect("tx");
            write_batch(
                &tx,
                1,
                1,
                &[fetched(1, "a@x", "one"), fetched(2, "b@x", "two")],
            )
            .expect("write");
            rethread(&tx, 1, 1000).expect("rethread");
            tx.commit().expect("commit");
        }

        let first = read_ids(&conn);

        {
            let tx = conn.transaction().expect("tx");
            rethread(&tx, 1, 1000).expect("rethread");
            tx.commit().expect("commit");
        }

        assert_eq!(first, read_ids(&conn));
    }

    #[test]
    fn a_late_message_merges_two_existing_threads() {
        // docs/03 §5's incremental re-threading, end to end through the database.
        let mut conn = store();

        {
            let tx = conn.transaction().expect("tx");
            write_batch(
                &tx,
                1,
                1,
                &[fetched(1, "a@x", "one"), fetched(2, "b@x", "two")],
            )
            .expect("write");
            rethread(&tx, 1, 1000).expect("rethread");
            tx.commit().expect("commit");
        }

        let before: i64 = conn
            .query_row("SELECT COUNT(DISTINCT thread_id) FROM message", [], |row| {
                row.get(0)
            })
            .expect("count");
        assert_eq!(before, 2);

        {
            let tx = conn.transaction().expect("tx");
            let mut bridge = fetched(3, "c@x", "Re: both");
            bridge.references = vec!["a@x".into(), "b@x".into()];

            write_batch(&tx, 1, 1, &[bridge]).expect("write");
            rethread(&tx, 1, 1000).expect("rethread");
            tx.commit().expect("commit");
        }

        let after: i64 = conn
            .query_row("SELECT COUNT(DISTINCT thread_id) FROM message", [], |row| {
                row.get(0)
            })
            .expect("count");
        assert_eq!(after, 1, "the bridging message merged both threads");
    }

    #[test]
    fn thread_aggregates_reflect_their_messages() {
        let mut conn = store();
        let tx = conn.transaction().expect("tx");

        let mut read = fetched(1, "a@x", "one");
        read.flags.seen = true;
        let mut reply = fetched(2, "b@x", "Re: one");
        reply.references = vec!["a@x".into()];

        write_batch(&tx, 1, 1, &[read, reply]).expect("write");
        rethread(&tx, 1, 1000).expect("rethread");

        let (count, unread): (i64, i64) = tx
            .query_row(
                "SELECT message_count, unread_count FROM thread LIMIT 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("thread");

        assert_eq!(count, 2);
        assert_eq!(unread, 1);
    }

    #[test]
    fn dropping_a_mailbox_clears_its_messages_and_its_search_index() {
        // UIDVALIDITY recovery. A cascade would leave the FTS rows behind and the removed
        // mail would still turn up in search with nothing to open — the same bug Phase 4
        // hit when removing an account.
        let mut conn = store();

        {
            let tx = conn.transaction().expect("tx");
            write_batch(&tx, 1, 1, &[fetched(1, "a@x", "Analytical Engine")]).expect("write");
            tx.commit().expect("commit");
        }

        let hits = |conn: &rusqlite::Connection| -> i64 {
            conn.query_row(
                "SELECT COUNT(*) FROM message_fts WHERE message_fts MATCH 'Analytical'",
                [],
                |row| row.get(0),
            )
            .expect("count")
        };
        assert_eq!(hits(&conn), 1);

        {
            let tx = conn.transaction().expect("tx");
            let removed = drop_mailbox_contents(&tx, 1).expect("drop");
            assert_eq!(removed, 1);
            tx.commit().expect("commit");
        }

        assert_eq!(
            hits(&conn),
            0,
            "the search index must not outlive the messages"
        );

        let validity: Option<i64> = conn
            .query_row("SELECT uid_validity FROM mailbox WHERE id = 1", [], |row| {
                row.get(0)
            })
            .expect("row");
        assert_eq!(validity, None, "the mailbox must resync from scratch");
    }

    #[test]
    fn the_cached_counts_follow_the_rows() {
        // The first real sync downloaded a mailbox correctly and then showed "0 messages" in
        // the header and no badge in the sidebar, because nothing refreshed these columns.
        // The rows are the truth; these are a cache, and an unrefreshed cache is a wrong
        // number in front of the user.
        let mut conn = store();
        let tx = conn.transaction().expect("tx");

        let mut read = fetched(1, "a@x", "read");
        read.flags.seen = true;

        write_batch(
            &tx,
            1,
            1,
            &[read, fetched(2, "b@x", "unread"), fetched(3, "c@x", "also")],
        )
        .expect("write");
        recount(&tx, 1).expect("recount");

        let (total, unread): (i64, i64) = tx
            .query_row(
                "SELECT total_count, unread_count FROM mailbox WHERE id = 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("row");

        assert_eq!(total, 3);
        assert_eq!(unread, 2);
    }

    #[test]
    fn recounting_after_a_replay_does_not_double_the_total() {
        // A resumed sync refetches the batch it was interrupted in. If the counts were
        // incremented rather than recomputed, every recovery would inflate the badge.
        let mut conn = store();
        let batch = vec![fetched(1, "a@x", "one"), fetched(2, "b@x", "two")];

        for _ in 0..3 {
            let tx = conn.transaction().expect("tx");
            write_batch(&tx, 1, 1, &batch).expect("write");
            recount(&tx, 1).expect("recount");
            tx.commit().expect("commit");
        }

        let total: i64 = conn
            .query_row("SELECT total_count FROM mailbox WHERE id = 1", [], |row| {
                row.get(0)
            })
            .expect("row");

        assert_eq!(
            total, 2,
            "three passes over the same batch is still two messages"
        );
    }

    #[test]
    fn mailbox_state_is_recorded_so_the_next_sync_resumes() {
        let mut conn = store();
        let tx = conn.transaction().expect("tx");

        record_mailbox_state(&tx, 1, 12345, 900, Some(4242)).expect("record");

        let (validity, next, modseq): (i64, i64, i64) = tx
            .query_row(
                "SELECT uid_validity, uid_next, highest_modseq FROM mailbox WHERE id = 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .expect("row");

        assert_eq!((validity, next, modseq), (12345, 900, 4242));
    }

    #[test]
    fn recording_state_without_a_modseq_keeps_the_stored_one() {
        // A server that stops advertising CONDSTORE mid-session must not wipe the sequence
        // we already hold — the next sync would fall back to a full windowed scan.
        let mut conn = store();

        {
            let tx = conn.transaction().expect("tx");
            record_mailbox_state(&tx, 1, 1, 100, Some(999)).expect("record");
            tx.commit().expect("commit");
        }

        {
            let tx = conn.transaction().expect("tx");
            record_mailbox_state(&tx, 1, 1, 200, None).expect("record");
            tx.commit().expect("commit");
        }

        let modseq: i64 = conn
            .query_row(
                "SELECT highest_modseq FROM mailbox WHERE id = 1",
                [],
                |row| row.get(0),
            )
            .expect("row");

        assert_eq!(modseq, 999);
    }

    #[test]
    fn an_empty_batch_is_a_no_op_rather_than_an_error() {
        let mut conn = store();
        let tx = conn.transaction().expect("tx");

        assert_eq!(
            write_batch(&tx, 1, 1, &[]).expect("write"),
            Written::default()
        );
    }

    #[test]
    fn a_flag_changed_elsewhere_is_applied_without_touching_the_envelope() {
        // The half of "stays correct" a UID-range sync cannot see: a message read on a phone,
        // anywhere in the mailbox. The envelope must survive untouched, or every such change
        // would rewrite the search index for a message whose text did not change.
        use crate::sync::fetch::{FlagChange, Flags};

        let mut conn = store();
        let tx = conn.transaction().expect("tx");

        write_batch(&tx, 1, 1, &[fetched(7, "<a@x>", "Original subject")]).expect("write");

        let updated = apply_flag_changes(
            &tx,
            1,
            &[FlagChange {
                uid: 7,
                flags: Flags {
                    seen: true,
                    answered: false,
                    flagged: true,
                    draft: false,
                    deleted: false,
                },
            }],
        )
        .expect("apply");

        assert_eq!(updated, 1);

        let (seen, flagged, subject): (bool, bool, String) = tx
            .query_row(
                "SELECT flag_seen, flag_flagged, subject FROM message WHERE mailbox_id = 1 AND uid = 7",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .expect("read back");

        assert!(seen);
        assert!(flagged);
        assert_eq!(
            subject, "Original subject",
            "the envelope must be untouched"
        );
    }

    #[test]
    fn a_flag_change_for_a_message_we_do_not_hold_is_ignored() {
        // It means the message is on the server and has not been fetched yet. Inserting a row
        // from flags alone would put a line with no sender and no subject in the list.
        let mut conn = store();
        let tx = conn.transaction().expect("tx");

        use crate::sync::fetch::{FlagChange, Flags};

        let updated = apply_flag_changes(
            &tx,
            1,
            &[FlagChange {
                uid: 999,
                flags: Flags {
                    seen: true,
                    answered: false,
                    flagged: false,
                    draft: false,
                    deleted: false,
                },
            }],
        )
        .expect("apply");

        assert_eq!(updated, 0);
        assert_eq!(
            tx.query_row("SELECT COUNT(*) FROM message", [], |row| row
                .get::<_, i64>(0))
                .expect("count"),
            0
        );
    }

    fn backfill_uid(conn: &rusqlite::Connection) -> Option<i64> {
        conn.query_row("SELECT backfill_uid FROM mailbox WHERE id = 1", [], |row| {
            row.get(0)
        })
        .expect("read backfill_uid")
    }

    #[test]
    fn backfill_progress_only_ever_moves_downwards() {
        // The walk goes from `uid_next` towards 1, so progress is a *decreasing* number, and
        // the newest-page sync that runs before it must not push the mark back up. Letting it
        // move upwards is how a finished backfill silently becomes an unfinished one, and the
        // symptom is an hour of zero-insert batches on every sync.
        let mut conn = store();

        {
            let tx = conn.transaction().expect("tx");
            assert_eq!(backfill_uid(&tx), None, "a new mailbox has walked nowhere");

            record_backfill_progress(&tx, 1, 40_000).expect("first");
            assert_eq!(backfill_uid(&tx), Some(40_000));

            record_backfill_progress(&tx, 1, 12_000).expect("further down");
            assert_eq!(backfill_uid(&tx), Some(12_000));

            record_backfill_progress(&tx, 1, 90_000).expect("a newer page");
            assert_eq!(
                backfill_uid(&tx),
                Some(12_000),
                "a higher UID must not undo progress already made"
            );

            tx.commit().expect("commit");
        }

        assert_eq!(backfill_uid(&conn), Some(12_000), "and it persists");
    }

    #[test]
    fn dropping_a_mailbox_forgets_how_far_it_had_been_backfilled() {
        // `UIDVALIDITY` changed, so every UID recorded refers to a numbering the server has
        // discarded. Keeping the mark would leave everything below it permanently unfetched —
        // a mailbox that looks synced and is missing most of its mail.
        let mut conn = store();
        let tx = conn.transaction().expect("tx");

        record_backfill_progress(&tx, 1, 1).expect("complete");
        assert_eq!(backfill_uid(&tx), Some(1));

        drop_mailbox_contents(&tx, 1).expect("drop");
        assert_eq!(backfill_uid(&tx), None);
    }

    /* ------------------------------------------------- messages the server no longer has */

    /// Adds a message with a given UID to a mailbox.
    fn with_uid(conn: &rusqlite::Connection, id: i64, mailbox_id: i64, uid: i64) {
        conn.execute(
            "INSERT INTO message (
                 id, account_id, mailbox_id, uid, subject, date_sent, date_received, size,
                 from_all, to_all, body_text, has_attachment, flag_seen, flag_flagged, is_junk
             ) VALUES (?1, 1, ?2, ?3, 'Subject', 0, 0, 100, 'a@b.test', '', '', 0, 0, 0, 0)",
            params![id, mailbox_id, uid],
        )
        .expect("message");
    }

    fn ids_in(conn: &rusqlite::Connection, mailbox_id: i64) -> Vec<i64> {
        let mut statement = conn
            .prepare("SELECT id FROM message WHERE mailbox_id = ?1 ORDER BY id")
            .expect("prepare");

        statement
            .query_map(params![mailbox_id], |row| row.get(0))
            .expect("query")
            .collect::<rusqlite::Result<Vec<i64>>>()
            .expect("rows")
    }

    #[test]
    fn a_message_the_server_no_longer_lists_is_removed() {
        // The whole point: archive something on your phone and it should stop being here.
        let mut conn = store();
        with_uid(&conn, 1, 1, 10);
        with_uid(&conn, 2, 1, 11);
        with_uid(&conn, 3, 1, 12);

        let tx = conn.transaction().expect("tx");
        let removed = remove_missing(&tx, 1, &[10, 12]).expect("remove");
        tx.commit().expect("commit");

        assert_eq!(removed, 1);
        assert_eq!(ids_in(&conn, 1), vec![1, 3]);
    }

    #[test]
    fn nothing_is_removed_when_the_server_still_has_everything() {
        let mut conn = store();
        with_uid(&conn, 1, 1, 10);
        with_uid(&conn, 2, 1, 11);

        let tx = conn.transaction().expect("tx");
        assert_eq!(remove_missing(&tx, 1, &[10, 11]).expect("remove"), 0);
        tx.commit().expect("commit");

        assert_eq!(ids_in(&conn, 1), vec![1, 2]);
    }

    #[test]
    fn an_empty_answer_removes_nothing_at_all() {
        // A server that answers `UID SEARCH ALL` with nothing is far more likely to be having a
        // bad moment than to have emptied the mailbox, and the cost of believing it is the
        // user's entire local copy. This is the single most destructive thing this function
        // could do, so it is the one it refuses outright.
        let mut conn = store();
        with_uid(&conn, 1, 1, 10);
        with_uid(&conn, 2, 1, 11);

        let tx = conn.transaction().expect("tx");
        assert_eq!(remove_missing(&tx, 1, &[]).expect("remove"), 0);
        tx.commit().expect("commit");

        assert_eq!(ids_in(&conn, 1), vec![1, 2]);
    }

    #[test]
    fn another_mailbox_is_never_touched() {
        // The UID sets of two mailboxes overlap — UID 10 exists in both and means different
        // messages. Reconciling one mailbox against the other's UID list would delete mail
        // that is perfectly present.
        let mut conn = store();
        conn.execute(
            "INSERT INTO mailbox (id, account_id, remote_path, display_name, role)
             VALUES (2, 1, 'Archive', 'Archive', 'archive')",
            [],
        )
        .expect("mailbox");

        with_uid(&conn, 1, 1, 10);
        with_uid(&conn, 2, 2, 10);
        with_uid(&conn, 3, 2, 11);

        let tx = conn.transaction().expect("tx");
        remove_missing(&tx, 1, &[99]).expect("remove");
        tx.commit().expect("commit");

        assert!(
            ids_in(&conn, 1).is_empty(),
            "the target mailbox was not cleared"
        );
        assert_eq!(
            ids_in(&conn, 2),
            vec![2, 3],
            "another mailbox lost messages"
        );
    }

    #[test]
    fn a_message_with_no_uid_is_left_alone() {
        // UID 0 means a row that has never been on the server — a draft written offline. It
        // cannot be in the server's list by definition, and deleting it would destroy
        // something the user typed.
        let mut conn = store();
        with_uid(&conn, 1, 1, 0);
        with_uid(&conn, 2, 1, 10);

        let tx = conn.transaction().expect("tx");
        remove_missing(&tx, 1, &[10]).expect("remove");
        tx.commit().expect("commit");

        assert_eq!(ids_in(&conn, 1), vec![1, 2], "a local-only row was deleted");
    }

    #[test]
    fn removing_a_message_takes_it_out_of_the_search_index_too() {
        // Row by row rather than a bulk delete, so the FTS5 triggers fire. A bulk delete leaves
        // the message searchable with nothing behind it, which is a result that opens nothing.
        let mut conn = store();
        with_uid(&conn, 1, 1, 10);

        let indexed: i64 = conn
            .query_row("SELECT COUNT(*) FROM message_fts", [], |row| row.get(0))
            .expect("count");
        assert_eq!(indexed, 1, "the fixture did not index the message");

        let tx = conn.transaction().expect("tx");
        remove_missing(&tx, 1, &[99]).expect("remove");
        tx.commit().expect("commit");

        let left: i64 = conn
            .query_row("SELECT COUNT(*) FROM message_fts", [], |row| row.get(0))
            .expect("count");

        assert_eq!(left, 0, "the message is gone but still searchable");
    }

    #[test]
    fn the_mailbox_counts_are_refreshed() {
        // The badge is a cache of the rows. Leaving it alone would show a count for mail that
        // is no longer there — which is the bug this whole change is fixing, in miniature.
        let mut conn = store();
        with_uid(&conn, 1, 1, 10);
        with_uid(&conn, 2, 1, 11);

        let tx = conn.transaction().expect("tx");
        recount(&tx, 1).expect("recount");
        remove_missing(&tx, 1, &[10]).expect("remove");
        tx.commit().expect("commit");

        let total: i64 = conn
            .query_row("SELECT total_count FROM mailbox WHERE id = 1", [], |row| {
                row.get(0)
            })
            .expect("count");

        assert_eq!(total, 1);
    }
}
