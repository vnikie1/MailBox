//! Carrying settings between this computer and the user's others. docs/settings-format.md.
//!
//! There is no server of ours in it. The settings are one encrypted file, kept in a mailbox of
//! the user's own or written out as a backup, and Halcyon for Mac reads and writes the same one.

pub mod backup;
pub mod exchange;
pub mod here;
pub mod items;
pub mod join;
pub mod ledger;
pub mod local;
pub mod locked;
pub mod mailbox;
pub mod service;
#[cfg(test)]
mod testing;

use rusqlite::{params, Connection};

use crate::db::DbError;

/// The accounts a sync has seen a settings mailbox in, whether or not this computer uses it.
const SEEN: &str = "carry.seen.";

/// Notes whether an account has a settings mailbox. Called by every full sync.
pub fn note_mailbox(conn: &Connection, account_id: i64, there: bool) -> Result<(), DbError> {
    let key = format!("{SEEN}{account_id}");
    if there {
        here::set_setting(conn, &key, "1")
    } else {
        conn.execute("DELETE FROM setting WHERE key = ?1", params![key])?;
        Ok(())
    }
}

/// The accounts that have one, in the order the user arranged them.
pub fn mailboxes_seen(conn: &Connection) -> Result<Vec<i64>, DbError> {
    let mut statement = conn.prepare(
        "SELECT account.id FROM account
           JOIN setting ON setting.key = 'carry.seen.' || account.id
          ORDER BY account.sort_order, account.id",
    )?;
    let ids = statement
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(ids)
}
