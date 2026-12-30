//! Halcyon — application shell.
//!
//! The IPC surface here is the seam described in docs/03-architecture.md §4. Phase 3 adds
//! the local store and the mail commands; networking arrives in Phase 5. The commands that
//! have no behaviour behind them yet are deliberately absent rather than stubbed.

pub mod accounts;
pub mod autodelete;
pub mod carry;
pub mod clock;
pub mod db;
pub mod diagnostics;
pub mod identity;
pub mod mail;
pub mod rules;
pub mod search;
pub mod sync;
pub mod transfer;
pub mod undo;

mod ipc;

mod platform;

/// A Store build must not carry the self-updater.
///
/// The Microsoft Store installs its own updates. An app that also updates itself produces
/// duplicate installs and fails certification — docs/07 §2.3 — and that failure arrives days
/// later as a rejection notice rather than at the moment the mistake was made.
///
/// A compile error rather than a runtime check or a test, because this is the class of mistake
/// that is invisible in every build except the one that matters. `store` and `self-update` are
/// contradictory by construction, so saying so costs nothing.
#[cfg(all(feature = "store", feature = "self-update"))]
compile_error!(
    "A Store build cannot contain the self-updater: the Store installs updates, and two \
     mechanisms fighting fails certification (docs/07 §2.3). Build the Store package with \
     --no-default-features --features store."
);

use tauri::{Manager, WindowEvent};

