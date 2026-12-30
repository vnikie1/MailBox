//! Waiting for the server to speak first. RFC 2177, docs/03 §5.
//!
//! Without this the app only learns about new mail when something asks it to look. Polling
//! every minute is both too slow to feel live and too chatty to be polite; IDLE is the server
//! telling us the moment something changes, on a connection that is otherwise silent.
//!
//! **On its own connection, always.** An IDLE'ing connection cannot be used for anything else
//! — the mailbox is held open and the client is mid-command — so sharing it with the sync
//! would mean tearing the idle down and rebuilding it around every fetch. docs/03 §5 budgets
//! 2–4 connections per account precisely so this one can sit still.
//!
//! Four things here are less obvious than they look, and each is commented where it happens:
//! the 29-minute re-issue, the debounce that stops our own writes waking us, the fallback to
//! polling on a server with no IDLE at all, and the watcher that *pauses* rather than dies when
//! the server refuses the sign-in.

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::Notify;

use crate::db::Db;

use super::events::{payload, Events};

use super::backoff::Backoff;
use super::engine::{credential_for, SyncEngine};
use super::fetch;
use super::missed::{self, Missed, There};
use super::session::{self, SyncError};

/// How long to hold one IDLE before re-issuing it.
///
/// RFC 2177 §3 is explicit: a server may treat an idling client as inactive and log it off, so
/// clients are advised to re-issue at least every 29 minutes. Sitting there for longer does not
/// get more notifications, it gets disconnected — and a disconnected watcher is indistinguishable
/// from a quiet mailbox, which is the failure nobody notices.
const IDLE_REISSUE: Duration = Duration::from_secs(29 * 60);

/// How long to wait after a notification before syncing.
///
/// The server tells us about *our own* writes too. A drain that stores twenty flags produces a
/// burst of notifications, each of which would otherwise start a sync, which would drain and
/// notify again. Coalescing the burst is what stops that becoming a loop.
const DEBOUNCE: Duration = Duration::from_secs(2);

/// The least time between two IDLE-triggered syncs.
///
/// The debounce handles a burst; this handles a mailbox that is genuinely busy. Without it a
/// mailing list arriving in bulk could start a sync per message.
const MIN_INTERVAL: Duration = Duration::from_secs(10);

/// How often to look when the server has no IDLE.
///
/// Slow enough to be polite on a protocol that charges a full round trip per look, fast enough
/// that mail is not visibly stale. docs/03 §5 names polling as the fallback, not the default.
const POLL_INTERVAL: Duration = Duration::from_secs(120);

/// How often every account is re-synced regardless of what IDLE is doing.
///
/// **IDLE watches INBOX and only INBOX.** Watching every mailbox would need a connection each,
/// and the note below `select("INBOX")` used to excuse that by saying the rest were "covered by
/// the periodic sync" — there was no periodic sync. Nothing polled an IDLE-capable server, so
/// on Gmail or Yahoo a message filed straight into a label by a server-side rule, a flag set on
/// a phone, or anything at all outside the inbox was invisible until the inbox happened to
/// change, the user pressed Get Mail, or the app was restarted.
///
/// It is also the only thing that recovers a *silently* dead connection inside the re-issue
/// window. A socket killed by a sleeping laptop or a NAT timeout does not report itself: the
/// watcher sits in a wait that will never be woken, and nothing notices until `IDLE_REISSUE`
/// comes round twenty-nine minutes later.
///
/// Five minutes is what Mail offers as its shortest automatic check, and `sync_account` locks
/// per account and returns quickly when there is nothing to do, so a pass that finds nothing
/// costs one round trip per mailbox and no writes.
const REFRESH_INTERVAL: Duration = Duration::from_secs(5 * 60);

/// The longest wait between two attempts while the server cannot be reached at all.
///
/// The five minutes of docs/03 §5 are there to spare a server that is having a bad time. An attempt
/// that finds no way to it costs it nothing, and after an evening without a network the app would
/// have stood there for up to five minutes more with the network back. Windows does not always say
/// that it is: not when the router lost its line and the Wi-Fi stayed.
const UNREACHED_CAP: Duration = Duration::from_secs(60);

/// How often a catching-up that fails is tried before the wait begins without it.
///
/// It fails with the connection as a rule, and then there is no wait to begin either. This is for
/// the account whose sync fails while its connection holds: hearing of the next change is worth
/// more than trying the same for ever.
const CATCH_UP_TRIES: u32 = 3;

/// What the UI is told when the server reports a change.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Activity {
    pub account_id: i64,
    /// True when this came from a real IDLE notification rather than the polling fallback.
    pub live: bool,
}

/// A stop that cannot be missed.
///
/// It was a bare `Notify`, and `notify_waiters` wakes only what is waiting at that moment. A
/// watcher stopped while it was connecting, or in the middle of the sync a notification had
/// started, missed it and ran on: syncing an account whose sync had been turned off, with nothing
/// left in the registry that could stop it, and a second watcher beside it once the account was
/// turned on again (M9, 2026-11-14 audit). This one remembers being stopped, so every wait for it
/// from then on returns at once.
#[derive(Debug, Default)]
pub(crate) struct StopSignal {
    stopped: std::sync::atomic::AtomicBool,
    notify: Notify,
}

