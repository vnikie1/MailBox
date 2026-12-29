//! Auto-Delete as the app runs it: when to look, whether it is this computer's turn, and what the
//! page of Settings shows.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use chrono::Local;
use rusqlite::Connection;
use serde::Serialize;
use serde_json::{json, Value};
use tokio::sync::{Mutex, Notify};
use ts_rs::TS;

use crate::carry::here::Computer;
use crate::carry::ledger;
use crate::carry::service::Carrier;
use crate::db::{Db, DbError};
use crate::sync::engine::SyncEngine;
use crate::sync::events::Events;

use super::find::{self, Stays};
use super::pattern::{self, SenderReach};
use super::run::{self, Failed, Job, Outcome, Why};
use super::schedule::{self, MINUTE, TRIES};
use super::store::{self, Settings};
use super::turns::{Cleaned, Mark, Standing, Turn, FRESH, TRY_AGAIN};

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

/// What the settings file says about an account, for this computer.
#[derive(Debug, Clone, Default)]
struct Known {
    me: String,
    /// The ids of the other computers that clear it, and what they are called.
    others: Vec<String>,
    names: Vec<String>,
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
            let is_on = value
                .get("cleans")
                .and_then(Value::as_array)
                .is_some_and(|cleans| {
                    cleans
                        .iter()
                        .filter_map(Value::as_str)
                        .any(|cleaned| cleaned.eq_ignore_ascii_case(address))
                });
            if is_on && id != me.id {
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

fn millis() -> i64 {
    chrono::Utc::now().timestamp_millis()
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
            wake: Notify::new(),
        }
    }

    /// Runs for as long as the app does. Looks at every whole minute, and right after waking.
    pub async fn run(self: Arc<Self>) {
        tokio::time::sleep(FIRST).await;

        loop {
            if let Err(error) = self.round().await {
                tracing::warn!(%error, "auto-delete: could not look for what is due");
            }

            let rest = MINUTE - millis().rem_euclid(MINUTE);
            let rest = Duration::from_millis(u64::try_from(rest).unwrap_or(0));
            tokio::select! {
                () = tokio::time::sleep(rest) => {}
                () = self.wake.notified() => {}
            }
        }
    }

    /// Look now: the computer has woken up, or something was set.
    pub fn look(&self) {
        self.wake.notify_one();
    }