pub fn run() {
    // docs/03 §5 budgets cold start to painted UI at under 800ms. This measures the half
    // the core is responsible for — process start to the window being shown, which
    // includes opening and migrating the store. The WebView's own load and first paint are
    // not included and cannot be from here; a true end-to-end figure needs a release build
    // with bundled assets, which is Phase 11's measurement.
    let started = std::time::Instant::now();

    // Diagnostics before anything else, so a panic during startup — opening the store, running
    // a migration — is recorded rather than lost. Those are the crashes hardest to reproduce and
    // the ones a user can say least about.
    let diagnostics = diagnostics::directory(
        db::default_path()
            .parent()
            .unwrap_or(std::path::Path::new(".")),
    );
    diagnostics::install_panic_hook(diagnostics.clone());

    init_tracing(&diagnostics);

    // Cloned for the setup hook, which needs to name the log directory in a dialog if it cannot
    // open the store. The original is consumed by init_tracing above.
    let diagnostics_dir = diagnostics.clone();

    // Before the window is built, not after. A window remembered on a display that no longer
    // exists is a rectangle WebView2 refuses outright, and the failure is not a mis-placed
    // window but a process that exits 101 with nothing on screen — see platform::window_state.
    // Undocking a laptop is enough to cause it.
    //
    // Skipped on a locked session, where the metrics describe the lock screen rather than the
    // user's displays. Correcting a window against those would shrink a perfectly good one.
    if platform::window_state::on_the_users_desktop() {
        platform::window_state::sanitise(
            &platform::window_state::default_state_path(),
            platform::window_state::virtual_screen(),
        );
    }

    with_updater(tauri::Builder::default())
        // Everything but visibility. The plugin restores a window the moment it is created,
        // and restoring "visible" meant `show()`: the main window appeared before `setup` had
        // put the backdrop and theme on it, which is the white flash on launch docs/02 §8 rules
        // out (L36, 2026-11-14 audit). Every window is shown by the code that made it.
        .plugin(
            tauri_plugin_window_state::Builder::default()
                .with_state_flags(
                    tauri_plugin_window_state::StateFlags::all()
                        - tauri_plugin_window_state::StateFlags::VISIBLE,
                )
                .build(),
        )
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_deep_link::init())
        // Off unless the user asks. An app that added itself to startup without being told is
        // one people uninstall.
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        // A second launch — from a mailto: link, or the Start menu — hands its arguments to the
        // running instance and exits. Without this, opening a mailto: link would start a whole
        // second copy of the app against the same database.
        //
        // `tray::show` rather than showing the window here, because it also makes the main
        // window again when it was closed while another window kept the app running (M30).
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            platform::tray::show(app);
            platform::links::handle_arguments(app, &argv);
        }))
        .invoke_handler(tauri::generate_handler![
            ipc::window::appearance_get,
            ipc::window::display_preferences_get,
            ipc::window::display_preferences_set,
            ipc::window::badge_paint,
            ipc::window::frame_theme,
            ipc::window::settings_open,
            ipc::window::handoff_take,
            ipc::transfer::import_sources,
            ipc::transfer::import_pick_files,
            ipc::transfer::import_run,
            ipc::transfer::export_pick_folder,
            ipc::transfer::export_run,
            ipc::update::update_check,
            ipc::update::update_install,
            ipc::eml::eml_read,
            ipc::carry::carry_status,
            ipc::carry::carry_now,
            ipc::carry::carry_turn_on,
            ipc::carry::carry_peek,
            ipc::carry::carry_enter,
            ipc::carry::carry_turn_off,
            ipc::carry::carry_code,
            ipc::carry::carry_new_code,
            ipc::carry::carry_forget_computer,
            ipc::carry::carry_not_here,
            ipc::carry::carry_backup_save,
            ipc::carry::carry_backup_pick,
            ipc::carry::carry_backup_restore,
            ipc::carry::layout_preferences_get,
            ipc::carry::layout_preferences_set,
            ipc::autodelete::autodelete_status,
            ipc::autodelete::autodelete_set_enabled,
            ipc::autodelete::autodelete_set_times,
            ipc::autodelete::autodelete_add,
            ipc::autodelete::autodelete_add_list,
            ipc::autodelete::autodelete_list,
            ipc::autodelete::autodelete_ignore_kept,
            ipc::autodelete::autodelete_remove,
            ipc::autodelete::autodelete_keep_add,
            ipc::autodelete::autodelete_keep_remove,
            ipc::autodelete::autodelete_preview,
            ipc::autodelete::autodelete_run,
            ipc::autodelete::autodelete_activity,
            ipc::autodelete::autodelete_offer,
            ipc::autodelete::autodelete_from_senders,
            ipc::diagnostics::crash_reports,
            ipc::diagnostics::crash_report_read,
            ipc::diagnostics::crash_reports_clear,
            ipc::diagnostics::diagnostics_reveal,
            platform::sound::sound_sent,
            ipc::mail::accounts_list,
            ipc::mail::mailboxes_tree,
            ipc::mail::messages_page,
            ipc::mail::message_get,
            ipc::mail::thread_get,
            ipc::mail::search,
            ipc::mail::mailbox_mark_read,
            ipc::folders::mailbox_create,
            ipc::folders::mailbox_rename,
            ipc::folders::mailbox_delete,
            ipc::folders::mailbox_erase,
            ipc::folders::mailbox_set_favourite,
            ipc::folders::mailbox_use_as,
            ipc::folders::mailbox_rebuild,
            ipc::folders::favourites_list,
            ipc::folders::favourite_move,
            ipc::mail::msg_set_flags,
            ipc::mail::msg_toggle_read,
            ipc::mail::msg_toggle_flag,
            ipc::mail::msg_archive,
            ipc::mail::msg_move,
            ipc::mail::msg_delete,
            ipc::accounts::providers_list,
            ipc::accounts::account_discover,
            ipc::accounts::account_test,
            ipc::accounts::account_add_password,
            ipc::accounts::account_add_oauth,
            ipc::accounts::oauth_cancel,
            ipc::accounts::accounts_detail,
            ipc::accounts::account_update,
            ipc::accounts::accounts_reorder,
            ipc::accounts::account_remove,
            ipc::accounts::account_reauth,
            ipc::accounts::account_set_password,
            ipc::accounts::account_credential_status,
            ipc::accounts::oauth_client_get,
            ipc::accounts::oauth_client_set,
            ipc::accounts::provider_open_setup,
            ipc::sync::sync_now,
            ipc::sync::sync_all,
            ipc::sync::bodies_ensure,
            ipc::sync::sync_watch,
            ipc::compose::compose_reply,
            ipc::compose::compose_send,
            ipc::compose::compose_undo,
            ipc::compose::outbox_list,
            ipc::compose::compose_open,
            ipc::compose::outbox_retry,
            ipc::compose::outbox_discard,
            ipc::compose::outbox_schedule,
            ipc::compose::compose_pick_files,
            ipc::compose::compose_describe_files,
            ipc::compose::compose_size_limit,
            ipc::compose::signature_get,
            ipc::compose::signature_set,
            ipc::compose::compose_blank,
            ipc::compose::compose_save_draft,
            ipc::compose::compose_redirect,
            ipc::compose::compose_undo_seconds,
            ipc::compose::compose_set_undo_seconds,
            ipc::organise::smart_list,
            ipc::organise::smart_save,
            ipc::organise::smart_delete,
            ipc::organise::smart_messages,
            ipc::organise::smart_count,
            ipc::organise::rules_list,
            ipc::organise::rule_save,
            ipc::organise::rule_delete,
            ipc::organise::rules_run,
            ipc::organise::flag_names,
            ipc::organise::flag_rename,
            ipc::organise::flag_set,
            ipc::organise::vips_list,
            ipc::organise::vip_add,
            ipc::organise::vip_remove,
            ipc::organise::junk_status,
            ipc::organise::junk_mark,
            ipc::organise::junk_scan,
            ipc::organise::junk_training_mode,
            ipc::organise::junk_set_training_mode,
            ipc::organise::blocked_list,
            ipc::organise::block_sender,
            ipc::organise::unblock_sender,
            ipc::organise::snooze,
            ipc::organise::unsnooze,
            ipc::organise::mute_thread,
            ipc::organise::follow_ups_detect,
            ipc::organise::notify_prefs,
            ipc::organise::notify_set_prefs,
            ipc::organise::run_at_login,
            ipc::organise::set_run_at_login,
            ipc::organise::undo_available,
            ipc::organise::undo_perform,
            ipc::organise::redo_perform,
            ipc::compose::compose_discard_draft,
            ipc::compose::compose_open_draft,
            ipc::compose::compose_load_draft,
            ipc::compose::contacts_suggest,
            ipc::search::search_run,
            ipc::search::search_suggest,
            ipc::search::search_history,
            ipc::search::search_remember,
            ipc::search::search_history_clear,
            ipc::search::search_save_as_smart,
            ipc::body::message_body,
            ipc::body::remote_images_enabled,
            ipc::body::set_remote_images_enabled,
            ipc::body::open_external,
            ipc::body::open_external_confirmed,
            ipc::attachments::attachment_preview,
            ipc::attachments::attachment_save,
            ipc::attachments::attachments_save_all,
        ])
        .setup(move |app| {
            let main = app
                .get_webview_window("main")
                .ok_or("main window missing from tauri.conf.json")?;

            // Opened before the window is shown, so the first frame the user sees is
            // already backed by the real store rather than by an empty one that fills in.
            let path = db::default_path();
            tracing::info!(path = %path.display(), "opening mail store");

            // Not a `?`, and not because this is survivable — it is not. A mail client whose
            // store will not open has nothing to show. But a `?` here is a panic, and a panic
            // here is a process that exits before painting anything: the user double-clicks the
            // icon and nothing happens, with the explanation written to a crash report only a
            // working installation can display.
            //
            // This is the likeliest startup failure a real user will ever hit — a truncated
            // write after a power cut, a half-restored backup, a file an antivirus has taken
            // away — so it is the one that most needs to say what went wrong.
            let store = match db::Db::open(&path) {
                Ok(store) => store,
                Err(error) => platform::fatal::cannot_start(
                    "Halcyon could not open its mail store.",
                    &format!("{}\n\n{error}", path.display()),
                    Some(&diagnostics_dir),
                ),
            };
            app.manage(store);
            app.manage(sync::engine::SyncEngine::new());
            app.manage(sync::idle::Watchers::new());
            // Behind an `Arc` because `Db::write` moves its closure to the writer thread, so
            // an undo command has to hand the stack across that boundary rather than borrow it.
            app.manage(std::sync::Arc::new(undo::Stack::new()));
            // What Windows asks of the main window before it can hear it. See platform::handoff.
            app.manage(platform::handoff::Handoff::new());

            // The outbox sender. Started here rather than on first send, because its first
            // job is to resolve whatever a previous run left in flight — a message that was
            // mid-send when the app was killed must be settled before anything else is sent.
            let sender = sync::sender::Sender::new();
            {
                let events: std::sync::Arc<dyn sync::events::Events> =
                    std::sync::Arc::new(app.handle().clone());
                let db: db::Db = app.state::<db::Db>().inner().clone();
                let root = path
                    .parent()
                    .map(std::path::Path::to_path_buf)
                    .unwrap_or_default();
                // `tauri::async_runtime::spawn` rather than `tokio::spawn`: `setup` does not run
                // inside a runtime, and the bare form panics there.
                tauri::async_runtime::spawn(sender.run(events, db, root));
            }
            app.manage(sender);

            // The upkeep tick: reminders that come due, follow-up detection. Started here for
            // the same reason as the sender — a reminder that fell due while the app was closed
            // has to fire on the first tick after launch, not be lost.
            {
                let events: std::sync::Arc<dyn sync::events::Events> =
                    std::sync::Arc::new(app.handle().clone());
                let db: db::Db = app.state::<db::Db>().inner().clone();
                tauri::async_runtime::spawn(sync::upkeep::run(db, events));
            }

            // The settings shared with the user's other computers. It looks every minute whether
            // Sync is on, and does nothing else while it is off.
            {
                let events: std::sync::Arc<dyn sync::events::Events> =
                    std::sync::Arc::new(app.handle().clone());
                let db: db::Db = app.state::<db::Db>().inner().clone();
                let carrier = std::sync::Arc::new(carry::service::Carrier::new(db, events));
                tauri::async_runtime::spawn(std::sync::Arc::clone(&carrier).run());

                // Auto-Delete, which asks the other computers through the same settings whether one
                // of them has done it already.
                let db: db::Db = app.state::<db::Db>().inner().clone();
                let events: std::sync::Arc<dyn sync::events::Events> =
                    std::sync::Arc::new(app.handle().clone());
                let engine = app.state::<sync::engine::SyncEngine>().inner().clone();
                let auto = std::sync::Arc::new(autodelete::service::AutoDelete::new(
                    db,
                    events,
                    engine,
                    std::sync::Arc::clone(&carrier),
                ));
                tauri::async_runtime::spawn(std::sync::Arc::clone(&auto).run());

                let woken = (
                    std::sync::Arc::clone(&carrier),
                    std::sync::Arc::clone(&auto),
                );
                platform::power::on_waking(move || {
                    woken.0.woken();
                    woken.1.woken();
                });
                app.manage(auto);
                app.manage(carrier);
            }

            // One-off repairs of what earlier versions stored wrongly. Each records itself done,
            // so after the first launch this is a single settings lookup.
            tauri::async_runtime::spawn(sync::repair::run(app.state::<db::Db>().inner().clone()));

            // No `?`: the backdrop is a decoration, and a decoration must not be able to stop
            // the app from starting. See `platform::install` — this line, with its `?`, is
            // six of the nine crash reports in the diagnostics folder.
            platform::install(app.handle(), &main);

            // The taskbar right-click menu. Installed once; the shell remembers it until the
            // next CommitList, so there is nothing to refresh and nothing to tear down.
            platform::jumplist::install();

            // The tray and the taskbar badge. Both driven by one unread count, so they cannot
            // show the user two different answers on the same screen.
            match platform::tray::install(app.handle()) {
                Ok(_) => {
                    let handle = app.handle().clone();

                    // Refreshed on every event that can move the count, once per burst.
                    //
                    // It listened for `mailbox:changed` alone, which a local action raises and
                    // a sync raises only for an expunge or a rebuild. Mail that arrived, or was
                    // read on a phone, is announced as `messages:added` — so the badge and the
                    // tooltip stayed where they were until the user did something here (H20,
                    // 2026-11-14 audit). `mailboxes:changed` covers an account added or removed.
                    for event in ["mailbox:changed", "messages:added", "mailboxes:changed"] {
                        let handle = handle.clone();
                        tauri::Listener::listen(app.handle(), event, move |_| {
                            platform::tray::refresh_soon(&handle);
                        });
                    }

                    // Once at startup, or the badge stays blank until the first sync finishes —
                    // which on a cold start is exactly when someone wants to know.
                    let handle = app.handle().clone();
                    tauri::async_runtime::spawn(async move {
                        platform::tray::refresh(&handle).await;
                    });

                    // New mail. Raised by the sync *after* rules and the junk filter have run,
                    // so nothing a rule filed away or the classifier caught raises a toast.
                    let handle = app.handle().clone();
                    tauri::Listener::listen(app.handle(), "mail:arrived", move |event| {
                        #[derive(serde::Deserialize)]
                        #[serde(rename_all = "camelCase")]
                        struct Arrived {
                            account_id: i64,
                            message_ids: Vec<i64>,
                        }

                        let Ok(arrived) = serde_json::from_str::<Arrived>(event.payload()) else {
                            return;
                        };

                        let handle = handle.clone();
                        tauri::async_runtime::spawn(async move {
                            let db = tauri::Manager::state::<db::Db>(&handle);
                            platform::notify::announce(
                                &handle,
                                db.inner(),
                                arrived.account_id,
                                arrived.message_ids,
                            )
                            .await;
                        });
                    });
                }
                // Logged, not fatal. A tray icon is a convenience, and a mail client that
                // refused to start because the shell would not give it one would be absurd.
                Err(error) => tracing::warn!(%error, "could not create the tray icon"),
            }

            // The window is created hidden so the DWM backdrop and the theme attribute
            // are both in place before the first frame. Showing it here is what stops
            // the white flash on launch that docs/02 §8 rules out.
            if cfg!(feature = "test-copy") {
                // Opened hundreds of times by a script, under the hands of whoever uses the computer.
                platform::show_out_of_the_way(&main);
            } else {
                main.show()?;
            }

            tracing::info!(
                elapsed_ms = started.elapsed().as_millis() as u64,
                "window shown (core side of cold start; excludes WebView paint)"
            );
            tracing::info!(
                app_id = platform::toast::app_id(),
                packaged = platform::package::is_packaged(),
                "toasts are addressed to this app ID"
            );

            // What this process was started with: a `mailto:` link, a `.eml` file, a Jump List
            // task. Only a second launch's arguments used to be read (H19, 2026-11-14 audit).
            // After the window is shown, because acting on one shows it too.
            let argv: Vec<String> = std::env::args().collect();
            platform::links::handle_arguments(app.handle(), &argv);

            Ok(())
        })
        // Every webview, as each page starts to load: the main window, compose, Settings, the
        // .eml viewer, and a main window made again. See platform::browser_keys (M39).
        .on_page_load(|webview, payload| {
            if matches!(payload.event(), tauri::webview::PageLoadEvent::Started) {
                platform::browser_keys::turn_off(webview);
            }
        })
        .on_window_event(|window, event| match event {
            WindowEvent::ThemeChanged(_) => {
                // Windows reports the theme flip here well before UISettings settles,
                // so this is the fast path for light/dark; appearance::watch covers
                // accent and transparency changes.

                platform::appearance::push(window.app_handle());
            }
            // Whatever Windows asks of the main window from now on waits for the next one.
            WindowEvent::Destroyed if window.label() == "main" => {
                window.state::<platform::handoff::Handoff>().window_closed();
            }
            _ => {}
        })
        .run(tauri::generate_context!())
        .expect("failed to start Halcyon");
}

