//! Sync as the app runs it: when to look, which mailbox to look in, and what to tell the windows.
//!
//! One thing at a time. Every operation holds `keys` for as long as it takes, so a round of the
//! schedule and a button in Settings cannot both be adding copies.

use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;
use serde_json::{json, Value};
use tokio::sync::{Mutex, Notify};
use tokio::time::Instant;
use ts_rs::TS;

use rusqlite::{params, Connection, OptionalExtension};

use crate::clock;
use crate::db::{Db, DbError};
use crate::sync::events::Events;

use super::exchange::{self, Codes, Home, Keys, Leaving, Trouble};
use super::here::{set_setting, setting, Computer, Touched, DISPLAY};
use super::items::Key;
use super::join::{Difference, Side};
use super::ledger;
use super::local::{stop_looking, Local};
use super::locked::{Password, RecoveryCode};
use super::mailbox::SettingsMailbox;
use super::{backup, mailboxes_seen, note_mailbox};

/// The account whose mailbox the settings are kept in. No row means that Sync is off.
const KEPT_IN: &str = "carry.account";
/// When it last worked, in milliseconds.
const LAST: &str = "carry.last";
/// Accounts of other computers that are not wanted here.
const NOT_HERE: &str = "carry.notHere";

/// How often this computer compares its settings with what they were.
const TICK: Duration = Duration::from_millis(ledger::TICK as u64);
/// How often it looks for what the others have changed.
const EVERY: Duration = Duration::from_secs(15 * 60);
/// Not in the first moments, when the mail is being fetched.
const FIRST: Duration = Duration::from_secs(30);

/// Something changed on the Sync page.
pub const STATUS_EVENT: &str = "settings:sync";
/// Settings from another computer were put in place.
const CARRIED_EVENT: &str = "settings:carried";
/// The theme and the rest of it: the event the windows tell each other with.
const DISPLAY_EVENT: &str = "settings:display";

/// A computer that shares these settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct SyncComputer {
    pub id: String,
    pub name: String,
    /// `mac` or `windows`, or whatever a newer version says.
    pub platform: String,
    pub is_this_one: bool,
}

/// An account another computer has and this one has not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct SyncAccount {
    pub address: String,
    pub name: String,
    pub provider: String,
}

/// Everything the Sync page shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct SyncStatus {
    /// The account the settings are kept in. `None` when Sync is off.
    #[ts(type = "number | null")]
    pub account_id: Option<i64>,
    /// Milliseconds since 1970.
    #[ts(type = "number | null")]
    pub last_synced: Option<i64>,
    /// Why the last look did not work: a code to branch on, and a sentence.
    pub trouble: Option<SyncTrouble>,
    pub computers: Vec<SyncComputer>,
    pub accounts_elsewhere: Vec<SyncAccount>,
    /// Accounts with settings in them that this computer does not use.
    #[ts(type = "Array<number>")]
    pub found_in: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct SyncTrouble {
    pub code: String,
    pub message: String,
}

impl From<&Trouble> for SyncTrouble {
    fn from(trouble: &Trouble) -> Self {
        let (code, message) = match trouble {
            Trouble::Newer => (
                "newer",
                "Another computer has a newer version of Halcyon. Update Halcyon here to go on syncing.".into(),
            ),
            Trouble::OtherCode => (
                "otherCode",
                "Another computer has made a new recovery code. Type it in here to go on syncing.".into(),
            ),
            Trouble::WrongCode => (
                "wrongCode",
                "That code does not open the settings in this account.".into(),
            ),
            Trouble::AlreadyThere => (
                "alreadyThere",
                "Another computer keeps its settings in this account already.".into(),
            ),
            Trouble::NotSeenYet => (
                "notSeenYet",
                "The mail server has not shown the new copy yet. Halcyon will look again.".into(),
            ),
            Trouble::Garbled => (
                "garbled",
                "The mail server changed the settings on the way. The copy from before is still there.".into(),
            ),
            Trouble::Place(error) => ("place", error.0.clone()),
            Trouble::NotSaved => (
                "notSaved",
                "Windows would not save the recovery code.".into(),
            ),
            Trouble::Ledger(_) | Trouble::Lock(_) => (
                "failed",
                "The settings could not be synchronised.".into(),
            ),
        };

        Self {
            code: code.into(),
            message,
        }
    }
}

