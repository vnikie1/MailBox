use super::super::testing::{store, ME};
use super::*;

fn write<T>(conn: &mut Connection, work: impl FnOnce(&Transaction<'_>) -> Result<T, DbError>) -> T {
    let tx = conn.transaction().expect("begin");
    let done = work(&tx).expect("write");
    tx.commit().expect("commit");
    done
}

fn read(conn: &Connection) -> Settings {
    settings(conn, 1).expect("read").expect("account")
}

#[test]
fn an_account_nobody_has_touched_is_off_and_as_the_app_comes() {
    let conn = store();
    let settings = read(&conn);

    assert!(!settings.enabled);
    assert_eq!(settings.times, Times::default());
    assert_eq!(
        (settings.address.as_str(), settings.last_run_at),
        (ME, None)
    );
    assert_eq!(all(&conn).expect("read"), [settings]);

    // An archive on this disk is no account for this.
    conn.execute("UPDATE account SET imap_host = NULL", [])
        .expect("local");
    assert!(all(&conn).expect("read").is_empty());
    assert_eq!(super::settings(&conn, 1).expect("read"), None);
}

#[test]
fn switching_it_on_starts_from_then_and_only_when_it_was_off() {
    let mut conn = store();
    write(&mut conn, |tx| set_enabled(tx, 1, true, 100));
    write(&mut conn, |tx| failed(tx, 1, 150, "no"));
    write(&mut conn, |tx| set_enabled(tx, 1, true, 200));
    assert_eq!(read(&conn).switched_on_at, Some(100));

    write(&mut conn, |tx| set_enabled(tx, 1, false, 300));
    assert!(!read(&conn).enabled);
    write(&mut conn, |tx| set_enabled(tx, 1, true, 400));
    let settings = read(&conn);
    assert_eq!((settings.switched_on_at, settings.failures), (Some(400), 0));
    assert_eq!(all(&conn).expect("read"), [settings]);

    // An account that is not looked at for mail is not cleared either.
    conn.execute("UPDATE account SET sync_enabled = 0", [])
        .expect("off");
    assert!(all(&conn).expect("read").is_empty());
}

#[test]
fn how_old_mail_may_be_does_not_put_the_next_run_off_and_other_times_do() {
    let mut conn = store();
    let hourly = Times::of(Some(24), vec![1260, 420, 420, 9_999], Some(60));
    assert_eq!(hourly.schedule.times, [420, 1260]);

    write(&mut conn, |tx| set_times(tx, 1, &hourly, 100));
    write(&mut conn, |tx| {
        set_times(tx, 1, &Times::of(None, vec![420, 1260], Some(60)), 200)
    });
    assert_eq!(read(&conn).changed_at, Some(100));
    assert_eq!(read(&conn).times.hours, None);

    write(&mut conn, |tx| {
        set_times(tx, 1, &Times::of(None, vec![420, 1260], None), 300)
    });
    assert_eq!(read(&conn).changed_at, Some(300));
}

#[test]
fn times_from_another_computer_are_read_with_care() {
    let read = |text: &str| Times::read(&serde_json::from_str(text).expect("json"));

    assert_eq!(
        read(r#"{"hours":72.0,"times":[1260,420],"every":60,"later":1}"#),
        Some(Times::of(Some(72), vec![420, 1260], Some(60)))
    );
    // Any age only where that is said.
    assert_eq!(
        read(r#"{"hours":null,"times":[]}"#).expect("times").hours,
        None
    );
    assert_eq!(read(r#"{"times":[]}"#).expect("times").hours, Some(24));
    for text in [
        r#"{"hours":0}"#,
        r#"{"hours":"24"}"#,
        r#"{"times":[1.5]}"#,
        r#"{"every":-5}"#,
        "7",
    ] {
        assert_eq!(read(text), None, "{text}");
    }
}

#[test]
fn a_seventh_failure_is_the_first_of_the_next_run() {
    let mut conn = store();
    for time in 1..=6 {
        write(&mut conn, |tx| failed(tx, 1, time, "No connection."));
    }
    assert_eq!(read(&conn).failures, 6);
    write(&mut conn, |tx| failed(tx, 1, 7, "No connection."));
    let settings = read(&conn);
    assert_eq!((settings.failures, settings.tried_at), (1, Some(7)));
    assert_eq!(settings.trouble.as_deref(), Some("No connection."));

    write(&mut conn, |tx| ran(tx, 1, 8, 3, 0));
    let settings = read(&conn);
    assert_eq!((settings.last_run_at, settings.last_moved), (Some(8), 3));
    assert_eq!((settings.failures, settings.trouble), (0, None));

    write(&mut conn, |tx| ran(tx, 1, 9, 3, 2));
    assert_eq!(
        read(&conn).trouble.as_deref(),
        Some("The mail server would not move 2 messages. They are tried again.")
    );
}

#[test]
fn removing_the_account_takes_its_lists_and_its_log_along() {
    let mut conn = store();
    let entry = Entry {
        message_id: None,
        from_name: None,
        from: "news@example.com".into(),
        subject: "Offers".into(),
        received_at: 1,
        mailbox: "INBOX".into(),
        uid: 7,
        uid_validity: Some(77),
    };
    write(&mut conn, |tx| {
        set_enabled(tx, 1, true, 1)?;
        add_sender(tx, 1, "example.com")?;
        put_keep(tx, 1, "order")?;
        note(tx, 1, 5, &[entry])
    });

    conn.execute("DELETE FROM account", []).expect("remove");
    for table in [
        "autodelete",
        "autodelete_sender",
        "autodelete_keep",
        "autodelete_log",
    ] {
        let left: i64 = conn
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .expect("count");
        assert_eq!(left, 0, "{table}");
    }
}
