//! This computer's side of the exchange: its store, who it is, and where its codes are kept.

use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::Connection;

use crate::accounts::credentials::{self, Kind};
use crate::db::{Db, DbError};

use super::exchange::{Codes, Home};
use super::here::{new_id, set_setting, setting, Computer};
use super::items::Items;
use super::join::{self, Difference, Side};
use super::ledger::{self, Looked};
use super::locked::RecoveryCode;

/// What the codes are filed under in the Credential Manager, beside the accounts.
const REFERENCE: &str = "halcyon:settings";

const DEVICE: &str = "carry.device";

/// When the app last compared the settings, while Sync is on. See `ledger::changed_at`.
const LOOKED: &str = "carry.looked";

/// The store, with a name for the computer it is on.
#[derive(Clone)]
pub struct Local {
    db: Db,
    me: Computer,
    reference: String,
}

impl Local {
    pub async fn open(db: &Db) -> Result<Self, DbError> {
        Self::filed_under(db, REFERENCE).await
    }

    /// With its codes under another name: for the tests, where one Windows is several computers.
    pub async fn filed_under(db: &Db, reference: &str) -> Result<Self, DbError> {
        let id = db.write(|tx| device_id(tx)).await?;

        Ok(Self {
            db: db.clone(),
            me: Computer {
                id,
                name: computer_name(),
            },
            reference: reference.to_string(),
        })
    }

    /// The codes as they were last saved. `None` when Sync has never been on, and when the
    /// Credential Manager has lost them.
    pub fn codes(&self) -> Option<Codes> {
        let load = |reference: &str| {
            credentials::load(reference, Kind::RecoveryCode)
                .ok()
                .and_then(|secret| RecoveryCode::typed(secret.expose()))
        };

        Some(Codes {
            current: load(&self.reference)?,
            before: load(&self.before()),
        })
    }

    /// Notes what has been changed here since the last look, and when this look was. Asks nobody and
    /// sends nothing, so it is done with or without a connection.
    ///
    /// `after_a_gap` is for the look at the very start of the app and for the one on waking up.
    pub async fn notice(&self, after_a_gap: bool) -> Result<Looked, DbError> {
        let (me, now) = (self.me.clone(), self.now());
        self.db
            .write(move |tx| {
                let last = if after_a_gap { last_look(tx)? } else { None };
                let looked = ledger::look_since(tx, &me, now, last, &Items::new())?;
                set_setting(tx, LOOKED, &now.to_string())?;
                Ok(looked)
            })
            .await
    }

    fn before(&self) -> String {
        format!("{}-before", self.reference)
    }

    fn keep(&self, codes: &Codes) -> Result<(), credentials::CredentialError> {
        // The old one first. Stopped in between, this computer has both and opens whatever there
        // is; the other way about it could have neither.
        match &codes.before {
            Some(before) => {
                credentials::store(&self.before(), Kind::RecoveryCode, before.secret())?;
            }
            None => forget(&self.before())?,
        }
        credentials::store(&self.reference, Kind::RecoveryCode, codes.current.secret())
    }
}

/// Removing what is not there is no failure.
fn forget(reference: &str) -> Result<(), credentials::CredentialError> {
    if credentials::exists(reference, Kind::RecoveryCode) {
        credentials::delete(reference, Kind::RecoveryCode)?;
    }
    Ok(())
}

impl Home for Local {
    fn me(&self) -> &Computer {
        &self.me
    }

