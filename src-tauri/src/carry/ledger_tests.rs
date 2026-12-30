//! Several made-up computers telling each other what they know, with no place in between yet.

use serde_json::json;

use super::super::join::Side;
use super::super::testing::{furnished, Pc, ME, WORK};
use super::*;
use crate::accounts::store;

fn value<'a>(items: &'a Items, key: &str) -> Option<&'a Value> {
    items.get(key).and_then(|item| item.value.as_ref())
}

#[test]
fn everything_set_here_is_said_and_nothing_that_is_only_a_default() {
    let items = furnished().says(1_000);

    assert_eq!(
        value(&items, "account/me@example.org"),
        Some(&json!({
            "name": "Home", "color": "green", "order": 0, "provider": "other", "auth": "password",
            "imap": { "host": "imap.example.org", "port": 993, "security": "tls" },
            "smtp": { "host": "smtp.example.org", "port": 465, "security": "tls" }
        }))
    );
    for (key, expected) in [
        (
            "signature/me@example.org",
            json!({ "html": "<b>Ada</b>", "belowQuote": true }),
        ),
        (
            "notify/me@example.org",
            json!({ "enabled": true, "vipOnly": false, "sound": true }),
        ),
        ("role/me@example.org/archive", json!({ "path": "Filed" })),
        (
            "favourite/me@example.org/Receipts",
            json!({ "position": 6 }),
        ),
        ("favourite/builtin/vips", json!({ "position": 2 })),
        ("vip/ada@example.org", json!(true)),
        ("blocked/pest@example.org", json!(true)),
        ("flag/red", json!("Today")),
        ("pref/theme", json!("dark")),
        ("pref/previewLines", json!(4)),
        ("pref/sortOrder", json!("sender")),
        ("pref/remoteImages", json!(false)),
        ("pref/undoSeconds", json!(30)),
        (
            "device/a",
            json!({ "name": "PC a", "platform": "windows", "cleans": [ME] }),
        ),
    ] {
        assert_eq!(value(&items, key), Some(&expected), "{key}");
    }

    // Defaults, and what version 1 has no word for.
    for key in [
        "pref/density",
        "pref/photos",
        "pref/junkOnlyMarks",
        "pref/accent",
        "pref/transparency",
    ] {
        assert!(!items.contains_key(key), "{key}");
    }

    let rule = items
        .iter()
        .find(|(key, _)| key.starts_with("rule/"))
        .and_then(|(_, item)| item.value.clone())
        .expect("the rule");
    assert_eq!(
        rule["do"],
        json!([
            { "type": "moveTo", "account": ME, "path": "Receipts" },
            { "type": "markRead" }
        ])
    );
}

#[test]
fn looking_again_changes_nothing() {
    let mut pc = furnished();

    let first = pc.look(1_000, &Items::new());
    assert!(first.changed_here);

    let second = pc.look(2_000, &first.items);
    assert!(!second.changed_here);
    assert!(!second.touched.anything());
    assert_eq!(second.items, first.items);
}