impl StopSignal {
    pub(crate) fn stop(&self) {
        self.stopped
            .store(true, std::sync::atomic::Ordering::SeqCst);
        self.notify.notify_waiters();
    }

    pub(crate) fn is_stopped(&self) -> bool {
        self.stopped.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Returns once stopped: at once, if that has already happened.
    pub(crate) async fn stopped(&self) {
        let notified = self.notify.notified();
        tokio::pin!(notified);

        // Registered before the flag is read, so a stop landing between the two still wakes it.
        notified.as_mut().enable();
        if self.is_stopped() {
            return;
        }

        notified.await;
    }
}

/// A running watcher. Dropping it does not stop the task; `stop` does.
pub struct Watcher {
    stop: Arc<StopSignal>,
    /// Wakes a watcher that has paused on a refused sign-in. See [`Watcher::resume`].
    resume: tokio::sync::watch::Sender<()>,
}

impl Watcher {
    /// Ends the watcher, whatever it is doing. See [`StopSignal`].
    pub fn stop(&self) {
        self.stop.stop();
    }

    /// Tells a watcher that has paused on a refused sign-in to try again.
    ///
    /// A watcher that is not paused ignores this, so calling it whenever an account *might* have
    /// been fixed is safe. Without it, a watcher that met an expired Google sign-in stayed down
    /// for the rest of the session: the user signed in again, mail synced once, and nothing
    /// arrived by IDLE until the app was restarted.
    ///
    /// A `watch` channel rather than a `Notify`, because both of `Notify`'s modes lose
    /// something here. `notify_waiters` drops a resume that arrives while the watcher is still
    /// mid-attempt — so a sign-in finishing during the refused token request that is about to
    /// pause it would be missed. `notify_one` keeps a permit for later, but keeps it for ever —
    /// so a resume sent while the account was healthy would fire the moment it first failed,
    /// spending a second attempt on a credential the server had just refused. The channel's
    /// version answers the actual question: has anything been resumed *since the attempt that
    /// failed began*?
    pub fn resume(&self) {
        self.resume.send_replace(());
    }
}

/// Starts watching one account for server-side changes.
///
/// Returns immediately; the work happens on a spawned task. Errors are handled inside — a
/// watcher that gave up on the first dropped connection would be worse than no watcher, because
/// the app would look live and not be.
pub fn watch(app: Arc<dyn Events>, db: Db, engine: SyncEngine, account_id: i64) -> Watcher {
    let stop = Arc::new(StopSignal::default());
    let signal = Arc::clone(&stop);
    let (resume, mut resumed) = tokio::sync::watch::channel(());

    // The safety net, on its own task because the watcher below spends its life parked in a
    // wait that only the server can end. One stop ends both.
    {
        let app = Arc::clone(&app);
        let db = db.clone();
        let engine = engine.clone();
        let signal = Arc::clone(&stop);
        let resume = resume.clone();

        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = tokio::time::sleep(REFRESH_INTERVAL) => {}
                    _ = signal.stopped() => return,
                }

                // The sync waits on `stop` too, so a stop ends it rather than the pass running on
                // for an account the user has just removed or turned off.
                //
                // Failures are the sync's business to report, not the watcher's: it has its
                // own backoff and its own error events.
                let synced = tokio::select! {
                    result = engine.sync_account(app.as_ref(), &db, account_id) => result.is_ok(),
                    _ = signal.stopped() => return,
                };

                // A pass that got through has just proved the account can sign in, however that
                // came about — a new sign-in, a password changed back, a provider that was
                // wrongly refusing for a while. A watcher paused on the refusal has no other way
                // to hear it, so this is what brings IDLE back within one interval even if
                // nothing else ever asks.
                if synced {
                    resume.send_replace(());
                }
            }
        });
    }

    tokio::spawn(async move {
        let mut backoff = Backoff::new();

        // Lives across reconnects, and has to. See `Memory`.
        let mut memory = Memory::default();

        loop {
            // Whatever asked for a resume before this attempt began is answered by the attempt,
            // so only a resume that arrives from here on can wake a pause that follows it.
            resumed.mark_unchanged();

            // Raced against the stop as a whole. Connecting, selecting and the sync a
            // notification starts are not waits on the stop, and a stop that landed in one of
            // them used to be lost there (M9).
            let outcome = tokio::select! {
                outcome = run(
                    app.as_ref(),
                    &db,
                    &engine,
                    account_id,
                    &signal,
                    &mut memory,
                ) => outcome,
                _ = signal.stopped() => Ok(Stopped::Requested),
            };

            match outcome {
                // Asked to stop.
                Ok(Stopped::Requested) => {
                    tracing::debug!(account_id, "idle watcher stopped");
                    return;
                }

                // The connection ended for an ordinary reason. Reconnect without treating it
                // as a failure — an idle connection being closed after half an hour is normal.
                Ok(Stopped::ConnectionEnded) => {
                    backoff.reset();
                }

                Err(error) if !error.is_retryable() => {
                    // A rejected credential or an unconfigured account will not fix itself,
                    // and the sync path already tells the user about it — so no reconnecting in
                    // a loop against a server that is saying no.
                    //
                    // But **paused, not finished**, and that is the fix. This used to `return`,
                    // which left a dead watcher in the registry: `Watchers::reconcile` skips an
                    // account it already holds, so when the user signed in again nothing ever
                    // started a new one. The log of a Gmail account whose seven-day token had
                    // expired shows it exactly — "giving up: not retryable", a successful
                    // re-sign-in half an hour later, and no IDLE traffic for that account again
                    // until the app was restarted.
                    tracing::info!(
                        account_id,
                        %error,
                        "idle watcher paused until the account can sign in again"
                    );

                    if !paused(&mut resumed, &signal).await {
                        tracing::debug!(account_id, "idle watcher stopped while paused");
                        return;
                    }

                    tracing::info!(account_id, "idle watcher resuming");
                    backoff.reset();
                }

                Err(error) => {
                    let mut answered = session::answered();
                    let delay = match error {
                        SyncError::Unreachable { .. } | SyncError::Timeout { .. } => {
                            backoff.next_delay_within(UNREACHED_CAP)
                        }
                        _ => backoff.next_delay(),
                    };
                    tracing::debug!(
                        account_id,
                        %error,
                        retry_in_ms = delay.as_millis() as u64,
                        "idle watcher failed; backing off"
                    );

                    tokio::select! {
                        _ = worth_trying(
                            delay,
                            MIN_INTERVAL,
                            &mut resumed,
                            &mut answered,
                            &memory.email,
                        ) => {}
                        _ = signal.stopped() => return,
                    }
                }
            }
        }
    });

    Watcher { stop, resume }
}