    fn now(&self) -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|since| i64::try_from(since.as_millis()).ok())
            .unwrap_or(0)
    }

    async fn look(&mut self, heard: Items) -> Result<Looked, DbError> {
        let (me, now) = (self.me.clone(), self.now());
        self.db
            .write(move |tx| ledger::look(tx, &me, now, &heard))
            .await
    }

    async fn join(&mut self, theirs: Items, side: Side) -> Result<Looked, DbError> {
        let (me, now) = (self.me.clone(), self.now());
        self.db
            .write(move |tx| join::join(tx, &me, now, &theirs, side))
            .await
    }

    async fn compare(&mut self, theirs: Items) -> Result<Vec<Difference>, DbError> {
        let me = self.me.clone();
        self.db
            .read(move |conn| join::compare(conn, &me, &theirs))
            .await
    }

    fn save(&mut self, codes: Option<&Codes>) -> bool {
        let saved = match codes {
            Some(codes) => self.keep(codes),
            None => forget(&self.reference).and_then(|()| forget(&self.before())),
        };

        // The error names the entry and never the code.
        if let Err(error) = &saved {
            tracing::warn!(%error, "the recovery code could not be saved");
        }
        saved.is_ok()
    }
}

/// `None` while Sync is off, when nothing looks.
fn last_look(conn: &Connection) -> Result<Option<i64>, DbError> {
    Ok(setting(conn, LOOKED)?.and_then(|text| text.parse().ok()))
}

/// Forgets when the last look was: from here on nothing looks, and what is changed meanwhile is not
/// to be dated back to it.
pub fn stop_looking(conn: &Connection) -> Result<(), DbError> {
    conn.execute("DELETE FROM setting WHERE key = ?1", [LOOKED])?;
    Ok(())
}

/// A random id, made the first time it is asked for. It says nothing about the computer.
fn device_id(conn: &Connection) -> Result<String, DbError> {
    if let Some(id) = setting(conn, DEVICE)? {
        return Ok(id);
    }

    let id = new_id();
    set_setting(conn, DEVICE, &id)?;
    Ok(id)
}

/// What Windows calls this computer, for the list of them.
fn computer_name() -> String {
    std::env::var("COMPUTERNAME")
        .ok()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "Windows PC".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn name_red(db: &Db, name: &str) {
        let name = name.to_string();
        db.write(move |tx| {
            tx.execute(
                "INSERT INTO flag_name (color, name) VALUES ('red', ?1)
                 ON CONFLICT(color) DO UPDATE SET name = excluded.name",
                [name],
            )?;
            Ok(())
        })
        .await
        .expect("write");
    }

    async fn looked_at(db: &Db, time: i64) {
        db.write(move |tx| set_setting(tx, LOOKED, &time.to_string()))
            .await
            .expect("write");
    }

    #[tokio::test]
    async fn a_change_from_before_a_gap_keeps_its_time_and_one_from_after_it_is_new() {
        let dir = tempfile::tempdir().expect("dir");
        let db = Db::open(&dir.path().join("test.db")).expect("open");
        let home = Local::filed_under(&db, "halcyon:no-such-test")
            .await
            .expect("home");
        let changed = |looked: Looked| looked.items["flag/red"].changed;
        let two_hours = 2 * 60 * 60 * 1000;

        // Running: dated when it is noticed.
        home.notice(true).await.expect("notice");
        name_red(&db, "First").await;
        let before = home.now();
        assert!(changed(home.notice(false).await.expect("notice")) >= before);

        // Changed, and closed at once. Found by the first look at the start, two hours later. The
        // stamp of the one before has to be older still, or it would have to come after that.
        let closed = home.now() - two_hours;
        db.write(|tx| {
            tx.execute("DELETE FROM carried", [])?;
            Ok(())
        })
        .await
        .expect("write");
        looked_at(&db, closed).await;
        name_red(&db, "Second").await;
        let at = changed(home.notice(true).await.expect("notice"));
        assert!((closed..=closed + ledger::TICK).contains(&at));

        // The computer woke up, and nothing said so. What the timer finds then may have been done
        // ten seconds ago, and is not to be dated to last night.
        looked_at(&db, closed).await;
        name_red(&db, "Third").await;
        let before = home.now();
        assert!(changed(home.notice(false).await.expect("notice")) >= before);

        // While Sync is off nothing looks, and there is no last look to go back to.
        looked_at(&db, closed).await;
        db.write(|tx| stop_looking(tx)).await.expect("write");
        name_red(&db, "Fourth").await;
        let before = home.now();
        assert!(changed(home.notice(true).await.expect("notice")) >= before);
    }
}
