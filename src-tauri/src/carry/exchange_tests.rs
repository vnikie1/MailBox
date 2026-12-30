//! Several made-up computers sharing a made-up place, where any step can fail.

use std::sync::{Arc, Mutex};

use futures::executor::block_on;
use proptest::prelude::*;

use crate::autodelete::turns::{Cleaned, Mark, Standing};

use super::super::ledger;
use super::super::testing::{Pc, ME};
use super::*;

/* ------------------------------------------------------------------------------ the place */

#[derive(Default)]
struct Shelf {
    copies: Vec<Copy>,
    added: usize,
    /// The step at which the connection goes, counting down. Each step is one call.
    fails_after: Option<usize>,
    /// Whether the step that fails has been done all the same, and only the answer was lost.
    answer_lost: bool,
    /// Copies that are there and cannot be seen yet.
    hides_new: bool,
    garbles_new: bool,
    gone: bool,
}

#[derive(Clone, Default)]
struct Mailbox(Arc<Mutex<Shelf>>);

impl Mailbox {
    fn with<T>(&self, job: impl FnOnce(&mut Shelf) -> T) -> T {
        job(&mut self.0.lock().expect("shelf"))
    }

    fn count(&self) -> usize {
        self.with(|shelf| shelf.copies.len())
    }

    fn step<T>(&self, job: impl FnOnce(&mut Shelf) -> T) -> Result<T, PlaceError> {
        self.with(|shelf| {
            let lost = || PlaceError("the connection was lost".into());
            match shelf.fails_after {
                Some(0) => {
                    if shelf.answer_lost {
                        job(shelf);
                    }
                    Err(lost())
                }
                Some(left) => {
                    shelf.fails_after = Some(left - 1);
                    Ok(job(shelf))
                }
                None => Ok(job(shelf)),
            }
        })
    }
}

impl Place for Mailbox {
    fn read_all(&mut self) -> impl Future<Output = Result<Vec<Copy>, PlaceError>> + Send {
        let copies = self.step(|shelf| {
            let seen = shelf.copies.iter();
            if shelf.hides_new {
                let newest = format!("name-{}", shelf.added);
                seen.filter(|copy| copy.name != newest).cloned().collect()
            } else {
                seen.cloned().collect()
            }
        });
        std::future::ready(copies)
    }

    fn add(&mut self, bytes: &[u8]) -> impl Future<Output = Result<String, PlaceError>> + Send {
        let mut bytes = bytes.to_vec();
        let name = self.step(|shelf| {
            shelf.added += 1;
            shelf.gone = false;
            if shelf.garbles_new {
                // Somewhere in the contents.
                let at = bytes.len() - 20;
                bytes[at] = if bytes[at] == b'A' { b'B' } else { b'A' };
            }
            let name = format!("name-{}", shelf.added);
            shelf.copies.push(Copy {
                id: format!("id-{}", shelf.added),
                name: name.clone(),
                bytes: bytes.clone(),
            });
            name
        });
        std::future::ready(name)
    }

    fn remove(&mut self, ids: &[String]) -> impl Future<Output = Result<(), PlaceError>> + Send {
        std::future::ready(self.step(|shelf| shelf.copies.retain(|copy| !ids.contains(&copy.id))))
    }

    fn take_away(&mut self) -> impl Future<Output = Result<(), PlaceError>> + Send {
        std::future::ready(self.step(|shelf| shelf.gone = shelf.copies.is_empty()))
    }
}

/* -------------------------------------------------------------------------- the computers */

struct Machine {
    pc: Pc,
    now: i64,
    saved: Option<Codes>,
}

impl Home for Machine {
    fn me(&self) -> &Computer {
        &self.pc.me
    }

    fn now(&self) -> i64 {
        self.now
    }

    fn look(&mut self, heard: Vec<Items>) -> impl Future<Output = Result<Looked, DbError>> + Send {
        std::future::ready(Ok(self.pc.look_at(self.now, &heard)))
    }

    fn join(
        &mut self,
        theirs: Vec<Items>,
        side: Side,
    ) -> impl Future<Output = Result<Looked, DbError>> + Send {
        std::future::ready(Ok(self.pc.join_at(self.now, &theirs, side)))
    }

    fn compare(
        &mut self,
        theirs: Items,
    ) -> impl Future<Output = Result<Vec<Difference>, DbError>> + Send {
        std::future::ready(Ok(self.pc.compare(&theirs)))
    }

    fn save(&mut self, codes: Option<&Codes>) -> bool {
        self.saved = codes.cloned();
        true
    }
}

