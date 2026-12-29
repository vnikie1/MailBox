//! Settings shared through a mailbox, against a real IMAP server.
//!
//! `#[ignore]`d — it needs the rig in `test/dovecot` running and its CA trusted, so it never runs
//! in CI or in `npm run verify`. Run with:
//!
//!   cargo test --test carry_gate -- --ignored --nocapture --test-threads=1
//!
//! Not at the same time as `dovecot_gate` or `folders_gate`: all three keep the rig's password
//! under the same Credential Manager entry.
//!
//! What the exchange does when a step fails is settled in `carry::exchange`, with a made-up place.
//! This is about the place itself: whether the mailbox is made, whether a file that was appended
//! comes back byte for byte, whether removing removes that and nothing else, and whether the
//! mailbox goes when it is empty and stays when it is not.

use halcyon_lib::accounts::credentials::{self, Kind, Secret};
use halcyon_lib::accounts::provider::{AuthKind, Provider, Security, ServerSettings};
use halcyon_lib::accounts::store::{self, NewAccount};
use halcyon_lib::carry::exchange::{
    enter, leave, new_code, peek, round, start, Home, Keys, Leaving, Place, Trouble,
};
use halcyon_lib::carry::join::Side;
use halcyon_lib::carry::local::Local;
use halcyon_lib::carry::mailbox::SettingsMailbox;
use halcyon_lib::db::Db;
use halcyon_lib::sync::session::{self, Credential};

fn host() -> String {
    std::env::var("HALCYON_TEST_IMAP_HOST").unwrap_or_else(|_| "192.168.1.15".to_string())
}

fn port() -> u16 {
    std::env::var("HALCYON_TEST_IMAP_PORT")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(9993)
}

const TEST_EMAIL: &str = "tester@halcyon.test";
const TEST_PASSWORD: &str = "halcyon-test-only";

/// One computer: a store of its own, never the user's, with the rig's account in it.
struct Computer {
    db: Db,
    account: i64,
    home: Local,
    keys: Keys,
    _dir: tempfile::TempDir,
}

impl Computer {
    async fn new(name: &str) -> Self {
        let dir = tempfile::Builder::new()
            .prefix("halcyon-carry-gate")
            .tempdir()
            .expect("temp dir");
        let db = Db::open(&dir.path().join("gate.db")).expect("open store");

        let server = |port, security| ServerSettings {
            host: host(),
            port,
            security,
        };
        let new = NewAccount {
            display_name: TEST_EMAIL.into(),
            email: TEST_EMAIL.into(),
            provider: Provider::Other,
            imap: server(port(), Security::Tls),
            smtp: server(9587, Security::StartTls),
            auth_kind: AuthKind::Password,
            color: None,
        };
        let account = db
            .write(move |tx| store::insert(tx, &new))
            .await
            .expect("insert account");

        let mut home = Local::filed_under(&db, &format!("halcyon:carry-gate-{name}"))
            .await
            .expect("home");
        home.save(None);

        Self {
            db,
            account,
            home,
            keys: Keys::default(),
            _dir: dir,
        }
    }

    async fn place(&self) -> SettingsMailbox {
        SettingsMailbox::open(&self.db, self.account)
            .await
            .expect("connect to the rig — see test/dovecot/README.md, \"The certificate\"")
    }

    async fn name_red(&self, name: &str) {
        let name = name.to_string();
        self.db
            .write(move |tx| {
                tx.execute(
                    "INSERT INTO flag_name (color, name) VALUES ('red', ?1)
                     ON CONFLICT(color) DO UPDATE SET name = excluded.name",
                    [name],
                )?;
                Ok(())
            })
            .await
            .expect("write");
    }

    async fn red(&self) -> Option<String> {
        self.db
            .read(|conn| {
                Ok(conn
                    .query_row(
                        "SELECT name FROM flag_name WHERE color = 'red'",
                        [],
                        |row| row.get(0),
                    )
                    .ok())
            })
            .await
            .expect("read")
    }