/// Logging, to the terminal and to a file.
///
/// Both, not one or the other. A developer running `npm run app:dev` wants it on the terminal;
/// a released build has no terminal at all, so until now every log line in the hands of an actual
/// user went nowhere — and the moment anyone wants a log is after something has gone wrong.
///
/// The file layer is dropped if the directory cannot be opened. A full or read-only disk is a
/// reason to lose the log, not a reason to refuse to start a mail client.
fn init_tracing(diagnostics: &std::path::Path) {
    use tracing_subscriber::{fmt, prelude::*, EnvFilter};

    let filter = EnvFilter::try_from_env("HALCYON_LOG")
        .unwrap_or_else(|_| EnvFilter::new(default_log_filter()));

    let file = diagnostics::log_writer(diagnostics).map(|file| {
        fmt::layer()
            .with_target(true)
            // No colour: the escape codes are noise in a file somebody opens in Notepad.
            .with_ansi(false)
            .with_writer(std::sync::Mutex::new(file))
    });

    tracing_subscriber::registry()
        .with(fmt::layer().with_target(true).compact())
        .with(file)
        .with(filter)
        .init();
}

/// What is logged unless `HALCYON_LOG` says otherwise.
///
/// html5ever at `error` only. Its tree builder says "foster parenting not implemented" for every
/// stray element inside a table, which marketing mail is full of: 129 lines of one session's log,
/// about markup the sanitiser handles anyway, burying the lines that mattered (L45).
fn default_log_filter() -> &'static str {
    if cfg!(debug_assertions) {
        "halcyon_lib=debug,html5ever=error,warn"
    } else {
        "halcyon_lib=info,html5ever=error,warn"
    }
}