/// A computer, and the place it looks in.
struct User {
    machine: Machine,
    place: Mailbox,
    keys: Keys,
}

impl User {
    fn new(id: &str, place: &Mailbox) -> Self {
        Self {
            machine: Machine {
                pc: Pc::new(id),
                now: 1_000,
                saved: None,
            },
            place: place.clone(),
            keys: Keys::quick(),
        }
    }

    fn flag(&self) -> Option<String> {
        self.machine
            .pc
            .text("SELECT name FROM flag_name WHERE color = 'red'")
    }

    fn set_flag(&self, name: &str) {
        self.machine.pc.run(&format!(
            "INSERT INTO flag_name (color, name) VALUES ('red', '{name}')
             ON CONFLICT(color) DO UPDATE SET name = excluded.name"
        ));
    }

    fn add_vip(&self, name: &str) {
        self.machine.pc.run(&format!(
            "INSERT OR IGNORE INTO vip (address, added_at) VALUES ('{name}@example.org', 1)"
        ));
    }

    fn vips(&self) -> String {
        self.machine
            .pc
            .text("SELECT group_concat(address) FROM (SELECT address FROM vip ORDER BY address)")
            .unwrap_or_default()
            .replace("@example.org", "")
    }

    fn code(&self) -> RecoveryCode {
        self.machine.saved.clone().expect("Sync is on").current
    }

    fn start(&mut self) -> Result<Codes, Trouble> {
        block_on(start(
            &mut self.machine,
            &mut self.place,
            &mut self.keys,
            false,
        ))
    }

    /// As the app does it: with the codes as they were last saved.
    fn round(&mut self) -> Result<Round, Trouble> {
        self.machine.now += 1_000;
        let mut codes = self.machine.saved.clone().expect("Sync is on");
        block_on(round(
            &mut self.machine,
            &mut self.place,
            &mut codes,
            &mut self.keys,
        ))
    }

    fn peek(&mut self, code: &RecoveryCode) -> Result<Vec<Difference>, Trouble> {
        block_on(peek(
            &mut self.machine,
            &mut self.place,
            code,
            &mut self.keys,
        ))
    }

    fn enter(&mut self, code: &RecoveryCode, side: Side) -> Result<(), Trouble> {
        self.machine.now += 1_000;
        let own = self.machine.saved.clone();
        block_on(enter(
            &mut self.machine,
            &mut self.place,
            code,
            own.as_ref(),
            side,
            &mut self.keys,
        ))
        .map(|_| ())
    }

    fn new_code(&mut self) -> Result<Round, Trouble> {
        self.machine.now += 1_000;
        let mut codes = self.machine.saved.clone().expect("Sync is on");
        block_on(new_code(
            &mut self.machine,
            &mut self.place,
            &mut codes,
            &mut self.keys,
        ))
    }

    fn leave(&mut self, leaving: Leaving) -> Result<(), Trouble> {
        self.machine.now += 1_000;
        let codes = self.machine.saved.clone().expect("Sync is on");
        block_on(leave(
            &mut self.machine,
            &mut self.place,
            &codes,
            &mut self.keys,
            leaving,
        ))
    }

    /// Auto-Delete has moved a message here, and says so as the app does. Where it is off somebody
    /// has asked for the run.
    fn moved(&mut self, message: usize, enabled: bool) {
        let me = self.machine.pc.me.clone();
        let now = self.machine.now;
        let mark = Mark::of(Some(&format!("m{message}")), "f", "s", now / 1_000);
        let tx = self.machine.pc.conn.transaction().expect("begin");
        let cleaned = cleaned(&ledger::live_items(&tx).expect("ledger"));

        let said = Standing {
            me: &me.id,
            others: &["another".to_string()],
            has_company: true,
            cleaned: cleaned.as_ref(),
            own_last: None,
            switched_on: 0,
            now,
        }
        .told_of_a_run(enabled, now, 1, &[mark], Some(24), None);
        let (said, time) = said.expect("something to say");
        let time = time.unwrap_or(ledger::ONLY_MORE);
        ledger::say(&tx, &me, time, CLEANED, said.write()).expect("say");
        tx.commit().expect("commit");
    }

    /// The messages it knows were moved, on any computer.
    fn known_moved(&self) -> usize {
        cleaned(&ledger::live_items(&self.machine.pc.conn).expect("ledger"))
            .map_or(0, |cleaned| cleaned.moved.len())
    }

