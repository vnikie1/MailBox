//! Auto-Delete as the app runs it: when to look, whether it is this computer's turn, and what the
//! page of Settings shows.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use chrono::Local;
use rusqlite::{Connection, Transaction};
use serde::Serialize;
use serde_json::{json, Value};
use tokio::sync::{Mutex, Notify};
use tokio::time::Instant;
use ts_rs::TS;

use crate::carry::here::Computer;
use crate::carry::ledger;
use crate::carry::service::Carrier;
use crate::clock;
use crate::db::{Db, DbError};
use crate::sync::engine::SyncEngine;
use crate::sync::events::Events;

use super::find::{self, Stays};
use super::pattern::{self, SenderReach};
use super::run::{self, Failed, Job, Outcome, Why};
use super::schedule::{self, MINUTE, TRIES};
use super::store::{self, Settings};
use super::turns::{Cleaned, Mark, Standing, Turn, FRESH, SETTLING, TRY_AGAIN};

/// Something on the page has changed: a run, or what the other computers have said.
pub const CHANGED_EVENT: &str = "autodelete:changed";

/// Not in the first moments, when the mail is being fetched.
const FIRST: Duration = Duration::from_secs(30);
/// How much of the log the page shows.
const SHOWN: i64 = 100;

/// One sender in the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct AutoDeleteSender {
    pub pattern: String,
    pub reach: SenderReach,
    pub ignores_kept: bool,
}

/// Another computer that clears the same mailbox.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct AutoDeleteHelper {
    pub name: String,
    /// It ran last, and goes on until it is not heard of.
    pub has_the_job: bool,
}

/// Everything the page shows about one account. Times are in milliseconds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct AutoDeleteStatus {
    #[ts(type = "number")]
    pub account_id: i64,
    pub enabled: bool,
    #[ts(type = "number | null")]
    pub hours: Option<i64>,
    #[ts(type = "Array<number>")]
    pub times: Vec<i64>,
    #[ts(type = "number | null")]
    pub every: Option<i64>,
    pub senders: Vec<AutoDeleteSender>,
    pub keep: Vec<String>,
    /// `None` when it is off or nothing says when.
    #[ts(type = "number | null")]
    pub next_run: Option<i64>,
    /// The last run without an error, on any computer.
    #[ts(type = "number | null")]
    pub last_run: Option<i64>,
    /// The other computer it was on. `None`: this one.
    pub last_run_by: Option<String>,
    /// Of a run here. The others only say when they ran.
    #[ts(type = "number")]
    pub last_moved: i64,
    /// The last try did not work, or not all of it.
    pub trouble: Option<String>,
    /// It is to be tried again, and `next_run` is when.
    pub is_retrying: bool,
    pub is_running: bool,
    pub helpers: Vec<AutoDeleteHelper>,
    /// Another computer may be doing it, and Sync does not say.
    pub waits_for_sync: bool,
}

/// What became of a message, for the list of what was moved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct AutoDeleteEntry {
    #[ts(type = "number")]
    pub id: i64,
    #[ts(type = "number")]
    pub moved_at: i64,
    pub from: String,
    pub subject: String,
    pub was_refused: bool,
}

/// A message from a listed sender: whether it would go now, and why not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct AutoDeletePreview {
    #[ts(type = "number")]
    pub id: i64,
    pub from: String,
    pub subject: String,
    /// In seconds, like every date of a message.
    #[ts(type = "number")]
    pub received_at: i64,
    pub stays: Option<Stays>,
}

/// A sender of a selected message, for the question the message menu asks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct AutoDeleteOffer {
    #[ts(type = "number")]
    pub account_id: i64,
    pub address: String,
    /// `None` where anybody can have an address.
    pub domain: Option<String>,
    pub is_listed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ask {
    /// Not again right after it has failed: without a network every minute would try for minutes.
    InTurn,
    Now,
}

