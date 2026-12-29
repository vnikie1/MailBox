//! The locked file against the example in docs/settings-format.md, which neither app made.

use super::*;

const CODE: &str = "0123-4567-89AB-CDEF-GHJK-MNPQ";
const KEY: &str = "1fef9f8f70d92641dbdb7faaccf8ad1595758639f6036fbb5784dfc0af763207";
const DATA: &str = "24/3sgpbh99LJVaKJDoAIBMExA/qsVMlYY1hEy0UXJF+LoiPXCCVxK7MXXngMdLYdebg923xLkNESEE+GbafXlcFj5fQReiqVsJsGSCC+nKZ8zrxrtwRtJhBFuczSuwI7Lu/B/R3Txw6gRucJwd489JtkpZ9OWti3RxdG/eRrY8VBVsvQcgtlRE+yQUDLqs=";
const CONTENTS: &str = r#"{"format":"halcyon-settings","items":{"vip/ada@example.org":{"by":"example","changed":1798502400000,"value":true}},"version":1}"#;

fn example() -> serde_json::Value {
    serde_json::json!({
        "halcyon": "settings",
        "version": 1,
        "lock": "code",
        "kdf": "pbkdf2-sha256",
        "rounds": 600_000,
        "salt": "AAECAwQFBgcICQoLDA0ODw==",
        "cipher": "aes-256-gcm",
        "nonce": "AAAAAAAAAAAAAAAB",
        "data": DATA,
    })
}

fn with(field: &str, value: serde_json::Value) -> Vec<u8> {
    let mut file = example();
    file[field] = value;
    file.to_string().into_bytes()
}

fn code() -> Opener {
    Opener::Code(RecoveryCode::typed(CODE).expect("a code"))
}

fn key_of_the_example() -> Key {
    let file = LockedFile::read(example().to_string().as_bytes()).expect("the example is read");
    Key::for_file(&code(), &file).expect("a key")
}

#[test]
fn the_example_opens_to_exactly_what_the_format_says() {
    let file = LockedFile::read(example().to_string().as_bytes()).expect("read");
    let key = key_of_the_example();

    let hex: String = key.bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    assert_eq!(hex, KEY);

    let opened = key.open(&file).expect("opens");
    assert_eq!(String::from_utf8(opened).expect("text"), CONTENTS);
}

#[test]
fn what_is_locked_here_opens_again_and_never_looks_the_same_twice() {
    let key = key_of_the_example();

    let first = key.seal(CONTENTS.as_bytes()).expect("locked");
    let second = key.seal(CONTENTS.as_bytes()).expect("locked");

    // A nonce used twice with one key gives the contents away.
    assert_ne!(first.nonce, second.nonce);
    assert_ne!(first.data, second.data);
    assert_eq!(first.salt(), second.salt());

    let read = LockedFile::read(&first.to_bytes()).expect("read back");
    assert_eq!(read, first);
    assert_eq!(key.open(&read).expect("opens"), CONTENTS.as_bytes());
}

#[test]
fn another_code_opens_nothing() {
    let file = LockedFile::read(example().to_string().as_bytes()).expect("read");
    let other = Opener::Code(RecoveryCode::random());
    let key = Key::for_file(&other, &file).expect("a key");

    assert_eq!(key.open(&file), Err(LockError::DoesNotOpen));
}

#[test]
fn a_password_is_not_tried_on_a_file_locked_with_a_code() {
    let file = LockedFile::read(example().to_string().as_bytes()).expect("read");
    let password = Opener::Password(Password::typed("0123456789ABCDEFGHJKMNPQ"));

    assert!(matches!(
        Key::for_file(&password, &file),
        Err(LockError::DoesNotOpen)
    ));
}

#[test]
fn contents_that_were_changed_do_not_open() {
    let key = key_of_the_example();
    let mut file = key.seal(CONTENTS.as_bytes()).expect("locked");

    let mut data = STANDARD.decode(&file.data).expect("base64");
    data[3] ^= 1;
    file.data = STANDARD.encode(data);

    assert_eq!(key.open(&file), Err(LockError::DoesNotOpen));
}