/// Managed by Tauri, and shared with the schedule.
pub struct Carrier {
    db: Db,
    events: Arc<dyn Events>,
    keys: Mutex<Keys>,
    trouble: parking_lot::Mutex<Option<SyncTrouble>>,
    /// Look now, whatever has failed before.
    wake: Notify,
    /// Something was changed here.
    changed: Notify,
    /// The computer slept, and does not any more.
    woken: Notify,
}

impl Carrier {
    pub fn new(db: Db, events: Arc<dyn Events>) -> Self {
        Self {
            db,
            events,
            keys: Mutex::new(Keys::default()),
            trouble: parking_lot::Mutex::new(None),
            wake: Notify::new(),
            changed: Notify::new(),
            woken: Notify::new(),
        }
    }

    /// Runs for as long as the app does.
    ///
    /// Two things that must not wait for each other. A look in the mailbox can take minutes to
    /// fail, and does so for hours while there is no connection; what is changed meanwhile has to
    /// be noted with the time it was changed.
    pub async fn run(self: Arc<Self>) {
        tokio::join!(self.notice(), self.exchange());
    }

    /// Compares the settings here with what they were, every [`TICK`], with or without a
    /// connection. It costs a few reads.
    ///
    /// The first time is at once, and so is the first after the computer slept, before anybody can
    /// change anything: what is found then is from before the gap, and is dated so.
    async fn notice(&self) {
        let mut after_a_gap = true;

        loop {
            if self.is_on().await && self.has_changed(after_a_gap).await {
                self.changed.notify_one();
            }

            after_a_gap = tokio::select! {
                biased;
                () = self.woken.notified() => true,
                () = tokio::time::sleep(clock::real(TICK)) => false,
            };
        }
    }

    /// The computer has just woken up.
    pub fn woken(&self) {
        self.woken.notify_one();
    }

    /// Looks in the mailbox every 15 minutes, and when something was changed here.
    async fn exchange(&self) {
        let mut next = Instant::now() + clock::real(FIRST);
        let mut failures = 0u32;

        loop {
            let due = tokio::select! {
                () = tokio::time::sleep_until(next) => true,
                () = self.wake.notified() => true,
                // After a failure it waits its turn: the change is in the ledger, and goes along
                // with the next look.
                () = self.changed.notified() => failures == 0,
            };
            if !due {
                continue;
            }
            if !self.is_on().await {
                next = Instant::now() + clock::real(TICK);
                continue;
            }

            match self.sync_now().await {
                Ok(()) => {
                    failures = 0;
                    next = Instant::now() + clock::real(EVERY);
                }
                Err(_) => {
                    failures = failures.saturating_add(1);
                    next = Instant::now() + clock::real(wait_after(failures));
                }
            }
        }
    }

    /// This computer among the others, and when it last exchanged settings with them. `None` while
    /// Sync is off, when it knows nothing of what they do.
    pub async fn among(&self) -> Result<Option<(Computer, Option<i64>)>, DbError> {
        if self.db.read(kept_in).await?.is_none() {
            return Ok(None);
        }
        let home = Local::open(&self.db).await?;
        let last = self.db.read(|conn| setting(conn, LAST)).await?;
        Ok(Some((
            home.me().clone(),
            last.and_then(|text| text.parse().ok()),
        )))
    }

    async fn is_on(&self) -> bool {
        matches!(self.db.read(kept_in).await, Ok(Some(_)))
    }

    /// Whether anything was changed here since the last look. Notes it in the ledger.
    async fn has_changed(&self, after_a_gap: bool) -> bool {
        let Ok(home) = Local::open(&self.db).await else {
            return false;
        };

        match home.notice(after_a_gap).await {
            Ok(looked) => {
                // Something that waited for its account or mailbox may have found it.
                self.tell(looked.touched).await;
                looked.changed_here
            }
            Err(error) => {
                tracing::warn!(%error, "the settings could not be compared");
                false
            }
        }
    }

