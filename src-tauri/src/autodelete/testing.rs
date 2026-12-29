//! A made-up account with mail in it, for the tests.

use rusqlite::{params, Connection};

pub const ME: &str = "me@example.org";
pub const INBOX: i64 = 1;
pub const BIN: i64 = 2;
pub const LABEL: i64 = 7;

/// The account, with the mailboxes an account has and some it might have.
pub fn store() -> Connection {
    let mut conn = Connection::open_in_memory().expect("open");
    conn.pragma_update(None, "foreign_keys", "ON").expect("fk");
    crate::db::unicode_lower(&conn).expect("lower");
    crate::db::migrate::run(&mut conn).expect("migrate");
    conn.execute(
        "INSERT INTO account (id, display_name, email, provider, auth_kind, cred_ref, imap_host,
                              imap_port, sync_enabled)
         VALUES (1, 'Me', ?1, 'other', 'password', 'ref', 'imap.example.org', 993, 1)",
        [ME],
    )
    .expect("account");

    for (id, path, role) in [
        (INBOX, "INBOX", Some("inbox")),
        (BIN, "Trash", Some("trash")),
        (3, "Sent", Some("sent")),
        (4, "Drafts", Some("drafts")),
        (5, "Spam", Some("junk")),
        (6, "Archive", Some("archive")),
        (LABEL, "Shopping", None),
        // Seconds, which have only the name.
        (8, "Old/Deleted Items", None),
        (9, "Old/Sent Items", None),
        (10, "Everything", Some("all")),
    ] {
        conn.execute(
            "INSERT INTO mailbox (id, account_id, remote_path, display_name, role, uid_validity, delimiter)
             VALUES (?1, 1, ?2, ?2, ?3, 77, '/')",
            params![id, path, role],
        )
        .expect("mailbox");
    }
    conn
}

/// A message, as [`Mail::default`] with something changed.
pub struct Mail<'a> {
    pub id: i64,
    pub mailbox: i64,
    pub from: &'a str,
    pub subject: &'a str,
    /// In seconds.
    pub received: i64,
    pub flagged: bool,
    pub gm_msgid: Option<&'a str>,
}

impl Default for Mail<'_> {
    fn default() -> Self {
        Self {
            id: 1,
            mailbox: INBOX,
            from: "news@example.com",
            subject: "Offers",
            received: 0,
            flagged: false,
            gm_msgid: None,
        }
    }
}

impl Mail<'_> {
    /// Its UID is its id and a hundred.
    pub fn put(&self, conn: &Connection) {
        conn.execute(
            "INSERT INTO message (id, account_id, mailbox_id, uid, message_id, from_addr, subject,
                                  date_sent, date_received, flag_flagged, gm_msgid)
             VALUES (?1, 1, ?2, ?1 + 100, ?3, ?4, ?5, ?6, ?6, ?7, ?8)",
            params![
                self.id,
                self.mailbox,
                format!("m{}@example.com", self.id),
                self.from,
                self.subject,
                self.received,
                self.flagged,
                self.gm_msgid,
            ],
        )
        .expect("message");
    }
}
