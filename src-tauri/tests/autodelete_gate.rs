//! Auto-Delete, against a real IMAP server.
//!
//! `#[ignore]`d — it needs the rig in `test/dovecot` running and its CA trusted, so it never runs
//! in CI or in `npm run verify`. Run with:
//!
//!   cargo test --test autodelete_gate -- --ignored --nocapture --test-threads=1
//!
//! It has an account of its own there, `cleaner@halcyon.test`: a run begins with a whole sync, and
//! the other account's Inbox holds fifty thousand messages. Every test empties the account first.
//!
//! What goes and what stays is settled in `autodelete::find`, and whose turn it is in
//! `autodelete::turns`. This is about what the server does with it, and about two computers that
//! know of each other only by what is in the settings mailbox.

use std::sync::Arc;

use halcyon_lib::accounts::credentials::{self, Kind, Secret};
use halcyon_lib::accounts::provider::{AuthKind, Provider, Security, ServerSettings};
use halcyon_lib::accounts::store::{self as accounts, NewAccount};
use halcyon_lib::autodelete::run::{run, Job, Outcome, Why};
use halcyon_lib::autodelete::service::AutoDelete;
use halcyon_lib::autodelete::store::{self, Times};
use halcyon_lib::carry::join::Side;
use halcyon_lib::carry::service::Carrier;
use halcyon_lib::db::Db;
use halcyon_lib::sync::engine::SyncEngine;
use halcyon_lib::sync::events::Events;
use halcyon_lib::sync::session::{self, Caps, Credential, ImapSession};

const EMAIL: &str = "cleaner@halcyon.test";
const PASSWORD: &str = "halcyon-test-only";
const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;

fn server() -> ServerSettings {
    ServerSettings {
        host: std::env::var("HALCYON_TEST_IMAP_HOST")
            .unwrap_or_else(|_| "192.168.1.15".to_string()),
        port: std::env::var("HALCYON_TEST_IMAP_PORT")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(9993),
        security: Security::Tls,
    }
}

fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

struct Silent;
impl Events for Silent {
    fn emit(&self, _: &str, _: serde_json::Value) {}
}

/// Takes the made-up password away again, pass or fail.
struct Access;
impl Access {
    fn new() -> Self {
        // The recovery code of these tests goes under the name the app has. In the dev app's build
        // that is where the user's own is.
        assert_eq!(
            halcyon_lib::identity::NAME,
            "Halcyon",
            "never with --features dev-app"
        );
        credentials::store(
            &credentials::reference_for(EMAIL),
            Kind::Password,
            &Secret::new(PASSWORD.to_string()),
        )
        .expect("store test password");
        Self
    }
}
impl Drop for Access {
    fn drop(&mut self) {
        let _ = credentials::purge(&credentials::reference_for(EMAIL));
    }
}

async fn connect() -> (ImapSession, Caps) {
    session::connect(
        &server(),
        EMAIL,
        &Credential::Password(Secret::new(PASSWORD.to_string())),
    )
    .await
    .expect("connect to the rig — see test/dovecot/README.md, \"The certificate\"")
}

/// The account as it is new: nothing in it, and no mailbox but the server's own.
async fn emptied() -> ImapSession {
    use futures::StreamExt;

    let (mut imap, _) = connect().await;
    let paths: Vec<String> = {
        let mut stream = imap.list(Some(""), Some("*")).await.expect("LIST");
        let mut paths = Vec::new();
        while let Some(item) = stream.next().await {
            paths.push(item.expect("LIST response").name().to_string());
        }
        paths
    };

    for path in paths.iter().filter(|path| !path.starts_with("Volatile")) {
        if imap.select(path).await.expect("SELECT").exists > 0 {
            {
                let mut stream = imap
                    .uid_store("1:*", "+FLAGS.SILENT (\\Deleted)")
                    .await
                    .expect("STORE");
                while let Some(item) = stream.next().await {
                    item.expect("STORE response");
                }
            }
            let stream = imap.expunge().await.expect("EXPUNGE");
            futures::pin_mut!(stream);
            while let Some(item) = stream.next().await {
                item.expect("EXPUNGE response");
            }
        }
    }
    imap.examine("INBOX").await.expect("EXAMINE");
    for path in &paths {
        if !["INBOX", "Drafts", "Sent", "Junk", "Trash", "Archive"].contains(&path.as_str())
            && !path.starts_with("Volatile")
        {
            imap.delete(path).await.expect("DELETE");
        }
    }
    imap
}

