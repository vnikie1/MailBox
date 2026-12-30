use super::super::store::{add_sender, note, put_keep, put_sender, settle, State};
use super::super::testing::{store, Mail, BIN, INBOX, LABEL, ME};
use super::super::turns::Mark;
use super::*;

/// A day after the first of the mail, in milliseconds.
const DAY: i64 = 86_400_000;

fn list(conn: &mut Connection, senders: &[&str], keep: &[&str]) {
    let tx = conn.transaction().expect("begin");
    for sender in senders {
        add_sender(&tx, 1, sender).expect("sender");
    }
    for word in keep {
        put_keep(&tx, 1, word).expect("word");
    }
    tx.commit().expect("commit");
}

fn look(conn: &Connection, cleaned: Option<&Cleaned>, cut_off: Option<i64>) -> Vec<Found> {
    let settings = store::settings(conn, 1).expect("read").expect("account");
    find(conn, &settings, cleaned, cut_off).expect("find")
}

/// What was found: the message, and why it stays.
fn found(conn: &Connection, cut_off: Option<i64>) -> Vec<(i64, Option<Stays>)> {
    look(conn, None, cut_off)
        .into_iter()
        .map(|found| (found.id, found.stays))
        .collect()
}

#[test]
fn it_looks_in_the_mailboxes_mail_is_kept_in_and_in_no_other() {
    let mut conn = store();
    list(&mut conn, &["example.com"], &[]);
    for id in 1..=10 {
        Mail {
            id,
            mailbox: id,
            received: 100 - id,
            ..Mail::default()
        }
        .put(&conn);
    }

    // The Inbox, the archive, and a mailbox of the user's own.
    assert_eq!(
        found(&conn, None),
        [(INBOX, None), (6, None), (LABEL, None)]
    );
}

#[test]
fn only_mail_that_is_new_enough_and_from_a_listed_sender_goes() {
    let mut conn = store();
    list(&mut conn, &["news@example.com"], &[]);
    let cut_off = 1_000;
    for (id, from, received) in [
        (1, "news@example.com", cut_off),
        (2, "news@example.com", cut_off - 1),
        (3, "News@Example.com", cut_off + 5),
        (4, "ada@example.com", cut_off + 5),
        (5, "news@example.com.example.net", cut_off + 5),
    ] {
        Mail {
            id,
            from,
            received,
            ..Mail::default()
        }
        .put(&conn);
    }

    assert_eq!(found(&conn, Some(cut_off * 1_000)), [(3, None), (1, None)]);
    // With nobody in the list nothing goes, however old it may be.
    conn.execute("DELETE FROM autodelete_sender", [])
        .expect("empty");
    assert!(found(&conn, None).is_empty());
}

#[test]
fn flagged_mail_and_mail_with_a_reminder_stay_whoever_sent_it() {
    let mut conn = store();
    list(&mut conn, &["example.com"], &["order"]);
    let tx = conn.transaction().expect("begin");
    put_sender(&tx, 1, "example.com", true).expect("sender");
    tx.commit().expect("commit");

    Mail {
        id: 1,
        flagged: true,
        received: 9,
        ..Mail::default()
    }
    .put(&conn);
    Mail {
        id: 2,
        received: 8,
        ..Mail::default()
    }
    .put(&conn);
    conn.execute("UPDATE message SET snooze_until = 5 WHERE id = 2", [])
        .expect("reminder");
    // On its way somewhere: the user has just moved it.
    Mail {
        id: 3,
        received: 7,
        ..Mail::default()
    }
    .put(&conn);
    conn.execute("UPDATE message SET uid = -3 WHERE id = 3", [])
        .expect("moved");

    assert_eq!(
        found(&conn, None),
        [(1, Some(Stays::Flagged)), (2, Some(Stays::Reminder))]
    );
}