    /// Everything it knows, for comparing with another.
    fn knows(&self) -> Items {
        ledger::load(&self.machine.pc.conn)
            .expect("ledger")
            .into_iter()
            .map(|(name, row)| (name, row.item))
            .collect()
    }
}

const CLEANED: &str = "cleaned/me@example.org";

fn cleaned(items: &[(String, serde_json::Value, bool)]) -> Option<Cleaned> {
    let (_, value, _) = items.iter().find(|(name, ..)| name == CLEANED)?;
    Cleaned::read(value)
}

/// Both look at the same moment: neither sees what the other writes.
fn at_once(place: &Mailbox, users: &mut [User], first: usize, second: usize) {
    let before = place.with(|shelf| shelf.copies.clone());
    let _ = users[first].round();
    let after_one = place.with(|shelf| std::mem::replace(&mut shelf.copies, before.clone()));
    let _ = users[second].round();
    place.with(|shelf| {
        let after_two = std::mem::take(&mut shelf.copies);
        let is_in = |copies: &[Copy], id: &str| copies.iter().any(|copy| copy.id == id);
        // An old one that either has removed is gone, and what either has added is there.
        let old = before
            .iter()
            .filter(|copy| is_in(&after_one, &copy.id) && is_in(&after_two, &copy.id));
        let new = after_one.iter().chain(&after_two);
        let new = new.filter(|copy| !is_in(&before, &copy.id));
        shelf.copies = old.chain(new).cloned().collect();
    });
}

/// Two that have Sync on in one place and know the same.
fn two() -> (Mailbox, User, User) {
    let place = Mailbox::default();
    let mut a = User::new("a", &place);
    let mut b = User::new("b", &place);
    a.set_flag("Today");
    a.start().expect("on");
    b.enter(&a.code(), Side::Theirs).expect("in");
    a.round().expect("round");
    b.round().expect("round");
    assert_eq!(place.count(), 1);
    (place, a, b)
}

/* ------------------------------------------------------------------------------ the tests */

#[test]
fn a_change_reaches_the_other_and_one_copy_is_left() {
    let (place, mut a, mut b) = two();
    assert_eq!(b.flag().as_deref(), Some("Today"));

    b.set_flag("Now");
    assert!(b.round().expect("round").wrote);
    let round = a.round().expect("round");
    assert!(round.looked.touched.organise && !round.wrote);

    assert_eq!(a.flag().as_deref(), Some("Now"));
    assert_eq!(place.count(), 1);
    assert_eq!(a.knows(), b.knows());
}

#[test]
fn looking_when_nothing_has_changed_writes_nothing() {
    let (place, mut a, mut b) = two();
    let before = place.with(|shelf| shelf.copies.clone());

    for _ in 0..3 {
        assert!(!a.round().expect("round").wrote);
        assert!(!b.round().expect("round").wrote);
    }
    assert_eq!(place.with(|shelf| shelf.copies.clone()), before);
}

#[test]
fn a_wrong_code_changes_nothing_on_either_side() {
    let (place, _, _) = two();
    let mut c = User::new("c", &place);
    c.set_flag("Mine");
    let there = place.with(|shelf| shelf.copies.clone());
    let here = c.machine.pc.dump();

    let wrong = RecoveryCode::random();
    assert!(matches!(c.peek(&wrong), Err(Trouble::WrongCode)));
    assert!(matches!(
        c.enter(&wrong, Side::Theirs),
        Err(Trouble::WrongCode)
    ));

    assert_eq!(place.with(|shelf| shelf.copies.clone()), there);
    assert_eq!(c.machine.pc.dump(), here);
    assert_eq!(c.machine.saved, None);
}

#[test]
fn asking_first_changes_nothing_on_either_side() {
    let (place, a, _) = two();
    let mut c = User::new("c", &place);
    c.set_flag("Mine");
    let there = place.with(|shelf| shelf.copies.clone());
    let here = c.machine.pc.dump();

    assert_eq!(c.peek(&a.code()).expect("opens").len(), 1);
    assert_eq!(place.with(|shelf| shelf.copies.clone()), there);
    assert_eq!(c.machine.pc.dump(), here);
}

