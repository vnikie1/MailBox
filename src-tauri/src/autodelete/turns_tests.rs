use super::*;

const ME: &str = "b";

fn mark(id: Option<&str>, subject: &str, date: i64) -> Mark {
    Mark::of(id, "news@example.com", subject, date)
}

fn cleaned(at: i64, device: &str) -> Cleaned {
    Cleaned {
        at,
        device: device.into(),
        moved: Vec::new(),
    }
}

/// Two computers, this one switched on long ago.
fn standing<'a>(others: &'a [String], cleaned: Option<&'a Cleaned>, now: i64) -> Standing<'a> {
    Standing {
        me: ME,
        others,
        has_company: !others.is_empty(),
        cleaned,
        own_last: None,
        switched_on: 0,
        now,
    }
}

const NOON: i64 = 1_000 * HOUR;

#[test]
fn a_mark_is_the_one_in_the_format() {
    // The example in docs/settings-format.md, which the Mac app's tests have too.
    let mark = Mark::of(
        Some("<offer-1@news.example.com>"),
        "News@Example.com",
        "Große ÄNDERUNG:\r\n\t50 % off",
        1_798_498_800,
    );
    let written = json!({
        "id": "57113c5c42ec0376",
        "from": "4a17202c0f720ed0",
        "subject": "239b26347845f8af",
        "date": 1_798_498_800,
    });
    assert_eq!(mark.write(), written);
    assert_eq!(Mark::read(&written), Some(mark));

    // Stored without its brackets it is the same, and without a subject it is that of nothing.
    let bare = Mark::of(Some("offer-1@news.example.com"), "", "  ", 0);
    assert_eq!(bare.id.as_deref(), Some("57113c5c42ec0376"));
    assert_eq!(bare.subject, "e3b0c44298fc1c14");
    assert_eq!(Mark::of(Some("<>"), "", "", 0).id, None);
}

#[test]
fn an_item_is_read_as_it_was_written_and_one_with_more_in_it_too() {
    let item = Cleaned {
        moved: vec![mark(Some("a"), "One", 5), mark(None, "Two", 6)],
        ..cleaned(NOON, "mac")
    };
    assert_eq!(Cleaned::read(&item.write()), Some(item.clone()));

    let mut newer = item.write();
    newer["later"] = json!(true);
    newer["moved"][0]["also"] = json!(1);
    newer["moved"][1] = json!("no mark");
    let read = Cleaned::read(&newer).expect("read");
    assert_eq!(read.moved, item.moved[..1]);

    assert_eq!(Cleaned::read(&json!({ "at": 5 })), None);
}

#[test]
fn a_message_is_known_again_by_its_id_and_something_else() {
    let moved = Moved::new([mark(Some("a"), "Offer", 100), mark(None, "Plain", 200)]);

    assert!(moved.has(&mark(Some("a"), "Offer", 100)));
    // Taken back by a mail app that gave it another date, or read by one that spells its subject
    // in another way.
    assert!(moved.has(&mark(Some("a"), "Offer", 999)));
    assert!(moved.has(&mark(Some("a"), "0ffer", 100)));
    // A sender that gives everything the same id.
    assert!(!moved.has(&mark(Some("a"), "Another", 999)));

    assert!(moved.has(&mark(None, "Plain", 200)));
    assert!(!moved.has(&mark(None, "Plain", 201)));
    assert!(!moved.has(&mark(None, "Offer", 100)));
}

#[test]
fn alone_there_are_no_turns_and_nothing_to_say() {
    let old = cleaned(NOON - 100 * HOUR, "mac");
    let alone = Standing {
        own_last: Some(NOON - HOUR),
        ..standing(&[], Some(&old), NOON)
    };

    assert_eq!(alone.turn(NOON), Turn::Mine);
    assert!(!alone.has_to_speak_up(None));
    assert!(!alone.is_worth_saying(5, None));
    assert_eq!(
        alone.completed(&[mark(Some("a"), "x", NOON / 1_000)], Some(24)),
        None
    );
    assert_eq!(alone.last_run(), Some(NOON - HOUR));
}

