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
use halcyon_lib::autodelete::run::{clear, read, Job, Outcome, Why};
use halcyon_lib::autodelete::service::AutoDelete;
use halcyon_lib::autodelete::store::{self, Times};
use halcyon_lib::carry::join::Side;
use halcyon_lib::carry::service::Carrier;
use halcyon_lib::db::{write, Db};
use halcyon_lib::sync::engine::SyncEngine;
use halcyon_lib::sync::events::Events;
use halcyon_lib::sync::ops;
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
        Self::at(server(), senders).await
    }

    /// With its mail server at some other address, for one that is not always there.
    async fn at(imap: ServerSettings, senders: &[&str]) -> Self {
        let dir = tempfile::Builder::new()
            .prefix("halcyon-autodelete-gate")
            .tempdir()
            .expect("temp dir");
        let db = Db::open(&dir.path().join("gate.db")).expect("open store");
        let new = NewAccount {
            display_name: "Cleaner".into(),
            email: EMAIL.into(),
            provider: Provider::Other,
            imap,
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
        read(&self.engine, &Silent, &self.db, self.account)
            .await
            .expect("read");
        clear(&self.engine, &Silent, &self.db, &job)
            .await
            .expect("clear")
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
    pc.auto.has_settled();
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

    pc.auto.woken();
    // Just opened, it leaves the job to the first for three minutes: that one may have been opened
    // in the same moment.
    pc.auto.round().await.expect("round");
    assert_eq!(pc.holder().await.expect("said").0, mac_id);
    // After that it asks once more before it takes the job, however fresh its knowledge is.
    pc.auto.has_settled();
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
    mac.auto.has_settled();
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

/// Killed in the middle of a run, and opened again when the other has long taken over: what it did is
/// told, and what it says of when is not believed any more.
#[tokio::test]
#[ignore = "needs the Dovecot rig in test/dovecot"]
async fn one_that_was_killed_tells_what_it_moved_and_does_not_take_the_job_back() {
    let _access = Access::new();
    let mut imap = emptied().await;
    let list = ["example.com"];
    put(&mut imap, "INBOX", "news@example.com", "Moved", 1, None).await;

    let mac = Computer::new(&list).await;
    assert_eq!(mac.run(Why::Due).await.moved, 1);
    let three_hours_ago = now() - 3 * HOUR;
    let account = mac.account;
    mac.db
        .write(move |tx| store::ran(tx, account, three_hours_ago, 1, 0))
        .await
        .expect("ran");
    let code = mac
        .carrier
        .turn_on(mac.account, false)
        .await
        .expect("turn on");
    let pc = Computer::new(&list).await;
    pc.carrier
        .enter(pc.account, &code, Side::Theirs)
        .await
        .expect("enter");
    mac.carrier.sync_now().await.expect("exchange");

    // As a kill leaves it: the server has moved the message, and nobody here has heard of it.
    mac.execute(
        "UPDATE autodelete_log SET state = 'moving'; UPDATE message SET mailbox_id = 1;".into(),
    )
    .await;

    // The other takes over, and the user takes the message back.
    pc.auto.has_settled();
    pc.execute("UPDATE autodelete SET last_run_at = NULL".into())
        .await;
    assert_eq!(pc.auto.run_now(pc.account).await.expect("run").moved, 0);
    let (holder, at) = pc.holder().await.expect("said");
    assert_eq!(holder, pc.id().await);
    take_back(&mut imap, "Moved").await;

    // Opened again. It has not heard of the other yet, and its own last run is three hours old.
    mac.out_of_touch().await;
    mac.auto.round().await.expect("round");
    assert_eq!(
        mac.holder().await,
        Some((pc.id().await, at)),
        "it took the job back"
    );
    // A minute later it finds the newer word without what it moved, and adds it.
    mac.auto.round().await.expect("round");

    // The other has been told, and leaves the message alone.
    pc.carrier.sync_now().await.expect("exchange");
    assert_eq!(pc.holder().await, Some((pc.id().await, at)));
    assert_eq!(pc.auto.run_now(pc.account).await.expect("run").moved, 0);
    assert_eq!(subjects(&mut imap, "INBOX").await, ["Moved"]);

    let _ = credentials::delete("halcyon:settings", Kind::RecoveryCode);
    let _ = credentials::delete("halcyon:settings-before", Kind::RecoveryCode);
    let _ = emptied().await.logout().await;
}

/// The server, through a door on this computer that turns away whoever comes while it is shut.
struct Door {
    port: u16,
    /// How many are still to be turned away.
    shut: Arc<std::sync::atomic::AtomicUsize>,
}

impl Door {
    async fn new() -> Self {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listen");
        let port = listener.local_addr().expect("address").port();
        let shut = Arc::new(AtomicUsize::new(0));

        let turned_away = Arc::clone(&shut);
        tokio::spawn(async move {
            while let Ok((mut app, _)) = listener.accept().await {
                let is_shut = turned_away
                    .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
                        left.checked_sub(1)
                    })
                    .is_ok();
                if is_shut {
                    continue;
                }
                tokio::spawn(async move {
                    let there = server();
                    let imap = tokio::net::TcpStream::connect((there.host, there.port)).await;
                    if let Ok(mut imap) = imap {
                        let _ = tokio::io::copy_bidirectional(&mut app, &mut imap).await;
                    }
                });
            }
        });
        Self { port, shut }
    }

    fn turn_away(&self, how_many: usize) {
        self.shut
            .store(how_many, std::sync::atomic::Ordering::SeqCst);
    }
}

