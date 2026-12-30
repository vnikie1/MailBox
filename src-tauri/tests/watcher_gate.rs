//! The watcher against a real server: what changed while nobody was told has to be here soon.
//!
//! Needs the rig in test/dovecot, and uses an account of its own there, `solo@halcyon.test`, whose
//! Inbox it empties. The app goes through a relay in this file, so its line can be cut without
//! touching the network of the computer.
//!
//! ```text
//! cargo test --test watcher_gate -- --ignored --nocapture
//! ```

use std::future::Future;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures::StreamExt;
use halcyon_lib::accounts::{
    credentials::{self, Kind, Secret},
    provider::{AuthKind, Provider, Security, ServerSettings},
    store::{self, NewAccount},
};
use halcyon_lib::db::Db;
use halcyon_lib::sync::engine::SyncEngine;
use halcyon_lib::sync::events::Events;
use halcyon_lib::sync::idle::{self, Watcher};
use halcyon_lib::sync::session::{self, Credential, ImapSession};
use tokio::net::{TcpListener, TcpStream};

const EMAIL: &str = "solo@halcyon.test";
const PASSWORD: &str = "halcyon-test-only";

/// Well under the five minutes that everything took before, and room for the ten-second gap between
/// two syncs.
const SOON: Duration = Duration::from_secs(40);

/// One account, so one test at a time.
static ACCOUNT: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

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

/// Everything between the app and the server goes through here.
struct Relay {
    port: u16,
    taken: Arc<AtomicUsize>,
    tasks: Mutex<Vec<tokio::task::JoinHandle<()>>>,
    lines: Arc<Mutex<Vec<tokio::task::JoinHandle<()>>>>,
}

