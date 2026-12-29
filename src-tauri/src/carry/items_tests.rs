//! The items: every computer has to come to the same answer, in whatever order it hears.

use proptest::prelude::*;
use serde_json::json;

use super::*;

fn item(value: Value, changed: i64, by: &str) -> Item {
    Item {
        value: Some(value).filter(|value| !value.is_null()),
        changed,
        by: by.into(),
    }
}

fn items(entries: &[(&str, Item)]) -> Items {
    entries
        .iter()
        .map(|(key, item)| ((*key).to_string(), item.clone()))
        .collect()
}

#[test]
fn the_contents_are_written_letter_for_letter_as_the_example_has_them() {
    let example = r#"{"format":"halcyon-settings","items":{"vip/ada@example.org":{"by":"example","changed":1798502400000,"value":true}},"version":1}"#;

    let read = read(example.as_bytes()).expect("read");
    assert_eq!(
        read,
        items(&[(
            "vip/ada@example.org",
            item(json!(true), 1_798_502_400_000, "example")
        )])
    );
    assert_eq!(String::from_utf8(write(&read)).expect("text"), example);
}

#[test]
fn what_is_not_understood_comes_through_unchanged() {
    let contents = json!({
        "format": "halcyon-settings",
        "version": 1,
        "items": {
            "autodelete/me@example.org": { "value": { "hours": null, "times": [60] }, "changed": 5, "by": "mac" },
            "sender/me@example.org/*@pest.example": { "value": { "ignoresKept": false }, "changed": 6, "by": "mac" },
            "hologram/7": { "value": { "depth": [1, { "b": 2, "a": 1.5 }] }, "changed": 7, "by": "later" },
            "pref/scent": { "value": "pine", "changed": 8, "by": "later" },
            "keep/me@example.org/a/b": { "changed": 9, "by": "mac" }
        }
    });

    let once = read(contents.to_string().as_bytes()).expect("read");
    assert_eq!(once.len(), 5);

    let written: Value = serde_json::from_slice(&write(&once)).expect("json");
    assert_eq!(written, contents);
}

#[test]
fn a_newer_version_is_told_apart_from_damage() {
    let with = |format: Value, version: Value| {
        read(
            json!({ "format": format, "version": version, "items": {} })
                .to_string()
                .as_bytes(),
        )
    };

    assert_eq!(with(json!("halcyon-settings"), json!(1)), Ok(Items::new()));
    assert_eq!(
        with(json!("halcyon-settings"), json!(2)),
        Err(ContentsError::Newer)
    );
    assert_eq!(
        with(json!("halcyon-settings"), json!("1")),
        Err(ContentsError::Damaged)
    );
    assert_eq!(with(json!("other"), json!(1)), Err(ContentsError::Damaged));
    assert_eq!(read(b"[]"), Err(ContentsError::Damaged));
}

#[test]
fn an_item_that_is_not_one_keeps_none_of_the_others_out() {
    let contents = json!({
        "format": "halcyon-settings",
        "version": 1,
        "items": {
            "vip/a@example.org": { "value": true, "changed": 1, "by": "a" },
            "vip/b@example.org": { "value": true, "by": "a" },
            "vip/c@example.org": { "value": true, "changed": 1 },
            "vip/d@example.org": { "value": true, "changed": "yesterday", "by": "a" },
            "vip/e@example.org": true
        }
    });

    let read = read(contents.to_string().as_bytes()).expect("read");
    assert_eq!(read.keys().collect::<Vec<_>>(), ["vip/a@example.org"]);
}

#[test]
fn a_null_value_is_a_deletion() {
    let contents = json!({
        "format": "halcyon-settings",
        "version": 1,
        "items": { "vip/a@example.org": { "value": null, "changed": 1.0, "by": "a" } }
    });

    let read = read(contents.to_string().as_bytes()).expect("read");
    assert!(read["vip/a@example.org"].is_deleted());
}

#[test]
fn the_later_change_is_right_and_a_tie_goes_the_same_way_everywhere() {
    let key = "pref/theme";
    let cases = [
        (item(json!("dark"), 2, "a"), item(json!("light"), 1, "b")),
        (item(json!("dark"), 2, "b"), item(json!("light"), 2, "a")),
        (item(json!("light"), 2, "a"), item(json!("dark"), 2, "a")),
        (item(Value::Null, 3, "a"), item(json!("dark"), 2, "z")),
    ];

    for (right, wrong) in cases {
        for (first, second) in [(&right, &wrong), (&wrong, &right)] {
            let mut held = items(&[(key, first.clone())]);
            merge(&mut held, &items(&[(key, second.clone())]));
            assert_eq!(held[key], right);
        }
    }
}