/// Waits, paused, until the watcher is resumed or stopped. `true` means try again.
///
/// A resume sent since the receiver was last marked seen counts, even if it landed before this
/// was called — that is the attempt-still-in-flight case [`Watcher::resume`] describes. Every
/// sender gone counts as a stop: nothing is left that could ever resume it.
async fn paused(resumed: &mut tokio::sync::watch::Receiver<()>, stop: &StopSignal) -> bool {
    tokio::select! {
        changed = resumed.changed() => changed.is_ok(),
        _ = stop.stopped() => false,
    }
}

/// Waits out the time to the next attempt, or less when there is a reason to try sooner: a resume,
/// which is also what the window asks for when Windows says the network is back, or the account's
/// server letting somebody else in. Never less than `least`, for a server that lets everybody in
/// but the watcher.
async fn worth_trying(
    delay: Duration,
    least: Duration,
    resumed: &mut tokio::sync::watch::Receiver<()>,
    answered: &mut tokio::sync::broadcast::Receiver<String>,
    email: &str,
) {
    use tokio::sync::broadcast::error::RecvError;

    let let_in = async {
        loop {
            match answered.recv().await {
                Ok(who) if who == email => return,
                Ok(_) | Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => std::future::pending().await,
            }
        }
    };

    tokio::time::sleep(delay.min(least)).await;
    tokio::select! {
        _ = tokio::time::sleep(delay.saturating_sub(least)) => {}
        Ok(()) = resumed.changed() => {}
        _ = let_in => {}
    }
}

/// What a watcher keeps from one connection to the next.
#[derive(Default)]
struct Memory {
    /// A notification ends the connection (the sync wants the slot), so scoped to one connection
    /// this would be discarded every time it was set — leaving `MIN_INTERVAL` enforced on paper
    /// and never in practice.
    last_sync: Option<std::time::Instant>,
    /// The Inbox as it was when it was last caught up with. If it still looks behind after that,
    /// it is not for want of a sync, and another would only be the first of many.
    caught_up: Option<There>,
    /// How often in a row catching up has failed.
    failed: u32,
    /// The account's address, as `session::answered` tells it.
    email: String,
}

impl Memory {
    /// Waits for the quiet gap after the last sync to end, and begins the next.
    async fn begin_sync(&mut self, account_id: i64, stop: &StopSignal) -> Option<Stopped> {
        let quiet = still_quiet(self.last_sync, std::time::Instant::now());
        if !quiet.is_zero() {
            tracing::debug!(account_id, ?quiet, "idle: change seen inside the quiet gap");
            tokio::select! {
                _ = tokio::time::sleep(quiet) => {}
                _ = stop.stopped() => return Some(Stopped::Requested),
            }
        }
        self.last_sync = Some(std::time::Instant::now());
        None
    }
}

enum Stopped {
    Requested,
    ConnectionEnded,
}

/// Every watcher this process is running, one per account at most.
///
/// Managed by Tauri so it outlives any single command. `reconcile` is idempotent, which is
/// what lets the UI call it whenever accounts change without tracking what is already running:
/// starting a second watcher for an account would double every notification and hold a
/// connection the account's budget does not have.
#[derive(Clone, Default)]
pub struct Watchers {
    running: Arc<std::sync::Mutex<std::collections::HashMap<i64, Watcher>>>,
}

impl Watchers {
    pub fn new() -> Self {
        Self::default()
    }

