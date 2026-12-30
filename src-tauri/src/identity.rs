//! What this build is called, and what it keeps under that name.
//!
//! There are two. **Halcyon** is the app people have. **Halcyon Dev** is the same source built with
//! `--features dev-app`, to be installed beside it and used (`tools/build-dev-app.ps1`). And there
//! is **Halcyon Test** (`--features test-copy`), which is never installed: a script opens and kills
//! it hundreds of times beside the other two, with made-up mail and a clock that runs fast. See
//! `clock`.
//!
//! ## Why a name is not enough
//!
//! A second copy with only a different icon would open the same database, from another version of
//! the code. It would read and write the same Credential Manager entries, so removing an account in
//! one would take its password from the other. And it would not start at all while the other ran,
//! because the single-instance lock goes by the identifier. So everything filed under the app's
//! name is named here, once, and the two copies share nothing.
//!
//! What Tauri derives for itself -- the WebView's profile, the lock, the installer's folder and
//! shortcuts -- comes from `tauri.conf.json` or, for the dev app, `tauri.devapp.conf.json` over
//! it. The tests below hold those files to these constants.

#[cfg(all(feature = "dev-app", feature = "store"))]
compile_error!("the dev app is never the Store package: build with one of the two features");
#[cfg(all(feature = "test-copy", any(feature = "dev-app", feature = "store")))]
compile_error!("the test copy is no other app as well: its clock can be set to run fast");

/// The name in the notification area, on toasts and in its menu.
#[cfg(not(any(feature = "dev-app", feature = "test-copy")))]
pub const NAME: &str = "Halcyon";
#[cfg(feature = "dev-app")]
pub const NAME: &str = "Halcyon Dev";
#[cfg(feature = "test-copy")]
pub const NAME: &str = "Halcyon Test";

/// The bundle identifier: the data folder, the window state's folder and the toasts' app ID.
#[cfg(not(any(feature = "dev-app", feature = "test-copy")))]
pub const ID: &str = "com.uniki.halcyon";
#[cfg(feature = "dev-app")]
pub const ID: &str = "com.uniki.halcyon.dev";
#[cfg(feature = "test-copy")]
pub const ID: &str = "com.uniki.halcyon.test";

/// The Credential Manager service name every entry is filed under.
///
/// Windows shows this in Credential Manager, so it is the product name rather than something
/// internal: a user auditing their credentials should recognise it.
#[cfg(not(any(feature = "dev-app", feature = "test-copy")))]
pub const CREDENTIAL_SERVICE: &str = "Halcyon Mail";
#[cfg(feature = "dev-app")]
pub const CREDENTIAL_SERVICE: &str = "Halcyon Dev";
#[cfg(feature = "test-copy")]
pub const CREDENTIAL_SERVICE: &str = "Halcyon Test";

#[cfg(test)]
mod tests {
    use super::*;

    fn config(source: &str) -> serde_json::Value {
        serde_json::from_str(source).expect("the config is valid JSON")
    }

    #[test]
    fn the_config_this_build_is_bundled_with_says_the_same() {
        // Toasts are addressed to the identifier the installer gives the shortcut. If the two
        // disagree they stop appearing, in installed builds and nowhere else.
        let bundled = config(if cfg!(feature = "dev-app") {
            include_str!("../tauri.devapp.conf.json")
        } else if cfg!(feature = "test-copy") {
            include_str!("../tauri.testcopy.conf.json")
        } else {
            include_str!("../tauri.conf.json")
        });

        assert_eq!(bundled["identifier"], ID);
        assert_eq!(bundled["productName"], NAME);
        assert_eq!(bundled["app"]["windows"][0]["title"], NAME);
    }

    #[test]
    fn the_dev_app_takes_nothing_from_the_app_it_is_installed_beside() {
        let app = config(include_str!("../tauri.conf.json"));
        let dev = config(include_str!("../tauri.devapp.conf.json"));

        assert_ne!(dev["identifier"], app["identifier"]);
        assert_ne!(dev["productName"], app["productName"]);

        // The installer closes a running program by its file's name before it replaces it.
        assert_eq!(dev["mainBinaryName"], "halcyon-dev");

        let test = config(include_str!("../tauri.testcopy.conf.json"));
        for other in [&app, &dev] {
            for name in ["identifier", "productName", "mainBinaryName"] {
                assert_ne!(test[name], other[name], "{name}");
            }
        }
        assert_eq!(
            test["plugins"]["deep-link"]["desktop"]["schemes"],
            serde_json::json!([])
        );

        // Lists replace lists, so an empty one is what leaves mailto: links and .eml files with
        // the app that has them.
        assert_eq!(dev["bundle"]["fileAssociations"], serde_json::json!([]));
        assert_eq!(
            dev["plugins"]["deep-link"]["desktop"]["schemes"],
            serde_json::json!([])
        );
    }

    #[test]
    fn the_dev_app_opens_the_same_window() {
        // The overlay has to repeat the whole window to change its title, and a repeated thing
        // drifts: `dragDropEnabled` left out here would quietly break dragging mail in this copy.
        let app = config(include_str!("../tauri.conf.json"));
        let mut dev = config(include_str!("../tauri.devapp.conf.json"));

        dev["app"]["windows"][0]["title"] = app["app"]["windows"][0]["title"].clone();
        assert_eq!(dev["app"]["windows"], app["app"]["windows"]);
    }
}