/// A message that arrived so many hours ago.
async fn put(
    imap: &mut ImapSession,
    path: &str,
    from: &str,
    subject: &str,
    hours: i64,
    flags: Option<&str>,
) {
    let arrived = chrono::Utc::now() - chrono::Duration::hours(hours);
    let id = subject.to_lowercase().replace(' ', "-");
    let message = format!(
        "From: Somebody <{from}>\r\nTo: {EMAIL}\r\nSubject: {subject}\r\n\
         Message-ID: <{id}@gate.test>\r\n\r\nPut here by autodelete_gate.\r\n"
    );
    imap.append(
        path,
        flags,
        Some(&format!(
            "\"{}\"",
            arrived.format("%d-%b-%Y %H:%M:%S +0000")
        )),
        message.as_bytes(),
    )
    .await
    .expect("APPEND");
}

/// The subjects of what a mailbox holds on the server, sorted.
async fn subjects(imap: &mut ImapSession, path: &str) -> Vec<String> {
    use futures::StreamExt;

    if imap.select(path).await.expect("SELECT").exists == 0 {
        return Vec::new();
    }
    let mut stream = imap
        .uid_fetch("1:*", "(UID BODY.PEEK[HEADER.FIELDS (SUBJECT)])")
        .await
        .expect("FETCH");
    let mut found = Vec::new();
    while let Some(item) = stream.next().await {
        let message = item.expect("FETCH response");
        let header = String::from_utf8_lossy(message.header().unwrap_or_default()).to_string();
        found.push(header.trim().trim_start_matches("Subject: ").to_string());
    }
    found.sort();
    found
}

/// What the user does in another mail app: out of the Bin, back where it was.
async fn take_back(imap: &mut ImapSession, subject: &str) {
    imap.select("Trash").await.expect("SELECT");
    let uids = imap
        .uid_search(format!("SUBJECT \"{subject}\""))
        .await
        .expect("SEARCH");
    assert_eq!(uids.len(), 1, "{subject} is in the Bin");
    for uid in uids {
        imap.uid_mv(uid.to_string(), "INBOX").await.expect("MOVE");
    }
}

/// One computer: a store of its own, never the user's, with the account in it.
struct Computer {
    db: Db,
    account: i64,
    engine: SyncEngine,
    carrier: Arc<Carrier>,
    auto: Arc<AutoDelete>,
    _dir: tempfile::TempDir,
}

impl Computer {
    async fn new(senders: &[&str]) -> Self {
        let dir = tempfile::Builder::new()
            .prefix("halcyon-autodelete-gate")
            .tempdir()
            .expect("temp dir");
        let db = Db::open(&dir.path().join("gate.db")).expect("open store");
        let new = NewAccount {
            display_name: "Cleaner".into(),
            email: EMAIL.into(),
            provider: Provider::Other,
            imap: server(),
            smtp: ServerSettings {
                port: 9587,
                security: Security::StartTls,
                ..server()
            },
            auth_kind: AuthKind::Password,
            color: None,
        };
        let senders: Vec<String> = senders.iter().map(|sender| (*sender).to_string()).collect();
        let account = db
            .write(move |tx| {
                let id = accounts::insert(tx, &new)?;
                for sender in &senders {
                    store::add_sender(tx, id, sender)?;
                }
                // Every hour, and on since last week.
                store::set_enabled(tx, id, true, now() - 7 * 24 * HOUR)?;
                store::set_times(
                    tx,
                    id,
                    &Times::of(Some(24), vec![], Some(60)),
                    now() - 7 * 24 * HOUR,
                )?;
                Ok(id)
            })
            .await
            .expect("insert account");

        let events: Arc<dyn Events> = Arc::new(Silent);
        let engine = SyncEngine::new();
        let carrier = Arc::new(Carrier::new(db.clone(), Arc::clone(&events)));
        let auto = Arc::new(AutoDelete::new(
            db.clone(),
            events,
            engine.clone(),
            Arc::clone(&carrier),
        ));
        Self {
            db,
            account,
            engine,
            carrier,
            auto,
            _dir: dir,
        }
    }