#[test]
fn what_a_newer_version_wrote_is_not_written_over() {
    let (place, mut a, _) = two();
    let newer = br#"{"halcyon":"settings","version":2,"lock":"code"}"#.to_vec();
    place.with(|shelf| {
        shelf.copies.push(Copy {
            id: "newer".into(),
            name: "newer".into(),
            bytes: newer,
        });
    });
    let there = place.with(|shelf| shelf.copies.clone());

    a.set_flag("Now");
    let code = a.code();
    let mut c = User::new("c", &place);
    assert!(matches!(a.round(), Err(Trouble::Newer)));
    assert!(matches!(a.new_code(), Err(Trouble::Newer)));
    assert!(matches!(c.start(), Err(Trouble::Newer)));
    assert!(matches!(c.enter(&code, Side::Theirs), Err(Trouble::Newer)));
    assert_eq!(place.with(|shelf| shelf.copies.clone()), there);
}

#[test]
fn other_files_and_backups_are_left_alone() {
    let (place, mut a, _) = two();
    let password = Opener::Password(super::super::locked::Password::typed("correct horse"));
    let backup = Key::fresh(&password)
        .and_then(|key| key.seal(b"{}"))
        .expect("locked")
        .to_bytes();
    place.with(|shelf| {
        for (id, bytes) in [("backup", backup), ("letter", b"Dear Ada".to_vec())] {
            shelf.copies.push(Copy {
                id: id.into(),
                name: id.into(),
                bytes,
            });
        }
    });

    a.set_flag("Now");
    a.round().expect("round");
    let left: Vec<String> =
        place.with(|shelf| shelf.copies.iter().map(|copy| copy.id.clone()).collect());
    assert_eq!(left.len(), 3);
    assert!(left.contains(&"backup".to_string()) && left.contains(&"letter".to_string()));
}

/// Puts a file there that no computer here has written.
fn put_there(place: &Mailbox, id: &str, text: &str) {
    place.with(|shelf| {
        shelf.copies.insert(
            0,
            Copy {
                id: id.into(),
                name: id.into(),
                bytes: text.as_bytes().to_vec(),
            },
        );
    });
}

#[test]
fn a_backup_that_is_damaged_or_newer_stops_nothing() {
    let (place, mut a, _) = two();
    put_there(
        &place,
        "newer backup",
        r#"{"halcyon":"settings","version":9,"lock":"password"}"#,
    );
    put_there(
        &place,
        "damaged backup",
        r#"{"halcyon":"settings","version":1,"lock":"password","salt":"?"}"#,
    );

    a.set_flag("Now");
    a.round().expect("round");
    a.leave(Leaving::Nothing).expect("left");
    assert_eq!(place.count(), 2);
}

#[test]
fn a_broken_copy_goes_when_somebody_starts_afresh_or_takes_the_copy_away() {
    let broken = r#"{"halcyon":"settings","version":1,"lock":"code","salt":"?"}"#;

    let (place, mut a, _) = two();
    put_there(&place, "broken", broken);
    a.round().expect("it is in nobody's way");
    assert_eq!(place.count(), 2);
    a.leave(Leaving::Nothing).expect("left");
    assert_eq!(place.count(), 0);

    let place = Mailbox::default();
    put_there(&place, "broken", broken);
    let mut c = User::new("c", &place);
    assert!(matches!(c.start(), Err(Trouble::AlreadyThere)));
    block_on(start(&mut c.machine, &mut c.place, &mut c.keys, true)).expect("on");
    assert_eq!(place.count(), 1);
    c.round().expect("round");
}

#[test]
fn two_that_write_at_the_same_moment_lose_nothing() {
    let (place, mut a, mut b) = two();
    let before = place.with(|shelf| shelf.copies.clone());

    a.add_vip("ann");
    b.add_vip("bob");
    a.round().expect("round");
    // B had looked before A had written.
    let from_a = place.with(|shelf| std::mem::replace(&mut shelf.copies, before));
    b.round().expect("round");
    place.with(|shelf| shelf.copies.extend(from_a));
    assert_eq!(place.count(), 2);

    a.round().expect("round");
    b.round().expect("round");
    assert_eq!(place.count(), 1);
    assert_eq!((a.vips(), b.vips()), ("ann,bob".into(), "ann,bob".into()));
    assert_eq!(a.knows(), b.knows());
}

#[test]
fn two_copies_that_say_the_same_leave_the_same_one_whoever_tidies_up() {
    let (place, mut a, mut b) = two();
    place.with(|shelf| {
        let mut twin = shelf.copies[0].clone();
        twin.id = "twin".into();
        shelf.copies.push(twin);
    });
    let both = place.with(|shelf| shelf.copies.clone());

    a.round().expect("round");
    let after_a = place.with(|shelf| std::mem::replace(&mut shelf.copies, both));
    b.round().expect("round");
    assert_eq!(place.with(|shelf| shelf.copies.clone()), after_a);
    assert_eq!(after_a.len(), 1);
}