    /// Wakes one account's watcher if it is paused on a refused sign-in. See [`Watcher::resume`].
    ///
    /// Called by `account_reauth` the moment a new sign-in is stored, so IDLE comes back without
    /// depending on any window being open to ask for it.
    pub fn resume(&self, account_id: i64) {
        if let Ok(running) = self.running.lock() {
            if let Some(watcher) = running.get(&account_id) {
                watcher.resume();
            }
        }
    }

    /// Starts watchers for accounts that should have one, stops the rest, and resumes any that
    /// are paused.
    ///
    /// The resume is the part that used to be missing. `account_reauth` announces
    /// `accounts:changed`, the window answers with `sync_watch`, and this is what that reaches —
    /// but an account already in the registry was simply skipped, and a watcher that had given
    /// up on a refused sign-in was still *in* the registry. So the comment promising that the
    /// event "restarts the watcher" was true of every watcher except the one that needed it.
    pub async fn reconcile(&self, app: &Arc<dyn Events>, db: &Db, engine: &SyncEngine) {
        let accounts = match db.read(crate::accounts::store::list).await {
            Ok(accounts) => accounts,
            Err(error) => {
                tracing::warn!(%error, "could not read accounts to reconcile idle watchers");
                return;
            }
        };

        let wanted: Vec<i64> = accounts
            .iter()
            .filter(|account| account.sync_enabled)
            .map(|account| account.id)
            .collect();

        let to_start: Vec<i64> = {
            let Ok(mut running) = self.running.lock() else {
                tracing::warn!("idle watcher registry is poisoned; leaving it alone");
                return;
            };

            // An account that was removed or had syncing turned off. Stopping it releases the
            // connection; leaving it would keep an idle open against an account the user has
            // told us to leave alone.
            //
            // And one that is kept is resumed. Every caller of this is a moment when an account
            // may have been fixed — signed in again, its client secret supplied, the network
            // back — and a watcher that is not paused ignores the resume.
            running.retain(|account_id, watcher| {
                let keep = wanted.contains(account_id);
                if keep {
                    watcher.resume();
                } else {
                    watcher.stop();
                }
                keep
            });

            wanted
                .into_iter()
                .filter(|account_id| !running.contains_key(account_id))
                .collect()
        };

        for account_id in to_start {
            let watcher = watch(app.clone(), db.clone(), engine.clone(), account_id);

            if let Ok(mut running) = self.running.lock() {
                // Checked again under the lock: two reconciles racing would otherwise both
                // see "not running" and start two watchers for the same account.
                if let Some(previous) = running.insert(account_id, watcher) {
                    previous.stop();
                }
            }
        }
    }

    /// Stops every watcher. Called on shutdown.
    pub fn stop_all(&self) {
        if let Ok(mut running) = self.running.lock() {
            for (_, watcher) in running.drain() {
                watcher.stop();
            }
        }
    }
}

/// One connection's worth of watching: connect, select, then idle until something happens.
async fn run(
    app: &dyn Events,
    db: &Db,
    engine: &SyncEngine,
    account_id: i64,
    stop: &StopSignal,
    memory: &mut Memory,
) -> Result<Stopped, SyncError> {
    let account = db
        .read(move |conn| crate::accounts::store::get(conn, account_id))
        .await?
        .ok_or(SyncError::ShuttingDown)?;
    memory.email.clone_from(&account.email);

    let imap = account
        .imap
        .clone()
        .ok_or_else(|| SyncError::NotConfigured {
            email: account.email.clone(),
        })?;

    let credential = credential_for(db, &account).await?;
    // The long read limit: this session is silent by design while it waits in IDLE.
    let (mut session, caps) = session::connect_for_idle(&imap, &account.email, &credential).await?;

    if !caps.idle {
        // No IDLE. Close the connection rather than hold one open doing nothing, and fall
        // back to looking on a timer. Holding an idle-less connection open would consume one
        // of the account's few permitted connections for no benefit at all.
        let _ = session.logout().await;
        tracing::debug!(account_id, "server has no IDLE; falling back to polling");

        return poll(app, db, engine, account_id, stop).await;
    }

    // The Inbox is what IDLE watches. Watching every mailbox would need a connection each, so
    // this is the one the user is looking at and the one mail arrives in. Everything else is
    // caught by `REFRESH_INTERVAL` above — which is a real timer now, where this comment used
    // to point at a "periodic sync" that did not exist.
    let there = There::from(&fetch::select(&mut session, "INBOX", None, caps).await?);

    // What was said up to here is in that answer. What is said from here on until the wait has
    // begun is put aside by async-imap, and has to be looked at below.
    while session.unsolicited_responses.try_recv().is_ok() {}

    // ---- what nobody was told ---------------------------------------------------------------
    // Nothing that happened while there was no line will ever be announced.
    if memory.caught_up != Some(there) && memory.failed < CATCH_UP_TRIES {
        match what_was_missed(db, engine, account_id, &there).await? {
            Missed::Nothing => {}

            Missed::Marks(inbox) => {
                tracing::debug!(account_id, "idle: marks may have changed unannounced");
                // On a connection of its own, while this one stays: what happens meanwhile is
                // told when the wait begins, so this cannot go round in circles. Its failures are
                // for the refresh to make good.
                let _ = engine.sync_mailboxes(app, db, account_id, &[inbox]).await;
            }

            Missed::Mail => {
                let _ = session.logout().await;
                if let Some(stopped) = memory.begin_sync(account_id, stop).await {
                    return Ok(stopped);
                }
                tracing::info!(account_id, "idle: the Inbox has changed unannounced");
                app.emit(
                    "sync:activity",
                    payload(&Activity {
                        account_id,
                        live: true,
                    }),
                );

                if let Err(error) = engine.sync_account(app, db, account_id).await {
                    memory.failed += 1;
                    return Err(error);
                }
                memory.failed = 0;
                memory.caught_up = Some(there);
                return Ok(Stopped::ConnectionEnded);
            }
        }
    }
    memory.failed = 0;

    tracing::debug!(account_id, "idling on INBOX");

    loop {
        let (mut handle, is_told) = begin_wait(session, &there).await?;
        if is_told {
            tracing::debug!(account_id, "idle: told of a change as the wait began");
            session = handle.done().await?;
            return changed(app, db, engine, account_id, stop, memory, session).await;
        }

        let (waiter, interrupt) = handle.wait_with_timeout(IDLE_REISSUE);

        let woke = tokio::select! {
            result = waiter => Some(result),
            _ = stop.stopped() => None,
        };

        // Ending the wait before taking the session back; the handle owns it until then.
        drop(interrupt);

        let Some(result) = woke else {
            let _ = handle.done().await;
            return Ok(Stopped::Requested);
        };

        session = handle.done().await?;

        match result? {
            // The re-issue timer. Nothing happened; go round and idle again.
            async_imap::extensions::idle::IdleResponse::Timeout => continue,

            async_imap::extensions::idle::IdleResponse::ManualInterrupt => {
                return Ok(Stopped::Requested)
            }

            async_imap::extensions::idle::IdleResponse::NewData(_) => {
                return changed(app, db, engine, account_id, stop, memory, session).await;
            }
        }
    }
}