    /// Nothing has looked while Sync was off, so what was changed then is not from the last look.
    async fn begin_looking(&self) -> Result<(), DbError> {
        self.db
            .write(|tx| {
                if kept_in(tx)?.is_none() {
                    stop_looking(tx)?;
                }
                Ok(())
            })
            .await
    }

    /// Looks now. Does nothing when Sync is off.
    pub async fn sync_now(&self) -> Result<(), Trouble> {
        let mut keys = self.keys.lock().await;
        let Some(account) = self.db.read(kept_in).await? else {
            return Ok(());
        };

        let outcome = self.round(account, &mut keys).await;
        self.note(account, outcome).await
    }

    async fn round(&self, account: i64, keys: &mut Keys) -> Result<(), Trouble> {
        let mut home = Local::open(&self.db).await?;
        // Windows has lost it, or somebody has removed it from the Credential Manager.
        let mut codes = home.codes().ok_or(Trouble::OtherCode)?;

        let mut place = SettingsMailbox::open(&self.db, account).await?;
        let done = exchange::round(&mut home, &mut place, &mut codes, keys).await;
        place.close().await;

        let done = done?;
        tracing::debug!(wrote = done.wrote, "settings synchronised");
        self.tell(done.looked.touched).await;
        Ok(())
    }

    /// Records how a look went, for the Sync page.
    async fn note(&self, account: i64, outcome: Result<(), Trouble>) -> Result<(), Trouble> {
        match &outcome {
            Ok(()) => {
                *self.trouble.lock() = None;
                self.db
                    .write(move |tx| {
                        set_setting(tx, KEPT_IN, &account.to_string())?;
                        set_setting(tx, LAST, &clock::millis().to_string())
                    })
                    .await?;
            }
            Err(trouble) => {
                tracing::warn!(error = %trouble, "the settings were not synchronised");
                *self.trouble.lock() = Some(trouble.into());
            }
        }

        self.events.emit(STATUS_EVENT, Value::Null);
        outcome
    }

    /// Turns Sync on in an account that has no settings in it, and returns the new code.
    ///
    /// `replace` is for somebody who no longer has the code of what is there.
    pub async fn turn_on(&self, account: i64, replace: bool) -> Result<String, Trouble> {
        let mut keys = self.keys.lock().await;
        self.begin_looking().await?;
        let mut home = Local::open(&self.db).await?;

        let mut place = SettingsMailbox::open(&self.db, account).await?;
        let codes = exchange::start(&mut home, &mut place, &mut keys, replace).await;
        place.close().await;

        let codes = codes?;
        self.note(account, Ok(())).await?;
        Ok(codes.current.shown())
    }

    /// What has to be asked before [`Carrier::enter`]. Changes nothing.
    pub async fn peek(&self, account: i64, code: &str) -> Result<Vec<Difference>, Trouble> {
        let typed = RecoveryCode::typed(code).ok_or(Trouble::WrongCode)?;
        let mut keys = self.keys.lock().await;
        let mut home = Local::open(&self.db).await?;

        let mut place = SettingsMailbox::open(&self.db, account).await?;
        let differences = exchange::peek(&mut home, &mut place, &typed, &mut keys).await;
        place.close().await;
        differences
    }