#[test]
fn the_only_one_tells_what_it_moved_where_there_is_another_computer() {
    let own = [mark(Some("own"), "a", NOON / 1_000 - 60)];
    let day = Some(24);
    let soon = Some(NOON + HOUR);
    let told = |company: bool| {
        Standing {
            has_company: company,
            own_last: Some(NOON - HOUR),
            ..standing(&[], None, NOON)
        }
        .told_of_a_run(true, NOON, 1, &own, day, soon)
    };

    // Somebody may ask the other for a run, and it has to know what was moved here.
    let (said, time) = told(true).expect("told");
    assert_eq!(
        (said.at, said.device.as_str(), time),
        (NOON, ME, Some(NOON))
    );
    assert_eq!(said.moved.len(), 1);
    assert_eq!(told(false), None, "there is nobody to tell");

    // One that moved nothing says nothing, however long ago the last word was.
    let old = cleaned(NOON - 100 * HOUR, ME);
    let here = Standing {
        has_company: true,
        own_last: Some(NOON - HOUR),
        ..standing(&[], Some(&old), NOON)
    };
    assert_eq!(here.told_of_a_run(true, NOON, 0, &[], day, soon), None);
    assert_eq!(here.untold(true, &[], day, None), None);
    assert_eq!(here.turn(NOON), Turn::Mine);
}

#[test]
fn what_was_moved_and_not_told_is_told_later() {
    let own = [mark(Some("own"), "a", NOON / 1_000 - 60)];
    let day = Some(24);
    let others = ["mac".to_string()];
    let theirs = cleaned(NOON - HOUR / 2, "mac");

    // Where it is on and where it is off, and what the item says of when stays.
    for enabled in [true, false] {
        let here = standing(&others, Some(&theirs), NOON);
        let (said, time) = here.untold(enabled, &own, day, None).expect("told");
        assert_eq!(
            (said.at, said.device.as_str(), time),
            (theirs.at, "mac", None)
        );
        assert_eq!(said.moved, own);
        let heard = standing(&others, Some(&said), NOON);
        assert_eq!(
            heard.untold(enabled, &own, day, None),
            None,
            "once is enough"
        );
    }

    // From before there was another computer, which does not clear this account by itself.
    let before = |enabled: bool, own: &[Mark]| {
        Standing {
            has_company: true,
            own_last: Some(NOON - HOUR),
            ..standing(&[], None, NOON)
        }
        .untold(enabled, own, day, None)
        .map(|(said, time)| (said.at, said.moved.len(), time))
    };
    assert_eq!(
        before(true, &own),
        Some((NOON - HOUR, 1, Some(NOON - HOUR)))
    );
    assert_eq!(before(false, &own), Some((0, 1, None)));
    assert_eq!(before(true, &[]), None);
    assert_eq!(before(false, &[]), None);
}

#[test]
fn a_run_another_has_made_since_is_right_about_when() {
    let others = ["mac".to_string()];
    let own = [mark(Some("own"), "a", NOON / 1_000 - 60)];
    let since = cleaned(NOON + MINUTE, "mac");
    let here = standing(&others, Some(&since), NOON + 2 * MINUTE);

    let (said, time) = here
        .told_of_a_run(true, NOON, 1, &own, Some(24), None)
        .expect("told");
    assert_eq!(
        (said.at, said.device.as_str(), time),
        (since.at, "mac", None)
    );
    assert_eq!(said.moved, own);
}