#[test]
fn a_copy_that_arrives_damaged_is_removed_and_the_old_ones_stay() {
    let (place, mut a, mut b) = two();
    let before = place.with(|shelf| shelf.copies.clone());

    a.set_flag("Now");
    place.with(|shelf| shelf.garbles_new = true);
    assert!(matches!(a.round(), Err(Trouble::Garbled)));
    assert_eq!(place.with(|shelf| shelf.copies.clone()), before);

    place.with(|shelf| shelf.garbles_new = false);
    a.round().expect("round");
    b.round().expect("round");
    assert_eq!(b.flag().as_deref(), Some("Now"));
}

#[test]
fn a_copy_that_cannot_be_seen_yet_leaves_the_old_ones() {
    let (place, mut a, mut b) = two();
    let before = place.with(|shelf| shelf.copies[0].clone());

    a.set_flag("Now");
    place.with(|shelf| shelf.hides_new = true);
    assert!(matches!(a.round(), Err(Trouble::NotSeenYet)));
    assert!(place.with(|shelf| shelf.copies.contains(&before)));

    place.with(|shelf| shelf.hides_new = false);
    assert!(!a.round().expect("round").wrote, "it has turned up");
    b.round().expect("round");
    assert_eq!(b.flag().as_deref(), Some("Now"));
    assert_eq!(place.count(), 1);
}

#[test]
fn a_damaged_copy_under_the_same_code_is_tidied_away() {
    let (place, mut a, _) = two();
    place.with(|shelf| {
        let mut broken = shelf.copies[0].clone();
        broken.id = "broken".into();
        let mut file: serde_json::Value = serde_json::from_slice(&broken.bytes).expect("json");
        file["data"] = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA".into();
        broken.bytes = file.to_string().into_bytes();
        shelf.copies.insert(0, broken);
    });

    a.round().expect("round");
    assert_eq!(place.count(), 1);
    assert_ne!(place.with(|shelf| shelf.copies[0].id.clone()), "broken");
}

#[test]
fn a_new_code_locks_out_whoever_does_not_have_it_and_nobody_loses_anything() {
    let (place, mut a, mut b) = two();
    b.set_flag("Now");
    let old = a.code();

    a.new_code().expect("a new code");
    assert_ne!(a.code(), old);
    assert_eq!(place.count(), 1);

    let there = place.with(|shelf| shelf.copies.clone());
    assert!(matches!(b.round(), Err(Trouble::OtherCode)));
    assert_eq!(place.with(|shelf| shelf.copies.clone()), there);

    // It has been here before, so nothing is asked, and its change counts by its time.
    assert_eq!(b.peek(&a.code()).expect("opens"), []);
    b.enter(&a.code(), Side::Theirs).expect("in");
    a.round().expect("round");
    assert_eq!(a.flag().as_deref(), Some("Now"));
    assert_eq!(place.count(), 1);
}

#[test]
fn a_new_code_that_is_cut_short_at_any_step_is_finished_later() {
    for answer_lost in [false, true] {
        for step in 0..9 {
            let (place, mut a, mut b) = two();
            a.set_flag("Now");
            b.add_vip("bob");

            place.with(|shelf| {
                shelf.fails_after = Some(step);
                shelf.answer_lost = answer_lost;
            });
            let outcome = a.new_code();
            place.with(|shelf| shelf.fails_after = None);
            let case = format!("step {step}, answer lost {answer_lost}, {outcome:?}");

            // B may not have heard of it, and writes under the old code meanwhile.
            let _ = b.round();
            a.round().expect(&case);
            a.round().expect(&case);

            if matches!(b.round(), Err(Trouble::OtherCode)) {
                b.enter(&a.code(), Side::Theirs).expect(&case);
            }
            a.round().expect(&case);
            b.round().expect(&case);

            assert_eq!(place.count(), 1, "{case}");
            assert_eq!(a.code(), b.code(), "{case}");
            assert_eq!(a.knows(), b.knows(), "{case}");
            assert_eq!(
                (b.flag().as_deref(), a.vips().as_str()),
                (Some("Now"), "bob"),
                "{case}"
            );
            assert_eq!(
                a.machine
                    .saved
                    .as_ref()
                    .and_then(|codes| codes.before.clone()),
                None,
                "{case}"
            );
        }
    }
}