#[test]
fn a_message_stays_after_its_reminder_has_come_and_the_others_are_told() {
    let mut conn = store();
    list(&mut conn, &["example.com"], &[]);
    for (id, from, received) in [
        (1, "a@example.com", 90),
        (2, "a@example.com", 80),
        (3, "ada@example.org", 70),
        (4, "a@example.com", 60),
    ] {
        Mail {
            id,
            from,
            received,
            ..Mail::default()
        }
        .put(&conn);
    }
    conn.execute_batch(
        "UPDATE message SET snooze_until = 5 WHERE id IN (1, 3);
         UPDATE message SET snooze_until = 500 WHERE id = 2;",
    )
    .expect("reminders");

    // The first and the third come due.
    let tx = conn.transaction().expect("begin");
    let woken = crate::rules::vip::wake_due(&tx, 100).expect("wake");
    store::reminded(&tx, &woken, 100_000).expect("note");
    tx.commit().expect("commit");

    let reminder = Some(Stays::Reminder);
    assert_eq!(
        found(&conn, None),
        [(1, reminder), (2, reminder), (4, None)]
    );

    // Nobody is told of mail that would not go anyway.
    let settings = store::settings(&conn, 1).expect("read").expect("account");
    let told = reminders(&conn, &settings, None).expect("reminders");
    let mark = |id: i64, date| {
        let message_id = format!("m{id}@example.com");
        Mark::of(Some(&message_id), "a@example.com", "Offers", date)
    };
    assert_eq!(told, [mark(1, 90), mark(2, 80)]);
    assert_eq!(
        reminders(&conn, &settings, Some(85_000))
            .expect("reminders")
            .len(),
        1
    );
    assert!(store::activity(&conn, 1, 100).expect("log").is_empty());
}

#[test]
fn a_word_in_the_subject_keeps_mail_unless_its_sender_goes_regardless() {
    let mut conn = store();
    list(
        &mut conn,
        &["example.com", "ads.example.net"],
        &["your order", "rechnung"],
    );
    let tx = conn.transaction().expect("begin");
    put_sender(&tx, 1, "ads.example.net", true).expect("sender");
    tx.commit().expect("commit");

    for (id, from, subject) in [
        (1, "a@example.com", "Re: YOUR   ORDER has shipped"),
        (2, "a@example.com", "Your orders"),
        (3, "a@example.com", "Jahresrechnung"),
        (4, "a@example.com", "In order"),
        (5, "a@ads.example.net", "Your order"),
    ] {
        Mail {
            id,
            from,
            subject,
            received: 100 - id,
            ..Mail::default()
        }
        .put(&conn);
    }

    let kept = Some(Stays::KeepWord);
    assert_eq!(
        found(&conn, None),
        [(1, kept), (2, kept), (3, kept), (4, None), (5, None)]
    );
}

#[test]
fn ones_own_mail_goes_only_when_that_very_address_is_listed() {
    let mut conn = store();
    list(&mut conn, &["example.org", "*@example.org"], &[]);
    Mail {
        from: ME,
        ..Mail::default()
    }
    .put(&conn);
    Mail {
        id: 2,
        from: "ada@example.org",
        ..Mail::default()
    }
    .put(&conn);
    assert_eq!(found(&conn, None), [(2, None)]);

    list(&mut conn, &[ME], &[]);
    assert_eq!(found(&conn, None).len(), 2);
}

#[test]
fn a_message_under_several_labels_goes_once_and_a_flag_on_one_keeps_all() {
    let mut conn = store();
    list(&mut conn, &["example.com"], &[]);
    for (id, mailbox, gm_msgid, flagged) in [
        (1, LABEL, "one", false),
        (2, INBOX, "one", false),
        (3, INBOX, "two", false),
        (4, LABEL, "two", true),
        // Flagged in a mailbox nobody looks in.
        (5, INBOX, "three", false),
        (6, 10, "three", true),
    ] {
        Mail {
            id,
            mailbox,
            flagged,
            gm_msgid: Some(gm_msgid),
            received: 100 - id,
            ..Mail::default()
        }
        .put(&conn);
    }

    assert_eq!(
        found(&conn, None),
        [
            (2, None),
            (3, Some(Stays::Flagged)),
            (5, Some(Stays::Flagged))
        ]
    );
}

