//! Auto-Delete, over IPC. The Auto-Delete page of Settings and the message menu.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tauri::State;
use ts_rs::TS;

use crate::autodelete::list;
use crate::autodelete::pattern;
use crate::autodelete::run::Failed;
use crate::autodelete::service::{
    AutoDelete, AutoDeleteEntry, AutoDeleteOffer, AutoDeletePreview, AutoDeleteStatus,
};
use crate::autodelete::store::{self, Times};
use crate::db::{Db, DbError};

use super::mail::AppError;

type Response<T> = Result<T, AppError>;

fn invalid(message: String) -> AppError {
    AppError {
        code: "invalid".into(),
        message,
    }
}

impl From<Failed> for AppError {
    fn from(failed: Failed) -> Self {
        Self {
            code: "autoDelete".into(),
            message: failed.sentence(),
        }
    }
}

fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// A change by the user. The page and the timer hear of it once it is stored.
async fn change<T, F>(db: &Db, auto: &AutoDelete, work: F) -> Response<T>
where
    T: Send + 'static,
    F: FnOnce(&rusqlite::Transaction<'_>) -> Result<T, DbError> + Send + 'static,
{
    let done = db.write(work).await?;
    auto.look();
    Ok(done)
}

#[tauri::command]
pub async fn autodelete_status(
    auto: State<'_, Arc<AutoDelete>>,
    account_id: i64,
) -> Response<Option<AutoDeleteStatus>> {
    Ok(auto.status(account_id).await?)
}

#[tauri::command]
pub async fn autodelete_set_enabled(
    db: State<'_, Db>,
    auto: State<'_, Arc<AutoDelete>>,
    account_id: i64,
    enabled: bool,
) -> Response<()> {
    change(&db, &auto, move |tx| {
        store::set_enabled(tx, account_id, enabled, now())
    })
    .await
}

/// When it runs and how old mail may be. See `AutoDeleteStatus`.
#[derive(Debug, Clone, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct AutoDeleteTimes {
    #[ts(type = "number | null")]
    pub hours: Option<i64>,
    #[ts(type = "Array<number>")]
    pub times: Vec<i64>,
    #[ts(type = "number | null")]
    pub every: Option<i64>,
}

#[tauri::command]
pub async fn autodelete_set_times(
    db: State<'_, Db>,
    auto: State<'_, Arc<AutoDelete>>,
    account_id: i64,
    times: AutoDeleteTimes,
) -> Response<()> {
    let times = Times::of(times.hours, times.times, times.every);
    change(&db, &auto, move |tx| {
        store::set_times(tx, account_id, &times, now())
    })
    .await
}

/// What became of a sender that was typed in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase", tag = "outcome")]
pub enum AutoDeleteAdded {
    Added {
        pattern: String,
    },
    /// Anybody can have an address there. Not added until the user says that they mean it.
    Shared {
        pattern: String,
    },
}

#[tauri::command]
pub async fn autodelete_add(
    db: State<'_, Db>,
    auto: State<'_, Arc<AutoDelete>>,
    account_id: i64,
    text: String,
    sure: bool,
) -> Response<AutoDeleteAdded> {
    let pattern = pattern::typed(&text).map_err(|refused| invalid(refused.to_string()))?;
    if !sure && pattern::is_shared(&pattern) {
        return Ok(AutoDeleteAdded::Shared { pattern });
    }

    let added = pattern.clone();
    change(&db, &auto, move |tx| {
        store::add_sender(tx, account_id, &added)
    })
    .await?;
    Ok(AutoDeleteAdded::Added { pattern })
}

/// What became of a pasted list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct AutoDeleteListAdded {
    /// Senders and words that were not in the list before.
    #[ts(type = "number")]
    pub added: usize,
    pub left_out: Vec<String>,
}

