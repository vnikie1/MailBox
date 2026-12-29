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