/// Notes a message as asked for, and what became of it.
fn log(conn: &mut Connection, id: i64, state: State) {
    let entry = look(conn, None, None)
        .into_iter()
        .find(|found| found.id == id)
        .expect("found")
        .entry;
    let tx = conn.transaction().expect("begin");
    let numbers = note(&tx, 1, 5, &[entry]).expect("note");
    store::became(&tx, &numbers, state).expect("became");
    tx.commit().expect("commit");
}

#[test]
fn what_the_user_took_back_out_of_the_bin_is_left_alone() {
    let mut conn = store();
    list(&mut conn, &["example.com"], &[]);
    for id in [1, 2] {
        Mail {
            id,
            received: 100 - id,
            ..Mail::default()
        }
        .put(&conn);
    }
    log(&mut conn, 1, State::Moved);

    // Back in another mailbox, under another number.
    conn.execute(
        "UPDATE message SET mailbox_id = ?1, uid = 900 WHERE id = 1",
        [LABEL],
    )
    .expect("taken back");
    assert_eq!(found(&conn, None), [(1, Some(Stays::TakenBack)), (2, None)]);

    // Moved by another computer, which has said so.
    let cleaned = Cleaned {
        at: 0,
        device: "mac".into(),
        moved: vec![Mark::of(
            Some("m2@example.com"),
            "news@example.com",
            "Offers",
            1,
        )],
    };
    let stays: Vec<_> = look(&conn, Some(&cleaned), None)
        .into_iter()
        .map(|found| found.stays)
        .collect();
    assert_eq!(stays, [Some(Stays::TakenBack); 2]);
}

#[test]
fn what_the_server_refused_is_tried_again_however_old_it_is() {
    let mut conn = store();
    list(&mut conn, &["example.com"], &[]);
    for id in [1, 2] {
        Mail {
            id,
            ..Mail::default()
        }
        .put(&conn);
    }
    assert!(found(&conn, Some(DAY)).is_empty());

    log(&mut conn, 1, State::Refused);
    assert_eq!(found(&conn, Some(DAY)), [(1, None)]);
}

#[test]
fn a_lost_answer_is_settled_by_whether_the_message_is_still_there() {
    let mut conn = store();
    list(&mut conn, &["example.com"], &[]);
    for id in [1, 2, 3] {
        Mail {
            id,
            received: 100 - id,
            ..Mail::default()
        }
        .put(&conn);
        log(&mut conn, id, State::Moving);
    }
    // The first did go, and has been read back from the Bin. The third is under another number,
    // because the user has taken it back.
    conn.execute("UPDATE message SET mailbox_id = ?1 WHERE id = 1", [BIN])
        .expect("gone");
    conn.execute("UPDATE message SET uid = 950 WHERE id = 3", [])
        .expect("back");

    let tx = conn.transaction().expect("begin");
    settle(&tx, 1).expect("settle");
    tx.commit().expect("commit");

    let states: Vec<String> = conn
        .prepare("SELECT state FROM autodelete_log ORDER BY id")
        .expect("prepare")
        .query_map([], |row| row.get(0))
        .expect("query")
        .collect::<rusqlite::Result<_>>()
        .expect("states");
    assert_eq!(states, ["moved", "refused", "moved"]);
    assert_eq!(found(&conn, None), [(2, None), (3, Some(Stays::TakenBack))]);
}

#[test]
fn an_account_without_a_bin_has_none_and_no_other_mailbox_is_taken_for_it() {
    let conn = store();
    assert_eq!(
        bin(&conn, 1).expect("read").map(|bin| bin.mailbox_id),
        Some(BIN)
    );

    // "Old/Deleted Items" is still there, and has only the name.
    conn.execute("UPDATE mailbox SET role = NULL WHERE id = ?1", [BIN])
        .expect("no bin");
    assert_eq!(bin(&conn, 1).expect("read"), None);
}