#[test]
fn any_round_that_is_cut_short_leaves_a_whole_copy() {
    for answer_lost in [false, true] {
        for step in 0..4 {
            let (place, mut a, mut b) = two();
            a.set_flag("Now");
            place.with(|shelf| {
                shelf.fails_after = Some(step);
                shelf.answer_lost = answer_lost;
            });
            assert!(a.round().is_err());
            place.with(|shelf| shelf.fails_after = None);

            b.round().expect("there is a copy it can open");
            assert!(place.count() >= 1);
            a.round().expect("round");
            b.round().expect("round");
            assert_eq!((b.flag().as_deref(), place.count()), (Some("Now"), 1));
        }
    }
}

#[test]
fn turning_sync_on_where_there_are_settings_asks_for_their_code() {
    let (place, _, _) = two();
    let there = place.with(|shelf| shelf.copies.clone());
    let mut c = User::new("c", &place);

    assert!(matches!(c.start(), Err(Trouble::AlreadyThere)));
    assert_eq!(c.machine.saved, None);
    assert_eq!(place.with(|shelf| shelf.copies.clone()), there);

    // Without the code they can only be replaced.
    block_on(start(&mut c.machine, &mut c.place, &mut c.keys, true)).expect("on");
    assert_eq!(place.count(), 1);
    c.round().expect("it is ours");
}

#[test]
fn two_that_turn_sync_on_at_the_same_moment_do_not_both_stay() {
    let place = Mailbox::default();
    let mut a = User::new("a", &place);
    a.start().expect("on");

    // B looked while there was nothing, and A was first with its copy.
    let mut b = User::new("b", &place);
    assert!(b.machine.save(Some(&Codes {
        current: RecoveryCode::random(),
        before: None
    })));
    let codes = b.machine.saved.clone().expect("codes");
    let begun = block_on(begin(
        &mut b.machine,
        &mut b.place,
        &mut b.keys,
        &codes,
        &[],
    ));
    assert!(matches!(begun, Err(Trouble::AlreadyThere)));
    assert_eq!(place.count(), 1);
    a.round().expect("nothing is in its way");
}

#[test]
fn a_failed_start_keeps_no_code() {
    for step in 0..3 {
        let place = Mailbox::default();
        let mut a = User::new("a", &place);
        place.with(|shelf| shelf.fails_after = Some(step));
        assert!(a.start().is_err());
        assert_eq!(a.machine.saved, None);
    }
}

#[test]
fn both_had_turned_it_on_and_one_code_is_enough() {
    for side in [Side::Theirs, Side::Ours] {
        // Each with a copy of its own, in the same mailbox.
        let place = Mailbox::default();
        let mut a = User::new("a", &place);
        let mut b = User::new("b", &place);
        a.set_flag("Theirs");
        a.add_vip("ann");
        a.start().expect("on");
        let from_a = place.with(|shelf| std::mem::take(&mut shelf.copies));
        b.set_flag("Ours");
        b.add_vip("bob");
        b.start().expect("on");
        place.with(|shelf| shelf.copies.extend(from_a));

        assert!(matches!(a.round(), Err(Trouble::OtherCode)));
        assert!(matches!(b.round(), Err(Trouble::OtherCode)));
        assert_eq!(place.count(), 2);

        // Its own opens a copy, and that does not make a wrong one right.
        let there = place.with(|shelf| shelf.copies.clone());
        assert!(matches!(
            b.enter(&RecoveryCode::random(), side),
            Err(Trouble::WrongCode)
        ));
        let own = b.code();
        assert_eq!(place.with(|shelf| shelf.copies.clone()), there);
        assert_ne!(own, a.code());

        assert_eq!(b.peek(&a.code()).expect("opens").len(), 1);
        b.enter(&a.code(), side).expect("in");
        a.round().expect("round");
        b.round().expect("round");

        let expected = if side == Side::Theirs {
            "Theirs"
        } else {
            "Ours"
        };
        for user in [&a, &b] {
            assert_eq!(user.flag().as_deref(), Some(expected));
            assert_eq!(user.vips(), "ann,bob");
        }
        assert_eq!(place.count(), 1);
        assert_eq!(a.knows(), b.knows());
    }
}