#[test]
fn of_two_items_the_later_is_right_about_when_and_both_about_what_was_moved() {
    let now = NOON / 1_000;
    let day = 24 * 3_600;
    let with = |at: i64, moved: Vec<Mark>| {
        Cleaned {
            moved,
            ..cleaned(at, "mac")
        }
        .write()
    };
    let (a, b) = (mark(Some("a"), "x", now - 60), mark(None, "y", now - 90));
    let old = mark(Some("old"), "z", now - day - 7_200);
    let right = with(NOON - HOUR / 2, vec![a.clone()]);
    let wrong = with(NOON - 5 * HOUR, vec![a.clone(), b.clone(), old.clone()]);

    let both =
        with_what_others_moved(&right, std::slice::from_ref(&wrong), Some(24), NOON).expect("more");
    let read = Cleaned::read(&both).expect("an item");
    assert_eq!(read.at, NOON - HOUR / 2);
    // Not the one that is too old for any run, or it would come back whenever it was left out.
    assert_eq!(read.moved, [a.clone(), b.clone()]);

    // And that is all there is to say.
    let again = [right.clone(), wrong.clone(), both.clone()];
    assert_eq!(with_what_others_moved(&both, &again, Some(24), NOON), None);
    assert_eq!(with_what_others_moved(&right, &[], Some(24), NOON), None);
    assert_eq!(
        with_what_others_moved(&right, &[json!(5)], Some(24), NOON),
        None
    );
    assert_eq!(
        with_what_others_moved(&json!(5), std::slice::from_ref(&wrong), Some(24), NOON),
        None
    );

    // With mail of any age it is one of the newest thousand.
    let any = with_what_others_moved(&right, &[wrong], None, NOON).expect("more");
    assert_eq!(Cleaned::read(&any).expect("an item").moved, [a, b, old]);
}

#[test]
fn the_one_that_ran_last_goes_on_and_the_other_waits_until_it_is_silent() {
    let others = ["mac".to_string()];

    let mine = cleaned(NOON - HOUR, ME);
    assert_eq!(standing(&others, Some(&mine), NOON).turn(NOON), Turn::Mine);

    // The Mac has the job. Every minute after the run was due, until it is taken over.
    let last = NOON - HOUR + 19_000;
    let theirs = cleaned(last, "mac");
    let turn = |now: i64| standing(&others, Some(&theirs), now).turn(NOON);
    assert_eq!(turn(NOON), Turn::Theirs);
    assert_eq!(turn(NOON + 9 * MINUTE), Turn::Theirs);
    // Ten minutes late, and not yet 70 minutes silent.
    assert_eq!(turn(NOON + 10 * MINUTE), Turn::Theirs);
    assert_eq!(turn(NOON + 11 * MINUTE), Turn::TakeOver);
}

#[test]
fn a_short_interval_does_not_make_a_takeover() {
    let others = ["mac".to_string()];
    // Every five minutes, and the Mac says so once an hour. Due long ago, by what is known here.
    let theirs = cleaned(NOON, "mac");
    for minutes in 0..70 {
        let now = NOON + minutes * MINUTE;
        let turn = standing(&others, Some(&theirs), now).turn(NOON + 5 * MINUTE);
        assert_eq!(turn, Turn::Theirs, "after {minutes} minutes");
    }
}

#[test]
fn one_that_was_just_switched_on_takes_no_job() {
    let others = ["mac".to_string()];
    let old = cleaned(NOON - 500 * HOUR, "mac");
    let at = |now: i64| {
        Standing {
            switched_on: NOON,
            ..standing(&others, Some(&old), now)
        }
        .turn(NOON - 400 * HOUR)
    };

    assert_eq!(at(NOON + 29 * MINUTE), Turn::Theirs);
    assert_eq!(at(NOON + 30 * MINUTE), Turn::TakeOver);
}

#[test]
fn where_nobody_has_it_the_smaller_id_is_first() {
    // The one that ran last does not clear this account any more.
    let gone = cleaned(NOON - HOUR, "gone");
    for item in [None, Some(&gone)] {
        let turn = |others: &[String], minutes: i64| {
            standing(others, item, NOON + minutes * MINUTE).turn(NOON)
        };

        assert_eq!(turn(&["c".into()], 9), Turn::Theirs);
        assert_eq!(turn(&["c".into()], 10), Turn::TakeOver);
        assert_eq!(turn(&["a".into(), "c".into()], 19), Turn::Theirs);
        assert_eq!(turn(&["a".into(), "c".into()], 20), Turn::TakeOver);
    }
}