/// Begins the wait, and says whether the server told of a change before it had begun.
async fn begin_wait<T>(
    session: async_imap::Session<T>,
    there: &There,
) -> Result<(async_imap::extensions::idle::Handle<T>, bool), SyncError>
where
    T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + std::fmt::Debug + Send,
{
    let notices = session.unsolicited_responses.clone();
    let mut handle = session.idle();
    handle.init().await?;

    // All of them are taken, or the rest would count for the next wait.
    let mut is_told = false;
    while let Ok(notice) = notices.try_recv() {
        is_told |= missed::is_news(&notice, there);
    }
    Ok((handle, is_told))
}

/// Compares the Inbox with what is held of it here, and if it looks behind, once more when no sync
/// is on its way: at the start of the app the first one and the watcher begin together.
async fn what_was_missed(
    db: &Db,
    engine: &SyncEngine,
    account_id: i64,
    there: &There,
) -> Result<Missed, SyncError> {
    let here = missed::here(db, account_id).await?;
    if missed::missed(there, here.as_ref()) == Missed::Nothing {
        return Ok(Missed::Nothing);
    }

    drop(engine.alone(account_id).await);
    let here = missed::here(db, account_id).await?;
    Ok(missed::missed(there, here.as_ref()))
}

/// The server has reported a change: syncs the account, and ends this connection.
async fn changed(
    app: &dyn Events,
    db: &Db,
    engine: &SyncEngine,
    account_id: i64,
    stop: &StopSignal,
    memory: &mut Memory,
    mut session: session::ImapSession,
) -> Result<Stopped, SyncError> {
    // Coalesce the burst. The server reports our own writes as well as other people's, so a drain
    // of twenty flags arrives as twenty notifications.
    tokio::select! {
        _ = tokio::time::sleep(DEBOUNCE) => {}
        _ = stop.stopped() => return Ok(Stopped::Requested),
    }

    // Inside the quiet gap the change waits for the gap to end and is synced then. It used to be
    // dropped: the loop went back to idling, and the server, having told us once, does not tell us
    // again — so new mail waited for the next notice or the five-minute refresh (L1).
    if let Some(stopped) = memory.begin_sync(account_id, stop).await {
        return Ok(stopped);
    }

    tracing::info!(account_id, "idle: the server reported a change");
    app.emit(
        "sync:activity",
        payload(&Activity {
            account_id,
            live: true,
        }),
    );

    // Dropped before syncing: the sync opens its own connection, and holding this one selected on
    // INBOX while it works wastes a slot for the whole pass.
    let _ = session.logout().await;

    // Failures are the sync's business to report, not the watcher's — it has its own backoff and
    // its own error events.
    let _ = engine.sync_account(app, db, account_id).await;

    Ok(Stopped::ConnectionEnded)
}

/// How much of the quiet gap after the last IDLE-triggered sync is still to run at `now`.
/// Zero when there has been no such sync, or the gap is over.
fn still_quiet(last_sync: Option<std::time::Instant>, now: std::time::Instant) -> Duration {
    last_sync.map_or(Duration::ZERO, |at| {
        MIN_INTERVAL.saturating_sub(now.saturating_duration_since(at))
    })
}