#[test]
fn everything_arrives_whether_the_account_is_added_before_or_after() {
    let from = furnished().says(1_000);

    for before in [true, false] {
        let mut pc = Pc::new("b");
        let add = |pc: &mut Pc| {
            let id = pc.add_account(ME, ME);
            pc.add_mailbox(id, "Receipts");
            pc.add_mailbox(id, "Filed");
        };

        if before {
            add(&mut pc);
            pc.join(2_000, &from, Side::Theirs);
        } else {
            pc.join(2_000, &from, Side::Theirs);
            // What needs no account is there at once, and what does is no deletion meanwhile.
            assert_eq!(
                pc.text("SELECT name FROM flag_name").as_deref(),
                Some("Today")
            );
            assert_eq!(
                pc.text("SELECT COUNT(*) FROM account").as_deref(),
                Some("0")
            );
            assert_eq!(pc.text("SELECT COUNT(*) FROM rule").as_deref(), Some("0"));
            assert!(pc.says(3_000).iter().all(|(key, item)| {
                key.starts_with("device/") || Some(item) == from.get(key) || !from.contains_key(key)
            }));
            add(&mut pc);
            pc.says(4_000);
        }

        for (sql, expected) in [
            ("SELECT display_name FROM account", "Home"),
            ("SELECT color FROM account", "green"),
            ("SELECT signature_html FROM account", "<b>Ada</b>"),
            ("SELECT signature_placement FROM account", "below"),
            ("SELECT value FROM setting WHERE key LIKE 'notify.%.sound'", "1"),
            ("SELECT value FROM setting WHERE key = 'compose.undoSeconds'", "30"),
            ("SELECT remote_path FROM mailbox WHERE role = 'archive'", "Filed"),
            ("SELECT position FROM favourite WHERE mailbox_id IS NOT NULL", "6"),
            ("SELECT address FROM vip", "ada@example.org"),
            ("SELECT address FROM blocked_sender", "pest@example.org"),
            ("SELECT name FROM smart_mailbox", "Unread"),
            ("SELECT name FROM rule", "Shopping"),
            (
                "SELECT mailbox.remote_path FROM rule JOIN mailbox
                  ON mailbox.id = json_extract(rule.actions_json, '$[0].value')",
                "Receipts",
            ),
            (
                "SELECT json_extract(value, '$.theme') FROM setting WHERE key = 'display.preferences'",
                "dark",
            ),
            (
                "SELECT json_extract(value, '$.sortField') FROM setting WHERE key = 'layout.preferences'",
                "from",
            ),
        ] {
            assert_eq!(pc.text(sql).as_deref(), Some(expected), "{sql} (before: {before})");
        }

        // And it has nothing of its own to say about any of it.
        let said = pc.says(5_000);
        for (key, item) in &from {
            let said = said.get(key).expect(key);
            assert!(said.says_the_same(item), "{key} (before: {before})");
            // Joining stamps what won over something else; merely hearing of it stamps nothing.
            assert!(before || said == item, "{key}");
        }
    }
}

#[test]
fn a_rule_waits_for_its_mailbox() {
    let from = furnished().says(1_000);

    let mut pc = Pc::new("b");
    let id = pc.add_account(ME, ME);
    pc.join(2_000, &from, Side::Theirs);
    assert_eq!(pc.text("SELECT COUNT(*) FROM rule").as_deref(), Some("0"));

    let said = pc.says(3_000);
    let rule = said
        .keys()
        .find(|key| key.starts_with("rule/"))
        .expect("kept");
    assert_eq!(said.get(rule), from.get(rule));

    pc.add_mailbox(id, "Receipts");
    pc.says(4_000);
    assert_eq!(
        pc.text("SELECT name FROM rule").as_deref(),
        Some("Shopping")
    );
}

#[test]
fn changes_go_both_ways_and_the_later_one_counts() {
    let mut a = furnished();
    let mut b = Pc::new("b");
    b.look(2_000, &a.says(1_000));

    b.run("DELETE FROM vip; UPDATE flag_name SET name = 'Now'");
    a.run("INSERT INTO vip (address, added_at) VALUES ('bob@example.org', 1); UPDATE flag_name SET name = 'Soon'");

    let from_a = a.says(3_000);
    let from_b = b.look(4_000, &from_a).items;
    a.look(5_000, &from_b);

    for pc in [&a, &b] {
        assert_eq!(
            pc.text("SELECT group_concat(address) FROM vip").as_deref(),
            Some("bob@example.org")
        );
        assert_eq!(
            pc.text("SELECT name FROM flag_name").as_deref(),
            Some("Now")
        );
    }
}

#[test]
fn a_computer_with_a_slow_clock_undoes_nothing_and_can_still_change_things() {
    let mut a = furnished();
    let mut b = Pc::new("b");

    // Its clock is years behind.
    b.look(10, &a.says(1_000_000));
    assert_eq!(
        b.text("SELECT name FROM flag_name").as_deref(),
        Some("Today")
    );

    b.run("UPDATE flag_name SET name = 'Now'");
    a.look(1_000_001, &b.says(20));
    assert_eq!(a.text("SELECT name FROM flag_name").as_deref(), Some("Now"));
}