/// The network comes back while the one with the job is trying to read its mail. What the other did
/// meanwhile has to be heard before anything is moved. And the user who presses Run Now has often
/// just taken something back.
#[tokio::test]
#[ignore = "needs the Dovecot rig in test/dovecot"]
async fn what_the_other_did_is_heard_before_anything_goes() {
    let _access = Access::new();
    let mut imap = emptied().await;
    let list = ["example.com"];
    let door = Door::new().await;

    // This one has the job, and last ran three hours ago.
    let mac = Computer::at(
        ServerSettings {
            host: "127.0.0.1".into(),
            port: door.port,
            security: Security::Tls,
        },
        &list,
    )
    .await;
    let account = mac.account;
    mac.db
        .write(move |tx| store::ran(tx, account, now() - 3 * HOUR, 0, 0))
        .await
        .expect("ran");
    let code = mac
        .carrier
        .turn_on(mac.account, false)
        .await
        .expect("turn on");
    let pc = Computer::new(&list).await;
    pc.carrier
        .enter(pc.account, &code, Side::Theirs)
        .await
        .expect("enter");
    mac.carrier.sync_now().await.expect("exchange");

    // The other moves something meanwhile, and the user takes it back.
    put(&mut imap, "INBOX", "news@example.com", "Rescued", 1, None).await;
    assert_eq!(pc.auto.run_now(pc.account).await.expect("run").moved, 1);
    take_back(&mut imap, "Rescued").await;
    let word = pc.holder().await;

    // The first question is turned away, and the mail can be read a moment later.
    mac.out_of_touch().await;
    door.turn_away(1);
    mac.auto.round().await.expect("round");
    assert_eq!(subjects(&mut imap, "INBOX").await, ["Rescued"]);
    assert_eq!(mac.holder().await, word, "it ran without having heard");
    let status = mac
        .auto
        .status(mac.account)
        .await
        .expect("status")
        .expect("account");
    assert_eq!(status.trouble, None, "a run another has made is no failure");

    // Run Now, seconds after an exchange that did not know of this one yet.
    put(&mut imap, "INBOX", "news@example.com", "Again", 1, None).await;
    assert_eq!(pc.auto.run_now(pc.account).await.expect("run").moved, 1);
    take_back(&mut imap, "Again").await;
    assert_eq!(mac.auto.run_now(mac.account).await.expect("run").moved, 0);
    assert_eq!(subjects(&mut imap, "INBOX").await, ["Again", "Rescued"]);

    let _ = credentials::delete("halcyon:settings", Kind::RecoveryCode);
    let _ = credentials::delete("halcyon:settings-before", Kind::RecoveryCode);
    let _ = emptied().await.logout().await;
}