#[test]
fn a_file_from_a_newer_version_says_so_whatever_else_is_in_it() {
    let newer = serde_json::json!({ "halcyon": "settings", "version": 2, "sealed": [] });

    assert_eq!(
        LockedFile::read(newer.to_string().as_bytes()),
        Err(LockError::Newer)
    );
}

#[test]
fn some_other_file_is_not_taken_for_settings() {
    for other in [
        &b"not json"[..],
        b"{}",
        b"[]",
        br#"{"halcyon":"something else","version":1}"#,
        br#"{"version":1}"#,
    ] {
        assert_eq!(LockedFile::read(other), Err(LockError::NotSettings));
    }
}

#[test]
fn a_file_is_refused_before_a_key_is_made_for_it() {
    for (field, value) in [
        ("rounds", serde_json::json!(99_999)),
        ("rounds", serde_json::json!(5_000_001)),
        ("rounds", serde_json::json!(-1)),
        ("rounds", serde_json::json!(u64::MAX)),
        ("kdf", serde_json::json!("scrypt")),
        ("cipher", serde_json::json!("aes-128-cbc")),
        ("lock", serde_json::json!("nothing")),
        ("version", serde_json::json!(0)),
        ("version", serde_json::json!("1")),
        ("data", serde_json::Value::Null),
    ] {
        assert_eq!(
            LockedFile::read(&with(field, value.clone())),
            Err(LockError::Damaged),
            "{field} = {value}"
        );
    }
}