/// What the settings file says about an account, for this computer.
#[derive(Debug, Clone, Default)]
struct Known {
    me: String,
    /// The ids of the other computers that clear it, and what they are called.
    others: Vec<String>,
    names: Vec<String>,
    /// Whether there is any other computer, clearing it or not.
    has_company: bool,
    /// Under which name the item is there.
    key: String,
    cleaned: Option<Cleaned>,
    /// When the settings were last exchanged.
    exchanged: Option<i64>,
}

impl Known {
    fn read(
        conn: &Connection,
        among: Option<&(Computer, Option<i64>)>,
        address: &str,
    ) -> Result<Self, DbError> {
        let mut known = Self {
            key: format!("cleaned/{address}"),
            ..Self::default()
        };

        for (name, value, _) in ledger::live_items(conn)? {
            // What was moved elsewhere is worth knowing also when Sync is off by now.
            if name.eq_ignore_ascii_case(&known.key) {
                known.cleaned = Cleaned::read(&value);
                known.key = name;
                continue;
            }

            let (Some((me, _)), Some(id)) = (among, name.strip_prefix("device/")) else {
                continue;
            };
            if id == me.id {
                continue;
            }
            known.has_company = true;
            let is_on = value
                .get("cleans")
                .and_then(Value::as_array)
                .is_some_and(|cleans| {
                    cleans
                        .iter()
                        .filter_map(Value::as_str)
                        .any(|cleaned| cleaned.eq_ignore_ascii_case(address))
                });
            if is_on {
                known.others.push(id.to_string());
                known.names.push(
                    value
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("Another computer")
                        .to_string(),
                );
            }
        }

        if let Some((me, exchanged)) = among {
            known.me.clone_from(&me.id);
            known.exchanged = *exchanged;
        }
        Ok(known)
    }

    fn standing<'a>(&'a self, settings: &Settings, now: i64) -> Standing<'a> {
        Standing {
            me: &self.me,
            others: &self.others,
            has_company: self.has_company,
            cleaned: self.cleaned.as_ref(),
            own_last: settings.last_run_at,
            switched_on: settings.switched_on_at.unwrap_or(0),
            now,
        }
    }

    fn name_of(&self, id: &str) -> Option<String> {
        self.others
            .iter()
            .position(|other| other == id)
            .and_then(|at| self.names.get(at).cloned())
    }
}

/// When the next run of an account is due: by its times, and with the wait after a failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Due {
    /// By its times.
    at: i64,
    /// When it is to be tried, which is later after a failure.
    not_before: i64,
}

fn due(settings: &Settings, standing: &Standing<'_>, now: &chrono::DateTime<Local>) -> Option<Due> {
    let since = [
        standing.last_run(),
        settings.changed_at,
        settings.switched_on_at,
    ]
    .into_iter()
    .flatten()
    .max()?;

    let schedule = &settings.times.schedule;
    let at = schedule.next(since, now)?;
    let Some(tried_at) = settings.tried_at.filter(|_| settings.failures > 0) else {
        return Some(Due { at, not_before: at });
    };

    match schedule::retry(tried_at, settings.failures) {
        Some(again) => Some(Due {
            at,
            not_before: at.max(again),
        }),
        // Often enough. Not before the next one after that.
        None => schedule
            .next(since.max(tried_at), now)
            .map(|at| Due { at, not_before: at }),
    }
}

/// Whether so much time went by between two looks that this computer has to be taken for one that was
/// just opened.
fn has_slept(before: i64, after: i64) -> bool {
    after - before >= SETTLING
}

fn millis() -> i64 {
    clock::millis()
}

/// Managed by Tauri, and shared with the timer.
pub struct AutoDelete {
    db: Db,
    events: Arc<dyn Events>,
    engine: SyncEngine,
    carrier: Arc<Carrier>,
    /// One run at a time.
    busy: Mutex<()>,
    running: parking_lot::Mutex<Option<i64>>,
    /// Accounts that wait because Sync does not work.
    waiting: parking_lot::Mutex<HashSet<i64>>,
    /// When an exchange was last tried and failed.
    unheard: parking_lot::Mutex<Option<i64>>,
    /// When it was last tried to find out about a run that was cut off, for each account.
    unsettled: parking_lot::Mutex<HashMap<i64, i64>>,
    /// When the app was opened, or the computer last woke up. `None` once that no longer matters.
    opened: parking_lot::Mutex<Option<Instant>>,
    wake: Notify,
}