#[test]
fn a_run_from_the_future_is_not_believed() {
    let others = ["mac".to_string()];
    let ahead = cleaned(NOON + 11 * MINUTE, "mac");
    let standing = Standing {
        own_last: Some(NOON - HOUR),
        ..standing(&others, Some(&ahead), NOON)
    };

    assert_eq!(standing.last_run(), Some(NOON - HOUR));
    assert_eq!(standing.holder(), None);
    assert!(standing.has_to_speak_up(Some(NOON)));
}

#[test]
fn one_that_was_alone_speaks_up_and_one_that_was_not_keeps_quiet() {
    let others = ["mac".to_string()];
    let speaks = |own_last: Option<i64>, item: Option<&Cleaned>| {
        Standing {
            own_last,
            ..standing(&others, item, NOON)
        }
        .has_to_speak_up(Some(NOON))
    };

    assert!(speaks(Some(NOON - HOUR), None));
    assert!(speaks(
        Some(NOON - HOUR),
        Some(&cleaned(NOON - 50 * HOUR, ME))
    ));
    assert!(!speaks(None, None));
    assert!(!speaks(
        Some(NOON - HOUR),
        Some(&cleaned(NOON - 2 * HOUR, "mac"))
    ));
}

/// It ran every hour alone, and the last of these runs moved nothing. Then it is switched on on
/// another, which knows only of the one before. Found with the user's own accounts: 59 minutes and
/// 43 seconds between two runs.
#[test]
fn one_that_has_the_job_tells_of_a_run_that_moved_nothing_before_it_seems_gone() {
    let others = ["mac".to_string()];
    let word = NOON - 80 * MINUTE;
    let tells = |device: &str, ran: i64, every: i64| {
        let item = cleaned(word, device);
        Standing {
            own_last: Some(ran),
            ..standing(&others, Some(&item), NOON)
        }
        .untold(true, &[], Some(24), Some(ran + every * MINUTE))
        .map(|(said, time)| (said.at, said.device, time))
    };

    let ran = word + 59 * MINUTE + 43_000;
    assert_eq!(tells(ME, ran, 60), Some((ran, ME.to_string(), Some(ran))));
    // It would have taken the job: this is what the other sees without the word.
    let heard = [ME.to_string()];
    let item = cleaned(word, ME);
    let other = Standing {
        me: "mac",
        ..standing(&heard, Some(&item), NOON)
    };
    assert_eq!(other.turn(word + 60 * MINUTE), Turn::TakeOver);

    // The word is of that run, or of a later one.
    assert_eq!(tells(ME, word, 60), None);
    assert_eq!(tells(ME, word - MINUTE, 60), None);
    // Another has the job, and is right about when.
    assert_eq!(tells("mac", ran, 60), None);
    // Every fifteen minutes: the next run comes before anybody would wonder.
    for later in [15, 45] {
        assert_eq!(tells(ME, word + later * MINUTE, 15), None);
    }
}

#[test]
fn a_run_is_said_when_it_matters_and_once_an_hour() {
    let others = ["mac".to_string()];
    let worth = |item: Option<&Cleaned>, moved: usize, next: i64| {
        standing(&others, item, NOON).is_worth_saying(moved, Some(next))
    };

    // Every hour: the next run is an hour from now, and the item two hours old by then. It is not
    // quite an hour old yet, and leaving it would have the Mac take over eleven minutes later.
    let an_hour_ago = cleaned(NOON - HOUR + 19_000, ME);
    assert!(worth(Some(&an_hour_ago), 0, NOON + HOUR));

    // Every five minutes.
    let recent = cleaned(NOON - 20 * MINUTE, ME);
    assert!(!worth(Some(&recent), 0, NOON + 5 * MINUTE));
    assert!(worth(Some(&recent), 1, NOON + 5 * MINUTE));
    assert!(worth(
        Some(&cleaned(NOON - 56 * MINUTE, ME)),
        0,
        NOON + 5 * MINUTE
    ));

    // Just taken over, or never said.
    assert!(worth(
        Some(&cleaned(NOON - MINUTE, "mac")),
        0,
        NOON + 5 * MINUTE
    ));
    assert!(worth(None, 0, NOON + 5 * MINUTE));
}