impl Relay {
    async fn open() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let relay = Self {
            port: listener.local_addr().expect("address").port(),
            taken: Arc::default(),
            tasks: Mutex::default(),
            lines: Arc::default(),
        };
        relay.serve(listener);
        relay
    }

    fn serve(&self, listener: TcpListener) {
        let (taken, lines) = (Arc::clone(&self.taken), Arc::clone(&self.lines));
        let task = tokio::spawn(async move {
            while let Ok((mut app, _)) = listener.accept().await {
                taken.fetch_add(1, Ordering::SeqCst);
                let line = tokio::spawn(async move {
                    let to = server();
                    if let Ok(mut imap) = TcpStream::connect((to.host.as_str(), to.port)).await {
                        let _ = tokio::io::copy_bidirectional(&mut app, &mut imap).await;
                    }
                });
                lines.lock().expect("lock").push(line);
            }
        });
        self.tasks.lock().expect("lock").push(task);
    }

    /// Hangs up, and turns away whoever comes.
    fn cut(&self) {
        for task in self.tasks.lock().expect("lock").drain(..) {
            task.abort();
        }
        for line in self.lines.lock().expect("lock").drain(..) {
            line.abort();
        }
    }

    async fn mend(&self) {
        // The port is free again a moment after its listener has gone.
        for _ in 0..50 {
            if let Ok(listener) = TcpListener::bind(("127.0.0.1", self.port)).await {
                return self.serve(listener);
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("the relay's port stays taken");
    }

    fn taken(&self) -> usize {
        self.taken.load(Ordering::SeqCst)
    }
}

/// Counts the syncs the watcher began because something had changed.
#[derive(Default)]
struct Activity(AtomicUsize);

impl Events for Activity {
    fn emit(&self, event: &str, _: serde_json::Value) {
        if event == "sync:activity" {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }
}

struct Rig {
    db: Db,
    account_id: i64,
    engine: SyncEngine,
    events: Arc<Activity>,
    relay: Relay,
    /// Another device: straight to the server.
    phone: ImapSession,
    _dir: tempfile::TempDir,
    _one_at_a_time: tokio::sync::MutexGuard<'static, ()>,
}

impl Rig {
    /// Two messages in the Inbox, "Old" and "Read me", on the server and here.
    async fn open() -> Self {
        let one_at_a_time = ACCOUNT.lock().await;
        assert_eq!(
            halcyon_lib::identity::NAME,
            "Halcyon",
            "never with --features dev-app: its passwords are the user's own"
        );
        credentials::store(
            &credentials::reference_for(EMAIL),
            Kind::Password,
            &Secret::new(PASSWORD.to_string()),
        )
        .expect("store test password");

        let (mut phone, _) = session::connect(
            &server(),
            EMAIL,
            &Credential::Password(Secret::new(PASSWORD.to_string())),
        )
        .await
        .expect("connect to the rig — see test/dovecot/README.md, \"The certificate\"");
        remove(&mut phone, "1:*").await;
        put(&mut phone, "Old").await;
        put(&mut phone, "Read me").await;

        let relay = Relay::open().await;
        let dir = tempfile::tempdir().expect("temp dir");
        let db = Db::open(&dir.path().join("gate.db")).expect("open store");
        let through = ServerSettings {
            host: "127.0.0.1".into(),
            port: relay.port,
            security: Security::Tls,
        };
        let account = NewAccount {
            display_name: "Watcher gate".into(),
            email: EMAIL.into(),
            provider: Provider::Other,
            imap: through.clone(),
            smtp: through,
            auth_kind: AuthKind::Password,
            color: None,
        };
        let account_id = db
            .write(move |tx| store::insert(tx, &account))
            .await
            .expect("insert account");

        let rig = Self {
            db,
            account_id,
            engine: SyncEngine::new(),
            events: Arc::default(),
            relay,
            phone,
            _dir: dir,
            _one_at_a_time: one_at_a_time,
        };
        // Twice: the first sync of all leaves some of its notes for the next.
        rig.sync().await;
        rig.sync().await;
        assert_eq!(rig.inbox().await, ["Old", "Read me"]);
        rig
    }

    async fn sync(&self) {
        self.engine
            .sync_account(self.events.as_ref(), &self.db, self.account_id)
            .await
            .expect("sync");
    }

    fn watch(&self) -> Watcher {
        let events: Arc<dyn Events> = self.events.clone();
        idle::watch(
            events,
            self.db.clone(),
            self.engine.clone(),
            self.account_id,
        )
    }

    async fn subjects(&self, only: &'static str) -> Vec<String> {
        self.db
            .read(move |conn| {
                let mut statement = conn.prepare(&format!(
                    "SELECT m.subject FROM message m JOIN mailbox b ON b.id = m.mailbox_id
                      WHERE b.remote_path = 'INBOX' {only} ORDER BY m.subject"
                ))?;
                let rows = statement.query_map([], |row| row.get(0))?;
                Ok(rows.collect::<Result<Vec<String>, _>>()?)
            })
            .await
            .expect("read")
    }

    async fn inbox(&self) -> Vec<String> {
        self.subjects("").await
    }

    /// Waits for the Inbox here to hold exactly this.
    async fn comes_to(&self, expected: &[&str], what: &str) {
        soon(what, || async { self.inbox().await == expected }).await;
    }

    fn syncs_begun(&self) -> usize {
        self.events.0.load(Ordering::SeqCst)
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.relay.cut();
        let _ = credentials::purge(&credentials::reference_for(EMAIL));
    }
}

async fn soon<F: Future<Output = bool>>(what: &str, is_so: impl Fn() -> F) {
    let began = Instant::now();
    while began.elapsed() < SOON {
        if is_so().await {
            println!("  {what}: after {:.1} s", began.elapsed().as_secs_f32());
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("{what}: not within {SOON:?}");
}

async fn put(imap: &mut ImapSession, subject: &str) {
    let message = format!(
        "From: Somebody <somebody@gate.test>\r\nTo: {EMAIL}\r\nSubject: {subject}\r\n\
         Message-ID: <{}@gate.test>\r\n\r\nPut here by watcher_gate.\r\n",
        subject.to_lowercase().replace(' ', "-")
    );
    imap.append("INBOX", None, None, message.as_bytes())
        .await
        .expect("APPEND");
}

async fn mark(imap: &mut ImapSession, which: &str, flag: &str) {
    if imap.select("INBOX").await.expect("SELECT").exists == 0 {
        return;
    }
    let mut answers = imap
        .store(which, format!("+FLAGS.SILENT ({flag})"))
        .await
        .expect("STORE");
    while let Some(answer) = answers.next().await {
        answer.expect("STORE response");
    }
}

/// Removes messages by their place in the Inbox.
async fn remove(imap: &mut ImapSession, which: &str) {
    mark(imap, which, "\\Deleted").await;
    let answers = imap.expunge().await.expect("EXPUNGE");
    futures::pin_mut!(answers);
    while let Some(answer) = answers.next().await {
        answer.expect("EXPUNGE response");
    }
}

/// The moment between a sync and the wait: one message comes and another goes, and the server tells
/// nobody, because nobody is waiting yet.
#[tokio::test]
#[ignore = "needs the Dovecot rig in test/dovecot"]
async fn what_changed_before_the_wait_began_is_here_soon() {
    let mut rig = Rig::open().await;
    put(&mut rig.phone, "New").await;
    remove(&mut rig.phone, "1").await;

    let watcher = rig.watch();
    rig.comes_to(&["New", "Read me"], "one came, one went")
        .await;
    assert_eq!(rig.syncs_begun(), 1, "one sync was enough");
    watcher.stop();
}

/// The line is cut while the app waits, and what happens meanwhile is never announced.
#[tokio::test]
#[ignore = "needs the Dovecot rig in test/dovecot"]
async fn what_happened_while_the_line_was_down_is_here_soon_after() {
    let mut rig = Rig::open().await;
    let watcher = rig.watch();

    put(&mut rig.phone, "While waiting").await;
    rig.comes_to(&["Old", "Read me", "While waiting"], "announced as usual")
        .await;
    // For the watcher to be waiting again.
    tokio::time::sleep(Duration::from_secs(2)).await;

    rig.relay.cut();
    put(&mut rig.phone, "Without a line").await;
    remove(&mut rig.phone, "1").await;
    tokio::time::sleep(Duration::from_secs(6)).await;
    assert_eq!(
        rig.inbox().await,
        ["Old", "Read me", "While waiting"],
        "there was a way round the relay"
    );

    rig.relay.mend().await;
    rig.comes_to(
        &["Read me", "While waiting", "Without a line"],
        "caught up after the line was back",
    )
    .await;

    // And it waits as before.
    put(&mut rig.phone, "Zuletzt").await;
    rig.comes_to(
        &["Read me", "While waiting", "Without a line", "Zuletzt"],
        "announced as usual again",
    )
    .await;
    watcher.stop();
}

/// A message read on another device. The Inbox is read again for that, and nothing else is.
#[tokio::test]
#[ignore = "needs the Dovecot rig in test/dovecot"]
async fn a_message_read_elsewhere_before_the_wait_began_is_read_here_soon() {
    let mut rig = Rig::open().await;
    mark(&mut rig.phone, "2", "\\Seen").await;
    assert!(rig.subjects("AND m.flag_seen = 1").await.is_empty());

    let watcher = rig.watch();
    soon("read here too", || async {
        rig.subjects("AND m.flag_seen = 1").await == ["Read me"]
    })
    .await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(rig.syncs_begun(), 0, "a whole sync for one mark");

    // The wait has begun nevertheless.
    put(&mut rig.phone, "New").await;
    rig.comes_to(&["New", "Old", "Read me"], "announced as usual")
        .await;
    watcher.stop();
}

/// The usual case costs one connection, and no sync.
#[tokio::test]
#[ignore = "needs the Dovecot rig in test/dovecot"]
async fn where_nothing_was_missed_nothing_is_done() {
    let rig = Rig::open().await;
    let before = rig.relay.taken();

    let watcher = rig.watch();
    tokio::time::sleep(Duration::from_secs(15)).await;

    assert_eq!(rig.syncs_begun(), 0);
    assert_eq!(rig.relay.taken() - before, 1, "the watcher's own");
    watcher.stop();
}

/// At the start of the app the first sync and the watcher begin together. The watcher asks the
/// server, waits for the sync to end, finds itself caught up with, and has to hear of what happened
/// in between: the server says that with the answer that begins the wait, or right after it.
#[tokio::test]
#[ignore = "needs the Dovecot rig in test/dovecot"]
async fn what_changed_while_the_watcher_waited_for_a_sync_is_here_soon() {
    let mut rig = Rig::open().await;
    put(&mut rig.phone, "First").await;

    // A sync is on its way, as far as the watcher can tell.
    let syncing = rig.engine.alone(rig.account_id).await;
    let watcher = rig.watch();
    tokio::time::sleep(Duration::from_secs(2)).await;

    SyncEngine::new()
        .sync_account(rig.events.as_ref(), &rig.db, rig.account_id)
        .await
        .expect("the sync that was on its way");
    assert_eq!(rig.inbox().await, ["First", "Old", "Read me"]);
    put(&mut rig.phone, "Second").await;
    drop(syncing);

    rig.comes_to(&["First", "Old", "Read me", "Second"], "told as it began")
        .await;
    assert_eq!(rig.syncs_begun(), 1, "for the second, and not the first");
    watcher.stop();
}

/// The same start, with nothing in between: what the first sync has read is not read twice.
#[tokio::test]
#[ignore = "needs the Dovecot rig in test/dovecot"]
async fn what_a_sync_on_its_way_brings_is_not_asked_for_again() {
    let mut rig = Rig::open().await;
    put(&mut rig.phone, "First").await;

    let syncing = rig.engine.alone(rig.account_id).await;
    let watcher = rig.watch();
    tokio::time::sleep(Duration::from_secs(2)).await;
    SyncEngine::new()
        .sync_account(rig.events.as_ref(), &rig.db, rig.account_id)
        .await
        .expect("the sync that was on its way");
    drop(syncing);

    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(rig.inbox().await, ["First", "Old", "Read me"]);
    assert_eq!(rig.syncs_begun(), 0);
    watcher.stop();
}

/// A message is missing here that no sync brings back, so the Inbox looks behind for good. That is
/// a reason for one sync, and not for one every ten seconds.
#[tokio::test]
#[ignore = "needs the Dovecot rig in test/dovecot"]
async fn what_a_sync_cannot_mend_is_tried_once() {
    let mut rig = Rig::open().await;
    rig.db
        .write(|tx| {
            tx.execute("DELETE FROM message WHERE subject = 'Old'", [])?;
            Ok(())
        })
        .await
        .expect("write");

    let watcher = rig.watch();
    tokio::time::sleep(Duration::from_secs(25)).await;
    assert_eq!(rig.syncs_begun(), 1);

    // And it waits after that, like any other.
    put(&mut rig.phone, "New").await;
    soon("announced as usual", || async {
        rig.inbox().await.contains(&"New".to_string())
    })
    .await;
    watcher.stop();
}