impl AutoDelete {
    pub fn new(db: Db, events: Arc<dyn Events>, engine: SyncEngine, carrier: Arc<Carrier>) -> Self {
        Self {
            db,
            events,
            engine,
            carrier,
            busy: Mutex::new(()),
            running: parking_lot::Mutex::new(None),
            waiting: parking_lot::Mutex::new(HashSet::new()),
            unheard: parking_lot::Mutex::new(None),
            unsettled: parking_lot::Mutex::new(HashMap::new()),
            opened: parking_lot::Mutex::new(Some(Instant::now())),
            wake: Notify::new(),
        }
    }

    /// Runs for as long as the app does. Looks at every whole minute, and right after waking.
    pub async fn run(self: Arc<Self>) {
        tokio::time::sleep(clock::real(FIRST)).await;

        loop {
            if let Err(error) = self.round().await {
                tracing::warn!(%error, "auto-delete: could not look for what is due");
            }

            let rest = MINUTE - millis().rem_euclid(MINUTE);
            let rest = clock::real(Duration::from_millis(u64::try_from(rest).unwrap_or(0)));
            let before = millis();
            tokio::select! {
                () = tokio::time::sleep(rest) => {}
                () = self.wake.notified() => {}
            }
            // Meant to be a minute at most. Windows says when the computer has woken up, and may
            // say it after this; and nobody says it of an app that was only held up.
            if has_slept(before, millis()) {
                *self.opened.lock() = Some(Instant::now());
            }
        }
    }

    /// The computer has just woken up.
    pub fn woken(&self) {
        *self.opened.lock() = Some(Instant::now());
        self.look();
    }

    /// As if it had been open for long. For the tests, which have no three minutes.
    pub fn has_settled(&self) {
        *self.opened.lock() = None;
    }

    /// Look now: something was set.
    pub fn look(&self) {
        self.wake.notify_one();
    }

    /// Everything that is due by now, one account after the other. The timer calls it.
    pub async fn round(&self) -> Result<(), DbError> {
        let _busy = self.busy.lock().await;
        let accounts = self.db.read(store::all).await?;

        // Also where it is off: a run may have been asked for there.
        let mut unsent = false;
        for settings in &accounts {
            self.settle(settings.account_id).await?;
            unsent |= self.keep_up(settings.account_id).await?;
        }

        // Whoever is not alone in this asks the others first, once for all accounts.
        let mut heard = true;
        let mut wanted = Vec::new();
        for settings in accounts.into_iter().filter(|settings| settings.enabled) {
            if let Some(turn) = self.is_our_turn(&settings).await? {
                wanted.push((settings.account_id, turn));
            }
        }
        if self.has_to_ask(&wanted).await? {
            heard = self.exchange(Ask::InTurn).await;
            unsent = unsent && !heard;
        }

        let mut has_run = false;
        let mut waiting = HashSet::new();
        for (account_id, _) in wanted {
            // As it is now: an exchange may have changed the times, the list and whose turn it is.
            let settings = self
                .db
                .read(move |conn| store::settings(conn, account_id))
                .await?;
            let Some(settings) = settings.filter(|settings| settings.enabled) else {
                continue;
            };
            let Some(turn) = self.is_our_turn(&settings).await? else {
                continue;
            };
            if turn == Turn::TakeOver {
                if !heard {
                    waiting.insert(account_id);
                    continue;
                }
                tracing::info!(account_id, "auto-delete: taking over");
            }
            has_run |= self.run_one(&settings, Why::Due, turn).await?.1;
        }

        let was = std::mem::replace(&mut *self.waiting.lock(), waiting.clone());
        for account_id in was.symmetric_difference(&waiting) {
            self.changed(*account_id);
        }
        if has_run {
            self.exchange(Ask::Now).await;
        } else if unsent {
            self.exchange(Ask::InTurn).await;
        }
        Ok(())
    }