    /// One look, over a connection of its own, as the app does it.
    async fn round(&mut self) -> Result<bool, Trouble> {
        let mut codes = self.home.codes().expect("Sync is on");
        let mut place = self.place().await;
        let done = round(&mut self.home, &mut place, &mut codes, &mut self.keys).await;
        place.close().await;
        done.map(|round| round.wrote)
    }
}

async fn copies(computer: &Computer) -> usize {
    let mut place = computer.place().await;
    let count = place.read_all().await.expect("read").len();
    place.close().await;
    count
}

/// Leaves the rig as it was found, whatever a run before this one did.
async fn clear(computer: &Computer) {
    let mut place = computer.place().await;
    let ids: Vec<String> = place
        .read_all()
        .await
        .expect("read")
        .into_iter()
        .map(|copy| copy.id)
        .collect();
    place.remove(&ids).await.expect("remove");
    place.take_away().await.expect("take away");
    place.close().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the Dovecot rig"]
async fn two_computers_share_their_settings_through_a_real_mailbox() {
    credentials::store(
        &credentials::reference_for(TEST_EMAIL),
        Kind::Password,
        &Secret::new(TEST_PASSWORD.to_string()),
    )
    .expect("store test password");

    let mut a = Computer::new("a").await;
    let mut b = Computer::new("b").await;
    clear(&a).await;

    // Turned on where there is nothing: the mailbox is made, and the copy read back.
    a.name_red("Heute, später").await;
    let mut place = a.place().await;
    assert!(!place.is_there());
    let codes = start(&mut a.home, &mut place, &mut a.keys, false)
        .await
        .expect("turned on");
    assert!(place.is_there());
    place.close().await;
    assert_eq!(copies(&a).await, 1);
    println!("turned on, one copy");

    // The other is let in with the code, and hears what there is.
    b.name_red("Mine").await;
    let mut place = b.place().await;
    let asked = peek(&mut b.home, &mut place, &codes.current, &mut b.keys)
        .await
        .expect("opens");
    assert_eq!(asked.len(), 1);
    enter(
        &mut b.home,
        &mut place,
        &codes.current,
        None,
        Side::Theirs,
        &mut b.keys,
    )
    .await
    .expect("let in");
    place.close().await;
    assert_eq!(b.red().await.as_deref(), Some("Heute, später"));
    println!("let in");

    // Back and forth, with one copy left each time and none added for nothing.
    b.name_red("Now").await;
    assert!(b.round().await.expect("round"));
    assert!(!a.round().await.expect("round"));
    assert_eq!(a.red().await.as_deref(), Some("Now"));
    assert!(!b.round().await.expect("round"));
    assert_eq!(copies(&a).await, 1);
    println!("a change went across");

    // A new code.
    let mut codes = a.home.codes().expect("codes");
    let mut place = a.place().await;
    new_code(&mut a.home, &mut place, &mut codes, &mut a.keys)
        .await
        .expect("a new code");
    place.close().await;
    assert!(matches!(b.round().await, Err(Trouble::OtherCode)));
    let own = b.home.codes();
    let mut place = b.place().await;
    enter(
        &mut b.home,
        &mut place,
        &codes.current,
        own.as_ref(),
        Side::Theirs,
        &mut b.keys,
    )
    .await
    .expect("let in again");
    place.close().await;
    assert_eq!(copies(&a).await, 1);
    println!("a new code");

    // Off for good: the copy goes, and the mailbox with it.
    let codes = a.home.codes().expect("codes");
    let mut place = a.place().await;
    leave(
        &mut a.home,
        &mut place,
        &codes,
        &mut a.keys,
        Leaving::Nothing,
    )
    .await
    .expect("left");
    place.close().await;
    let place = a.place().await;
    assert!(!place.is_there());
    place.close().await;
    println!("off, and nothing is left");

    a.home.save(None);
    b.home.save(None);
    let _ = credentials::delete(&credentials::reference_for(TEST_EMAIL), Kind::Password);
}

/// Takes this run's own messages out of the rig's bin again.
async fn tidy_the_bin(run: u32) {
    use futures::TryStreamExt;

    let server = ServerSettings {
        host: host(),
        port: port(),
        security: Security::Tls,
    };
    let password = Credential::Password(Secret::new(TEST_PASSWORD.to_string()));
    let (mut imap, _) = session::connect(&server, TEST_EMAIL, &password)
        .await
        .expect("connect");
    imap.select("Trash").await.expect("select");
    let ours = imap
        .uid_search(format!("HEADER Subject \"carry gate {run}.\""))
        .await
        .expect("search");
    for uid in ours {
        let uid = uid.to_string();
        let _: Vec<_> = imap
            .uid_store(&uid, "+FLAGS.SILENT (\\Deleted)")
            .await
            .expect("store")
            .try_collect()
            .await
            .expect("store");
        let _: Vec<_> = imap
            .uid_expunge(&uid)
            .await
            .expect("expunge")
            .try_collect()
            .await
            .expect("expunge");
    }
    let _ = imap.logout().await;
}

/// How many messages the rig's bin holds, after adding one that has nothing to do with this.
async fn bin_with(message: Option<&str>) -> u32 {
    let server = ServerSettings {
        host: host(),
        port: port(),
        security: Security::Tls,
    };
    let password = Credential::Password(Secret::new(TEST_PASSWORD.to_string()));
    let (mut imap, _) = session::connect(&server, TEST_EMAIL, &password)
        .await
        .expect("connect");
    if let Some(message) = message {
        imap.append("Trash", Some("(\\Seen)"), None, message.as_bytes())
            .await
            .expect("append");
    }
    let held = imap.select("Trash").await.expect("select").exists;
    let _ = imap.logout().await;
    held
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the Dovecot rig"]
async fn deleting_through_the_bin_deletes_nothing_else_there() {
    credentials::store(
        &credentials::reference_for(TEST_EMAIL),
        Kind::Password,
        &Secret::new(TEST_PASSWORD.to_string()),
    )
    .expect("store test password");

    let mut a = Computer::new("a").await;
    clear(&a).await;

    // Mail of the user's own: one like any other, one without a Message-ID, and one whose
    // Message-ID contains the end of ours.
    let run = std::process::id();
    let before = bin_with(None).await;
    for id in [
        format!("Message-ID: <holiday-{run}@example.org>\r\n"),
        String::new(),
        format!("Message-ID: <{run}-1@halcyon.invalid>\r\n"),
    ] {
        bin_with(Some(&format!(
            "From: a@example.org\r\nSubject: carry gate {run}.\r\n{id}\r\nKeep me\r\n"
        )))
        .await;
    }
    assert_eq!(bin_with(None).await, before + 3);

    // Three copies go through the bin: one for each change, and the last.
    let mut place = a.place().await;
    place.delete_through_the_bin();
    let mut codes = start(&mut a.home, &mut place, &mut a.keys, false)
        .await
        .expect("on");
    for name in ["One", "Two"] {
        a.name_red(name).await;
        round(&mut a.home, &mut place, &mut codes, &mut a.keys)
            .await
            .expect("round");
    }
    assert_eq!(place.read_all().await.expect("read").len(), 1);
    leave(
        &mut a.home,
        &mut place,
        &codes,
        &mut a.keys,
        Leaving::Nothing,
    )
    .await
    .expect("left");
    place.close().await;

    assert_eq!(bin_with(None).await, before + 3, "only our own copies went");
    println!(
        "three copies went through the bin, and {} other messages stayed",
        before + 3
    );

    tidy_the_bin(run).await;
    assert_eq!(bin_with(None).await, before);
    a.home.save(None);
    let _ = credentials::delete(&credentials::reference_for(TEST_EMAIL), Kind::Password);
}