/// Auto-Delete is on on one computer only, and the user presses Run Now on the other. Each has to know
/// what the other has moved, and however short ago the two last heard of each other.
#[tokio::test]
#[ignore = "needs the Dovecot rig in test/dovecot"]
async fn where_it_is_on_on_one_computer_only_both_know_what_was_taken_back() {
    let _access = Access::new();
    let mut imap = emptied().await;
    let list = ["example.com"];

    // On here, and last run three hours ago.
    let pc = Computer::new(&list).await;
    let account = pc.account;
    let is_due = "UPDATE autodelete SET last_run_at = last_run_at - 10800000;
                  UPDATE carried SET value_json = json_set(value_json, '$.at', json_extract(value_json, '$.at') - 10800000)
                   WHERE key LIKE 'cleaned/%' AND json_extract(value_json, '$.at') > 0;";
    pc.db
        .write(move |tx| store::ran(tx, account, now() - 3 * HOUR, 0, 0))
        .await
        .expect("ran");
    let code = pc
        .carrier
        .turn_on(pc.account, false)
        .await
        .expect("turn on");
    // Off there.
    let mac = Computer::new(&list).await;
    mac.execute("UPDATE autodelete SET enabled = 0".into())
        .await;
    mac.carrier
        .enter(mac.account, &code, Side::Theirs)
        .await
        .expect("enter");
    pc.carrier.sync_now().await.expect("exchange");

    // Moved by the other, taken back, and this one is due seconds after it last heard anything.
    put(&mut imap, "INBOX", "news@example.com", "Wanted", 1, None).await;
    assert_eq!(mac.auto.run_now(mac.account).await.expect("run").moved, 1);
    take_back(&mut imap, "Wanted").await;
    put(&mut imap, "INBOX", "news@example.com", "Offer", 1, None).await;
    pc.auto.round().await.expect("round");
    assert_eq!(subjects(&mut imap, "INBOX").await, ["Wanted"]);
    assert_eq!(subjects(&mut imap, "Trash").await, ["Offer"]);

    // The other way about: moved by this one, taken back, and the other is asked for a run.
    take_back(&mut imap, "Offer").await;
    assert_eq!(mac.auto.run_now(mac.account).await.expect("run").moved, 0);
    assert_eq!(subjects(&mut imap, "INBOX").await, ["Offer", "Wanted"]);

    // One that has moved nothing has nothing to tell.
    let word = "SELECT changed_at || value_json FROM carried WHERE key LIKE 'cleaned/%'";
    let before = pc.text(word).await;
    assert!(before.is_some());
    assert_eq!(pc.auto.run_now(pc.account).await.expect("run").moved, 0);
    assert_eq!(pc.text(word).await, before);

    // On on both, and this one has the job. The other runs in between because it was asked to.
    mac.execute("UPDATE autodelete SET enabled = 1".into())
        .await;
    pc.execute(is_due.into()).await;
    pc.carrier.sync_now().await.expect("exchange");
    mac.carrier.sync_now().await.expect("exchange");
    pc.carrier.sync_now().await.expect("exchange");
    put(&mut imap, "INBOX", "news@example.com", "Third", 1, None).await;
    assert_eq!(mac.auto.run_now(mac.account).await.expect("run").moved, 1);
    take_back(&mut imap, "Third").await;
    pc.auto.round().await.expect("round");
    assert_eq!(
        subjects(&mut imap, "INBOX").await,
        ["Offer", "Third", "Wanted"]
    );

    let _ = credentials::delete("halcyon:settings", Kind::RecoveryCode);
    let _ = credentials::delete("halcyon:settings-before", Kind::RecoveryCode);
    let _ = emptied().await.logout().await;
}