    /// Finds out what became of a run that was cut off: the app was killed, or the answer was lost.
    /// Not left to the next run, which may be another computer's: until then that one is not told
    /// what was moved here, and would clear what the user has taken back.
    async fn settle(&self, account_id: i64) -> Result<(), DbError> {
        let is_open = self
            .db
            .read(move |conn| store::has_unsettled(conn, account_id))
            .await?;
        let tried = self.unsettled.lock().get(&account_id).copied();
        if !is_open || tried.is_some_and(|tried| (millis() - tried).abs() < TRY_AGAIN) {
            return Ok(());
        }

        self.unsettled.lock().insert(account_id, millis());
        let read = self
            .engine
            .sync_account(self.events.as_ref(), &self.db, account_id)
            .await;
        if read.is_ok() {
            self.db
                .write(move |tx| store::settle(tx, account_id))
                .await?;
            self.unsettled.lock().remove(&account_id);
        }
        Ok(())
    }

    async fn known(&self, address: &str) -> Result<Known, DbError> {
        let among = self.carrier.among().await?;
        let address = address.to_string();
        self.db
            .read(move |conn| Known::read(conn, among.as_ref(), &address))
            .await
    }

    /// Tells the others what they cannot know: that it ran here while it was alone, and what it
    /// moved that the item does not say. Returns whether there is something to send.
    async fn keep_up(&self, account_id: i64) -> Result<bool, DbError> {
        self.tell(account_id, |settings, standing, own| {
            let next = due(settings, standing, &clock::local()).map(|due| due.at);
            standing.untold(settings.enabled, own, settings.times.hours, next)
        })
        .await
    }