#[test]
fn a_short_or_unreadable_salt_or_nonce_is_damage_and_not_a_panic() {
    for (field, value) in [
        ("salt", ""),
        ("salt", "AAEC"),
        ("salt", "not base64!"),
        ("nonce", "AAAA"),
        ("nonce", "?"),
        ("data", "?"),
        // Shorter than the tag alone.
        ("data", "AAAA"),
    ] {
        assert_eq!(
            LockedFile::read(&with(field, value.into())),
            Err(LockError::Damaged),
            "{field}: {value}"
        );
        assert_eq!(
            LockedFile::claimed_lock(&with(field, value.into())),
            Some(Lock::Code)
        );
    }

    assert_eq!(LockedFile::claimed_lock(b"a letter"), None);
    assert_eq!(LockedFile::claimed_lock(br#"{"lock":"code"}"#), None);
}

#[test]
fn a_file_from_the_mac_opens_and_is_written_again_letter_for_letter() {
    // Made by Halcyon for Mac with the code of the example, everything in it made up.
    const FROM_THE_MAC: &[u8] = include_bytes!("from_mac.halcyonsettings");
    const INSIDE: &str = r#"{"format":"halcyon-settings","items":{"autodelete/me@x.org":{"by":"mac","changed":1798502400000,"value":{"every":60,"hours":null,"times":[420,1260]}},"favourite/a%2Fb@x.org/100% done/Jan":{"by":"mac","changed":1798502400000,"value":{"position":6}},"gesture/new":{"by":"mac","changed":1798502400000,"value":{"a":[null,-3],"z":1.5}},"keep/me@x.org/größe":{"by":"mac","changed":1798502400000,"value":true},"sender/me@x.org/@ads.example":{"by":"mac","changed":1798502400000,"value":{"ignoresKept":true}},"signature/me@x.org":{"by":"mac","changed":1798502400000,"value":{"belowQuote":false,"html":"<p>Zoë 😀 \"a/b\"</p>"}},"vip/gone@x.org":{"by":"mac","changed":1798502400000}},"version":1}"#;

    let file = LockedFile::read(FROM_THE_MAC).expect("read");
    let opened = Key::for_file(&code(), &file)
        .and_then(|key| key.open(&file))
        .expect("opens");
    assert_eq!(String::from_utf8(opened.clone()).expect("text"), INSIDE);

    let items = super::super::items::read(&opened).expect("items");
    assert_eq!(items.len(), 7);
    assert_eq!(super::super::items::write(&items), opened);

    // And out of the database again, with nothing of it understood here lost.
    let mut pc = super::super::testing::Pc::new("b");
    pc.look(1_000, &items);
    let kept = pc.says(2_000);
    for (key, item) in &items {
        assert_eq!(kept.get(key), Some(item), "{key}");
    }
}

#[test]
fn a_code_is_read_however_it_was_typed() {
    let right = RecoveryCode::typed(CODE).expect("a code");

    for typed in [
        "0123456789abcdefghjkmnpq",
        "  0123 4567 89ab cdef ghjk mnpq\n",
        "0123\u{2013}4567\u{2014}89AB\u{2011}CDEF\u{2212}GHJK-MNPQ",
        "OI23-4567-89AB-CDEF-GHJK-MNPQ",
        "ol23-4567-89ab-cdef-ghjk-mnpq",
    ] {
        assert_eq!(RecoveryCode::typed(typed).as_ref(), Some(&right), "{typed}");
    }

    for wrong in [
        "",
        "0123-4567",
        "0123-4567-89AB-CDEF-GHJK-MNPQR",
        "U123-4567-89AB-CDEF-GHJK-MNPQ",
        "é123-4567-89AB-CDEF-GHJK-MNPQ",
    ] {
        assert!(RecoveryCode::typed(wrong).is_none(), "{wrong}");
    }
}

#[test]
fn a_new_code_can_be_written_down_and_typed_in_again() {
    let code = RecoveryCode::random();
    let shown = code.shown();

    assert_eq!(shown.len(), 29);
    assert!(shown.split('-').all(|part| part.len() == 4));
    assert_eq!(RecoveryCode::typed(&shown), Some(code));
    assert_ne!(RecoveryCode::random(), RecoveryCode::random());
}

#[test]
fn a_password_opens_the_backup_however_its_accents_were_typed() {
    let composed = Opener::Password(Password::typed("caf\u{e9} noir"));
    let decomposed = Opener::Password(Password::typed("cafe\u{301} noir"));

    let file = Key::fresh(&composed)
        .and_then(|key| key.seal(CONTENTS.as_bytes()))
        .expect("locked");
    assert_eq!(file.lock(), Lock::Password);
    // What the format says to write, whatever the tests of the exchange make do with.
    assert_eq!(file.rounds, 600_000);
    assert_eq!(super::super::exchange::Keys::default().rounds(), 600_000);

    let key = Key::for_file(&decomposed, &file).expect("a key");
    assert_eq!(key.open(&file).expect("opens"), CONTENTS.as_bytes());

    assert!(!Password::typed("1234567").is_long_enough());
    assert!(Password::typed("12345678").is_long_enough());
}

#[test]
fn nothing_secret_can_be_printed() {
    let code = RecoveryCode::typed(CODE).expect("a code");
    let printed = format!(
        "{code:?} {:?} {:?}",
        Opener::Code(code.clone()),
        key_of_the_example()
    );

    assert!(!printed.contains("0123"));
    assert!(!printed.contains(&KEY[..8]));
}

/// Not a test of anything here: it prints a file for the other app to open. The code is the one in
/// the format's example, and everything in it is made up.
///
///     cargo test --lib -- --ignored --nocapture a_file_for_the_other_app
#[test]
#[ignore = "prints a file for Halcyon for Mac to open"]
fn a_file_for_the_other_app() {
    let contents = serde_json::json!({
        "format": "halcyon-settings",
        "version": 1,
        "items": {
            "blocked/old@example.org": { "changed": 1_798_502_400_001_i64, "by": "windows" },
            "favourite/a%2Fb@example.org/Work/Done": {
                "value": { "position": 6 }, "changed": 1_798_502_400_002_i64, "by": "windows"
            },
            "flag/red": { "value": "Später", "changed": 1_798_502_400_003_i64, "by": "windows" },
            "rule/00000000-0000-4000-8000-000000000001": {
                "value": {
                    "name": "Shopping", "enabled": true, "order": 0,
                    "when": { "type": "is", "value": { "field": "from", "op": "contains", "value": "shop" } },
                    "do": [{ "type": "moveTo", "account": "me@example.org", "path": "Receipts" }]
                },
                "changed": 1_798_502_400_004_i64, "by": "windows"
            }
        }
    });
    let items = super::super::items::read(contents.to_string().as_bytes()).expect("items");
    let file = Key::fresh(&code())
        .and_then(|key| key.seal(&super::super::items::write(&items)))
        .expect("locked");

    println!("{}", String::from_utf8(file.to_bytes()).expect("text"));
}