    async fn run(&self, why: Why) -> Outcome {
        let job = Job {
            account_id: self.account,
            why,
            began: now(),
            last_run: None,
            cleaned: None,
        };
        run(&self.engine, &Silent, &self.db, &job)
            .await
            .expect("run")
    }

    async fn execute(&self, sql: String) {
        self.db
            .write(move |tx| Ok(tx.execute_batch(&sql)?))
            .await
            .expect("sql");
    }

    async fn text(&self, sql: &'static str) -> Option<String> {
        self.db
            .read(move |conn| Ok(conn.query_row(sql, [], |row| row.get(0)).ok()))
            .await
            .expect("read")
    }

    /// As if the settings had last been exchanged long enough ago for a run to ask again.
    async fn out_of_touch(&self) {
        self.execute(format!(
            "UPDATE setting SET value = '{}' WHERE key = 'carry.last'",
            now() - 14 * MINUTE
        ))
        .await;
    }

    /// The computer that last ran, by what is known here, and when that was.
    async fn holder(&self) -> Option<(String, i64)> {
        let item = self
            .text("SELECT value_json FROM carried WHERE key LIKE 'cleaned/%'")
            .await?;
        let item: serde_json::Value = serde_json::from_str(&item).expect("json");
        Some((
            item["device"].as_str().expect("device").to_string(),
            item["at"].as_i64().expect("at"),
        ))
    }

    async fn id(&self) -> String {
        self.text("SELECT value FROM setting WHERE key = 'carry.device'")
            .await
            .expect("an id")
    }
}

#[tokio::test]
#[ignore = "needs the Dovecot rig in test/dovecot"]
async fn a_run_moves_what_is_listed_and_nothing_else() {
    let _access = Access::new();
    let mut imap = emptied().await;
    imap.create("Shopping").await.expect("CREATE");
    imap.create("Old").await.expect("CREATE");
    imap.create("Old/Deleted Items").await.expect("CREATE");

    for (path, from, subject, hours, flags) in [
        ("INBOX", "news@example.com", "Goes one", 1, None),
        (
            "INBOX",
            "a@mail.example.net",
            "Goes two",
            20,
            Some("(\\Seen)"),
        ),
        ("Shopping", "news@example.com", "Goes three", 2, None),
        ("Archive", "news@example.com", "Goes four", 3, None),
        ("INBOX", "ada@example.org", "Another sender", 1, None),
        (
            "INBOX",
            "news@example.com",
            "Flagged",
            1,
            Some("(\\Flagged)"),
        ),
        ("INBOX", "news@example.com", "Too old", 30, None),
        ("INBOX", "news@example.com", "Your order one", 1, None),
        ("INBOX", EMAIL, "My own", 1, None),
        ("Sent", "news@example.com", "In Sent", 1, None),
        ("Junk", "news@example.com", "In Junk", 1, None),
        (
            "Old/Deleted Items",
            "news@example.com",
            "In an old bin",
            1,
            None,
        ),
    ] {
        put(&mut imap, path, from, subject, hours, flags).await;
    }

    let pc = Computer::new(&["news@example.com", "example.net", "halcyon.test"]).await;
    let account = pc.account;
    pc.db
        .write(move |tx| store::put_keep(tx, account, "your order"))
        .await
        .expect("word");
    let outcome = pc.run(Why::Due).await;

    assert_eq!(
        outcome,
        Outcome {
            moved: 4,
            refused: 0
        }
    );
    assert_eq!(
        subjects(&mut imap, "Trash").await,
        ["Goes four", "Goes one", "Goes three", "Goes two"]
    );
    assert_eq!(
        subjects(&mut imap, "INBOX").await,
        [
            "Another sender",
            "Flagged",
            "My own",
            "Too old",
            "Your order one"
        ]
    );
    for path in ["Shopping", "Archive"] {
        assert!(subjects(&mut imap, path).await.is_empty(), "{path}");
    }
    for path in ["Sent", "Junk", "Old/Deleted Items"] {
        assert_eq!(subjects(&mut imap, path).await.len(), 1, "{path}");
    }

    // Here as there, before anything is read again, and nothing is left to be sent.
    let bin = "SELECT CAST(COUNT(*) AS TEXT) FROM message JOIN mailbox ON mailbox.id = mailbox_id
                WHERE role = 'trash'";
    assert_eq!(pc.text(bin).await.as_deref(), Some("4"));
    assert_eq!(
        pc.text("SELECT CAST(COUNT(*) AS TEXT) FROM pending_op")
            .await
            .as_deref(),
        Some("0")
    );

    // Again: nothing goes twice, and reading the Bin makes no second rows.
    assert_eq!(pc.run(Why::Due).await, Outcome::default());
    assert_eq!(pc.text(bin).await.as_deref(), Some("4"));
    assert_eq!(
        pc.text("SELECT group_concat(DISTINCT state) FROM autodelete_log")
            .await
            .as_deref(),
        Some("moved")
    );
    let _ = emptied().await.logout().await;
}