/// What a message is moved by when the user does it here: here at once, and queued for the server.
async fn move_by_hand(pc: &Computer, subject: &str, to: &str) {
    let (subject, to) = (subject.to_string(), to.to_string());
    pc.db
        .write(move |tx| {
            let id = tx.query_row(
                "SELECT id FROM message WHERE subject = ?1",
                [subject],
                |row| row.get::<_, i64>(0),
            )?;
            let mailbox = tx.query_row(
                "SELECT id FROM mailbox WHERE remote_path = ?1",
                [to],
                |row| row.get::<_, i64>(0),
            )?;
            let homecoming = ops::queue_move(tx, &[id], mailbox)?;
            write::move_to(tx, &[id], mailbox)?;
            ops::settle(tx, &homecoming)
        })
        .await
        .expect("move by hand");
}

/// The queue goes to the server a moment later, and no mailbox is read for that.
async fn pushed(pc: &Computer) {
    pc.engine.push_soon(Arc::new(Silent), pc.db.clone()).await;
    for _ in 0..100 {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        let waiting = pc
            .text("SELECT CAST(COUNT(*) AS TEXT) FROM pending_op")
            .await;
        if waiting.as_deref() == Some("0") {
            return;
        }
    }
    panic!("the queue was not sent");
}

/// What a mailbox holds here, sorted, and a star at what has no number.
async fn held(pc: &Computer, path: &'static str) -> Vec<String> {
    pc.db
        .read(move |conn| {
            Ok(conn
                .prepare(
                    "SELECT subject || CASE WHEN uid > 0 THEN '' ELSE '*' END FROM message
                       JOIN mailbox ON mailbox.id = mailbox_id
                      WHERE remote_path = ?1 ORDER BY 1",
                )?
                .query_map([path], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?)
        })
        .await
        .expect("held")
}

async fn sync(pc: &Computer) {
    pc.engine
        .sync_account(&Silent, &pc.db, pc.account)
        .await
        .expect("sync");
}

async fn move_there(imap: &mut ImapSession, from: &str, what: &str, to: &str) {
    imap.select(from).await.expect("SELECT");
    let uids = imap.uid_search(what).await.expect("SEARCH");
    assert_eq!(uids.len(), 1, "{what} in {from}");
    for uid in uids {
        imap.uid_mv(uid.to_string(), to).await.expect("MOVE");
    }
}

async fn append(imap: &mut ImapSession, path: &str, message: String) {
    imap.append(path, None, None, message.as_bytes())
        .await
        .expect("APPEND");
}

/// Seen with two real apps: moved, and gone from the Bin again before the Bin was read here. It was in
/// the Bin and in the Inbox from then on. A mail moved by hand is no different.
#[tokio::test]
#[ignore = "needs the Dovecot rig in test/dovecot"]
async fn what_left_a_mailbox_before_it_was_read_is_not_there_any_more() {
    let _access = Access::new();
    let mut imap = emptied().await;
    for (from, subject) in [
        ("news@example.com", "Wanted"),
        ("news@example.com", "Rubbish"),
        ("ada@example.org", "Filed"),
        ("ada@example.org", "Deleted"),
        ("ada@example.org", "Filed for good"),
    ] {
        put(&mut imap, "INBOX", from, subject, 1, None).await;
    }
    append(
        &mut imap,
        "INBOX",
        "From: news@example.com\r\nSubject: Without an id\r\n\
         Date: Tue, 29 Dec 2026 10:00:00 +0000\r\n\r\nNo Message-ID.\r\n"
            .into(),
    )
    .await;

    let pc = Computer::new(&["example.com"]).await;
    assert_eq!(pc.run(Why::Due).await.moved, 3);
    move_by_hand(&pc, "Filed", "Archive").await;
    move_by_hand(&pc, "Filed for good", "Archive").await;
    move_by_hand(&pc, "Deleted", "Trash").await;
    pushed(&pc).await;
    assert_eq!(
        held(&pc, "Trash").await,
        ["Deleted*", "Rubbish*", "Wanted*", "Without an id*"]
    );
    assert_eq!(held(&pc, "Archive").await, ["Filed for good*", "Filed*"]);

    // On the phone, before this computer has read either.
    for subject in ["Wanted", "Without an id", "Deleted"] {
        take_back(&mut imap, subject).await;
    }
    move_there(
        &mut imap,
        "Archive",
        "HEADER Message-ID \"<filed@gate.test>\"",
        "INBOX",
    )
    .await;

    sync(&pc).await;
    assert_eq!(held(&pc, "Trash").await, ["Rubbish"]);
    assert_eq!(held(&pc, "Archive").await, ["Filed for good"]);
    let inbox = ["Deleted", "Filed", "Wanted", "Without an id"];
    assert_eq!(held(&pc, "INBOX").await, inbox);
    let counts = "SELECT group_concat(remote_path || total_count, ' ') FROM
                   (SELECT * FROM mailbox WHERE total_count > 0 ORDER BY remote_path)";
    assert_eq!(
        pc.text(counts).await.as_deref(),
        Some("Archive1 INBOX4 Trash1")
    );

    // And it all stays as it is.
    assert_eq!(pc.run(Why::Due).await, Outcome::default());
    assert_eq!(held(&pc, "INBOX").await, inbox);
    assert_eq!(subjects(&mut imap, "INBOX").await, inbox);

    // The Bin emptied elsewhere, with one in it that was never read here.
    move_by_hand(&pc, "Deleted", "Trash").await;
    pushed(&pc).await;
    imap.select("Trash").await.expect("SELECT");
    imap.uid_mv("1:*", "Junk").await.expect("MOVE");
    sync(&pc).await;
    assert!(held(&pc, "Trash").await.is_empty());
    assert_eq!(held(&pc, "Junk").await, ["Deleted", "Rubbish"]);
    let _ = emptied().await.logout().await;
}

/// The same mail twice, straight and through a list. Both go, and one of them is taken back.
#[tokio::test]
#[ignore = "needs the Dovecot rig in test/dovecot"]
async fn of_two_with_one_message_id_the_right_one_stays() {
    let _access = Access::new();
    for (taken, footer) in [
        (0, "Sent through a list.\r\n"),
        (1, "Sent through a list.\r\n"),
        (0, ""),
    ] {
        let mut imap = emptied().await;
        for footer in ["", footer] {
            append(
                &mut imap,
                "INBOX",
                format!(
                    "From: news@example.com\r\nSubject: Twice\r\nMessage-ID: <twice@gate.test>\r\n\
                     Date: Tue, 29 Dec 2026 10:00:00 +0000\r\n\r\nOffer.\r\n{footer}"
                ),
            )
            .await;
        }
        let pc = Computer::new(&["example.com"]).await;
        assert_eq!(pc.run(Why::Due).await.moved, 2);
        let ids = "SELECT group_concat(id || ':' || size, ' ') FROM
                    (SELECT * FROM message WHERE mailbox_id =
                      (SELECT id FROM mailbox WHERE remote_path = 'Trash') ORDER BY id)";
        let before = pc.text(ids).await.expect("two");

        imap.select("Trash").await.expect("SELECT");
        let mut uids: Vec<u32> = imap
            .uid_search("ALL")
            .await
            .expect("SEARCH")
            .into_iter()
            .collect();
        uids.sort_unstable();
        assert_eq!(uids.len(), 2);
        imap.uid_mv(uids[taken].to_string(), "INBOX")
            .await
            .expect("MOVE");

        sync(&pc).await;
        assert_eq!(held(&pc, "Trash").await, ["Twice"]);
        assert_eq!(held(&pc, "INBOX").await, ["Twice"]);
        // The row that stays is the one whose message stayed: known by its size, if by anything.
        let after = pc.text(ids).await.expect("one");
        if footer.is_empty() {
            assert!(before.contains(&after));
        } else {
            assert_eq!(before.split(' ').nth(1 - taken), Some(after.as_str()));
        }
    }
    let _ = emptied().await.logout().await;
}

/// A move the server never made, and which is not tried any more. The mail must not be nowhere.
#[tokio::test]
#[ignore = "needs the Dovecot rig in test/dovecot"]
async fn what_the_server_never_moved_goes_back_to_where_it_is() {
    let _access = Access::new();
    let mut imap = emptied().await;
    for subject in ["Given up", "Moved on", "Other"] {
        put(&mut imap, "INBOX", "ada@example.org", subject, 1, None).await;
    }
    let pc = Computer::new(&[]).await;
    sync(&pc).await;

    move_by_hand(&pc, "Given up", "Trash").await;
    // Filed, and sent; then deleted out of there before the Archive was read, and that not sent.
    move_by_hand(&pc, "Moved on", "Archive").await;
    pc.execute("DELETE FROM pending_op WHERE payload_json LIKE '%Trash%'".into())
        .await;
    pushed(&pc).await;
    move_by_hand(&pc, "Moved on", "Trash").await;
    pc.execute("DELETE FROM pending_op".into()).await;
    assert_eq!(held(&pc, "Trash").await, ["Given up*", "Moved on*"]);

    // Twice, because the Archive may come before the Bin or after it.
    for _ in 0..2 {
        sync(&pc).await;
        assert!(held(&pc, "Trash").await.is_empty());
        assert_eq!(held(&pc, "INBOX").await, ["Given up", "Other"]);
        assert_eq!(held(&pc, "Archive").await, ["Moved on"]);
    }
    let _ = emptied().await.logout().await;
}

/// More than a page came into the Bin after what was moved there, and most of it is not held here.
#[tokio::test]
#[ignore = "needs the Dovecot rig in test/dovecot"]
async fn what_lies_deep_in_the_bin_is_found_there() {
    let _access = Access::new();
    let mut imap = emptied().await;
    for subject in ["Deep", "Gone"] {
        put(&mut imap, "INBOX", "news@example.com", subject, 1, None).await;
    }
    let pc = Computer::new(&["example.com"]).await;
    assert_eq!(pc.run(Why::Due).await.moved, 2);
    take_back(&mut imap, "Gone").await;
    for n in 0..420 {
        put(
            &mut imap,
            "Trash",
            "ada@example.org",
            &format!("Old {n}"),
            1,
            None,
        )
        .await;
    }

    // As if this Bin had never been read here: the newest page, and no more.
    pc.execute(
        "UPDATE mailbox SET uid_next = NULL, highest_modseq = NULL WHERE role = 'trash'".into(),
    )
    .await;
    sync(&pc).await;
    let bin = held(&pc, "Trash").await;
    assert_eq!(bin.len(), 201, "the page, and the one that was asked for");
    assert!(bin.contains(&"Deep".to_string()));
    assert!(!bin.iter().any(|subject| subject.contains("Gone")));
    assert_eq!(held(&pc, "INBOX").await, ["Gone"]);

    // Read before, on a server that cannot say what has changed: everything that came is read, since
    // one without a Message-ID can be known in no other way.
    append(
        &mut imap,
        "INBOX",
        "From: news@example.com\r\nSubject: Without an id\r\n\
         Date: Tue, 29 Dec 2026 10:00:00 +0000\r\n\r\nNo Message-ID.\r\n"
            .into(),
    )
    .await;
    assert_eq!(pc.run(Why::Due).await.moved, 1);
    for n in 0..210 {
        put(
            &mut imap,
            "Trash",
            "ada@example.org",
            &format!("New {n}"),
            1,
            None,
        )
        .await;
    }
    pc.execute("UPDATE mailbox SET highest_modseq = NULL WHERE role = 'trash'".into())
        .await;
    sync(&pc).await;
    let bin = held(&pc, "Trash").await;
    assert_eq!(bin.len(), 201 + 1 + 210);
    assert!(bin.contains(&"Without an id".to_string()));
    let _ = emptied().await.logout().await;
}
