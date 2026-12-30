use chrono::{TimeZone, Utc};

use super::super::schedule::HOUR;
use super::super::store::{add_sender, set_enabled, set_times, Times};
use super::super::testing::{store, Mail, ME};
use super::*;

fn among(exchanged: Option<i64>) -> Option<(Computer, Option<i64>)> {
    Some((
        Computer {
            id: "pc".into(),
            name: "PC".into(),
        },
        exchanged,
    ))
}

fn write(conn: &mut Connection, work: impl FnOnce(&Transaction<'_>) -> Result<(), DbError>) {
    let tx = conn.transaction().expect("begin");
    work(&tx).expect("write");
    tx.commit().expect("commit");
}

fn say(conn: &mut Connection, key: &str, value: Value) {
    let mac = Computer {
        id: "mac".into(),
        name: "Studio".into(),
    };
    let key = key.to_string();
    write(conn, |tx| ledger::say(tx, &mac, 5, &key, value));
}

fn on(conn: &mut Connection, since: i64) {
    write(conn, |tx| {
        add_sender(tx, 1, "example.com")?;
        set_enabled(tx, 1, true, since)?;
        set_times(tx, 1, &Times::of(Some(24), vec![], Some(60)), since)
    });
}

fn settings(conn: &Connection) -> Settings {
    store::settings(conn, 1).expect("read").expect("account")
}

fn time(millis: i64) -> chrono::DateTime<Local> {
    Utc.timestamp_millis_opt(millis)
        .single()
        .expect("time")
        .with_timezone(&Local)
}

const START: i64 = 500_000 * HOUR;

#[test]
fn another_computer_counts_while_sync_is_on_and_it_clears_this_account() {
    let mut conn = store();
    say(
        &mut conn,
        "device/mac",
        json!({ "name": "Studio", "platform": "mac", "cleans": ["Me@Example.org"] }),
    );
    say(
        &mut conn,
        "device/old",
        json!({ "name": "Old", "platform": "mac", "cleans": [] }),
    );
    say(
        &mut conn,
        "device/pc",
        json!({ "name": "PC", "platform": "windows", "cleans": [ME] }),
    );
    // Written with another spelling of the address. It is this one that has to be written again.
    say(
        &mut conn,
        "cleaned/Me@Example.org",
        json!({ "at": 7, "device": "mac", "moved": [] }),
    );

    let known = Known::read(&conn, among(Some(3)).as_ref(), ME).expect("read");
    assert_eq!((known.me.as_str(), known.exchanged), ("pc", Some(3)));
    assert_eq!(known.others, ["mac"]);
    assert_eq!(known.names, ["Studio"]);
    assert!(known.has_company);
    assert_eq!(known.key, "cleaned/Me@Example.org");
    assert_eq!(known.cleaned.as_ref().map(|cleaned| cleaned.at), Some(7));

    let off = Known::read(&conn, None, ME).expect("read");
    assert!(off.others.is_empty() && !off.has_company);
    assert!(off.cleaned.is_some(), "what was moved is still known");
}

#[test]
fn a_run_is_due_after_the_last_one_on_any_computer() {
    let mut conn = store();
    on(&mut conn, START);
    let due_at = |conn: &Connection, now: i64| {
        let known = Known::read(conn, among(None).as_ref(), ME).expect("read");
        let settings = settings(conn);
        due(&settings, &known.standing(&settings, now), &time(now)).map(|due| due.at)
    };

    // Never run: from when it was switched on.
    assert_eq!(due_at(&conn, START + 1), Some(START + HOUR));

    write(&mut conn, |tx| {
        store::ran(tx, 1, START + HOUR + 2_000, 0, 0)
    });
    assert_eq!(due_at(&conn, START + HOUR + 3_000), Some(START + 2 * HOUR));

    say(
        &mut conn,
        &format!("cleaned/{ME}"),
        json!({ "at": START + 3 * HOUR + 1_000, "device": "mac", "moved": [] }),
    );
    assert_eq!(
        due_at(&conn, START + 3 * HOUR + 2_000),
        Some(START + 4 * HOUR)
    );
}

#[test]
fn after_a_failure_it_waits_and_after_six_it_waits_for_the_next_one() {
    let mut conn = store();
    on(&mut conn, START);
    let due_now = |conn: &Connection, now: i64| {
        let known = Known::default();
        let settings = settings(conn);
        due(&settings, &known.standing(&settings, now), &time(now)).expect("due")
    };

    let mut now = START + HOUR;
    for _ in 1..6 {
        write(&mut conn, |tx| store::failed(tx, 1, now, "no"));
        let next = due_now(&conn, now);
        assert_eq!(
            (next.at, next.not_before),
            (START + HOUR, now + 10 * MINUTE)
        );
        now = next.not_before;
    }
    write(&mut conn, |tx| store::failed(tx, 1, now, "no"));
    let next = due_now(&conn, now);
    assert_eq!((next.at, next.not_before), (now + HOUR, now + HOUR));
}

#[test]
fn the_page_says_who_does_it_and_when_it_is_next() {
    let mut conn = store();
    let page = |conn: &Connection, now: i64| {
        let known = Known::read(conn, among(None).as_ref(), ME).expect("read");
        status(settings(conn), &known, &time(now), false, false)
    };

    let off = page(&conn, START);
    assert_eq!(
        (off.enabled, off.next_run, off.last_run),
        (false, None, None)
    );
    assert_eq!(
        (off.hours, off.times.as_slice()),
        (Some(24), &[420, 1260][..])
    );

    on(&mut conn, START);
    write(&mut conn, |tx| store::ran(tx, 1, START + HOUR, 3, 0));
    let mine = page(&conn, START + HOUR);
    assert_eq!(mine.next_run, Some(START + 2 * HOUR));
    assert_eq!((mine.last_run_by, mine.last_moved), (None, 3));
    assert_eq!(mine.senders[0].reach, SenderReach::Domain);
    assert!(mine.helpers.is_empty());

    say(
        &mut conn,
        "device/mac",
        json!({ "name": "Studio", "cleans": [ME] }),
    );
    say(
        &mut conn,
        &format!("cleaned/{ME}"),
        json!({ "at": START + 2 * HOUR, "device": "mac", "moved": [] }),
    );
    let theirs = page(&conn, START + 2 * HOUR);
    assert_eq!(theirs.last_run, Some(START + 2 * HOUR));
    assert_eq!(theirs.last_run_by.as_deref(), Some("Studio"));
    assert_eq!(
        theirs.helpers,
        [AutoDeleteHelper {
            name: "Studio".into(),
            has_the_job: true
        }]
    );

    // It was here, whatever the table says of it.
    say(
        &mut conn,
        &format!("cleaned/{ME}"),
        json!({ "at": START + 2 * HOUR, "device": "pc", "moved": [] }),
    );
    assert_eq!(page(&conn, START + 2 * HOUR).last_run_by, None);

    write(&mut conn, |tx| {
        store::failed(tx, 1, START + 3 * HOUR, "No connection.")
    });
    let failing = page(&conn, START + 3 * HOUR);
    assert!(failing.is_retrying);
    assert_eq!(failing.next_run, Some(START + 3 * HOUR + 10 * MINUTE));
}

#[test]
fn the_menu_offers_each_sender_once_and_no_domain_that_is_everybodys() {
    let mut conn = store();
    write(&mut conn, |tx| add_sender(tx, 1, "example.net").map(|_| ()));
    for (id, from) in [
        (1, "News@Example.com"),
        (2, "news@example.com"),
        (3, "ada@gmail.com"),
        (4, "ads@example.net"),
        (5, "nobody"),
    ] {
        Mail {
            id,
            from,
            ..Mail::default()
        }
        .put(&conn);
    }

    let offered: Vec<_> = offer(&conn, &[1, 2, 3, 4, 5, 99])
        .expect("offer")
        .into_iter()
        .map(|offer| (offer.address, offer.domain, offer.is_listed))
        .collect();
    assert_eq!(
        offered,
        [
            ("news@example.com".into(), Some("example.com".into()), false),
            ("ada@gmail.com".into(), None, false),
            ("ads@example.net".into(), Some("example.net".into()), true),
        ]
    );
}

#[test]
fn a_gap_between_two_looks_is_a_sleep_and_a_clock_put_back_is_none() {
    assert!(!has_slept(START, START + MINUTE));
    assert!(has_slept(START, START + 3 * MINUTE));
    assert!(has_slept(START, START + 9 * HOUR));
    assert!(!has_slept(START, START - HOUR));
}

fn moved(conn: &mut Connection, id: i64, subject: &str, now: i64) -> Mark {
    let mail = Mail {
        id,
        subject,
        received: now / 1_000 - 60,
        ..Mail::default()
    };
    let entry = store::Entry {
        message_id: Some(format!("m{id}@example.com")),
        from_name: None,
        from: mail.from.into(),
        subject: subject.into(),
        received_at: mail.received,
        mailbox: "INBOX".into(),
        uid: 5,
        uid_validity: Some(77),
    };
    let mark = entry.mark();
    write(conn, |tx| {
        let numbers = store::note(tx, 1, now, &[entry])?;
        store::became(tx, &numbers, store::State::Moved)
    });
    mark
}

fn told(conn: &mut Connection) -> bool {
    let tx = conn.transaction().expect("begin");
    let among = among(None).expect("Sync is on");
    let told = tell(&tx, among, 1, |settings, standing, own| {
        let next = due(settings, standing, &clock::local()).map(|due| due.at);
        standing.untold(settings.enabled, own, settings.times.hours, next)
    })
    .expect("tell");
    tx.commit().expect("commit");
    told
}

fn cleaned(conn: &Connection) -> Option<Cleaned> {
    Known::read(conn, among(None).as_ref(), ME)
        .expect("read")
        .cleaned
}

/// Auto-Delete is off here, and was asked for a run. That word was lost: another has written the
/// item without having heard it.
#[test]
fn where_it_is_off_what_was_moved_is_told_until_it_is_there() {
    let mut conn = store();
    let now = millis();
    write(&mut conn, |tx| add_sender(tx, 1, "example.com").map(|_| ()));
    let mine = moved(&mut conn, 1, "Offer", now);
    assert!(!told(&mut conn), "there is nobody to tell");

    say(
        &mut conn,
        "device/mac",
        json!({ "name": "Studio", "cleans": [ME] }),
    );
    assert!(told(&mut conn));
    assert_eq!(cleaned(&conn).expect("said").at, 0);
    assert!(!told(&mut conn), "it is there");

    say(
        &mut conn,
        &format!("cleaned/{ME}"),
        json!({ "at": now, "device": "mac", "moved": [] }),
    );
    assert!(told(&mut conn));
    let said = cleaned(&conn).expect("said");
    assert_eq!((said.at, said.device.as_str()), (now, "mac"));
    assert_eq!(said.moved, [mine]);
}

/// The other's word came while mail was being moved here.
#[test]
fn what_was_heard_during_a_run_is_not_written_over() {
    let mut conn = store();
    let now = millis();
    on(&mut conn, now - 30 * HOUR);
    say(
        &mut conn,
        "device/mac",
        json!({ "name": "Studio", "cleans": [] }),
    );
    let mine = moved(&mut conn, 1, "Mine", now);
    write(&mut conn, |tx| store::ran(tx, 1, now, 1, 0));

    let theirs = Mark::of(
        Some("theirs"),
        "news@example.com",
        "Theirs",
        now / 1_000 - 30,
    );
    let mut item = Cleaned {
        at: now - HOUR,
        device: "pc".into(),
        moved: vec![theirs.clone()],
    };
    say(&mut conn, &format!("cleaned/{ME}"), item.write());

    write(&mut conn, |tx| {
        let among = among(None).expect("Sync is on");
        let said = tell(tx, among, 1, move |settings, standing, own| {
            standing.told_of_a_run(settings.enabled, now, 1, own, Some(24), None)
        })?;
        assert!(said);
        Ok(())
    });
    item.at = now;
    item.moved = vec![theirs, mine];
    assert_eq!(cleaned(&conn), Some(item));
}