#[test]
fn two_places_become_one() {
    let (here, mut a, mut b) = two();
    let there = Mailbox::default();
    let mut c = User::new("c", &there);
    c.add_vip("cat");
    c.start().expect("on");

    // B goes over to where C is, and A stays behind.
    b.add_vip("bob");
    let old = b.machine.saved.clone().expect("codes");
    b.place = there.clone();
    b.enter(&c.code(), Side::Theirs).expect("in");
    b.place = here.clone();
    block_on(leave(
        &mut b.machine,
        &mut b.place,
        &old,
        &mut b.keys,
        Leaving::CopyForOthers,
    ))
    .expect("left");
    b.place = there.clone();

    // A hears that B has gone, and what it had changed.
    a.round().expect("round");
    assert_eq!(a.vips(), "bob,cat");
    assert!(a.knows()["device/b"].is_deleted());
    assert_eq!(here.count(), 1);

    c.round().expect("round");
    assert_eq!(c.vips(), "bob,cat");
    assert!(!c.knows()["device/b"].is_deleted());

    // Nobody is left behind A, so it takes everything away. It knows of C by now, and C has never
    // been here.
    let old = a.machine.saved.clone().expect("codes");
    a.place = there.clone();
    a.enter(&c.code(), Side::Theirs).expect("in");
    a.place = here.clone();
    block_on(leave(
        &mut a.machine,
        &mut a.place,
        &old,
        &mut a.keys,
        Leaving::CopyForOthers,
    ))
    .expect("left");
    assert_eq!(here.count(), 0);
    assert!(here.with(|shelf| shelf.gone));
}

#[test]
fn turning_it_off_for_good_leaves_nothing() {
    let (place, mut a, _) = two();
    a.leave(Leaving::Nothing).expect("left");
    assert_eq!(place.count(), 0);
    assert!(place.with(|shelf| shelf.gone));
}

#[test]
fn the_last_one_to_leave_takes_the_place_away() {
    let place = Mailbox::default();
    let mut a = User::new("a", &place);
    a.start().expect("on");
    a.leave(Leaving::CopyForOthers).expect("left");
    assert_eq!(place.count(), 0);
    assert!(place.with(|shelf| shelf.gone));
}

#[test]
fn a_computer_that_left_can_come_back() {
    let (place, mut a, mut b) = two();
    b.leave(Leaving::Copy).expect("left");
    b.machine.saved = None;
    a.round().expect("round");
    assert!(a.knows()["device/b"].is_deleted());

    b.set_flag("Mine");
    a.set_flag("Theirs");
    a.round().expect("round");
    // It was away, so the clock does not decide.
    assert_eq!(b.peek(&a.code()).expect("opens").len(), 1);
    b.enter(&a.code(), Side::Theirs).expect("in");
    a.round().expect("round");
    assert!(!a.knows()["device/b"].is_deleted());
    assert_eq!(b.flag().as_deref(), Some("Theirs"));
    assert_eq!(place.count(), 1);
}

/* ----------------------------------------------------------------------- anything at all */

#[derive(Debug, Clone)]
enum Deed {
    Flag(usize, u8),
    Vip(usize, u8),
    NoVip(usize, u8),
    Rule(usize, u8),
    NoRule(usize),
    Look(usize),
    LookCutShort(usize, usize, bool),
    NewCode(usize),
    LeaveAndReturn(usize, bool),
    Moved(usize, bool),
    BothAtOnce(usize, usize),
}

fn any_deed() -> impl Strategy<Value = Deed> {
    let who = 0..3usize;
    prop_oneof![
        3 => (who.clone(), 0..3u8).prop_map(|(who, name)| Deed::Flag(who, name)),
        3 => (who.clone(), 0..3u8).prop_map(|(who, name)| Deed::Vip(who, name)),
        2 => (who.clone(), 0..3u8).prop_map(|(who, name)| Deed::NoVip(who, name)),
        2 => (who.clone(), 0..3u8).prop_map(|(who, name)| Deed::Rule(who, name)),
        1 => who.clone().prop_map(Deed::NoRule),
        6 => who.clone().prop_map(Deed::Look),
        2 => (who.clone(), 0..5usize, any::<bool>())
            .prop_map(|(who, step, lost)| Deed::LookCutShort(who, step, lost)),
        1 => who.clone().prop_map(Deed::NewCode),
        1 => (who.clone(), any::<bool>()).prop_map(|(who, ours)| Deed::LeaveAndReturn(who, ours)),
        4 => (who.clone(), any::<bool>()).prop_map(|(who, on)| Deed::Moved(who, on)),
        2 => (who, 1..3usize).prop_map(|(who, next)| Deed::BothAtOnce(who, (who + next) % 3)),
    ]
}