#[tokio::test]
#[ignore = "needs the Dovecot rig in test/dovecot"]
async fn what_is_taken_back_out_of_the_bin_stays_and_off_is_off() {
    let _access = Access::new();
    let mut imap = emptied().await;
    put(&mut imap, "INBOX", "news@example.com", "Wanted", 1, None).await;
    put(
        &mut imap,
        "INBOX",
        "news@example.com",
        "Other offer",
        1,
        None,
    )
    .await;

    let pc = Computer::new(&["example.com"]).await;
    // Switched off, it does nothing by itself, and does what it is asked.
    pc.execute("UPDATE autodelete SET enabled = 0".into()).await;
    assert_eq!(pc.run(Why::Due).await.moved, 0);
    assert_eq!(pc.run(Why::Asked).await.moved, 2);

    pc.execute("UPDATE autodelete SET enabled = 1".into()).await;
    take_back(&mut imap, "Wanted").await;
    put(&mut imap, "INBOX", "news@example.com", "Next one", 0, None).await;
    assert_eq!(pc.run(Why::Due).await.moved, 1);
    assert_eq!(subjects(&mut imap, "INBOX").await, ["Wanted"]);
    let _ = emptied().await.logout().await;
}

/// The Bin has to be made unwritable from outside, which no mail app can do:
///
///   docker exec halcyon-dovecot chmod 500 /srv/mail/cleaner@halcyon.test/Maildir/.Trash/{cur,new,tmp}
///
/// and `HALCYON_GATE_SHUT_BIN=1` says that this was done.
#[tokio::test]
#[ignore = "needs the Dovecot rig in test/dovecot, and its Bin shut by hand"]
async fn what_the_server_will_not_move_stays_where_it_is_and_is_tried_again() {
    if std::env::var("HALCYON_GATE_SHUT_BIN").is_err() {
        println!("  skipped: HALCYON_GATE_SHUT_BIN is not set");
        return;
    }
    let _access = Access::new();
    let (mut imap, _) = connect().await;
    put(&mut imap, "INBOX", "news@example.com", "Refused", 1, None).await;

    let pc = Computer::new(&["example.com"]).await;
    for _ in 0..2 {
        let outcome = pc.run(Why::Due).await;
        println!("  the server's answer: {outcome:?}");
        assert_eq!((outcome.moved, outcome.refused), (0, 1));
        assert_eq!(subjects(&mut imap, "INBOX").await, ["Refused"]);
        // Not in the Bin here either, and one line for it however often it is tried.
        assert_eq!(
            pc.text(
                "SELECT role || uid || (SELECT group_concat(state) FROM autodelete_log)
                   FROM message JOIN mailbox ON mailbox.id = mailbox_id"
            )
            .await
            .map(|text| text.trim_matches(|c: char| c.is_ascii_digit()).to_string())
            .map(|text| text.replace(|c: char| c.is_ascii_digit(), "")),
            Some("inboxrefused".into())
        );
    }
}