#[test]
fn what_two_computers_moved_is_put_together_and_does_not_go_back_and_forth() {
    let others = ["mac".to_string()];
    let day = 24 * 3_600;
    let now = NOON / 1_000;
    let theirs = Cleaned {
        moved: vec![
            mark(Some("theirs"), "a", now - 60),
            mark(Some("old"), "b", now - 3 * day),
        ],
        ..cleaned(NOON - HOUR, "mac")
    };
    let own = [
        mark(Some("own"), "c", now - 120),
        mark(Some("theirs"), "a", now - 60),
        // Older than anything a run could still clear, and not yet a day older than that.
        mark(Some("late"), "d", now - day - 7_200),
    ];
    let here = standing(&others, Some(&theirs), NOON);

    let said = here.after_a_run(NOON, &own, Some(24));
    assert_eq!((said.at, said.device.as_str()), (NOON, ME));
    assert_eq!(said.moved, [own[1].clone(), own[0].clone()]);

    // Found without something moved here: added, and nothing else is changed.
    let added = here.completed(&own, Some(24)).expect("something to add");
    assert_eq!((added.at, added.device.as_str()), (theirs.at, "mac"));
    assert_eq!(added.moved.len(), 2);
    assert_eq!(
        standing(&others, Some(&added), NOON).completed(&own, Some(24)),
        None
    );

    // One that is there already stays for a day after it could be added.
    let lingering = Cleaned {
        moved: vec![own[2].clone()],
        ..theirs.clone()
    };
    let here = standing(&others, Some(&lingering), NOON);
    assert_eq!(
        here.after_a_run(NOON, &[], Some(24)).moved,
        [own[2].clone()]
    );
}

#[test]
fn with_mail_of_any_age_the_newest_thousand_are_kept() {
    let others = ["mac".to_string()];
    let own: Vec<Mark> = (0..1_500)
        .map(|n| mark(Some(&format!("m{n}")), "x", n))
        .collect();
    let item = cleaned(NOON, "mac");
    let said = standing(&others, Some(&item), NOON).after_a_run(NOON, &own, None);

    assert_eq!(said.moved.len(), 1_000);
    assert_eq!(said.moved.first(), own.last());
    assert_eq!(said.moved.last(), Some(&own[500]));
    // The older ones are not added again and again.
    assert_eq!(
        standing(&others, Some(&said), NOON).completed(&own, None),
        None
    );
}