    /// Uses the settings another computer keeps in an account. Where Sync was on somewhere else,
    /// that place is left afterwards.
    pub async fn enter(&self, account: i64, code: &str, side: Side) -> Result<(), Trouble> {
        let typed = RecoveryCode::typed(code).ok_or(Trouble::WrongCode)?;
        let mut keys = self.keys.lock().await;
        self.begin_looking().await?;
        let mut home = Local::open(&self.db).await?;

        let was = self.db.read(kept_in).await?;
        let own = was.and_then(|_| home.codes());
        let own_here = own.as_ref().filter(|_| was == Some(account));

        let mut place = SettingsMailbox::open(&self.db, account).await?;
        let entered =
            exchange::enter(&mut home, &mut place, &typed, own_here, side, &mut keys).await;
        place.close().await;
        let (_, looked) = entered?;

        self.note(account, Ok(())).await?;
        self.tell(looked.touched).await;

        if let Some((old, codes)) = was.zip(own).filter(|(old, _)| *old != account) {
            self.leave_behind(old, &codes, &mut home, &mut keys).await;
        }
        // What the old place still had to say goes to the new one.
        self.wake.notify_one();
        Ok(())
    }

    /// Leaves the place Sync was in before. This computer is in the other one by now, so whatever
    /// goes wrong here only leaves a copy behind that nobody minds.
    async fn leave_behind(&self, account: i64, codes: &Codes, home: &mut Local, keys: &mut Keys) {
        let left = async {
            let mut place = SettingsMailbox::open(&self.db, account).await?;
            let left = exchange::leave(home, &mut place, codes, keys, Leaving::CopyForOthers).await;
            place.close().await;
            left
        };
        if let Err(error) = left.await {
            tracing::warn!(%error, "the settings mailbox of before could not be left tidily");
        }
    }

    /// Turns Sync off, and with `remove` takes the copy away too.
    ///
    /// With `remove` it stays on when that fails, so that it can be tried again. Without it, it is
    /// off whether or not the others could be told.
    pub async fn turn_off(&self, remove: bool) -> Result<(), Trouble> {
        let mut keys = self.keys.lock().await;
        let mut home = Local::open(&self.db).await?;

        let kept = self.db.read(kept_in).await?;
        if let Some((account, codes)) = kept.zip(home.codes()) {
            let leaving = if remove {
                Leaving::Nothing
            } else {
                Leaving::Copy
            };
            let left = async {
                let mut place = SettingsMailbox::open(&self.db, account).await?;
                let left = exchange::leave(&mut home, &mut place, &codes, &mut keys, leaving).await;
                place.close().await;
                left
            }
            .await;

            match left {
                Err(error) if remove => return Err(error),
                Err(error) => tracing::warn!(%error, "the other computers could not be told"),
                Ok(()) => {}
            }
        }

        home.save(None);
        *keys = Keys::default();
        *self.trouble.lock() = None;
        self.db
            .write(move |tx| {
                tx.execute(
                    "DELETE FROM setting WHERE key IN (?1, ?2)",
                    params![KEPT_IN, LAST],
                )?;
                stop_looking(tx)?;
                // What was just removed is not to be offered until the next sync of the mail has
                // seen that it is gone.
                if let Some(account) = kept.filter(|_| remove) {
                    note_mailbox(tx, account, false)?;
                }
                Ok(())
            })
            .await?;
        self.events.emit(STATUS_EVENT, Value::Null);
        Ok(())
    }

    /// The code, for the user to read. `None` when Sync is off or Windows has lost it.
    pub async fn code(&self) -> Result<Option<String>, Trouble> {
        let home = Local::open(&self.db).await?;
        Ok(home.codes().map(|codes| codes.current.shown()))
    }

    /// Makes a new code, and returns it once the settings are under it.
    pub async fn new_code(&self) -> Result<String, Trouble> {
        let mut keys = self.keys.lock().await;
        let mut home = Local::open(&self.db).await?;
        let (Some(account), Some(mut codes)) = (self.db.read(kept_in).await?, home.codes()) else {
            return Err(Trouble::OtherCode);
        };

        let mut place = SettingsMailbox::open(&self.db, account).await?;
        let changed = exchange::new_code(&mut home, &mut place, &mut codes, &mut keys).await;
        place.close().await;

        let outcome = match changed {
            Ok(round) => {
                self.tell(round.looked.touched).await;
                Ok(())
            }
            Err(trouble) => Err(trouble),
        };
        self.note(account, outcome).await?;
        Ok(codes.current.shown())
    }