/// The user's question: with both open only one runs, and with one closed the other does.
#[tokio::test]
#[ignore = "needs the Dovecot rig in test/dovecot"]
async fn two_computers_take_turns_through_the_settings_mailbox() {
    let _access = Access::new();
    let mut imap = emptied().await;
    let list = ["example.com"];

    // The first has been doing it alone, and last did three hours ago. It moved something then.
    put(
        &mut imap,
        "INBOX",
        "news@example.com",
        "From before",
        1,
        None,
    )
    .await;
    let mac = Computer::new(&list).await;
    assert_eq!(mac.run(Why::Due).await.moved, 1);
    let account = mac.account;
    mac.db
        .write(move |tx| store::ran(tx, account, now() - 3 * HOUR, 1, 0))
        .await
        .expect("ran");
    let code = mac
        .carrier
        .turn_on(mac.account, false)
        .await
        .expect("turn on");

    // Alone, it says nothing of it.
    assert_eq!(mac.holder().await, None);

    let pc = Computer::new(&list).await;
    pc.carrier
        .enter(pc.account, &code, Side::Theirs)
        .await
        .expect("enter");
    let (mac_id, pc_id) = (mac.id().await, pc.id().await);
    assert_ne!(mac_id, pc_id);

    // The user has taken that one back meanwhile, and there is new mail.
    take_back(&mut imap, "From before").await;
    put(&mut imap, "INBOX", "news@example.com", "New one", 0, None).await;

    // Both look at the same moment. The first hears of the second, says what it did, and runs.
    mac.carrier.sync_now().await.expect("exchange");
    mac.auto.round().await.expect("round");
    assert_eq!(subjects(&mut imap, "INBOX").await, ["From before"]);
    let (holder, at) = mac.holder().await.expect("said");
    assert_eq!(holder, mac_id);

    // The second is open too, and leaves it alone.
    put(&mut imap, "INBOX", "news@example.com", "Next one", 0, None).await;
    pc.out_of_touch().await;
    pc.auto.round().await.expect("round");
    assert_eq!(pc.holder().await, Some((mac_id.clone(), at)));
    assert_eq!(
        subjects(&mut imap, "INBOX").await,
        ["From before", "Next one"],
        "both ran"
    );

    // The first is closed, and has not been heard of for 80 minutes.
    let silent = at - 80 * MINUTE;
    for computer in [&mac, &pc] {
        computer
            .execute(format!(
                "UPDATE carried
                    SET value_json = json_set(value_json, '$.at', {silent}), changed_at = {}
                  WHERE key LIKE 'cleaned/%';
                 UPDATE autodelete SET last_run_at = {silent} WHERE last_run_at IS NOT NULL;",
                now()
            ))
            .await;
    }
    pc.carrier.sync_now().await.expect("exchange");
    pc.out_of_touch().await;
    pc.auto.round().await.expect("round");

    // The second has taken over. What the user took back from the first is left alone.
    assert_eq!(pc.holder().await.expect("said").0, pc_id);
    assert_eq!(subjects(&mut imap, "INBOX").await, ["From before"]);

    // The first is opened again. Its last run was long ago, and it finds that it is done.
    put(&mut imap, "INBOX", "news@example.com", "Last one", 0, None).await;
    mac.out_of_touch().await;
    mac.auto.round().await.expect("round");
    assert_eq!(mac.holder().await.expect("heard").0, pc_id);
    assert_eq!(
        subjects(&mut imap, "INBOX").await,
        ["From before", "Last one"]
    );

    // Without the settings the one that does not have the job waits, and says why.
    for computer in [&mac, &pc] {
        computer
            .execute(format!(
                "UPDATE carried SET value_json = json_set(value_json, '$.at', {silent})
                  WHERE key LIKE 'cleaned/%';
                 UPDATE autodelete SET last_run_at = {silent};"
            ))
            .await;
    }
    mac.out_of_touch().await;
    credentials::delete("halcyon:settings", Kind::RecoveryCode).expect("lose the code");
    mac.auto.round().await.expect("round");
    let status = mac
        .auto
        .status(mac.account)
        .await
        .expect("status")
        .expect("account");
    assert!(status.waits_for_sync);
    assert!(status.helpers[0].has_the_job);
    assert_eq!(subjects(&mut imap, "INBOX").await.len(), 2);

    // Asked by the user, it runs all the same.
    assert_eq!(mac.auto.run_now(mac.account).await.expect("run").moved, 1);
    assert_eq!(subjects(&mut imap, "INBOX").await, ["From before"]);

    let _ = credentials::delete("halcyon:settings", Kind::RecoveryCode);
    let _ = credentials::delete("halcyon:settings-before", Kind::RecoveryCode);
    let _ = emptied().await.logout().await;
}