/// The fallback for a server with no IDLE: look every so often.
async fn poll(
    app: &dyn Events,
    db: &Db,
    engine: &SyncEngine,
    account_id: i64,
    stop: &StopSignal,
) -> Result<Stopped, SyncError> {
    loop {
        tokio::select! {
            _ = tokio::time::sleep(POLL_INTERVAL) => {}
            _ = stop.stopped() => return Ok(Stopped::Requested),
        }

        app.emit(
            "sync:activity",
            payload(&Activity {
                account_id,
                live: false,
            }),
        );

        let _ = engine.sync_account(app, db, account_id).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_inside_the_quiet_gap_waits_for_the_rest_of_it() {
        // It was dropped, and the mail it announced waited up to five minutes (L1). Waited for
        // instead: never longer than the gap, and not at all once the gap is over.
        let synced = std::time::Instant::now();

        assert_eq!(still_quiet(None, synced), Duration::ZERO);
        assert_eq!(still_quiet(Some(synced), synced), MIN_INTERVAL);
        assert_eq!(
            still_quiet(Some(synced), synced + Duration::from_secs(4)),
            MIN_INTERVAL - Duration::from_secs(4)
        );
        assert_eq!(
            still_quiet(Some(synced), synced + MIN_INTERVAL),
            Duration::ZERO
        );
        assert_eq!(
            still_quiet(Some(synced), synced + REFRESH_INTERVAL),
            Duration::ZERO
        );
        assert!(MIN_INTERVAL < REFRESH_INTERVAL);
    }

    #[test]
    fn every_account_is_refreshed_well_inside_the_reissue_window() {
        // The safety net has to close two holes, and both are silent.
        //
        // IDLE watches INBOX alone, so without this nothing outside the inbox is ever noticed
        // — on Gmail that is every label a filter files into. And a connection killed by a
        // sleeping laptop reports nothing, so the watcher parks in a wait that will never be
        // woken; only `IDLE_REISSUE` ends that, twenty-nine minutes later. A refresh longer
        // than the re-issue would leave the second hole exactly as it was.
        assert!(
            REFRESH_INTERVAL < IDLE_REISSUE,
            "a refresh slower than the re-issue closes neither hole it exists for"
        );
        assert!(
            REFRESH_INTERVAL >= Duration::from_secs(60),
            "re-syncing every mailbox more than once a minute is a poll, not a safety net"
        );
        assert!(
            REFRESH_INTERVAL <= Duration::from_secs(10 * 60),
            "mail that takes more than ten minutes to appear reads as not arriving at all"
        );
    }

    #[test]
    fn the_reissue_period_stays_inside_the_rfc_limit() {
        // RFC 2177 §3: re-issue at least every 29 minutes or risk being logged off. Going over
        // does not gain anything — the server stops talking to us — and the failure is silent,
        // which is what makes it worth a test rather than a comment.
        assert!(IDLE_REISSUE <= Duration::from_secs(29 * 60));
        assert!(
            IDLE_REISSUE >= Duration::from_secs(20 * 60),
            "re-issuing far more often than needed is a connection storm on a slow timer"
        );
    }

    #[test]
    fn the_debounce_is_shorter_than_the_quiet_gap() {
        // The debounce coalesces one burst; the gap rate-limits a busy mailbox. If the
        // debounce were the longer of the two it would be doing both jobs and the gap would
        // never be reached, which would quietly remove the rate limit.
        assert!(DEBOUNCE < MIN_INTERVAL);
    }

    #[test]
    fn polling_is_slower_than_the_quiet_gap_between_live_syncs() {
        // The fallback must not be more aggressive than the real thing, or a server without
        // IDLE would get more traffic from us than one with it.
        assert!(POLL_INTERVAL > MIN_INTERVAL);
    }

    /// Long enough that a pause which was going to end on its own would have.
    const STILL_WAITING: Duration = Duration::from_millis(100);

    const LONG: Duration = Duration::from_secs(60);
    const SHORT: Duration = Duration::from_millis(10);

    /// Whether a wait of a minute is over at once, for the account me@example.org.
    async fn ends_early(
        least: Duration,
        resumed: &mut tokio::sync::watch::Receiver<()>,
        told: &mut tokio::sync::broadcast::Receiver<String>,
    ) -> bool {
        let wait = worth_trying(LONG, least, resumed, told, "me@example.org");
        tokio::time::timeout(STILL_WAITING, wait).await.is_ok()
    }

    #[tokio::test]
    async fn a_long_wait_after_an_outage_ends_when_the_window_asks_or_the_server_answers() {
        let (resume, mut resumed) = tokio::sync::watch::channel(());
        let (tell, mut told) = tokio::sync::broadcast::channel(4);

        tell.send("ada@example.org".to_string()).expect("send");
        assert!(
            !ends_early(SHORT, &mut resumed, &mut told).await,
            "somebody else's server says nothing about this one"
        );

        tell.send("me@example.org".to_string()).expect("send");
        assert!(
            ends_early(SHORT, &mut resumed, &mut told).await,
            "the server let the account in"
        );

        resume.send_replace(());
        assert!(
            ends_early(SHORT, &mut resumed, &mut told).await,
            "the network is back, says the window"
        );
    }

    #[tokio::test]
    async fn a_reason_to_try_sooner_does_not_make_a_tight_loop() {
        // A server that lets every sync in and turns the watcher away, for one connection too many.
        let (resume, mut resumed) = tokio::sync::watch::channel(());
        let (tell, mut told) = tokio::sync::broadcast::channel(4);
        resume.send_replace(());
        tell.send("me@example.org".to_string()).expect("send");

        assert!(!ends_early(LONG / 2, &mut resumed, &mut told).await);
        assert!(MIN_INTERVAL >= Duration::from_secs(5));
    }

    /// A session with a server that says exactly this to IDLE.
    async fn told_by_a_server_that_answers(idle: &'static str) -> bool {
        use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};

        let (here, there) = tokio::io::duplex(4096);
        tokio::spawn(async move {
            let (read, mut write) = tokio::io::split(there);
            let mut lines = BufReader::new(read).lines();
            write.write_all(b"* OK ready\r\n").await.expect("write");
            while let Ok(Some(line)) = lines.next_line().await {
                let tag = line.split(' ').next().unwrap_or_default();
                let answer = if line.contains("LOGIN") {
                    format!("{tag} OK in\r\n")
                } else if line.contains("SELECT") {
                    format!(
                        "* 40 EXISTS\r\n* OK [UIDVALIDITY 7] ok\r\n* OK [UIDNEXT 100] ok\r\n{tag} OK done\r\n"
                    )
                } else {
                    idle.to_string()
                };
                write.write_all(answer.as_bytes()).await.expect("write");
            }
        });

        let mut client = async_imap::Client::new(here);
        let _greeting = client.read_response().await.expect("greeting");
        let mut session = client
            .login("me@example.org", "x")
            .await
            .map_err(|(error, _)| error)
            .expect("LOGIN");
        let selected = session.select("INBOX").await.expect("SELECT");
        let there = There::from(&fetch::Selected {
            uid_validity: 7,
            uid_next: 100,
            exists: selected.exists,
            highest_modseq: None,
        });
        begin_wait(session, &there).await.expect("IDLE").1
    }

    #[tokio::test]
    async fn what_the_server_says_before_the_wait_has_begun_is_heard() {
        // RFC 3501 §7 lets it: with whatever it answers next, and it does not say it twice.
        assert!(told_by_a_server_that_answers("* 41 EXISTS\r\n+ idling\r\n").await);
        assert!(told_by_a_server_that_answers("* 3 EXPUNGE\r\n+ idling\r\n").await);
        assert!(told_by_a_server_that_answers("* 3 FETCH (FLAGS (\\Seen))\r\n+ idling\r\n").await);

        assert!(!told_by_a_server_that_answers("+ idling\r\n").await);
        assert!(
            !told_by_a_server_that_answers("* 40 EXISTS\r\n+ idling\r\n").await,
            "the count it gave already"
        );
    }

    #[test]
    fn without_a_way_to_the_server_the_wait_is_shorter_than_the_refresh() {
        assert!(UNREACHED_CAP < REFRESH_INTERVAL);
        assert!(UNREACHED_CAP > MIN_INTERVAL);
    }

    #[tokio::test]
    async fn a_resume_that_lands_while_the_failing_attempt_is_in_flight_is_not_lost() {
        // The race `Watcher::resume` exists to win: the sign-in finishes while the watcher is
        // still waiting on the refused token request that is about to pause it. With
        // `notify_waiters` that resume reached nobody, and IDLE stayed down.
        let stop = StopSignal::default();
        let (resume, mut resumed) = tokio::sync::watch::channel(());

        // The attempt begins; the user finishes signing in; then the attempt fails and the
        // watcher pauses — in that order.
        resumed.mark_unchanged();
        resume.send_replace(());
        let woke = tokio::time::timeout(STILL_WAITING, paused(&mut resumed, &stop)).await;

        assert_eq!(woke.ok(), Some(true), "the resume must still count");
    }

    #[tokio::test]
    async fn a_resume_from_before_the_failing_attempt_does_not_wake_the_pause() {
        // The opposite mistake, and the reason this is not a `notify_one` permit. A resume sent
        // while the account was healthy — any `accounts:changed` sends one — must not make the
        // first refusal retry at once, spending a second request on a credential just refused.
        let stop = StopSignal::default();
        let (resume, mut resumed) = tokio::sync::watch::channel(());

        resume.send_replace(()); // an account was renamed, hours ago
        resumed.mark_unchanged(); // the attempt that is about to fail begins

        let woke = tokio::time::timeout(STILL_WAITING, paused(&mut resumed, &stop)).await;

        assert!(woke.is_err(), "an old resume must not end the pause");
    }

    #[tokio::test]
    async fn a_paused_watcher_resumes_when_asked_and_ends_when_stopped() {
        let stop = Arc::new(StopSignal::default());
        let (resume, mut resumed) = tokio::sync::watch::channel(());
        resumed.mark_unchanged();

        let waiting = tokio::spawn(async move { paused(&mut resumed, &stop).await });
        tokio::task::yield_now().await;
        resume.send_replace(());

        assert!(
            waiting.await.expect("join"),
            "a resume should wake it to try again"
        );

        // Stopped while paused: removing an account, or turning its sync off.
        let stop = StopSignal::default();
        let (_resume, mut resumed) = tokio::sync::watch::channel(());
        resumed.mark_unchanged();

        let waiting = paused(&mut resumed, &stop);
        tokio::pin!(waiting);
        // Polled once first, so the stop lands on a pause already waiting. A zero timeout polls
        // the future and then reports the deadline as passed.
        assert!(
            tokio::time::timeout(Duration::ZERO, waiting.as_mut())
                .await
                .is_err(),
            "nothing has asked it to stop yet"
        );
        stop.stop();

        assert!(!waiting.await, "a stop must end the pause");
    }

    #[tokio::test]
    async fn a_stop_given_while_nothing_was_waiting_for_it_still_counts() {
        // M9. The watcher spends seconds at a time not waiting on the stop — connecting,
        // selecting, inside the sync a notification started — and a stop given then was lost.
        let stop = StopSignal::default();
        stop.stop();

        assert!(
            tokio::time::timeout(STILL_WAITING, stop.stopped())
                .await
                .is_ok(),
            "a stop given before anything waited must still end the wait"
        );

        let (_resume, mut resumed) = tokio::sync::watch::channel(());
        resumed.mark_unchanged();
        let woke = tokio::time::timeout(STILL_WAITING, paused(&mut resumed, &stop)).await;
        assert_eq!(
            woke.ok(),
            Some(false),
            "nor may a pause begun afterwards wait"
        );
    }

    #[tokio::test]
    async fn a_paused_watcher_with_no_one_left_to_resume_it_ends() {
        // Once the registry entry and the safety net have both gone, nothing can ever send a
        // resume. Waiting on regardless would leave a task parked for the life of the process.
        let stop = StopSignal::default();
        let (resume, mut resumed) = tokio::sync::watch::channel(());
        resumed.mark_unchanged();
        drop(resume);

        let woke = tokio::time::timeout(STILL_WAITING, paused(&mut resumed, &stop)).await;

        assert_eq!(woke.ok(), Some(false));
    }

    /// A watcher whose resumes the test can see, registered by hand rather than started.
    fn registered(watchers: &Watchers, account_id: i64) -> tokio::sync::watch::Receiver<()> {
        let (resume, mut resumed) = tokio::sync::watch::channel(());
        resumed.mark_unchanged();

        watchers.running.lock().expect("registry").insert(
            account_id,
            Watcher {
                stop: Arc::new(StopSignal::default()),
                resume,
            },
        );

        resumed
    }

    #[test]
    fn resuming_one_account_leaves_the_others_alone() {
        let watchers = Watchers::new();
        let first = registered(&watchers, 1);
        let second = registered(&watchers, 2);

        watchers.resume(2);
        // An account with no watcher at all is not an error: it may have sync turned off.
        watchers.resume(99);

        assert!(!first.has_changed().expect("sender alive"));
        assert!(second.has_changed().expect("sender alive"));
    }

    struct Silent;

    impl Events for Silent {
        fn emit(&self, _event: &str, _payload: serde_json::Value) {}
    }

    #[tokio::test]
    async fn reconcile_resumes_a_watcher_it_already_holds() {
        // The bug, end to end at the registry. `account_reauth` announces `accounts:changed`,
        // the window calls `sync_watch`, and that lands here — where an account already in the
        // registry used to be skipped outright, so a watcher that had given up on an expired
        // sign-in was never replaced. Mail then stopped arriving by IDLE until a restart.
        use crate::accounts::provider::{AuthKind, Provider, Security, ServerSettings};
        use crate::accounts::store::{self, NewAccount};

        let dir = tempfile::tempdir().expect("temp dir");
        let db = Db::open(&dir.path().join("watchers.db")).expect("open store");

        let server = |host: &str, port: u16| ServerSettings {
            host: host.into(),
            port,
            security: Security::Tls,
        };
        let account = NewAccount {
            display_name: "Ada".into(),
            email: "ada@example.test".into(),
            provider: Provider::Google,
            imap: server("imap.example.test", 993),
            smtp: server("smtp.example.test", 465),
            auth_kind: AuthKind::OAuth2,
            color: None,
        };
        let account_id = db
            .write(move |tx| store::insert(tx, &account))
            .await
            .expect("insert");

        let watchers = Watchers::new();
        let resumed = registered(&watchers, account_id);

        let events: Arc<dyn Events> = Arc::new(Silent);
        watchers.reconcile(&events, &db, &SyncEngine::new()).await;

        assert!(
            resumed.has_changed().expect("sender alive"),
            "a watcher reconcile keeps must be told to try again"
        );
        assert_eq!(
            watchers.running.lock().expect("registry").len(),
            1,
            "and must not be joined by a second one for the same account"
        );
    }
}