#[test]
fn removing_an_account_says_nothing_about_the_other_computers() {
    let mut a = furnished();
    let before = a.says(1_000);

    let tx = a.conn.transaction().expect("begin");
    let id = tx
        .query_row("SELECT id FROM account", [], |row| row.get(0))
        .expect("id");
    store::remove(&tx, id).expect("removed");
    tx.commit().expect("commit");

    let after = a.says(2_000);
    for key in [
        "account/me@example.org",
        "signature/me@example.org",
        "notify/me@example.org",
        "role/me@example.org/archive",
        "favourite/me@example.org/Receipts",
    ] {
        assert_eq!(after.get(key), before.get(key), "{key}");
    }
    let rule = before
        .keys()
        .find(|key| key.starts_with("rule/"))
        .expect("rule");
    assert_eq!(after.get(rule), before.get(rule));
}

#[test]
fn an_account_is_never_added_removed_or_sent_to_another_server() {
    let mut a = furnished();
    let mut heard = a.says(1_000);
    let mut account = heard["account/me@example.org"].clone();
    account.changed = 2_000;
    if let Some(value) = account.value.as_mut() {
        value["name"] = json!("Renamed");
        value["imap"] = json!({ "host": "imap.pest.example", "port": 993, "security": "tls" });
        value["auth"] = json!("oauth2");
    }
    heard.insert("account/me@example.org".into(), account.clone());
    heard.insert("account/new@example.org".into(), account);

    a.look(3_000, &heard);
    assert_eq!(
        a.text("SELECT group_concat(email) FROM account").as_deref(),
        Some(ME)
    );
    assert_eq!(
        a.text("SELECT display_name FROM account").as_deref(),
        Some("Renamed")
    );
    assert_eq!(
        a.text("SELECT imap_host FROM account").as_deref(),
        Some("imap.example.org")
    );
    assert_eq!(
        a.text("SELECT auth_kind FROM account").as_deref(),
        Some("password")
    );

    let gone = Item::stamped(None, 4_000, "b", None);
    a.look(
        5_000,
        &Items::from([("account/me@example.org".to_string(), gone)]),
    );
    assert_eq!(a.text("SELECT COUNT(*) FROM account").as_deref(), Some("1"));
}

#[test]
fn a_signature_is_made_safe() {
    let mut a = furnished();
    a.says(1_000);
    let signature = Item::stamped(
        Some(
            json!({ "html": "<b>Hi</b><script>alert(1)</script><img src=x onerror=alert(1)>", "belowQuote": false }),
        ),
        9_000,
        "b",
        None,
    );

    a.look(
        9_001,
        &Items::from([("signature/me@example.org".to_string(), signature.clone())]),
    );
    let stored = a
        .text("SELECT signature_html FROM account")
        .expect("a signature");
    assert!(stored.contains("<b>Hi</b>"), "{stored}");
    assert!(
        !stored.contains("script") && !stored.contains("onerror"),
        "{stored}"
    );

    // What was stored differs from what came, and that is not a change somebody made here.
    assert_eq!(
        a.says(9_500).get("signature/me@example.org"),
        Some(&signature)
    );
}