/// Looks, and types in the code of whoever made a new one if it is asked for.
fn look_or_ask(users: &mut [User], who: usize) {
    if !matches!(users[who].round(), Err(Trouble::OtherCode)) {
        return;
    }
    let codes: Vec<RecoveryCode> = users
        .iter()
        .filter_map(|user| user.machine.saved.as_ref())
        .map(|codes| codes.current.clone())
        .collect();
    for code in codes {
        if users[who].enter(&code, Side::Theirs).is_ok() {
            return;
        }
    }
}

/// How many made-up histories. `CARRY_CASES=2000` for a long run.
fn cases() -> u32 {
    std::env::var("CARRY_CASES")
        .ok()
        .and_then(|cases| cases.parse().ok())
        .unwrap_or(48)
}

proptest! {
    #![proptest_config(ProptestConfig { cases: cases(), ..ProptestConfig::default() })]

    #[test]
    fn whatever_they_do_they_end_up_alike_with_one_copy(
        deeds in proptest::collection::vec(any_deed(), 0..24),
        clocks in proptest::array::uniform3(-50_000..50_000i64),
    ) {
        let place = Mailbox::default();
        let mut users: Vec<User> = ["a", "b", "c"].iter().map(|id| User::new(id, &place)).collect();
        for (user, clock) in users.iter_mut().zip(clocks) {
            user.machine.now = 100_000 + clock;
            let id = user.machine.pc.add_account(ME, ME);
            user.machine.pc.add_mailbox(id, "Receipts");
        }
        users[0].start().expect("on");
        let code = users[0].code();
        for user in &mut users[1..] {
            user.enter(&code, Side::Theirs).expect("in");
        }

        let mut moved = 0;
        for deed in deeds {
            match deed {
                Deed::Moved(who, enabled) => {
                    moved += 1;
                    users[who].moved(moved, enabled);
                }
                Deed::BothAtOnce(one, other) => at_once(&place, &mut users, one, other),
                Deed::Flag(who, name) => users[who].set_flag(&format!("Flag {name}")),
                Deed::Vip(who, name) => users[who].add_vip(&format!("vip{name}")),
                Deed::NoVip(who, name) => users[who]
                    .machine
                    .pc
                    .run(&format!("DELETE FROM vip WHERE address = 'vip{name}@example.org'")),
                Deed::Rule(who, name) => users[who]
                    .machine
                    .pc
                    .add_rule(&format!("Rule {name}"), r#"[{"type":"markRead"}]"#),
                Deed::NoRule(who) => users[who]
                    .machine
                    .pc
                    .run("DELETE FROM rule WHERE id = (SELECT MIN(id) FROM rule)"),
                Deed::Look(who) => look_or_ask(&mut users, who),
                Deed::LookCutShort(who, step, lost) => {
                    place.with(|shelf| {
                        shelf.fails_after = Some(step);
                        shelf.answer_lost = lost;
                    });
                    let _ = users[who].round();
                    place.with(|shelf| shelf.fails_after = None);
                }
                Deed::NewCode(who) => {
                    let _ = users[who].new_code();
                }
                Deed::LeaveAndReturn(who, ours) => {
                    // Written down, as it says to: nobody else may have it yet.
                    let own = users[who].code();
                    if users[who].leave(Leaving::Copy).is_ok() {
                        users[who].machine.saved = None;
                        let side = if ours { Side::Ours } else { Side::Theirs };
                        let codes: Vec<RecoveryCode> = users
                            .iter()
                            .filter_map(|user| user.machine.saved.as_ref())
                            .map(|codes| codes.current.clone())
                            .chain([own])
                            .collect();
                        let back = codes.iter().any(|code| users[who].enter(code, side).is_ok());
                        prop_assert!(back, "it could not come back");
                    }
                }
            }
        }

        for _ in 0..4 {
            for who in 0..users.len() {
                look_or_ask(&mut users, who);
            }
        }

        prop_assert_eq!(place.count(), 1);
        // Nothing that was moved is forgotten anywhere, or it would be moved again once the user has
        // taken it back. And they have nothing more to tell each other.
        for user in &mut users {
            prop_assert_eq!(user.known_moved(), moved);
            prop_assert!(!user.round().expect("round").wrote);
        }
        for user in &users[1..] {
            prop_assert_eq!(user.code(), users[0].code());
            prop_assert_eq!(user.knows(), users[0].knows());
            prop_assert_eq!(user.vips(), users[0].vips());
            prop_assert_eq!(user.flag(), users[0].flag());
            let rules = "SELECT group_concat(name) FROM (SELECT name FROM rule ORDER BY sort_order, name)";
            prop_assert_eq!(user.machine.pc.text(rules), users[0].machine.pc.text(rules));
        }
    }
}