    /// Takes a computer that is no longer used off the list.
    pub async fn forget_computer(&self, id: String) -> Result<(), Trouble> {
        let home = Local::open(&self.db).await?;
        if home.me().id != id {
            let (me, now) = (home.me().clone(), home.now());
            self.db
                .write(move |tx| ledger::delete(tx, &me, now, &Key::Device(id)))
                .await?;
            self.events.emit(STATUS_EVENT, Value::Null);
            self.wake.notify_one();
        }
        Ok(())
    }

    /// Stops offering an account of another computer. Said to nobody: it is about this one.
    pub async fn not_here(&self, address: String) -> Result<(), Trouble> {
        self.db
            .write(move |tx| {
                let mut addresses = not_here(tx)?;
                if !addresses.contains(&address) {
                    addresses.push(address);
                }
                set_setting(tx, NOT_HERE, &json!(addresses).to_string())
            })
            .await?;
        self.events.emit(STATUS_EVENT, Value::Null);
        Ok(())
    }

    /// The settings of this computer as a backup file.
    pub async fn backup(&self, password: Password) -> Result<Vec<u8>, Trouble> {
        let _busy = self.keys.lock().await;
        let mut home = Local::open(&self.db).await?;
        let items = home.look(Vec::new()).await?.items;

        // Off the runtime, because making a key takes a good part of a second.
        let bytes = tokio::task::spawn_blocking(move || backup::write(&items, &password))
            .await
            .map_err(|_| DbError::WriterGone)??;
        Ok(bytes)
    }

    /// Puts a backup in place.
    pub async fn restore(&self, bytes: Vec<u8>, password: Password) -> Result<(), Trouble> {
        let _busy = self.keys.lock().await;
        let items = tokio::task::spawn_blocking(move || backup::read(&bytes, &password))
            .await
            .map_err(|_| DbError::WriterGone)??;

        let home = Local::open(&self.db).await?;
        let (me, now) = (home.me().clone(), home.now());
        let restored = self
            .db
            .write(move |tx| backup::restore(tx, &me, now, &items))
            .await?;

        self.tell(restored.touched).await;
        self.wake.notify_one();
        Ok(())
    }

    pub async fn status(&self) -> Result<SyncStatus, Trouble> {
        let home = Local::open(&self.db).await?;
        let me = home.me().id.clone();
        let trouble = self.trouble.lock().clone();
        Ok(self.db.read(move |conn| status(conn, &me, trouble)).await?)
    }

    /// Tells the windows what has changed under them.
    async fn tell(&self, touched: Touched) {
        if !touched.anything() {
            return;
        }

        if touched.display {
            let stored = self.db.read(|conn| setting(conn, DISPLAY)).await;
            if let Some(display) = stored
                .ok()
                .flatten()
                .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            {
                self.events.emit(DISPLAY_EVENT, display);
            }
        }

        self.events.emit(
            CARRIED_EVENT,
            json!({
                "layout": touched.layout,
                "accounts": touched.accounts,
                "mailboxes": touched.mailboxes,
                "organise": touched.organise,
                "autoDelete": touched.auto_delete,
            }),
        );
        self.events.emit(STATUS_EVENT, Value::Null);
    }
}

/// 2, 4, 8 and then 15 minutes.
fn wait_after(failures: u32) -> Duration {
    let minutes = 2u64.saturating_pow(failures.clamp(1, 4)).min(15);
    Duration::from_secs(minutes * 60)
}

/// The account the settings are kept in, while there is such an account.
fn kept_in(conn: &Connection) -> Result<Option<i64>, DbError> {
    Ok(conn
        .query_row(
            "SELECT account.id FROM account
               JOIN setting ON setting.key = ?1 AND setting.value = CAST(account.id AS TEXT)",
            params![KEPT_IN],
            |row| row.get(0),
        )
        .optional()?)
}

fn not_here(conn: &Connection) -> Result<Vec<String>, DbError> {
    Ok(setting(conn, NOT_HERE)?
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default())
}