/// Adds the updater plugin, in builds that update themselves.
///
/// A function rather than a `cfg` inside the chain because `Builder` is consumed and returned
/// by each call, so a conditional in the middle of it does not typecheck. Store builds get the
/// identity function: the Store installs its own updates, and two mechanisms fighting produces
/// duplicate installs and fails certification. docs/07 §2.3.
#[cfg(feature = "self-update")]
fn with_updater<R: tauri::Runtime>(builder: tauri::Builder<R>) -> tauri::Builder<R> {
    builder.plugin(tauri_plugin_updater::Builder::new().build())
}

#[cfg(not(feature = "self-update"))]
fn with_updater<R: tauri::Runtime>(builder: tauri::Builder<R>) -> tauri::Builder<R> {
    builder
}

#[cfg(test)]
mod log_filter_tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use tracing_subscriber::layer::{Context, Layer};
    use tracing_subscriber::prelude::*;
    use tracing_subscriber::EnvFilter;

    struct Count(Arc<AtomicUsize>);

    impl<S: tracing::Subscriber> Layer<S> for Count {
        fn on_event(&self, _: &tracing::Event<'_>, _: Context<'_, S>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// How many of `emit`'s events the default filter lets through.
    fn logged(emit: impl FnOnce()) -> usize {
        let count = Arc::new(AtomicUsize::new(0));
        let subscriber = tracing_subscriber::registry()
            .with(Count(Arc::clone(&count)))
            .with(EnvFilter::new(super::default_log_filter()));

        tracing::subscriber::with_default(subscriber, emit);
        count.load(Ordering::SeqCst)
    }

    #[test]
    fn html5evers_table_warnings_stay_out_of_the_log() {
        assert_eq!(
            logged(|| tracing::warn!(
                target: "html5ever::tree_builder",
                "foster parenting not implemented"
            )),
            0
        );
        assert_eq!(
            logged(|| tracing::error!(target: "html5ever::tree_builder", "a real failure")),
            1
        );
    }

    #[test]
    fn everything_else_is_logged_as_before() {
        assert_eq!(
            logged(|| tracing::warn!(target: "halcyon_lib::sync", "a warning of ours")),
            1
        );
        assert_eq!(
            logged(|| tracing::warn!(target: "rustls::conn", "a library's warning")),
            1
        );
        assert_eq!(
            logged(|| tracing::info!(target: "rustls::conn", "a library's chatter")),
            0
        );
    }
}