/// Two computers and a mailbox between them, minute by minute for days: whoever is open looks,
/// and what counts is that a time is never missed for long and hardly ever done twice.
#[test]
fn over_days_with_computers_that_come_and_go_it_is_done_and_done_once() {
    use chrono::{TimeZone, Utc};
    use rand::{Rng, SeedableRng};

    use crate::autodelete::schedule::Schedule;

    struct Computer {
        id: &'static str,
        /// Minutes until it is opened or closed.
        until: i64,
        open: bool,
        own_last: Option<i64>,
        /// What it last read, and when.
        known: Option<Cleaned>,
        exchanged: i64,
    }

    let schedules = [
        (vec![420, 1260], Some(60)),
        (vec![], Some(5)),
        (vec![], Some(40)),
        (vec![], Some(720)),
        (vec![420, 1260], None),
    ];

    for (which, (times, every)) in schedules.into_iter().enumerate() {
        let schedule = Schedule { times, every };
        let longest = schedule.every.map(|every| every * MINUTE);

        for seed in 0..40 {
            for is_always_open in [true, false] {
                let mut dice = rand::rngs::StdRng::seed_from_u64(seed * 10 + which as u64);
                let start = 20_000 * 24 * HOUR;
                let mut kept: Option<Cleaned> = None;
                let mut computers = ["a", ME].map(|id| Computer {
                    id,
                    until: if is_always_open {
                        i64::MAX
                    } else {
                        dice.gen_range(1..600)
                    },
                    open: true,
                    own_last: None,
                    known: None,
                    exchanged: start - HOUR,
                });
                let mut runs: Vec<(i64, &str)> = Vec::new();

                for minute in 0..4 * 24 * 60 {
                    let now = start + minute * MINUTE + dice.gen_range(0..20_000);
                    for computer in &mut computers {
                        computer.until -= 1;
                        if computer.until <= 0 {
                            computer.open = !computer.open;
                            computer.until = dice.gen_range(1..600);
                        }
                        if !computer.open {
                            continue;
                        }

                        if now - computer.exchanged >= 15 * MINUTE {
                            computer.known = kept.clone();
                            computer.exchanged = now;
                        }
                        let others = [if computer.id == "a" { ME } else { "a" }.to_string()];
                        let own_last = computer.own_last;
                        let look = |known: Option<&Cleaned>| {
                            let standing = Standing {
                                me: computer.id,
                                others: &others,
                                has_company: true,
                                cleaned: known,
                                own_last,
                                switched_on: start,
                                now,
                            };
                            let since = standing.last_run().unwrap_or(start);
                            let clock = Utc.timestamp_millis_opt(now).single().expect("time");
                            schedule
                                .next(since, &clock)
                                .is_some_and(|due| due <= now && standing.turn(due) != Turn::Theirs)
                        };

                        if !look(computer.known.as_ref()) {
                            continue;
                        }
                        if now - computer.exchanged > FRESH {
                            computer.known = kept.clone();
                            computer.exchanged = now;
                            if !look(computer.known.as_ref()) {
                                continue;
                            }
                        }

                        runs.push((now, computer.id));
                        computer.own_last = Some(now);
                        let standing = Standing {
                            me: computer.id,
                            others: &others,
                            has_company: true,
                            cleaned: computer.known.as_ref(),
                            own_last: None,
                            switched_on: start,
                            now,
                        };
                        let clock = Utc.timestamp_millis_opt(now).single().expect("time");
                        if standing.is_worth_saying(0, schedule.next(now, &clock)) {
                            let said = standing.after_a_run(now, &[], Some(24));
                            kept = Some(said.clone());
                            computer.known = Some(said);
                            computer.exchanged = now;
                        }
                    }
                }

                assert!(runs.len() > 4, "{schedule:?} {seed}");
                let changes = runs.windows(2).filter(|two| two[0].1 != two[1].1).count();
                // Two that ran for the same time.
                let doubled = runs
                    .windows(2)
                    .filter(|two| two[0].1 != two[1].1 && two[1].0 - two[0].0 < 5 * MINUTE)
                    .count();
                if is_always_open {
                    assert_eq!(changes, 0, "{schedule:?} {seed}: {runs:?}");
                    if let Some(longest) = longest {
                        let gap = runs.windows(2).map(|two| two[1].0 - two[0].0).max();
                        assert!(
                            gap <= Some(longest + 2 * MINUTE),
                            "{schedule:?} {seed}: {gap:?}"
                        );
                    }
                } else {
                    assert!(doubled <= 1, "{schedule:?} {seed}: {doubled} times");
                }
            }
        }
    }
}

#[test]
fn a_run_asked_for_where_it_is_off_says_what_it_moved_and_nothing_of_when() {
    let others = ["mac".to_string()];
    let own = [mark(Some("own"), "a", NOON / 1_000 - 60)];

    // The Mac has been off for three days. It has to look back over all of them.
    let old = cleaned(NOON - 72 * HOUR, "mac");
    let aside = standing(&others, Some(&old), NOON)
        .after_a_run_aside(&own, Some(24))
        .expect("something to say");
    assert_eq!((aside.at, aside.device.as_str()), (old.at, "mac"));
    assert_eq!(aside.moved, own);

    // Nobody has said anything yet.
    let first = standing(&others, None, NOON)
        .after_a_run_aside(&own, Some(24))
        .expect("something to say");
    assert_eq!((first.at, first.device.as_str()), (0, ME));
    assert_eq!(
        standing(&others, None, NOON).after_a_run_aside(&[], Some(24)),
        None
    );
    assert_eq!(
        standing(&[], Some(&old), NOON).after_a_run_aside(&own, Some(24)),
        None
    );
}