    /// Writes down what `what` makes of what is known, for the others, and returns whether that was
    /// anything.
    ///
    /// All in one step. The settings are exchanged beside this, and what was worked out from what was
    /// known a moment ago would take the place of what another has said since.
    async fn tell(
        &self,
        account_id: i64,
        what: impl FnOnce(&Settings, &Standing<'_>, &[Mark]) -> Option<(Cleaned, Option<i64>)>
            + Send
            + 'static,
    ) -> Result<bool, DbError> {
        let Some(among) = self.carrier.among().await? else {
            return Ok(false);
        };
        self.db
            .write(move |tx| tell(tx, among, account_id, what))
            .await
    }

    /// Whether a run is due here and now, by what is known.
    async fn is_our_turn(&self, settings: &Settings) -> Result<Option<Turn>, DbError> {
        if settings.senders.is_empty() {
            return Ok(None);
        }
        let known = self.known(&settings.address).await?;
        let now = clock::local();
        let standing = known.standing(settings, now.timestamp_millis());

        let turn = due(settings, &standing, &now)
            .filter(|due| due.not_before <= now.timestamp_millis())
            .map(|due| standing.turn(due.at));
        if let Some(turn) = turn {
            tracing::debug!(account_id = settings.account_id, ?turn, "auto-delete: due");
        }
        let settling = Duration::from_millis(SETTLING.unsigned_abs());
        let is_settling = self
            .opened
            .lock()
            .is_some_and(|opened| opened.elapsed() < clock::real(settling));
        Ok(turn.filter(|turn| match turn {
            Turn::Mine => true,
            Turn::TakeOver => !is_settling,
            Turn::Theirs => false,
        }))
    }

    /// Whether any of these is shared with another computer, and has to be asked about first.
    async fn has_to_ask(&self, accounts: &[(i64, Turn)]) -> Result<bool, DbError> {
        for (account_id, turn) in accounts {
            let account_id = *account_id;
            let Some(settings) = self
                .db
                .read(move |conn| store::settings(conn, account_id))
                .await?
            else {
                continue;
            };
            let known = self.known(&settings.address).await?;
            let is_old = known
                .exchanged
                .is_none_or(|exchanged| (millis() - exchanged).abs() > FRESH);
            if !known.others.is_empty() && (is_old || *turn == Turn::TakeOver) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Exchanges the settings. Returns whether what is known is as the others have it.
    async fn exchange(&self, ask: Ask) -> bool {
        let tried = *self.unheard.lock();
        let is_too_soon = tried.is_some_and(|tried| (millis() - tried).abs() < TRY_AGAIN);
        if ask == Ask::InTurn && is_too_soon {
            return false;
        }

        let worked = self.carrier.sync_now().await.is_ok();
        *self.unheard.lock() = (!worked).then(millis);
        worked
    }

    /// Runs, and notes how it went. Returns whether there is something to tell the others.
    async fn run_one(
        &self,
        settings: &Settings,
        why: Why,
        turn: Turn,
    ) -> Result<(Result<Outcome, Failed>, bool), DbError> {
        let account_id = settings.account_id;
        let began = millis();

        *self.running.lock() = Some(account_id);
        self.changed(account_id);
        let result = self.read_and_clear(account_id, why, turn, began).await;
        *self.running.lock() = None;

        let noted = match &result {
            Ok(Some(outcome)) => self.note(account_id, began, *outcome).await,
            // Another has made this run, or it was switched off meanwhile. No failure.
            Ok(None) => {
                tracing::debug!(
                    account_id,
                    "auto-delete: due no more once the mail was read"
                );
                Ok(false)
            }
            Err(error) => {
                tracing::warn!(account_id, %error, "auto-delete: a run did not work");
                let sentence = error.sentence();
                self.db
                    .write(move |tx| store::failed(tx, account_id, millis(), &sentence))
                    .await
                    .map(|()| false)
            }
        };
        self.changed(account_id);
        Ok((result.map(Option::unwrap_or_default), noted?))
    }

    /// `None` where the run turned out not to be due here any more.
    async fn read_and_clear(
        &self,
        account_id: i64,
        why: Why,
        turn: Turn,
        began: i64,
    ) -> Result<Option<Outcome>, Failed> {
        run::read(&self.engine, self.events.as_ref(), &self.db, account_id).await?;

        // Whatever another has moved and the user has taken back has to be known before anything
        // goes, however short ago the last time was, and also where no other clears this account by
        // itself: it can be asked to. Not before the mail is read: that may take minutes, while the
        // network is away, or a night, if the computer sleeps in the middle of it. And the server can
        // be reached now.
        let is_synchronised = self.carrier.among().await?.is_some();
        let heard = !is_synchronised || self.exchange(Ask::Now).await;

        let settings = self
            .db
            .read(move |conn| store::settings(conn, account_id))
            .await?;
        let Some(settings) = settings else {
            return Ok(None);
        };
        if why == Why::Due {
            let now = if settings.enabled {
                self.is_our_turn(&settings).await?
            } else {
                None
            };
            let Some(now) = now else {
                return Ok(None);
            };
            // The one that has the job goes on: then only Sync does not work.
            if !heard && (turn == Turn::TakeOver || now == Turn::TakeOver) {
                return Ok(None);
            }
        }

        let known = self.known(&settings.address).await?;
        let job = Job {
            account_id,
            why,
            began,
            last_run: known.standing(&settings, began).last_run(),
            cleaned: known.cleaned.clone(),
        };
        let outcome = run::clear(&self.engine, self.events.as_ref(), &self.db, &job).await?;
        Ok(Some(outcome))
    }

    async fn note(&self, account_id: i64, began: i64, outcome: Outcome) -> Result<bool, DbError> {
        tracing::info!(
            account_id,
            moved = outcome.moved,
            refused = outcome.refused,
            "auto-delete: ran"
        );
        self.db
            .write(move |tx| store::ran(tx, account_id, began, outcome.moved, outcome.refused))
            .await?;

        self.tell(account_id, move |settings, standing, own| {
            let times = &settings.times;
            let next = times.schedule.next(began, &clock::local());
            standing.told_of_a_run(
                settings.enabled,
                began,
                outcome.moved,
                own,
                times.hours,
                next,
            )
        })
        .await
    }

    fn changed(&self, account_id: i64) {
        self.events.emit(CHANGED_EVENT, json!(account_id));
    }

    /* ------------------------------------------------------------------------- for the page */

    /// A run because the user has asked for one.
    pub async fn run_now(&self, account_id: i64) -> Result<Outcome, Failed> {
        let _busy = self.busy.lock().await;
        let Some(settings) = self
            .db
            .read(move |conn| store::settings(conn, account_id))
            .await?
        else {
            return Ok(Outcome::default());
        };

        // It asks the others before it moves anything, and then runs also if nothing could be heard.
        let (result, unsent) = self.run_one(&settings, Why::Asked, Turn::Mine).await?;
        if unsent {
            self.exchange(Ask::Now).await;
        }
        result
    }

    pub async fn status(&self, account_id: i64) -> Result<Option<AutoDeleteStatus>, DbError> {
        let Some(settings) = self
            .db
            .read(move |conn| store::settings(conn, account_id))
            .await?
        else {
            return Ok(None);
        };
        let known = self.known(&settings.address).await?;
        let running = *self.running.lock();
        let waits = self.waiting.lock().contains(&account_id);

        Ok(Some(status(
            settings,
            &known,
            &clock::local(),
            running == Some(account_id),
            waits,
        )))
    }

    /// What a run would do now, from what is in the store. Moves nothing.
    pub async fn preview(&self, account_id: i64) -> Result<Vec<AutoDeletePreview>, DbError> {
        let Some(settings) = self
            .db
            .read(move |conn| store::settings(conn, account_id))
            .await?
        else {
            return Ok(Vec::new());
        };
        let known = self.known(&settings.address).await?;

        self.db
            .read(move |conn| {
                let now = millis();
                let since = schedule::cut_off(
                    settings.times.hours,
                    settings.switched_on_at.filter(|_| settings.enabled),
                    known.standing(&settings, now).last_run(),
                    now,
                );
                let found = find::find(conn, &settings, known.cleaned.as_ref(), since)?;
                Ok(found
                    .into_iter()
                    .map(|found| AutoDeletePreview {
                        id: found.id,
                        from: found
                            .entry
                            .from_name
                            .filter(|name| !name.trim().is_empty())
                            .unwrap_or(found.entry.from),
                        subject: found.entry.subject,
                        received_at: found.entry.received_at,
                        stays: found.stays,
                    })
                    .collect())
            })
            .await
    }

    pub async fn activity(&self, account_id: i64) -> Result<Vec<AutoDeleteEntry>, DbError> {
        self.db
            .read(move |conn| store::activity(conn, account_id, SHOWN))
            .await
    }

    /// The senders of these messages, for the message menu.
    pub async fn offer(&self, message_ids: Vec<i64>) -> Result<Vec<AutoDeleteOffer>, DbError> {
        self.db.read(move |conn| offer(conn, &message_ids)).await
    }
}

/// See [`AutoDelete::tell`].
fn tell(
    tx: &Transaction<'_>,
    among: (Computer, Option<i64>),
    account_id: i64,
    what: impl FnOnce(&Settings, &Standing<'_>, &[Mark]) -> Option<(Cleaned, Option<i64>)>,
) -> Result<bool, DbError> {
    let Some(settings) = store::settings(tx, account_id)? else {
        return Ok(false);
    };
    let known = Known::read(tx, Some(&among), &settings.address)?;
    if !known.has_company {
        return Ok(false);
    }

    let now = millis();
    let standing = known.standing(&settings, now);
    // What no other computer is to clear, of what a run could still find: what was moved here, and
    // what the user wants to be reminded of here.
    let last = [
        standing.said_run().map(|cleaned| cleaned.at),
        settings.last_run_at,
    ];
    let last = last.into_iter().flatten().min().unwrap_or(0);
    let since = schedule::oldest_anywhere(settings.times.hours, last, now);
    let mut own = store::moved(tx, account_id, since)?;
    own.extend(find::reminders(tx, &settings, since)?);

    let Some((say, time)) = what(&settings, &standing, &own) else {
        return Ok(false);
    };
    let time = time.unwrap_or(ledger::ONLY_MORE);
    ledger::say(tx, &among.0, time, &known.key, say.write())?;
    Ok(true)
}

fn status(
    settings: Settings,
    known: &Known,
    now: &chrono::DateTime<Local>,
    is_running: bool,
    waits_for_sync: bool,
) -> AutoDeleteStatus {
    let standing = known.standing(&settings, now.timestamp_millis());
    let holder = standing.holder().map(str::to_string);
    let last_run = standing.last_run();
    let last_run_by = standing
        .said_run()
        .filter(|cleaned| cleaned.device != known.me)
        .filter(|cleaned| settings.last_run_at.is_none_or(|own| cleaned.at > own))
        .map(|cleaned| {
            known
                .name_of(&cleaned.device)
                .unwrap_or_else(|| "another computer".into())
        });
    let next = settings
        .enabled
        .then(|| due(&settings, &standing, now))
        .flatten();

    AutoDeleteStatus {
        account_id: settings.account_id,
        enabled: settings.enabled,
        next_run: next.map(|due| due.not_before),
        is_retrying: settings.failures > 0
            && settings.failures < TRIES
            && next.is_some_and(|due| due.not_before > due.at),
        last_run,
        last_run_by,
        last_moved: settings.last_moved,
        trouble: settings.trouble,
        is_running,
        helpers: known
            .others
            .iter()
            .zip(&known.names)
            .map(|(id, name)| AutoDeleteHelper {
                name: name.clone(),
                has_the_job: holder.as_ref() == Some(id),
            })
            .collect(),
        waits_for_sync,
        hours: settings.times.hours,
        times: settings.times.schedule.times,
        every: settings.times.schedule.every,
        senders: settings
            .senders
            .into_iter()
            .map(|sender| AutoDeleteSender {
                reach: pattern::reach(&sender.pattern),
                pattern: sender.pattern,
                ignores_kept: sender.ignores_kept,
            })
            .collect(),
        keep: settings.keep,
    }
}

fn offer(conn: &Connection, message_ids: &[i64]) -> Result<Vec<AutoDeleteOffer>, DbError> {
    let mut statement = conn.prepare(
        "SELECT message.account_id, message.from_addr FROM message
           JOIN account ON account.id = message.account_id
          WHERE message.id = ?1 AND message.from_addr IS NOT NULL
            AND account.imap_host IS NOT NULL",
    )?;

    let mut offers: Vec<AutoDeleteOffer> = Vec::new();
    for id in message_ids {
        let mut rows = statement.query([id])?;
        let Some(row) = rows.next()? else {
            continue;
        };
        let (account_id, from): (i64, String) = (row.get(0)?, row.get(1)?);
        let address = pattern::normalise(&from);
        // Not one the list would take.
        if !pattern::is_usable(&address) || !address.contains('@') {
            continue;
        }
        if offers
            .iter()
            .any(|offer| offer.account_id == account_id && offer.address == address)
        {
            continue;
        }

        let Some(settings) = store::settings(conn, account_id)? else {
            continue;
        };
        offers.push(AutoDeleteOffer {
            account_id,
            is_listed: find::Senders::new(&settings).meant(&address).is_some(),
            domain: find::domain(&address)
                .filter(|domain| pattern::is_usable(domain) && !pattern::is_shared(domain)),
            address,
        });
    }
    Ok(offers)
}

#[cfg(test)]
#[path = "service_tests.rs"]
mod tests;