    /// Everything that is due by now, one account after the other. The timer calls it.
    pub async fn round(&self) -> Result<(), DbError> {
        let _busy = self.busy.lock().await;
        let accounts = self.db.read(store::switched_on).await?;
        if accounts.is_empty() {
            self.waiting.lock().clear();
            return Ok(());
        }

        let mut unsent = false;
        for settings in &accounts {
            unsent |= self.keep_up(settings).await?;
        }

        // Whoever is not alone in this asks the others first, once for all accounts.
        let mut heard = true;
        let mut wanted = Vec::new();
        for settings in accounts {
            if self.is_our_turn(&settings).await?.is_some() {
                wanted.push(settings.account_id);
            }
        }
        if self.has_to_ask(&wanted).await? {
            heard = self.exchange().await;
            unsent = unsent && !heard;
        }

        let mut waiting = HashSet::new();
        for account_id in wanted {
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
            if !heard && turn == Turn::TakeOver {
                waiting.insert(account_id);
                continue;
            }
            unsent |= self.run_one(&settings, Why::Due).await?.1;
        }

        let was = std::mem::replace(&mut *self.waiting.lock(), waiting.clone());
        for account_id in was.symmetric_difference(&waiting) {
            self.changed(*account_id);
        }
        if unsent {
            self.exchange().await;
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

    /// What no other computer is to clear, of what a run could still find: what was moved here, and
    /// what the user wants to be reminded of here.
    async fn own_marks(&self, settings: &Settings, at: i64) -> Result<Vec<Mark>, DbError> {
        let settings = settings.clone();
        let since = schedule::oldest_anywhere(settings.times.hours, at, millis());
        self.db
            .read(move |conn| {
                let mut marks = store::moved(conn, settings.account_id, since)?;
                marks.extend(find::reminders(conn, &settings, since)?);
                Ok(marks)
            })
            .await
    }

    /// Tells the others what they cannot know: that it ran here while it was alone, and what it
    /// moved that the item does not say. Returns whether there is something to send.
    async fn keep_up(&self, settings: &Settings) -> Result<bool, DbError> {
        let known = self.known(&settings.address).await?;
        let standing = known.standing(settings, millis());
        if standing.is_alone() {
            return Ok(false);
        }

        let hours = settings.times.hours;
        let at = standing.said_run().map_or(i64::MAX, |cleaned| cleaned.at);
        let own = self
            .own_marks(settings, at.min(settings.last_run_at.unwrap_or(i64::MAX)))
            .await?;
        let say = match settings.last_run_at {
            Some(last) if standing.has_to_speak_up() => {
                Some(standing.after_a_run(last, &own, hours))
            }
            _ => standing.completed(&own, hours),
        };

        match say {
            Some(say) => self.say(&known.key, &say).await.map(|()| true),
            None => Ok(false),
        }
    }

    async fn say(&self, key: &str, cleaned: &Cleaned) -> Result<(), DbError> {
        let Some((me, _)) = self.carrier.among().await? else {
            return Ok(());
        };
        let (key, value) = (key.to_string(), cleaned.write());
        self.db
            .write(move |tx| ledger::say(tx, &me, millis(), &key, value))
            .await
    }

    /// Whether a run is due here and now, by what is known.
    async fn is_our_turn(&self, settings: &Settings) -> Result<Option<Turn>, DbError> {
        if settings.senders.is_empty() {
            return Ok(None);
        }
        let known = self.known(&settings.address).await?;
        let now = Local::now();
        let standing = known.standing(settings, now.timestamp_millis());

        Ok(due(settings, &standing, &now)
            .filter(|due| due.not_before <= now.timestamp_millis())
            .map(|due| standing.turn(due.at))
            .filter(|turn| *turn != Turn::Theirs))
    }

    /// Whether any of these is shared with another computer, and the last exchange too long ago.
    async fn has_to_ask(&self, accounts: &[i64]) -> Result<bool, DbError> {
        for account_id in accounts {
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
            if !known.others.is_empty() && is_old {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Exchanges the settings, but not again right after that has failed. Returns whether what is
    /// known is as the others have it.
    async fn exchange(&self) -> bool {
        let tried = *self.unheard.lock();
        if tried.is_some_and(|tried| (millis() - tried).abs() < TRY_AGAIN) {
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
    ) -> Result<(Result<Outcome, Failed>, bool), DbError> {
        let account_id = settings.account_id;
        let known = self.known(&settings.address).await?;
        let began = millis();
        let standing = known.standing(settings, began);

        *self.running.lock() = Some(account_id);
        self.changed(account_id);
        let job = Job {
            account_id,
            why,
            began,
            last_run: standing.last_run(),
            cleaned: known.cleaned.clone(),
        };
        let result = run::run(&self.engine, self.events.as_ref(), &self.db, &job).await;
        *self.running.lock() = None;

        let noted = match &result {
            Ok(outcome) => self.note(settings, &known, began, *outcome).await,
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
        Ok((result, noted?))
    }

    async fn note(
        &self,
        settings: &Settings,
        known: &Known,
        began: i64,
        outcome: Outcome,
    ) -> Result<bool, DbError> {
        let account_id = settings.account_id;
        tracing::info!(
            account_id,
            moved = outcome.moved,
            refused = outcome.refused,
            "auto-delete: ran"
        );
        self.db
            .write(move |tx| store::ran(tx, account_id, began, outcome.moved, outcome.refused))
            .await?;

        let standing = known.standing(settings, millis());
        if !settings.enabled {
            let own = self.own_marks(settings, 0).await?;
            let Some(say) = standing.after_a_run_aside(&own, settings.times.hours) else {
                return Ok(false);
            };
            self.say(&known.key, &say).await?;
            return Ok(true);
        }

        let next = settings.times.schedule.next(began, &Local::now());
        if !standing.is_worth_saying(outcome.moved, next) {
            return Ok(false);
        }

        let own = self.own_marks(settings, began).await?;
        self.say(
            &known.key,
            &standing.after_a_run(began, &own, settings.times.hours),
        )
        .await?;
        Ok(true)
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

        // What the user has taken back on another computer stays also now, if that can be heard.
        if self.has_to_ask(&[account_id]).await? {
            self.exchange().await;
        }
        let (result, unsent) = self.run_one(&settings, Why::Asked).await?;
        if unsent {
            self.exchange().await;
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
            &Local::now(),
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