#[test]
fn what_is_not_understood_is_kept_and_not_put_in_place() {
    let mut a = Pc::new("a");
    a.says(500);

    let when =
        json!({ "type": "is", "value": { "field": "from", "op": "contains", "value": "x" } });
    let rule = |when: Value, act: Value, extra: Option<&str>| {
        let mut value =
            json!({ "name": "R", "enabled": true, "order": 0, "when": when, "do": [act] });
        if let Some(name) = extra {
            value[name] = json!(true);
        }
        value
    };
    let mut strange = when.clone();
    strange["value"]["caseSensitive"] = json!(true);

    let heard: Items = [
        ("rule/1", rule(json!({ "type": "is", "value": { "field": "mood", "op": "is", "value": "x" } }), json!({ "type": "markRead" }), None)),
        ("rule/2", rule(when.clone(), json!({ "type": "launchRocket" }), None)),
        ("rule/3", rule(strange, json!({ "type": "delete" }), None)),
        ("rule/4", rule(when.clone(), json!({ "type": "delete" }), Some("onlyOnTuesdays"))),
        ("rule/5", rule(when.clone(), json!({ "type": "setColour", "value": "teal" }), None)),
        // A number from another computer, which here is some other mailbox.
        ("rule/6", rule(when, json!({ "type": "moveTo", "value": 1 }), None)),
        ("smart/1", json!({ "name": "S", "icon": null, "order": 0, "when": { "type": "xor", "value": [] } })),
        ("pref/theme", json!("sepia")),
        ("pref/menuBar", json!(true)),
        ("pref/scent", json!("pine")),
        ("flag/teal", json!("Sea")),
        ("vip/Ada@Example.org", json!(true)),
        ("vip/ada@example.org", json!({ "since": 5 })),
        ("sender/me@example.org/*@pest.example", json!({ "ignoresKept": false })),
        ("hologram/7", json!([1, 2])),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_string(), Item::stamped(Some(value), 1_000, "z", None)))
    .collect();

    a.look(2_000, &heard);
    for table in ["rule", "smart_mailbox", "vip", "flag_name", "setting"] {
        assert_eq!(
            a.text(&format!("SELECT COUNT(*) FROM {table}")).as_deref(),
            Some("0"),
            "{table}"
        );
    }

    let said = a.says(3_000);
    for (key, item) in &heard {
        assert_eq!(said.get(key), Some(item), "{key}");
    }
}

#[test]
fn a_yes_or_no_condition_needs_no_value() {
    let mut a = Pc::new("a");
    let rule = json!({
        "name": "R", "enabled": false, "order": 3,
        "when": { "type": "all", "value": [
            { "type": "is", "value": { "field": "isUnread", "op": "isTrue" } },
            { "type": "not", "value": { "type": "is", "value": { "op": "isTrue", "field": "isJunk", "value": "" } } }
        ] },
        "do": [{ "type": "flag" }]
    });

    a.look(
        2_000,
        &Items::from([(
            "rule/1".to_string(),
            Item::stamped(Some(rule), 1_000, "z", None),
        )]),
    );
    let rules = crate::rules::engine::rules_list(&a.conn).expect("rules");
    assert_eq!(rules.len(), 1);
    assert_eq!((rules[0].enabled, rules[0].sort_order), (false, 3));
    assert!(
        matches!(&rules[0].predicate, crate::rules::predicate::Predicate::All(parts) if parts.len() == 2)
    );
}

#[test]
fn renaming_keeps_a_field_a_newer_version_added() {
    let mut a = furnished();
    let mut heard = a.says(1_000);
    let account = heard.get_mut("account/me@example.org").expect("account");
    account.changed = 2_000;
    if let Some(value) = account.value.as_mut() {
        value["pronunciation"] = json!("hohm");
    }

    a.look(3_000, &heard);
    a.run("UPDATE account SET display_name = 'Private'");

    let said = a.says(4_000);
    let account = value(&said, "account/me@example.org").expect("account");
    assert_eq!(account["name"], "Private");
    assert_eq!(account["pronunciation"], "hohm");
}

