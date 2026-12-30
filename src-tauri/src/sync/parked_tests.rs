use super::*;
use crate::db::migrate;
use crate::sync::envelope::{Address, Envelope};

const INBOX: i64 = 1;
const BIN: i64 = 2;

fn store() -> Connection {
    let mut conn = Connection::open_in_memory().expect("open");
    migrate::run(&mut conn).expect("migrate");
    conn.execute_batch(
        "INSERT INTO account (id, display_name, email, provider, auth_kind, cred_ref)
         VALUES (1, 'Test', 'ada@example.test', 'other', 'password', 'halcyon:ada');
         INSERT INTO mailbox (id, account_id, remote_path, display_name, role, uid_validity)
         VALUES (1, 1, 'INBOX', 'Inbox', 'inbox', 7), (2, 1, 'Trash', 'Trash', 'trash', 8);",
    )
    .expect("rows");
    conn
}

/// A row; parked if `uid` is negative, and then from UID 100 + id of the Inbox.
fn row(conn: &Connection, id: i64, mailbox_id: i64, uid: i64, message_id: Option<&str>) {
    let is_parked = uid < 0;
    conn.execute(
        "INSERT INTO message (id, account_id, mailbox_id, uid, message_id, from_addr, subject,
                              date_sent, date_received, size, origin_mailbox_id, origin_uid)
         VALUES (?1, 1, ?2, ?3, ?4, 'news@example.com', 'Offer', 500, 500, 1000, ?5, ?6)",
        params![
            id,
            mailbox_id,
            uid,
            message_id,
            is_parked.then_some(INBOX),
            is_parked.then_some(100 + id)
        ],
    )
    .expect("row");
}

fn on_server(uid: u32, message_id: Option<&str>, size: u32) -> Fetched {
    Fetched {
        uid,
        envelope: Envelope {
            message_id: message_id.map(ToString::to_string),
            subject: "Offer".into(),
            from: vec![Address {
                name: None,
                email: "news@example.com".into(),
            }],
            date_sent: 500,
            ..Envelope::default()
        },
        flags: Flags {
            seen: true,
            ..Flags::default()
        },
        size,
        internal_date: 500,
        modseq: None,
        gm_thrid: None,
        gm_msgid: None,
        references: Vec::new(),
    }
}

fn parked(conn: &Connection) -> Vec<Parked> {
    let ids = parked_in(conn, BIN).expect("parked");
    still_parked(conn, BIN, &ids).expect("rows")
}

fn uids(found: &Found) -> Vec<(i64, Option<u32>)> {
    let mut uids: Vec<_> = found
        .iter()
        .map(|(id, there)| (*id, there.map(|(uid, _)| uid)))
        .collect();
    uids.sort_unstable();
    uids
}

fn rows(conn: &Connection) -> Vec<(i64, i64, i64)> {
    conn.prepare("SELECT id, mailbox_id, uid FROM message ORDER BY id")
        .expect("prepare")
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .expect("query")
        .collect::<rusqlite::Result<_>>()
        .expect("rows")
}

#[test]
fn only_what_was_moved_here_and_told_is_asked_about() {
    let mut conn = store();
    row(&conn, 1, BIN, 11, Some("a@x"));
    row(&conn, 2, BIN, -2, Some(" b@x "));
    row(&conn, 3, BIN, -3, None);
    row(&conn, 4, INBOX, -4, Some("d@x"));

    let there = parked(&conn);
    let ids: Vec<i64> = there.iter().map(|parked| parked.id).collect();
    assert_eq!(ids, [3, 2]);
    assert_eq!(there[0].message_id, None);
    assert_eq!(there[1].message_id.as_deref(), Some("b@x"));
    assert_eq!(there[1].origin, Some((INBOX, Some(102))));

    // One moved in while the mailbox was being read is for the next time.
    assert_eq!(still_parked(&conn, BIN, &[2]).expect("rows").len(), 1);

    // Moved on before its number was known.
    let tx = conn.transaction().expect("tx");
    tx.execute("UPDATE message SET origin_uid = NULL WHERE id = 2", [])
        .expect("update");
    assert_eq!(
        still_parked(&tx, BIN, &[2]).expect("rows")[0].origin,
        Some((INBOX, None))
    );
}

/// Asked for by the Mac's side: one number is never given to two rows.
#[test]
fn of_two_with_one_message_id_the_one_that_is_like_it_stays() {
    let conn = store();
    for id in [2, 3] {
        row(&conn, id, BIN, -id, Some("same@x"));
    }
    conn.execute("UPDATE message SET size = 1200 WHERE id = 2", [])
        .expect("through a list");
    let asked = parked(&conn);

    // Both there, one there, the other one there, none there.
    let straight = on_server(20, Some("same@x"), 1000);
    let through_a_list = on_server(21, Some("same@x"), 1200);
    let both = [straight.clone(), through_a_list.clone()];
    assert_eq!(
        uids(&match_up(&asked, &both)),
        [(2, Some(21)), (3, Some(20))]
    );
    assert_eq!(
        uids(&match_up(&asked, std::slice::from_ref(&straight))),
        [(2, None), (3, Some(20))]
    );
    assert_eq!(
        uids(&match_up(&asked, &[through_a_list])),
        [(2, Some(21)), (3, None)]
    );
    assert_eq!(uids(&match_up(&asked, &[])), [(2, None), (3, None)]);

    // The same in everything: one of the two, and only one.
    conn.execute("UPDATE message SET size = 1000", [])
        .expect("alike");
    let found = match_up(&parked(&conn), &[straight]);
    assert_eq!(found.values().filter(|there| there.is_some()).count(), 1);
}