#[test]
fn a_time_of_nought_is_no_run() {
    let others = ["mac".to_string()];
    let item = Cleaned {
        moved: vec![mark(Some("a"), "x", NOON / 1_000)],
        ..cleaned(0, ME)
    };
    let here = Standing {
        own_last: Some(NOON - HOUR),
        ..standing(&others, Some(&item), NOON)
    };

    assert_eq!(here.last_run(), Some(NOON - HOUR));
    assert_eq!(here.holder(), None);
    assert!(here.has_to_speak_up(Some(NOON)));
    assert!(here.is_worth_saying(0, Some(NOON + 5 * MINUTE)));
    // Older than a run could clear, which is what it says even though 0 is long ago.
    let old = [mark(Some("old"), "y", NOON / 1_000 - 30 * 3_600)];
    assert_eq!(here.completed(&old, Some(24)), None);
    assert_eq!(here.after_a_run(NOON, &[], Some(24)).moved, item.moved);
}

/// A file the Mac app has written, with the made-up code of the format.
const FROM_THE_MAC: &[u8] = include_bytes!("from_the_mac.json");
const CODE: &str = "0123-4567-89AB-CDEF-GHJK-MNPQ";

fn opened(bytes: &[u8]) -> crate::carry::items::Items {
    use crate::carry::locked::{Key, LockedFile, Opener, RecoveryCode};

    let file = LockedFile::read(bytes).expect("a settings file");
    let code = RecoveryCode::typed(CODE).expect("a code");
    let key = Key::for_file(&Opener::Code(code), &file).expect("a key");
    crate::carry::items::read(&key.open(&file).expect("opens")).expect("items")
}

#[test]
fn what_the_mac_app_says_is_understood_and_what_only_it_knows_stays() {
    use crate::carry::ledger;
    use crate::carry::testing::Pc;

    let items = opened(FROM_THE_MAC);
    let key = "cleaned/me@example.org";
    let value = items[key].value.as_ref().expect("a value");
    let said = Cleaned::read(value).expect("an item");
    println!(
        "at {} by {}, {} marks",
        said.at,
        said.device,
        said.moved.len()
    );
    println!(
        "fields: {:?}",
        value.as_object().map(|all| all.keys().collect::<Vec<_>>())
    );

    for mark in [
        Mark::of(
            Some("<offer-1@news.example.com>"),
            "News@Example.com",
            "Große ÄNDERUNG:\r\n\t50 % off",
            1_798_498_800,
        ),
        Mark::of(None, "a@shop.example", "", 1_798_498_700),
        Mark::of(
            Some("<x+y=z@shop.example>"),
            "A@Shop.example",
            "10\u{a0}€ für dich \u{1f381}",
            1_798_498_700,
        ),
    ] {
        assert!(
            said.moved.contains(&mark),
            "{mark:?} is not in {:?}",
            said.moved
        );
    }

    // Written again here, with a run of our own in it.
    let mut pc = Pc::new("pc");
    pc.look(1_000, &items);
    let me = pc.me.clone();
    let tx = pc.conn.transaction().expect("begin");
    let ours = Cleaned {
        at: said.at + HOUR,
        device: "pc".into(),
        ..said
    };
    ledger::say(&tx, &me, 2_000, key, ours.write()).expect("say");
    tx.commit().expect("commit");
    let again = pc.says(3_000)[key].value.clone().expect("a value");
    assert_eq!(again["later"], value["later"]);
    assert!(!again["later"].is_null());
    assert_eq!(Cleaned::read(&again), Some(ours));
}
