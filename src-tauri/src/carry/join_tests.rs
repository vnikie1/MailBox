//! Every row of the table in docs/settings-format.md, with either side winning.

use super::super::testing::{furnished, Pc, ME};
use super::*;

const BOTH: [Side; 2] = [Side::Theirs, Side::Ours];

fn item(value: Value, changed: i64) -> Item {
    Item {
        value: Some(value).filter(|value| !value.is_null()),
        changed,
        by: "z".into(),
    }
}

fn items(entries: &[(&str, Value)], changed: i64) -> Items {
    entries
        .iter()
        .map(|(key, value)| ((*key).to_string(), item(value.clone(), changed)))
        .collect()
}

fn rule(name: &str, order: i64, enabled: bool, when: Value) -> Value {
    json!({ "name": name, "order": order, "enabled": enabled, "when": when, "do": [{ "type": "markRead" }] })
}

fn from_shop() -> Value {
    json!({ "type": "is", "value": { "field": "from", "op": "contains", "value": "shop" } })
}

/// Everybody who heard of either has to believe the winner.
fn is_later_than(item: &Item, others: &[i64]) {
    assert!(others.iter().all(|changed| item.changed > *changed));
}

#[test]
fn what_only_one_side_has_is_kept_by_both() {
    for side in BOTH {
        let mut pc = Pc::new("b");
        pc.run("INSERT INTO flag_name (color, name) VALUES ('blue', 'Mine')");

        let said = pc
            .join(5, &items(&[("flag/red", json!("Yours"))], 1_000), side)
            .items;
        assert_eq!(said["flag/red"], item(json!("Yours"), 1_000));
        assert_eq!(said["flag/blue"].value, Some(json!("Mine")));
        assert_eq!(
            pc.text("SELECT group_concat(name) FROM (SELECT name FROM flag_name ORDER BY name)")
                .as_deref(),
            Some("Mine,Yours")
        );
    }
}

#[test]
fn what_is_the_same_keeps_their_stamp() {
    for side in BOTH {
        let mut pc = Pc::new("b");
        pc.run("INSERT INTO flag_name (color, name) VALUES ('red', 'Today')");

        let theirs = items(&[("flag/red", json!("Today"))], 1_000);
        let said = pc.join(9_000, &theirs, side).items;
        assert_eq!(said["flag/red"], theirs["flag/red"]);
    }
}

#[test]
fn where_they_differ_the_chosen_side_wins_whatever_the_clocks_say() {
    for (side, expected) in [(Side::Theirs, "Yours"), (Side::Ours, "Mine")] {
        for now in [5, 9_000] {
            let mut pc = Pc::new("b");
            pc.run("INSERT INTO flag_name (color, name) VALUES ('red', 'Mine')");

            let said = pc
                .join(now, &items(&[("flag/red", json!("Yours"))], 1_000), side)
                .items;
            assert_eq!(said["flag/red"].value, Some(json!(expected)));
            is_later_than(&said["flag/red"], &[1_000, now]);
            assert_eq!(
                pc.text("SELECT name FROM flag_name").as_deref(),
                Some(expected)
            );
        }
    }
}

#[test]
fn what_one_side_deleted_comes_back() {
    for side in BOTH {
        // Deleted there, here.
        let mut pc = Pc::new("b");
        pc.run("INSERT INTO flag_name (color, name) VALUES ('red', 'Mine')");
        let said = pc
            .join(5, &items(&[("flag/red", Value::Null)], 1_000), side)
            .items;
        assert_eq!(said["flag/red"].value, Some(json!("Mine")));
        is_later_than(&said["flag/red"], &[1_000]);

        // There, deleted here.
        let mut pc = Pc::new("b");
        pc.run("INSERT INTO flag_name (color, name) VALUES ('red', 'Mine')");
        pc.says(2_000);
        pc.run("DELETE FROM flag_name");
        pc.says(3_000);
        let said = pc
            .join(3_500, &items(&[("flag/red", json!("Yours"))], 1_000), side)
            .items;
        assert_eq!(said["flag/red"].value, Some(json!("Yours")));
        is_later_than(&said["flag/red"], &[1_000, 3_000]);
        assert_eq!(
            pc.text("SELECT name FROM flag_name").as_deref(),
            Some("Yours")
        );
    }
}

#[test]
fn a_sender_whose_mail_is_deleted_does_not_come_back() {
    let key = "sender/me@example.org/*@pest.example";
    let value = json!({ "ignoresKept": false });

    for side in BOTH {
        let mut pc = Pc::new("b");
        pc.look(10, &items(&[(key, value.clone())], 1_000));

        let gone = items(&[(key, Value::Null)], 2_000);
        assert_eq!(pc.join(3_000, &gone, side).items[key], gone[key]);

        let older = items(&[(key, value.clone())], 1_500);
        assert_eq!(pc.join(4_000, &older, side).items[key], gone[key]);
    }
}

