//! Made-up computers for the tests, each with a store of its own in memory.

use rusqlite::{params, Connection};

use super::here::Computer;
use super::items::Items;
use super::join::{compare, join, Difference, Side};
use super::ledger::{look, Looked};
use crate::accounts::provider::{AuthKind, Provider, Security, ServerSettings};
use crate::accounts::store;
use crate::db::migrate;

pub const ME: &str = "me@example.org";
pub const WORK: &str = "work@example.org";

pub struct Pc {
    pub conn: Connection,
    pub me: Computer,
}

impl Pc {
    pub fn new(id: &str) -> Self {
        let mut conn = Connection::open_in_memory().expect("open");
        conn.pragma_update(None, "foreign_keys", "ON").expect("fk");
        crate::db::unicode_lower(&conn).expect("lower");
        migrate::run(&mut conn).expect("migrate");

        Self {
            conn,
            me: Computer {
                id: id.into(),
                name: format!("PC {id}"),
            },
        }
    }

    pub fn look(&mut self, now: i64, heard: &Items) -> Looked {
        self.look_at(now, std::slice::from_ref(heard))
    }

    /// With more than one copy there.
    pub fn look_at(&mut self, now: i64, copies: &[Items]) -> Looked {
        let tx = self.conn.transaction().expect("begin");
        let looked = look(&tx, &self.me, now, copies).expect("look");
        tx.commit().expect("commit");
        looked
    }

    pub fn join(&mut self, now: i64, theirs: &Items, side: Side) -> Looked {
        self.join_at(now, std::slice::from_ref(theirs), side)
    }

    pub fn join_at(&mut self, now: i64, copies: &[Items], side: Side) -> Looked {
        let tx = self.conn.transaction().expect("begin");
        let joined = join(&tx, &self.me, now, copies, side).expect("join");
        tx.commit().expect("commit");
        joined
    }

    pub fn compare(&self, theirs: &Items) -> Vec<Difference> {
        compare(&self.conn, &self.me, theirs).expect("compare")
    }

    /// Everything a setting could be in, as text.
    pub fn dump(&self) -> String {
        [
            "account",
            "carried",
            "setting",
            "vip",
            "blocked_sender",
            "flag_name",
            "rule",
            "smart_mailbox",
            "favourite",
            "mailbox_role",
            "autodelete",
            "autodelete_sender",
            "autodelete_keep",
            "mailbox",
        ]
        .iter()
        .map(|table| {
            let mut statement = self
                .conn
                .prepare(&format!("SELECT * FROM {table}"))
                .expect("table");
            let columns = statement.column_count();
            let rows: Vec<String> = statement
                .query_map([], |row| {
                    (0..columns)
                        .map(|at| row.get::<_, rusqlite::types::Value>(at))
                        .collect::<rusqlite::Result<Vec<_>>>()
                })
                .expect("rows")
                .map(|row| format!("{:?}", row.expect("row")))
                .collect();
            format!("{table}: {}\n", rows.join("; "))
        })
        .collect()
    }

    /// What it knows, having heard nothing.
    pub fn says(&mut self, now: i64) -> Items {
        self.look(now, &Items::new()).items
    }

    pub fn run(&self, sql: &str) {
        self.conn.execute_batch(sql).expect("sql");
    }

    pub fn text(&self, sql: &str) -> Option<String> {
        self.conn
            .query_row(sql, [], |row| {
                row.get::<_, Option<rusqlite::types::Value>>(0)
            })
            .ok()
            .flatten()
            .map(|value| match value {
                rusqlite::types::Value::Integer(number) => number.to_string(),
                rusqlite::types::Value::Text(text) => text,
                other => format!("{other:?}"),
            })
    }

    pub fn add_account(&mut self, address: &str, name: &str) -> i64 {
        let server = |host: &str, port| ServerSettings {
            host: host.into(),
            port,
            security: Security::Tls,
        };
        let tx = self.conn.transaction().expect("begin");
        let id = store::insert(
            &tx,
            &store::NewAccount {
                display_name: name.into(),
                email: address.into(),
                provider: Provider::Other,
                imap: server("imap.example.org", 993),
                smtp: server("smtp.example.org", 465),
                auth_kind: AuthKind::Password,
                color: None,
            },
        )
        .expect("account");
        tx.commit().expect("commit");
        id
    }

    pub fn add_mailbox(&self, account: i64, path: &str) -> i64 {
        self.conn
            .execute(
                "INSERT INTO mailbox (account_id, remote_path, display_name) VALUES (?1, ?2, ?2)",
                params![account, path],
            )
            .expect("mailbox");
        self.conn.last_insert_rowid()
    }

    pub fn add_rule(&self, name: &str, actions: &str) {
        self.conn
            .execute(
                "INSERT INTO rule (name, predicate_json, actions_json, sort_order)
                 VALUES (?1, ?2, ?3, (SELECT COUNT(*) FROM rule))",
                params![
                    name,
                    r#"{"type":"is","value":{"field":"from","op":"contains","value":"shop"}}"#,
                    actions
                ],
            )
            .expect("rule");
    }
}

/// One with something of every kind.
pub fn furnished() -> Pc {
    let mut pc = Pc::new("a");
    let me = pc.add_account(ME, "Home");
    let receipts = pc.add_mailbox(me, "Receipts");
    let filed = pc.add_mailbox(me, "Filed");

    pc.run(&format!(
        r#"UPDATE account SET color = 'green', signature_html = '<b>Ada</b>', signature_placement = 'below';
           INSERT INTO setting (key, value) VALUES
             ('notify.{me}.sound', '1'),
             ('display.preferences', '{{"theme":"dark","density":"default","transparency":"full","accent":"pink"}}'),
             ('layout.preferences', '{{"previewLines":4,"showPhotos":true,"sortField":"from","sortAscending":true}}'),
             ('reader.loadRemoteImages', '0'),
             ('compose.undoSeconds', '30');
           INSERT INTO mailbox_role (account_id, role, mailbox_id) VALUES ({me}, 'archive', {filed});
           INSERT INTO favourite (position, mailbox_id) VALUES (6, {receipts});
           INSERT INTO vip (address, added_at) VALUES ('ada@example.org', 1);
           INSERT INTO blocked_sender (address, blocked_at) VALUES ('pest@example.org', 1);
           INSERT INTO flag_name (color, name) VALUES ('red', 'Today');
           INSERT INTO autodelete (account_id, enabled, hours, times_json, every, chosen)
           VALUES ({me}, 1, 72, '[420]', 60, 1);
           INSERT INTO autodelete_sender (account_id, pattern, ignores_kept)
           VALUES ({me}, 'news@example.com', 0), ({me}, 'ads.example.net', 1);
           INSERT INTO autodelete_keep (account_id, word) VALUES ({me}, 'your order');
           INSERT INTO smart_mailbox (name, predicate_json) VALUES
             ('Unread', '{{"type":"is","value":{{"field":"isUnread","op":"isTrue","value":""}}}}');"#
    ));
    pc.add_rule(
        "Shopping",
        &format!(r#"[{{"type":"moveTo","value":{receipts}}},{{"type":"markRead"}}]"#),
    );
    pc
}