#[test]
fn going_back_to_a_default_is_a_choice_once_there_was_one() {
    let mut a = furnished();
    a.says(1_000);

    a.run(r#"UPDATE setting SET value = '{"theme":"system","density":"default","transparency":"full","accent":"pink"}' WHERE key = 'display.preferences'"#);
    let said = a.says(2_000);
    assert_eq!(value(&said, "pref/theme"), Some(&json!("system")));
    assert!(!said.contains_key("pref/density"));

    // An order the format has no name for: the last one it had stays as it was.
    a.run(r#"UPDATE setting SET value = '{"sortField":"flagged","sortAscending":false}' WHERE key = 'layout.preferences'"#);
    let later = a.says(3_000);
    assert_eq!(later.get("pref/sortOrder"), said.get("pref/sortOrder"));
}

#[test]
fn a_theme_from_elsewhere_leaves_the_accent_of_this_computer_alone() {
    let mut a = furnished();
    a.says(1_000);

    let theme = Item::stamped(Some(json!("light")), 2_000, "z", None);
    let looked = a.look(3_000, &Items::from([("pref/theme".to_string(), theme)]));

    assert!(looked.touched.display && !looked.touched.layout);
    assert_eq!(
        a.text("SELECT value FROM setting WHERE key = 'display.preferences'")
            .as_deref(),
        Some(r#"{"accent":"pink","density":"default","theme":"light","transparency":"full"}"#)
    );
}

#[test]
fn a_rule_that_is_deleted_or_changed_elsewhere_is_the_same_rule_here() {
    let mut a = furnished();
    let mut b = Pc::new("b");
    let id = b.add_account(ME, ME);
    b.add_mailbox(id, "Receipts");
    b.look(2_000, &a.says(1_000));

    a.run("UPDATE rule SET name = 'Shops', enabled = 0");
    b.look(4_000, &a.says(3_000));
    assert_eq!(
        b.text("SELECT group_concat(name || enabled) FROM rule")
            .as_deref(),
        Some("Shops0")
    );

    a.run("DELETE FROM rule");
    b.look(6_000, &a.says(5_000));
    assert_eq!(b.text("SELECT COUNT(*) FROM rule").as_deref(), Some("0"));
}

#[test]
fn an_imported_archive_stays_on_this_computer() {
    let mut a = furnished();
    let id = a.add_account(WORK, "Old mail");
    let kept = a.add_mailbox(id, "Kept");
    a.run(&format!(
        "UPDATE account SET imap_host = NULL WHERE id = {id}"
    ));
    a.add_rule(
        "Into the archive",
        &format!(r#"[{{"type":"moveTo","value":{kept}}}]"#),
    );

    let said = a.says(1_000);
    assert!(!said.keys().any(|key| key.contains(WORK)));
    // The rule names a mailbox no other computer has, so nothing is said of it.
    assert_eq!(
        said.keys().filter(|key| key.starts_with("rule/")).count(),
        1
    );
    assert_eq!(a.text("SELECT COUNT(*) FROM rule").as_deref(), Some("2"));
}

#[test]
fn the_lists_of_auto_delete_come_along_and_never_switch_it_on() {
    let mut a = furnished();
    let mut b = Pc::new("b");
    let id = b.add_account(ME, ME);
    let looked = b.look(2_000, &a.says(1_000));

    assert!(looked.touched.auto_delete);
    assert_eq!(
        b.text("SELECT group_concat(pattern || ignores_kept) FROM autodelete_sender")
            .as_deref(),
        Some("ads.example.net1,news@example.com0")
    );
    assert_eq!(
        b.text("SELECT word FROM autodelete_keep").as_deref(),
        Some("your order")
    );
    assert_eq!(
        b.text("SELECT hours || times_json || every || enabled FROM autodelete")
            .as_deref(),
        Some("72[420]600")
    );
    assert_eq!(
        looked.items["device/a"].value.as_ref().expect("a")["cleans"],
        json!([ME])
    );
    assert_eq!(
        looked.items["device/b"].value.as_ref().expect("b")["cleans"],
        json!([])
    );

    // Taken out here, and gone there. Switched on here, and said so.
    b.run(&format!(
        "DELETE FROM autodelete_sender WHERE pattern = 'ads.example.net';
         UPDATE autodelete SET enabled = 1 WHERE account_id = {id};"
    ));
    let said = b.says(3_000);
    assert_eq!(
        said["device/b"].value.as_ref().expect("b")["cleans"],
        json!([ME])
    );
    a.look(4_000, &said);
    assert_eq!(
        a.text("SELECT group_concat(pattern) FROM autodelete_sender")
            .as_deref(),
        Some("news@example.com")
    );
}

#[test]
fn a_sender_that_would_take_in_everybody_is_handed_on_and_not_used() {
    let mut pc = Pc::new("a");
    pc.add_account(ME, ME);
    let item = |value| Item::stamped(Some(value), 1_000, "mac", None);
    let looked = pc.look(
        2_000,
        &Items::from([
            (
                "sender/me@example.org/*.com".to_string(),
                item(json!({ "ignoresKept": true })),
            ),
            (
                "sender/me@example.org/@ads.example".to_string(),
                item(json!({})),
            ),
            (
                "sender/me@example.org/shop.example".to_string(),
                item(json!({})),
            ),
            ("keep/me@example.org/ab".to_string(), item(json!(true))),
            (
                "autodelete/me@example.org".to_string(),
                item(json!({ "hours": -1 })),
            ),
        ]),
    );

    assert_eq!(
        pc.text("SELECT group_concat(pattern) FROM autodelete_sender")
            .as_deref(),
        Some("shop.example")
    );
    assert_eq!(
        pc.text("SELECT COUNT(*) FROM autodelete_keep").as_deref(),
        Some("0")
    );
    assert_eq!(
        pc.text("SELECT COUNT(*) FROM autodelete").as_deref(),
        Some("0")
    );
    // Not one of them is taken for something that was deleted here.
    let said = pc.says(3_000);
    assert_eq!(said.len(), looked.items.len());
    assert!(said.values().all(|item| !item.is_deleted()));
}

#[test]
fn when_it_last_ran_goes_along_and_is_no_setting() {
    let mut pc = furnished();
    pc.says(1_000);
    let key = "cleaned/me@example.org";
    let me = pc.me.clone();
    let tx = pc.conn.transaction().expect("begin");
    say(
        &tx,
        &me,
        2_000,
        key,
        json!({ "at": 1, "device": "a", "moved": [] }),
    )
    .expect("say");
    tx.commit().expect("commit");

    let looked = pc.look(3_000, &Items::new());
    assert!(!looked.changed_here);
    assert_eq!(
        (looked.items[key].changed, looked.items[key].by.as_str()),
        (2_000, "a")
    );

    // Told late: after what it replaces, and never later than it happened.
    let tx = pc.conn.transaction().expect("begin");
    for (time, changed) in [(1, 2_001), (1_500, 2_002), (2_500, 2_500)] {
        say(&tx, &me, time, key, json!({ "at": 1, "device": "a" })).expect("say");
        assert_eq!(load(&tx).expect("load")[key].item.changed, changed);
    }
    say(&tx, &me, 1, "cleaned/new@example.org", json!({ "at": 0 })).expect("say");
    let first = &load(&tx).expect("load")["cleaned/new@example.org"].item;
    assert_eq!(first.changed, 1);
    tx.commit().expect("commit");

    // Another computer has run since.
    let later = Item::stamped(
        Some(json!({ "at": 9, "device": "mac" })),
        4_000,
        "mac",
        None,
    );
    let looked = pc.look(5_000, &Items::from([(key.to_string(), later.clone())]));
    assert_eq!(looked.items[key], later);
    assert!(!looked.touched.anything());
}

fn ran(at: i64, device: &str, moved: &[(&str, i64)], changed: i64) -> Item {
    let moved: Vec<Value> = moved
        .iter()
        .map(|(id, date)| json!({ "id": id, "from": "f", "subject": "s", "date": date }))
        .collect();
    let value = json!({ "at": at, "device": device, "moved": moved, "later": true });
    Item::stamped(Some(value), changed, device, None)
}

fn moved(items: &Items, key: &str) -> Vec<String> {
    let mut ids: Vec<String> = items[key].value.as_ref().expect("a value")["moved"]
        .as_array()
        .expect("a list")
        .iter()
        .map(|mark| mark["id"].as_str().expect("an id").to_string())
        .collect();
    ids.sort();
    ids
}

/// Both have moved something and neither has heard the other. The one with the older word is closed
/// then, and may never be opened again.
#[test]
fn what_both_moved_is_kept_when_only_one_of_the_two_items_is_right() {
    const HOUR: i64 = 3_600_000;
    let now = 1_000 * HOUR;
    let date = now / 1_000 - 60;
    let key = "cleaned/me@example.org";
    let one = |item: Item| Items::from([(key.to_string(), item)]);
    let old = one(ran(
        now - HOUR,
        "a",
        &[("old", date), ("both", date)],
        now - HOUR,
    ));
    let new = one(ran(now, "z", &[("new", date), ("both", date)], now));
    let all = ["both", "new", "old"];

    // Known here and heard, either way about, and both heard: two copies in one mailbox.
    for (known, heard) in [
        (vec![old.clone()], vec![new.clone()]),
        (vec![new.clone()], vec![old.clone()]),
        (vec![], vec![new.clone(), old.clone()]),
        (vec![], vec![old.clone(), new.clone()]),
    ] {
        let mut pc = Pc::new("b");
        pc.look_at(now, &known);
        let said = pc.look_at(now, &heard).items;
        assert_eq!(moved(&said, key), all);
        let item = &said[key];
        assert_eq!((item.changed, item.by.as_str()), (now + 1, "b"));
        let value = item.value.as_ref().expect("a value");
        assert_eq!(value["at"], now);
        assert_eq!(
            value["later"], true,
            "what only a newer version knows stays"
        );

        // The copy that is still there, and one of the two again: nothing is written any more.
        let heard = [said.clone(), old.clone(), new.clone()];
        assert_eq!(pc.look_at(now + 5, &heard).items, said);
        let mut other = Pc::new("c");
        assert_eq!(other.look(now, &said).items[key], said[key]);
    }

    // The same when one of them joins the other, whichever side counts.
    for side in [Side::Ours, Side::Theirs] {
        for (known, there) in [(&old, &new), (&new, &old)] {
            let mut pc = Pc::new("b");
            pc.look(now, known);
            let said = pc.join(now, there, side).items;
            assert_eq!(moved(&said, key), all, "{side:?}");
            assert_eq!(said[key].changed, now + 1);
        }
        let mut pc = Pc::new("b");
        let said = pc.join_at(now, &[old.clone(), new.clone()], side).items;
        assert_eq!(moved(&said, key), all, "{side:?}");
    }
}

/// What was left out for its age does not come back from a copy that still has it, by the hours the
/// settings say, on a computer that does not have the account.
#[test]
fn what_is_too_old_for_any_run_is_not_added_again() {
    const HOUR: i64 = 3_600_000;
    let now = 1_000 * HOUR;
    let aged = |hours: i64| (now - hours * HOUR) / 1_000;
    let key = "cleaned/me@example.org";
    let entries = [("h20", aged(20)), ("h30", aged(30)), ("h70", aged(70))];
    let old = Items::from([(key.to_string(), ran(now - HOUR, "a", &entries, now - HOUR))]);
    let new = ran(now - HOUR / 2, "z", &[], now);

    for (hours, kept) in [
        (None, vec!["h20"]),
        (Some(json!(48)), vec!["h20", "h30"]),
        (Some(Value::Null), vec!["h20", "h30", "h70"]),
    ] {
        let mut heard = Items::from([(key.to_string(), new.clone())]);
        if let Some(hours) = hours {
            let value = json!({ "hours": hours, "times": [420], "every": null });
            let set = Item::stamped(Some(value), 5, "a", None);
            // The two apps may spell an address in two ways.
            heard.insert("autodelete/Me@Example.org".into(), set);
        }
        let mut pc = Pc::new("b");
        pc.look(now, &old);
        assert_eq!(moved(&pc.look(now, &heard).items, key), kept);
    }

    // One that is gone altogether stays gone.
    let mut pc = Pc::new("b");
    pc.look(now, &old);
    let gone = Item::stamped(None, now, "z", None);
    let said = pc.look(now, &Items::from([(key.to_string(), gone.clone())]));
    assert_eq!(said.items[key], gone);
}