#[test]
fn a_new_computer_is_asked_nothing_and_gets_everything() {
    let theirs = furnished().says(1_000);

    // The account has been added, and nothing has been set.
    let mut pc = Pc::new("b");
    let id = pc.add_account(ME, ME);
    pc.add_mailbox(id, "Receipts");
    pc.add_mailbox(id, "Filed");

    assert_eq!(pc.compare(&theirs), []);
    pc.join(2_000, &theirs, Side::Theirs);
    assert_eq!(
        pc.text("SELECT display_name FROM account").as_deref(),
        Some("Home")
    );
}

#[test]
fn comparing_changes_nothing() {
    let theirs = items(
        &[
            ("flag/red", json!("Yours")),
            ("pref/theme", json!("light")),
            ("vip/pest@example.org", json!(true)),
        ],
        1_000,
    );
    let mut pc = furnished();
    let before = pc.dump();

    assert_eq!(pc.compare(&theirs).len(), 3);
    assert_eq!(pc.dump(), before);

    // Nor once there is a ledger.
    pc.says(2_000);
    let before = pc.dump();
    assert_eq!(pc.compare(&theirs).len(), 3);
    assert_eq!(pc.dump(), before);
}

#[test]
fn what_both_have_set_differently_is_asked_about_and_nothing_else() {
    let mut pc = furnished();
    let mut theirs = pc.says(1_000);
    let mut set = |key: &str, change: &dyn Fn(&mut Value)| {
        let value = theirs
            .get_mut(key)
            .and_then(|item| item.value.as_mut())
            .expect(key);
        change(value);
    };

    // Not worth a question.
    set("account/me@example.org", &|value| {
        value["color"] = json!("red");
        value["order"] = json!(7);
    });
    set("favourite/builtin/vips", &|value| {
        value["position"] = json!(5)
    });
    assert_eq!(pc.compare(&theirs), []);

    let mut set = |key: &str, change: &dyn Fn(&mut Value)| {
        let value = theirs
            .get_mut(key)
            .and_then(|item| item.value.as_mut())
            .expect(key);
        change(value);
    };
    set("account/me@example.org", &|value| {
        value["name"] = json!("Private")
    });
    set("signature/me@example.org", &|value| {
        value["html"] = json!("Bob")
    });
    set("notify/me@example.org", &|value| {
        value["enabled"] = json!(false)
    });
    set("role/me@example.org/archive", &|value| {
        value["path"] = json!("Receipts")
    });
    set("flag/red", &|value| *value = json!("Now"));
    set("pref/theme", &|value| *value = json!("light"));

    let asked: Vec<String> = pc
        .compare(&theirs)
        .into_iter()
        .map(|difference| difference.key.to_string())
        .collect();
    assert_eq!(
        asked,
        [
            "account/me@example.org",
            "flag/red",
            "notify/me@example.org",
            "pref/theme",
            "role/me@example.org/archive",
            "signature/me@example.org"
        ]
    );
}

#[test]
fn an_account_called_by_its_address_has_no_name_to_defend() {
    for side in BOTH {
        for (here, there) in [(ME, "Home"), ("Home", ME)] {
            let mut pc = Pc::new("b");
            pc.add_account(ME, here);
            let mut theirs = pc.says(1_000);
            if let Some(value) = theirs
                .get_mut("account/me@example.org")
                .and_then(|item| item.value.as_mut())
            {
                value["name"] = json!(there);
            }

            assert_eq!(pc.compare(&theirs), []);
            pc.join(2_000, &theirs, side);
            assert_eq!(
                pc.text("SELECT display_name FROM account").as_deref(),
                Some("Home")
            );
        }
    }
}

#[test]
fn the_same_rule_made_by_hand_on_both_is_one_rule() {
    // The same condition with its fields in another order, and another number.
    let written_otherwise: Value = serde_json::from_str(
        r#"{"value":{"value":"shop","op":"contains","field":"from"},"type":"is"}"#,
    )
    .expect("json");

    for (side, on) in [(Side::Theirs, "0"), (Side::Ours, "1")] {
        let mut pc = Pc::new("b");
        pc.add_rule("Shopping", r#"[{"type":"markRead"}]"#);

        let theirs = items(
            &[(
                "rule/theirs",
                rule("Shopping", 4, false, written_otherwise.clone()),
            )],
            1_000,
        );
        let asked = pc.compare(&theirs);
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0].key, Key::Rule("theirs".into()));

        let said = pc.join(2_000, &theirs, side).items;
        assert_eq!(
            said.keys()
                .filter(|key| key.starts_with("rule/"))
                .collect::<Vec<_>>(),
            ["rule/theirs"]
        );
        assert_eq!(
            pc.text("SELECT group_concat(enabled) FROM rule").as_deref(),
            Some(on)
        );

        // It is the same rule from now on.
        pc.run("DELETE FROM rule");
        assert!(pc.says(3_000)["rule/theirs"].is_deleted());
    }
}