#[test]
fn a_computer_whose_clock_is_behind_can_still_change_things() {
    let theirs = item(json!("dark"), 1_000, "right-time");

    let ours = Item::stamped(Some(json!("light")), 10, "slow", Some(&theirs));
    assert_eq!(ours.changed, 1_001);

    let ours = Item::stamped(Some(json!("light")), 5_000, "fast", Some(&theirs));
    assert_eq!(ours.changed, 5_000);

    let endless = item(json!("dark"), i64::MAX, "broken");
    assert_eq!(
        Item::stamped(None, 10, "slow", Some(&endless)).changed,
        i64::MAX
    );
}

#[test]
fn values_are_compared_by_what_they_say() {
    let same = |a: Value, b: Value| item(a, 1, "a").says_the_same(&item(b, 2, "b"));

    assert!(same(
        json!({ "a": 1, "b": [2] }),
        json!({ "b": [2.0], "a": 1.0 })
    ));
    assert!(!same(json!({ "a": 1 }), json!({ "a": 1, "b": null })));
    assert!(!same(json!([1, 2]), json!([2, 1])));
    assert!(!same(json!(1.5), json!(1)));
}

#[test]
fn keys_are_written_the_way_the_format_has_them() {
    for (key, written) in [
        (
            Key::Role {
                address: "me@example.org".into(),
                role: "sent".into(),
            },
            "role/me@example.org/sent",
        ),
        (
            Key::Favourite {
                address: "a/b%2F@example.org".into(),
                path: "Work/100%/Done".into(),
            },
            "favourite/a%2Fb%252F@example.org/Work/100%/Done",
        ),
        (Key::Builtin("vips".into()), "favourite/builtin/vips"),
        (Key::Vip("a/b@example.org".into()), "vip/a/b@example.org"),
        (Key::Pref("theme".into()), "pref/theme"),
        (
            Key::AutoDelete("me@example.org".into()),
            "autodelete/me@example.org",
        ),
        (
            Key::Sender {
                address: "a/b@example.org".into(),
                pattern: "news/x@example.com".into(),
            },
            "sender/a%2Fb@example.org/news/x@example.com",
        ),
        (
            Key::Keep {
                address: "me@example.org".into(),
                word: "50% off/on".into(),
            },
            "keep/me@example.org/50% off/on",
        ),
    ] {
        assert_eq!(key.to_string(), written);
        assert_eq!(Key::read(written), Some(key));
    }

    for unknown in [
        "",
        "vip",
        "vip/",
        "role/me@example.org",
        "role//sent",
        "favourite/x/",
        "sender/me@example.org",
        "cleaned/me@example.org",
        "hologram/7",
    ] {
        assert_eq!(Key::read(unknown), None, "{unknown}");
    }
}

/// Few keys, few times and few computers, so that ties of every kind come up.
fn any_items() -> impl Strategy<Value = Items> {
    let value = prop_oneof![
        Just(None),
        Just(Some(json!(true))),
        (0..3i64).prop_map(|number| Some(json!({ "n": number }))),
    ];
    let item =
        (value, 0..3i64, "[ab]").prop_map(|(value, changed, by)| Item { value, changed, by });

    proptest::collection::btree_map("(vip|pref|hologram)/[xy]", item, 0..6)
}

fn merged(mut into: Items, from: &Items) -> Items {
    merge(&mut into, from);
    into
}

proptest! {
    #[test]
    fn the_order_things_are_heard_in_makes_no_difference(
        a in any_items(), b in any_items(), c in any_items()
    ) {
        prop_assert_eq!(merged(a.clone(), &b), merged(b.clone(), &a));
        prop_assert_eq!(
            merged(merged(a.clone(), &b), &c),
            merged(a.clone(), &merged(b.clone(), &c))
        );

        let both = merged(a.clone(), &b);
        let mut again = both.clone();
        prop_assert!(!merge(&mut again, &a));
        prop_assert_eq!(again, both);
    }

    #[test]
    fn what_is_written_is_read_back(items in any_items()) {
        prop_assert_eq!(read(&write(&items)), Ok(items));
    }

    #[test]
    fn a_key_reads_back_as_itself(address in "[a%/2F5]{1,8}", path in "[a%/2F5]{1,8}") {
        prop_assume!(address != "builtin");
        let key = Key::Favourite { address, path };
        prop_assert_eq!(Key::read(&key.to_string()), Some(key));
    }
}
