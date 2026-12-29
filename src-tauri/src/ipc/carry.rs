//! Sync and the backup file, over IPC. The Sync page of Settings.
//!
//! What a recovery code or a password is appears here twice: on its way in, as it was typed, and
//! on its way out, when the user asks to see the code. Neither is ever logged.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tauri::State;
use ts_rs::TS;

use crate::carry::exchange::Trouble;
use crate::carry::here::{set_setting, setting, LAYOUT};
use crate::carry::join::{Difference, Side};
use crate::carry::locked::{LockError, Password};
use crate::carry::service::{Carrier, SyncStatus, SyncTrouble};
use crate::db::Db;

use super::mail::AppError;

type Response<T> = Result<T, AppError>;

/// More than any backup comes to.
const LARGEST_BACKUP: u64 = 8 * 1024 * 1024;

impl From<Trouble> for AppError {
    fn from(trouble: Trouble) -> Self {
        let SyncTrouble { code, message } = (&trouble).into();
        Self { code, message }
    }
}

/// Something both sides have set to something else.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct SyncDifference {
    /// The key of the item, as docs/settings-format.md has it.
    pub key: String,
    #[ts(type = "unknown")]
    pub theirs: serde_json::Value,
    #[ts(type = "unknown")]
    pub ours: serde_json::Value,
}

impl From<Difference> for SyncDifference {
    fn from(difference: Difference) -> Self {
        Self {
            key: difference.key.to_string(),
            theirs: difference.theirs,
            ours: difference.ours,
        }
    }
}

/// Whose settings count where the two differ.
#[derive(Debug, Clone, Copy, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub enum SyncSide {
    Theirs,
    Ours,
}

#[tauri::command]
pub async fn carry_status(carrier: State<'_, Arc<Carrier>>) -> Response<SyncStatus> {
    Ok(carrier.status().await?)
}

#[tauri::command]
pub async fn carry_now(carrier: State<'_, Arc<Carrier>>) -> Response<()> {
    Ok(carrier.sync_now().await?)
}

/// Turns Sync on, and returns the recovery code for the user to write down.
#[tauri::command]
pub async fn carry_turn_on(
    carrier: State<'_, Arc<Carrier>>,
    account_id: i64,
    replace: bool,
) -> Response<String> {
    Ok(carrier.turn_on(account_id, replace).await?)
}

/// What to ask before `carry_enter`. Changes nothing, here or in the mailbox.
#[tauri::command]
pub async fn carry_peek(
    carrier: State<'_, Arc<Carrier>>,
    account_id: i64,
    code: String,
) -> Response<Vec<SyncDifference>> {
    let differences = carrier.peek(account_id, &code).await?;
    Ok(differences.into_iter().map(Into::into).collect())
}

#[tauri::command]
pub async fn carry_enter(
    carrier: State<'_, Arc<Carrier>>,
    account_id: i64,
    code: String,
    side: SyncSide,
) -> Response<()> {
    let side = match side {
        SyncSide::Theirs => Side::Theirs,
        SyncSide::Ours => Side::Ours,
    };
    Ok(carrier.enter(account_id, &code, side).await?)
}

#[tauri::command]
pub async fn carry_turn_off(carrier: State<'_, Arc<Carrier>>, remove: bool) -> Response<()> {
    Ok(carrier.turn_off(remove).await?)
}

#[tauri::command]
pub async fn carry_code(carrier: State<'_, Arc<Carrier>>) -> Response<Option<String>> {
    Ok(carrier.code().await?)
}

#[tauri::command]
pub async fn carry_new_code(carrier: State<'_, Arc<Carrier>>) -> Response<String> {
    Ok(carrier.new_code().await?)
}

#[tauri::command]
pub async fn carry_forget_computer(carrier: State<'_, Arc<Carrier>>, id: String) -> Response<()> {
    Ok(carrier.forget_computer(id).await?)
}

#[tauri::command]
pub async fn carry_not_here(carrier: State<'_, Arc<Carrier>>, address: String) -> Response<()> {
    Ok(carrier.not_here(address).await?)
}

/* ------------------------------------------------------------------------------- a backup */

/// Saves the settings where the user says. `false` when they thought better of it.
#[tauri::command]
pub async fn carry_backup_save(
    carrier: State<'_, Arc<Carrier>>,
    password: String,
) -> Response<bool> {
    let password = Password::typed(&password);
    if !password.is_long_enough() {
        return Err(AppError {
            code: "shortPassword".into(),
            message: format!(
                "The password needs at least {} characters.",
                Password::SHORTEST
            ),
        });
    }

    let suggested = format!(
        "Halcyon {}.halcyonsettings",
        chrono::Local::now().format("%Y-%m-%d")
    );
    let picked = tauri::async_runtime::spawn_blocking(move || {
        crate::platform::files::save_file_dialog(&suggested)
    })
    .await
    .unwrap_or(None);
    let Some(path) = picked else {
        return Ok(false);
    };

    let bytes = carrier.backup(password).await?;
    std::fs::write(&path, bytes).map_err(|error| {
        tracing::warn!(%error, "the backup could not be written");
        AppError {
            code: "file".into(),
            message: "The file could not be saved there.".into(),
        }
    })?;
    Ok(true)
}

/// Asks for a backup file. `None` when cancelled.
#[tauri::command]
pub async fn carry_backup_pick() -> Response<Option<String>> {
    let picked = tauri::async_runtime::spawn_blocking(crate::platform::files::open_files_dialog)
        .await
        .unwrap_or_default();
    Ok(picked
        .into_iter()
        .next()
        .map(|path| path.to_string_lossy().to_string()))
}

#[tauri::command]
pub async fn carry_backup_restore(
    carrier: State<'_, Arc<Carrier>>,
    path: String,
    password: String,
) -> Response<()> {
    let unreadable = |error: std::io::Error| {
        tracing::warn!(%error, "the backup could not be read");
        AppError {
            code: "file".into(),
            message: "The file could not be read.".into(),
        }
    };

    if std::fs::metadata(&path).map_err(unreadable)?.len() > LARGEST_BACKUP {
        return Err(not_a_backup());
    }
    let bytes = std::fs::read(&path).map_err(unreadable)?;

    carrier
        .restore(bytes, Password::typed(&password))
        .await
        .map_err(|trouble| match trouble {
            Trouble::Lock(LockError::DoesNotOpen) => AppError {
                code: "wrongPassword".into(),
                message: "The password does not open this file.".into(),
            },
            Trouble::Lock(LockError::NotSettings | LockError::Damaged) => not_a_backup(),
            Trouble::Lock(LockError::Newer) => Trouble::Newer.into(),
            other => other.into(),
        })
}

fn not_a_backup() -> AppError {
    AppError {
        code: "notABackup".into(),
        message: "This is not a Halcyon backup, or it is damaged.".into(),
    }
}

/* ----------------------------------------------------------------------------- the layout */

/// Preview lines, photos and the sort order, which the window keeps for itself and hands over so
/// that they can be shared. `None` before anything has been chosen.
#[tauri::command]
pub async fn layout_preferences_get(db: State<'_, Db>) -> Response<Option<String>> {
    Ok(db.read(|conn| setting(conn, LAYOUT)).await?)
}

/// Stores them. The shape belongs to the window; `carry::here` reads the parts it knows.
#[tauri::command]
pub async fn layout_preferences_set(db: State<'_, Db>, value: String) -> Response<()> {
    Ok(db.write(move |tx| set_setting(tx, LAYOUT, &value)).await?)
}