#[test]
fn a_rule_the_others_knew_by_another_key_is_deleted_under_that_one() {
    let mut pc = Pc::new("b");
    pc.add_rule("Shopping", r#"[{"type":"markRead"}]"#);
    let old = pc
        .says(500)
        .keys()
        .find(|key| key.starts_with("rule/"))
        .cloned()
        .expect("a rule");

    let theirs = items(
        &[("rule/theirs", rule("Shopping", 0, true, from_shop()))],
        1_000,
    );
    let said = pc.join(2_000, &theirs, Side::Theirs).items;
    assert!(said[&old].is_deleted());
    assert_eq!(said["rule/theirs"], theirs["rule/theirs"]);
    assert_eq!(pc.text("SELECT COUNT(*) FROM rule").as_deref(), Some("1"));
}

#[test]
fn rules_that_only_this_computer_has_come_after_theirs_in_the_order_they_had() {
    for side in BOTH {
        let mut pc = Pc::new("b");
        for name in ["Zebra", "Apple", "Shopping"] {
            pc.add_rule(name, r#"[{"type":"markRead"}]"#);
        }

        let theirs = items(
            &[
                ("rule/1", rule("Shopping", 3, true, from_shop())),
                ("rule/2", rule("Their own", 8, true, from_shop())),
            ],
            1_000,
        );
        pc.join(2_000, &theirs, side);

        let names: Vec<String> = crate::rules::engine::rules_list(&pc.conn)
            .expect("rules")
            .into_iter()
            .map(|rule| rule.name)
            .collect();
        let expected = match side {
            Side::Theirs => ["Shopping", "Their own", "Zebra", "Apple"],
            // Ours was the third of three, and its order counts.
            Side::Ours => ["Shopping", "Their own", "Zebra", "Apple"],
        };
        assert_eq!(names, expected, "{side:?}");
    }
}

#[test]
fn a_vip_who_is_blocked_on_the_other_side_is_what_the_winning_side_says() {
    for (side, vips, blocked) in [(Side::Theirs, "1", "0"), (Side::Ours, "0", "1")] {
        let mut pc = Pc::new("b");
        pc.run("INSERT INTO blocked_sender (address, blocked_at) VALUES ('ada@example.org', 1)");
        let theirs = items(&[("vip/ada@example.org", json!(true))], 1_000);

        let asked = pc.compare(&theirs);
        assert_eq!(
            asked,
            [Difference {
                key: Key::Vip("ada@example.org".into()),
                theirs: json!("vip"),
                ours: json!("blocked"),
            }]
        );

        let said = pc.join(2_000, &theirs, side).items;
        assert_eq!(said["vip/ada@example.org"].is_deleted(), side == Side::Ours);
        assert_eq!(
            said["blocked/ada@example.org"].is_deleted(),
            side == Side::Theirs
        );
        is_later_than(&said["vip/ada@example.org"], &[1_000]);
        assert_eq!(pc.text("SELECT COUNT(*) FROM vip").as_deref(), Some(vips));
        assert_eq!(
            pc.text("SELECT COUNT(*) FROM blocked_sender").as_deref(),
            Some(blocked)
        );
    }
}

#[test]
fn after_joining_both_say_the_same() {
    for side in BOTH {
        let mut a = furnished();
        let mut b = Pc::new("b");
        let id = b.add_account(ME, "Mine");
        b.add_mailbox(id, "Receipts");
        b.add_mailbox(id, "Filed");
        b.run(
            r#"INSERT INTO flag_name (color, name) VALUES ('red', 'Mine'), ('gray', 'Later');
               INSERT INTO vip (address, added_at) VALUES ('pest@example.org', 1);
               INSERT INTO setting (key, value) VALUES ('compose.undoSeconds', '5');"#,
        );
        b.add_rule("Mine", r#"[{"type":"flag"}]"#);

        let from_b = b.join(500, &a.says(1_000), side).items;
        let from_a = a.look(1_500, &from_b).items;
        assert_eq!(from_a, from_b);

        let again = b.look(2_000, &from_a);
        assert_eq!(again.items, from_b);
        assert!(!again.changed_here);

        for sql in [
            "SELECT group_concat(color || name) FROM (SELECT * FROM flag_name ORDER BY color)",
            "SELECT group_concat(address) FROM vip",
            "SELECT group_concat(address) FROM blocked_sender",
            "SELECT group_concat(name || sort_order) FROM (SELECT * FROM rule ORDER BY sort_order)",
            "SELECT value FROM setting WHERE key = 'compose.undoSeconds'",
            "SELECT display_name || signature_html FROM account",
        ] {
            assert_eq!(a.text(sql), b.text(sql), "{sql} ({side:?})");
        }
    }
}

#[test]
fn what_nobody_has_set_overrules_nothing_whichever_side_is_chosen() {
    // One that was set up, and one with every page of Settings opened and nothing changed.
    let set_up = |id: &str| {
        let mut pc = Pc::new(id);
        let account = pc.add_account(ME, "Home");
        pc.run(&format!(
            "UPDATE account SET signature_html = '<b>Ada</b>', signature_placement = 'below';
             INSERT INTO setting (key, value) VALUES
               ('notify.{account}.enabled', '1'), ('notify.{account}.vipOnly', '1'),
               ('notify.{account}.sound', '0');"
        ));
        pc
    };
    let as_it_comes = |id: &str| {
        let mut pc = Pc::new(id);
        let account = pc.add_account(ME, ME);
        pc.run(&format!(
            "UPDATE account SET signature_html = '';
             INSERT INTO setting (key, value) VALUES
               ('notify.{account}.enabled', '1'), ('notify.{account}.vipOnly', '0'),
               ('notify.{account}.sound', '0');"
        ));
        pc
    };

    for set_up_first in [true, false] {
        for side in BOTH {
            let (mut first, mut second) = if set_up_first {
                (set_up("a"), as_it_comes("b"))
            } else {
                (as_it_comes("a"), set_up("b"))
            };
            let case = format!("set up first: {set_up_first}, {side:?}");

            let mut theirs = first.says(1_000);
            // As the Mac may write it: a signature that is there and empty.
            theirs
                .entry("signature/me@example.org".into())
                .or_insert_with(|| item(json!({ "html": "", "belowQuote": false }), 1_000));

            assert_eq!(second.compare(&theirs), [], "{case}");
            let joined = second.join(2_000, &theirs, side).items;
            first.look(3_000, &joined);

            for pc in [&first, &second] {
                for (sql, expected) in [
                    ("SELECT display_name FROM account", "Home"),
                    ("SELECT signature_html FROM account", "<b>Ada</b>"),
                    ("SELECT signature_placement FROM account", "below"),
                    (
                        "SELECT value FROM setting WHERE key LIKE 'notify.%.vipOnly'",
                        "1",
                    ),
                ] {
                    assert_eq!(pc.text(sql).as_deref(), Some(expected), "{sql} ({case})");
                }
            }
        }
    }
}

#[test]
fn what_belongs_to_auto_delete_is_joined_as_the_mac_does_it() {
    let usual = json!({ "hours": 24, "times": [420, 1260], "every": null });
    let set = json!({ "hours": 48, "times": [420], "every": null });
    let key = "autodelete/me@example.org";

    for side in BOTH {
        for (ours, theirs) in [(&usual, &set), (&set, &usual)] {
            let mut pc = Pc::new("b");
            pc.look(10, &items(&[(key, ours.clone())], 1_000));
            let said = pc
                .join(3_000, &items(&[(key, theirs.clone())], 2_000), side)
                .items;
            assert_eq!(said[key].value.as_ref(), Some(&set), "{side:?}");
        }
    }

    // A word that keeps mail comes back when one side has deleted it, which loses nothing.
    let mut pc = Pc::new("b");
    pc.look(
        10,
        &items(&[("keep/me@example.org/invoice", Value::Null)], 2_000),
    );
    let said = pc
        .join(
            3_000,
            &items(&[("keep/me@example.org/invoice", json!(true))], 1_000),
            Side::Theirs,
        )
        .items;
    assert!(!said["keep/me@example.org/invoice"].is_deleted());
}

#[test]
fn when_auto_delete_last_ran_is_what_was_said_last_whichever_side_counts() {
    let key = "cleaned/me@example.org";
    for side in [Side::Ours, Side::Theirs] {
        let mut pc = furnished();
        let earlier = Item::stamped(Some(json!({ "at": 1, "device": "a" })), 1_000, "a", None);
        let later = Item::stamped(Some(json!({ "at": 2, "device": "z" })), 2_000, "z", None);
        pc.look(3_000, &Items::from([(key.to_string(), later.clone())]));

        let theirs = Items::from([(key.to_string(), earlier)]);
        assert!(pc.compare(&theirs).is_empty());
        assert_eq!(pc.join(4_000, &theirs, side).items[key], later);
    }
}