fn status(
    conn: &Connection,
    me: &str,
    trouble: Option<SyncTrouble>,
) -> Result<SyncStatus, DbError> {
    let account_id = kept_in(conn)?;
    let unwanted = not_here(conn)?;
    let mut computers = Vec::new();
    let mut accounts_elsewhere = Vec::new();

    if account_id.is_some() {
        for (name, item, waiting) in ledger::live_items(conn)? {
            let said = |field: &str| {
                item.get(field)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string()
            };

            match Key::read(&name) {
                Some(Key::Device(id)) => computers.push(SyncComputer {
                    is_this_one: id == me,
                    id,
                    name: said("name"),
                    platform: said("platform"),
                }),
                Some(Key::Account(address)) if waiting && !unwanted.contains(&address) => {
                    accounts_elsewhere.push(SyncAccount {
                        address,
                        name: said("name"),
                        provider: said("provider"),
                    });
                }
                _ => {}
            }
        }
        // This one first, and then by name.
        computers.sort_by(|a, b| {
            (!a.is_this_one, &a.name, &a.id).cmp(&(!b.is_this_one, &b.name, &b.id))
        });
    }

    Ok(SyncStatus {
        account_id,
        last_synced: setting(conn, LAST)?.and_then(|text| text.parse().ok()),
        trouble,
        computers,
        accounts_elsewhere,
        found_in: mailboxes_seen(conn)?
            .into_iter()
            .filter(|id| Some(*id) != account_id)
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::super::testing::{furnished, Pc, ME};
    use super::*;

    #[test]
    fn it_waits_a_little_longer_after_each_failure() {
        let minutes: Vec<u64> = (1..=6)
            .map(|failures| wait_after(failures).as_secs() / 60)
            .collect();
        assert_eq!(minutes, [2, 4, 8, 15, 15, 15]);
    }

    #[test]
    fn an_open_page_hears_of_a_settings_mailbox_only_when_it_comes_or_goes() {
        let pc = Pc::new("b");
        let seen: Vec<bool> = [false, true, true, false, false]
            .into_iter()
            .map(|there| crate::carry::note_mailbox(&pc.conn, 1, there).expect("note"))
            .collect();
        assert_eq!(seen, [false, true, false, true, false]);
    }

    #[test]
    fn the_page_shows_the_computers_and_the_accounts_that_are_not_here() {
        let mut pc = Pc::new("b");
        let id = pc.add_account("mine@example.org", "Mine");
        pc.join(2_000, &furnished().says(1_000), Side::Theirs);
        crate::carry::note_mailbox(&pc.conn, id, true).expect("seen");

        // Off: only that there is something to use.
        let off = status(&pc.conn, "b", None).expect("status");
        assert_eq!((off.account_id, off.found_in.as_slice()), (None, &[id][..]));
        assert!(off.computers.is_empty() && off.accounts_elsewhere.is_empty());

        set_setting(&pc.conn, KEPT_IN, &id.to_string()).expect("on");
        let on = status(&pc.conn, "b", None).expect("status");
        assert_eq!((on.account_id, on.found_in.as_slice()), (Some(id), &[][..]));
        let names: Vec<(&str, bool)> = on
            .computers
            .iter()
            .map(|computer| (computer.name.as_str(), computer.is_this_one))
            .collect();
        assert_eq!(names, [("PC b", true), ("PC a", false)]);
        assert_eq!(
            on.accounts_elsewhere,
            [SyncAccount {
                address: ME.into(),
                name: "Home".into(),
                provider: "other".into()
            }]
        );

        set_setting(&pc.conn, NOT_HERE, r#"["me@example.org"]"#).expect("not here");
        let on = status(&pc.conn, "b", None).expect("status");
        assert!(on.accounts_elsewhere.is_empty());
    }

    #[test]
    fn it_is_off_once_the_account_it_was_kept_in_is_gone() {
        let pc = Pc::new("a");
        set_setting(&pc.conn, KEPT_IN, "7").expect("setting");
        assert_eq!(kept_in(&pc.conn).expect("read"), None);
    }
}