#[test]
fn one_without_a_message_id_is_known_by_everything_else() {
    let conn = store();
    row(&conn, 2, BIN, -2, None);
    let asked = parked(&conn);

    assert_eq!(
        uids(&match_up(&asked, &[on_server(20, None, 1000)])),
        [(2, Some(20))]
    );
    for other in [on_server(20, None, 1001), on_server(20, Some("a@x"), 1000)] {
        assert_eq!(uids(&match_up(&asked, &[other])), [(2, None)]);
    }
}

#[test]
fn what_was_found_and_not_recognised_is_not_known() {
    let flags = Flags::default();
    let mut found: Found = [
        (1, Some((20, flags))),
        (2, None),
        (3, None),
        (4, None),
        (5, None),
    ]
    .into();
    let called = [
        (1, vec![20]),
        // Not found at all; found, and it is the message of row 1; found, and nobody's.
        (2, vec![]),
        (3, vec![20]),
        (4, vec![21]),
        // 5 was never asked about.
    ]
    .into();
    settle_doubts(&mut found, &called);
    assert_eq!(uids(&found), [(1, Some(20)), (2, None), (3, None)]);
}

#[test]
fn a_row_takes_its_number_goes_back_or_goes() {
    let mut conn = store();
    row(&conn, 1, BIN, 11, Some("held@x"));
    for id in 2..=6 {
        row(&conn, id, BIN, -id, Some("a@x"));
    }
    let tx = conn.transaction().expect("tx");
    let here = |mailbox_id, uid| Answer::Here {
        mailbox_id,
        uid,
        flags: Flags {
            seen: true,
            ..Flags::default()
        },
    };

    let changed = apply(
        &tx,
        1,
        BIN,
        &[
            (2, here(BIN, 12)),
            // The server never moved it.
            (3, here(INBOX, 103)),
            (4, Answer::Nowhere),
            // A second row for a message that has one.
            (5, here(BIN, 11)),
            // Nothing is known about 6.
        ],
    )
    .expect("apply");
    assert_eq!(changed, [INBOX, BIN]);
    assert_eq!(
        rows(&tx),
        [(1, BIN, 11), (2, BIN, 12), (3, INBOX, 103), (6, BIN, -6)]
    );

    let (origins, unread, total): (i64, i64, i64) = tx
        .query_row(
            "SELECT (SELECT COUNT(origin_mailbox_id) FROM message WHERE id IN (2, 3)),
                    unread_count, total_count FROM mailbox WHERE id = ?1",
            [BIN],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("counts");
    assert_eq!((origins, unread, total), (0, 2, 3));

    // A row that has its number by now is not touched, whatever the answer was.
    let changed = apply(&tx, 1, BIN, &[(1, Answer::Nowhere), (2, Answer::Nowhere)]).expect("apply");
    assert!(changed.is_empty());
    assert_eq!(rows(&tx).len(), 4);
}

#[test]
fn nothing_goes_while_a_change_to_the_mailbox_waits_to_be_sent() {
    let mut conn = store();
    row(&conn, 2, BIN, -2, Some("a@x"));
    let tx = conn.transaction().expect("tx");
    ops::enqueue(
        &tx,
        1,
        &ops::Op::Move {
            from: "INBOX".into(),
            to: "Trash".into(),
            uids: vec![102],
        },
    )
    .expect("queue");

    let changed = apply(&tx, 1, BIN, &[(2, Answer::Nowhere)]).expect("apply");
    assert!(changed.is_empty());
    assert_eq!(rows(&tx), [(2, BIN, -2)]);
}

#[tokio::test]
async fn a_move_on_its_way_is_not_asked_about() {
    let dir = tempfile::tempdir().expect("dir");
    let db = Db::open(&dir.path().join("parked.db")).expect("open");
    db.write(|tx| {
        tx.execute_batch(
            "INSERT INTO account (id, display_name, email, provider, auth_kind, cred_ref)
             VALUES (1, 'Test', 'ada@example.test', 'other', 'password', 'halcyon:ada');
             INSERT INTO mailbox (id, account_id, remote_path, display_name, role)
             VALUES (1, 1, 'INBOX', 'Inbox', 'inbox'), (2, 1, 'Trash', 'Trash', 'trash');",
        )?;
        row(tx, 2, BIN, -2, Some("a@x"));
        Ok(())
    })
    .await
    .expect("rows");
    assert_eq!(told(&db, 1, BIN, "Trash").await.expect("told"), [2]);
    assert!(told(&db, 1, INBOX, "INBOX").await.expect("told").is_empty());

    db.write(|tx| {
        ops::enqueue(
            tx,
            1,
            &ops::Op::MoveByMessageId {
                from: "INBOX".into(),
                to: "Trash".into(),
                message_id: "a@x".into(),
            },
        )
    })
    .await
    .expect("queue");
    assert!(told(&db, 1, BIN, "Trash").await.expect("told").is_empty());
}