#[tauri::command]
pub async fn autodelete_add_list(
    db: State<'_, Db>,
    auto: State<'_, Arc<AutoDelete>>,
    account_id: i64,
    text: String,
) -> Response<AutoDeleteListAdded> {
    let read = list::read(&text);
    let left_out = read.left_out;
    let (senders, keep) = (read.senders, read.keep);

    let added = change(&db, &auto, move |tx| {
        let before = store::settings(tx, account_id)?;
        let mut added = 0;
        for (pattern, ignores_kept) in senders {
            if store::add_sender(tx, account_id, &pattern)? {
                added += 1;
            }
            if ignores_kept {
                store::put_sender(tx, account_id, &pattern, true)?;
            }
        }
        for word in keep {
            if before
                .as_ref()
                .is_none_or(|before| !before.keep.contains(&word))
            {
                added += 1;
            }
            store::put_keep(tx, account_id, &word)?;
        }
        Ok(added)
    })
    .await?;
    Ok(AutoDeleteListAdded { added, left_out })
}

/// The list as text, for the clipboard.
#[tauri::command]
pub async fn autodelete_list(db: State<'_, Db>, account_id: i64) -> Response<String> {
    let settings = db
        .read(move |conn| store::settings(conn, account_id))
        .await?;
    Ok(settings
        .map(|settings| list::write(&settings))
        .unwrap_or_default())
}

#[tauri::command]
pub async fn autodelete_ignore_kept(
    db: State<'_, Db>,
    auto: State<'_, Arc<AutoDelete>>,
    account_id: i64,
    pattern: String,
    ignores_kept: bool,
) -> Response<()> {
    change(&db, &auto, move |tx| {
        // Only one that is still in the list: another computer may have taken it out just now.
        let is_there = store::settings(tx, account_id)?
            .is_some_and(|all| all.senders.iter().any(|sender| sender.pattern == pattern));
        if is_there {
            store::put_sender(tx, account_id, &pattern, ignores_kept)?;
        }
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn autodelete_remove(
    db: State<'_, Db>,
    auto: State<'_, Arc<AutoDelete>>,
    account_id: i64,
    pattern: String,
) -> Response<()> {
    change(&db, &auto, move |tx| {
        store::remove_sender(tx, account_id, &pattern)
    })
    .await
}

#[tauri::command]
pub async fn autodelete_keep_add(
    db: State<'_, Db>,
    auto: State<'_, Arc<AutoDelete>>,
    account_id: i64,
    word: String,
) -> Response<()> {
    let stored = pattern::typed_keep_word(&word).ok_or_else(|| invalid(list::too_short(&word)))?;
    change(&db, &auto, move |tx| {
        store::put_keep(tx, account_id, &stored)
    })
    .await
}

#[tauri::command]
pub async fn autodelete_keep_remove(
    db: State<'_, Db>,
    auto: State<'_, Arc<AutoDelete>>,
    account_id: i64,
    word: String,
) -> Response<()> {
    change(&db, &auto, move |tx| {
        store::remove_keep(tx, account_id, &word)
    })
    .await
}

#[tauri::command]
pub async fn autodelete_preview(
    auto: State<'_, Arc<AutoDelete>>,
    account_id: i64,
) -> Response<Vec<AutoDeletePreview>> {
    Ok(auto.preview(account_id).await?)
}

/// Returns how many messages went to the Bin.
#[tauri::command]
pub async fn autodelete_run(auto: State<'_, Arc<AutoDelete>>, account_id: i64) -> Response<usize> {
    Ok(auto.run_now(account_id).await?.moved)
}

#[tauri::command]
pub async fn autodelete_activity(
    auto: State<'_, Arc<AutoDelete>>,
    account_id: i64,
) -> Response<Vec<AutoDeleteEntry>> {
    Ok(auto.activity(account_id).await?)
}

#[tauri::command]
pub async fn autodelete_offer(
    auto: State<'_, Arc<AutoDelete>>,
    message_ids: Vec<i64>,
) -> Response<Vec<AutoDeleteOffer>> {
    Ok(auto.offer(message_ids).await?)
}

/// From the message menu: lists these and switches it on, in one step.
#[tauri::command]
pub async fn autodelete_from_senders(
    db: State<'_, Db>,
    auto: State<'_, Arc<AutoDelete>>,
    account_id: i64,
    patterns: Vec<String>,
) -> Response<()> {
    let patterns = patterns
        .iter()
        .map(|text| pattern::typed(text))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|refused| invalid(refused.to_string()))?;

    change(&db, &auto, move |tx| {
        for pattern in &patterns {
            store::add_sender(tx, account_id, pattern)?;
        }
        store::set_enabled(tx, account_id, true, now())
    })
    .await
}
