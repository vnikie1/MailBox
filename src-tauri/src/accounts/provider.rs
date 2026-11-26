//! What we know about each mail provider before the user types anything.
//!
//! docs/05 §2–§5 is the source: each provider has its own failure modes, and the value of a
//! provider picker is that it lets us say something specific instead of "authentication
//! failed". Every string in this file exists because a user would otherwise be stuck.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::ClientSource;

/// Which of a provider's two ways in the assistant offers first, where it has two.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignInRoute {
    /// The provider's own sign-in page, in the system browser.
    Browser,
    /// An app password, typed into the assistant.
    AppPassword,
}

/// **The switch.** Which way in a Google account is offered first.
///
/// Google's browser sign-in is the shorter road: no 2-Step Verification, nothing to create. But
/// Google has not verified Halcyon's sign-in application, and will not without an assessment
/// bought from a lab every year, which was declined on 2026-11-26. So the browser sign-in stays
/// behind Google's warning screen and is limited to a hundred people for the life of the
/// project, a number Google says "cannot be reset or changed". An app password is limited by
/// neither.
///
/// The application cannot count its own users: it has no server, and Google tells it nothing.
/// Only the publisher sees the number, on the Google Auth Platform's Audience page. So this is
/// a constant, changed by hand and shipped as an update, and not something the app works out:
///
/// - `Browser` while the count is low. It was 3 of 100 on 2026-11-26.
/// - `AppPassword` when it nears the cap (about 80), or at once if Google ever closes the
///   browser sign-in. The browser sign-in is then still offered, second.
///
/// Either way a browser sign-in that does not finish lands on the app password, so reaching the
/// cap between two updates strands nobody.
pub const GOOGLE_OFFERS_FIRST: SignInRoute = SignInRoute::Browser;

/// How an account proves who it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub enum AuthKind {
    /// OAuth 2.0 with PKCE, in the system browser. docs/03 §7.
    OAuth2,
    /// A password or an app-specific password, over TLS.
    Password,
}

/// Transport security for a host.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub enum Security {
    /// TLS from the first byte. IMAP 993, SMTP 465.
    Tls,
    /// Plaintext connection upgraded with STARTTLS. IMAP 143, SMTP 587.
    StartTls,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct ServerSettings {
    pub host: String,
    pub port: u16,
    pub security: Security,
}

/// A provider the picker offers. docs/04 Phase 4 — Google, Microsoft, iCloud, Yahoo, Other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub enum Provider {
    Google,
    Microsoft,
    ICloud,
    Yahoo,
    Other,
}

impl Provider {
    pub fn id(self) -> &'static str {
        match self {
            Provider::Google => "google",
            Provider::Microsoft => "microsoft",
            Provider::ICloud => "icloud",
            Provider::Yahoo => "yahoo",
            Provider::Other => "other",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "google" | "gmail" => Some(Provider::Google),
            "microsoft" | "outlook" => Some(Provider::Microsoft),
            "icloud" => Some(Provider::ICloud),
            "yahoo" => Some(Provider::Yahoo),
            "other" | "imap" => Some(Provider::Other),
            _ => None,
        }
    }

    pub fn auth_kind(self) -> AuthKind {
        match self {
            // docs/05 §2 and §3: both mandate OAuth. Microsoft has disabled basic auth for
            // IMAP and SMTP outright, and Google blocks password auth for most accounts.
            Provider::Google | Provider::Microsoft => AuthKind::OAuth2,
            // docs/05 §4: Apple offers no third-party OAuth at all.
            Provider::ICloud => AuthKind::Password,
            Provider::Yahoo | Provider::Other => AuthKind::Password,
        }
    }

    /// Known-good servers, so autodiscovery is only needed for `Other`.
    pub fn servers(self) -> Option<(ServerSettings, ServerSettings)> {
        let pair = match self {
            Provider::Google => (
                ("imap.gmail.com", 993, Security::Tls),
                ("smtp.gmail.com", 587, Security::StartTls),
            ),
            Provider::Microsoft => (
                ("outlook.office365.com", 993, Security::Tls),
                ("smtp.office365.com", 587, Security::StartTls),
            ),
            // docs/05 §4 gives these exactly.
            Provider::ICloud => (
                ("imap.mail.me.com", 993, Security::Tls),
                ("smtp.mail.me.com", 587, Security::StartTls),
            ),
            Provider::Yahoo => (
                ("imap.mail.yahoo.com", 993, Security::Tls),
                ("smtp.mail.yahoo.com", 465, Security::Tls),
            ),
            Provider::Other => return None,
        };

        Some((
            ServerSettings {
                host: pair.0 .0.into(),
                port: pair.0 .1,
                security: pair.0 .2,
            },
            ServerSettings {
                host: pair.1 .0.into(),
                port: pair.1 .1,
                security: pair.1 .2,
            },
        ))
    }

    /// The OAuth scopes this provider needs for mail.
    pub fn scopes(self) -> &'static [&'static str] {
        match self {
            // docs/05 §2: the restricted scope. Anything narrower cannot read mail over IMAP.
            Provider::Google => &["https://mail.google.com/"],
            // docs/05 §3 lists four permissions for the *app registration*, and `User.Read` is
            // one of them. It is not requested here, and requesting it was a bug that made
            // Microsoft sign-in impossible: `User.Read` belongs to Microsoft Graph and the other
            // two to Exchange Online, and the identity platform will not issue one token for
            // two resources. The authorise request fails with AADSTS28000, "contains more than
            // one resource", before the user sees a sign-in page — whatever app is registered.
            //
            // It never surfaced because no Microsoft client had ever been configured. Nothing in
            // Halcyon calls Graph, so the scope bought nothing even where it would have worked.
            // This is the set Microsoft's own IMAP/SMTP OAuth guide lists; `offline_access` is
            // an OpenID scope, not a resource, and may accompany either.
            Provider::Microsoft => &[
                "https://outlook.office.com/IMAP.AccessAsUser.All",
                "https://outlook.office.com/SMTP.Send",
                "offline_access",
            ],
            _ => &[],
        }
    }

    pub fn authorize_endpoint(self) -> Option<&'static str> {
        match self {
            Provider::Google => Some("https://accounts.google.com/o/oauth2/v2/auth"),
            // docs/05 §3: consumer accounts need the `common` (or `consumers`) tenant.
            Provider::Microsoft => {
                Some("https://login.microsoftonline.com/common/oauth2/v2.0/authorize")
            }
            _ => None,
        }
    }

    pub fn token_endpoint(self) -> Option<&'static str> {
        match self {
            Provider::Google => Some("https://oauth2.googleapis.com/token"),
            Provider::Microsoft => {
                Some("https://login.microsoftonline.com/common/oauth2/v2.0/token")
            }
            _ => None,
        }
    }

    /// Whether this provider refuses to refresh a token without a client secret.
    ///
    /// Google issues a secret even for "Desktop app" clients and requires it on every token
    /// exchange; Microsoft public clients have none and reject one if sent. Getting this
    /// wrong produces `invalid_request` from the token endpoint, which says nothing about
    /// which of the two mistakes was made.
    pub fn requires_client_secret(self) -> bool {
        matches!(self, Provider::Google)
    }

    /// Where this provider issues app passwords, when it takes one in place of its browser
    /// sign-in. docs/05 §2's third mitigation.
    ///
    /// Google alone. Microsoft has switched basic authentication off, so there is nothing an app
    /// password could sign in to; iCloud and Yahoo take nothing but one, and their setup notes
    /// say so.
    pub fn app_password_url(self) -> Option<&'static str> {
        self.page_url(ProviderPage::AppPassword)
    }

    /// The address of one of this provider's pages, where it has that page.
    ///
    /// Every address the assistant can open in a browser is in this one table. The window names
    /// a page and never sends an address, so a hostile message has nothing to aim.
    pub fn page_url(self, page: ProviderPage) -> Option<&'static str> {
        match (self, page) {
            (Provider::ICloud, ProviderPage::Setup) => {
                Some("https://appleid.apple.com/account/manage")
            }
            (Provider::Yahoo, ProviderPage::Setup) => {
                Some("https://login.yahoo.com/account/security")
            }
            (Provider::Google, ProviderPage::AppPassword) => {
                Some("https://myaccount.google.com/apppasswords")
            }
            // The address Google's own Security page links "2-Step Verification" to, read there
            // on 2026-11-26. Google asks for the password again before showing it, so it could
            // not be opened to look; a made-up path beside it answers 404 at once and this one
            // answers with that sign-in, which is how a real page was told from a guess.
            (Provider::Google, ProviderPage::TwoStepVerification) => {
                Some("https://myaccount.google.com/signinoptions/twosv")
            }
            // Halcyon's own page of the same instructions, for reading beside the browser. The
            // one address here that is not the provider's.
            (Provider::Google, ProviderPage::Help) => {
                Some("https://halcyon.unikie1.com/gmail.html")
            }
            _ => None,
        }
    }

    /// Which way in the assistant offers first. Only Google has two.
    pub fn offers_first(self) -> SignInRoute {
        match self {
            Provider::Google => GOOGLE_OFFERS_FIRST,
            _ => SignInRoute::Browser,
        }
    }

    /// How many connections this provider tolerates. docs/05 §5.
    ///
    /// Yahoo and AOL throttle aggressively, and being throttled looks to a user exactly like
    /// the app being broken.
    pub fn connection_limit(self) -> u8 {
        match self {
            Provider::Yahoo => 2,
            _ => 3,
        }
    }
}

/// Whether a host is one of Google's mail servers.
///
/// An account can be Gmail without its provider saying so: a Google address added with an app
/// password is stored as `Other` on these hosts.
pub fn is_google_host(host: &str) -> bool {
    let host = host.trim().trim_end_matches('.').to_ascii_lowercase();

    matches!(
        host.as_str(),
        "imap.gmail.com" | "imap.googlemail.com" | "smtp.gmail.com" | "smtp.googlemail.com"
    )
}

/// A provider's other way in: an app password in place of its browser sign-in.
///
/// The browser sign-in depends on what the provider thinks of the application asking — Google
/// caps an unverified one at a hundred users for life — and an app password depends on none of
/// it. An account added this way is an ordinary password account on the provider's own servers.
/// It is stored as `Other`, and everything that treats Gmail differently already finds it by
/// its host: `sync::folders::is_gmail`, `mail::attachment_policy::sends_through_gmail`, and the
/// window's `isGmail`.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct AppPasswordRoute {
    /// What an app password is, in a sentence or two. Shown above the steps.
    pub note: String,
    /// What the user does at the provider, in order, one step to a screen. One note under a
    /// password box was not enough: it named a page and a setting and left the order to be
    /// worked out. The last step is done in the assistant, and is where the box goes.
    pub steps: Vec<GuideStep>,
    /// What to say when the browser sign-in did not finish and this is the way on.
    pub after_failed_sign_in: String,
    /// Whether the assistant offers this before the browser sign-in. See `GOOGLE_OFFERS_FIRST`.
    pub offered_first: bool,
    /// The servers such an account connects to, which are the provider's own. Sent to the
    /// window so that it has no copy of them to fall out of step.
    pub imap: ServerSettings,
    pub smtp: ServerSettings,
}

/// One step of a guide: what to do, what the screen it is done on looks like, and the page it
/// is done on when it is not done here.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct GuideStep {
    pub text: String,
    /// The provider's screen for this step, with the thing to press marked. The window draws
    /// it; this only says which.
    pub picture: Option<GuidePicture>,
    pub link: Option<GuideLink>,
    /// What to know if this step cannot be done as written. Shown smaller, under the step.
    pub aside: Option<String>,
}

/// The pictures a guide can show: one of the provider's screens each, drawn by the window with
/// the control to press marked.
///
/// Drawn, not photographed. A photograph of Google's page shows somebody's account, and of the
/// page that issues an app password it shows a live password. A drawing shows neither, follows
/// the theme, and marks the one thing to press.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub enum GuidePicture {
    /// "Choose an account", on the way to the sign-in.
    GoogleAccount,
    /// "Google hasn't verified this app", with Advanced marked.
    GoogleWarning,
    /// The same page once Advanced is open, with "Go to Halcyon (unsafe)" marked.
    GoogleAdvanced,
    /// "Halcyon wants access to your Google Account", with Continue marked.
    GoogleConsent,
    /// The 2-Step Verification page, with the button that turns it on marked.
    GoogleTwoStep,
    /// The app passwords page, with a name typed and Create marked.
    GoogleAppPasswordCreate,
    /// The 16 letters Google shows once.
    GoogleAppPasswordShown,
}

/// A button beside a step. It names a page; the address stays in `Provider::page_url`.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct GuideLink {
    pub page: ProviderPage,
    pub label: String,
}

/// A page the assistant can open in the browser for a provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub enum ProviderPage {
    /// Where the provider's own setup step happens: Apple's app-specific passwords, Yahoo's
    /// account security.
    Setup,
    /// Where the provider issues app passwords.
    AppPassword,
    /// Where the setting an app password depends on is turned on.
    TwoStepVerification,
    /// Halcyon's own instructions for this provider, on its website.
    Help,
}

/// What the provider's sign-in page will show before it lets the user in, said before the
/// browser opens.
///
/// Google puts "Google hasn't verified this app" in front of every sign-in to an application it
/// has not verified, and the way past it is a link labelled "unsafe". Met cold, that reads as
/// the app being dangerous, and closing the browser is the sensible response. Said first, with
/// the reason and the exact links, it is a step in a list.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct SignInWarning {
    /// The heading on the provider's own screen, word for word, so that it is recognised.
    pub heading: String,
    /// Why the screen appears, and that it is expected.
    pub explanation: String,
    /// What to press, in order, in the provider's own words, one step to a screen.
    pub steps: Vec<GuideStep>,
}

/// What the UI needs to describe a provider, including the guidance docs/05 says is the
/// single most common support issue for every third-party mail client.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct ProviderInfo {
    pub id: String,
    pub display_name: String,
    pub auth_kind: AuthKind,
    /// Whether the app already knows the servers, or the user must supply them.
    pub needs_manual_setup: bool,
    /// Set where signing in needs a step outside this app.
    pub setup_note: Option<String>,
    /// Where that step happens, for a "Open in browser" button.
    pub setup_url: Option<String>,
    /// True when no OAuth client is configured, so the provider cannot be used yet.
    pub needs_oauth_client: bool,
    /// Whether this provider refuses to refresh a token without a client secret.
    ///
    /// Surfaced so the settings field can be labelled honestly. It was marked "(optional)"
    /// for every provider, which is true of Microsoft and false of Google — and the symptom
    /// of leaving it blank for Google is a token refresh failing an hour later with a
    /// message about the sign-in being rejected.
    pub requires_client_secret: bool,
    /// Set where the provider also takes an app password in place of its browser sign-in.
    pub app_password: Option<AppPasswordRoute>,
    /// Set where the browser sign-in will meet a warning the user should hear about first.
    pub sign_in_warning: Option<SignInWarning>,
    /// Where Halcyon's own instructions for this provider are, for a button that opens them.
    pub help_url: Option<String>,
}

/// What the picker says about a provider. `client` is the sign-in application that a browser
/// sign-in would use, and where it came from; `None` where there is none.
pub fn describe(provider: Provider, client: Option<ClientSource>) -> ProviderInfo {
    describe_offering(provider, client, provider.offers_first())
}

/// `describe`, with the route offered first passed in rather than read.
///
/// `GOOGLE_OFFERS_FIRST` is one value in any one build, so no test could see the other. Both
/// positions ship sooner or later, and the second must not be met for the first time by users.
pub fn describe_offering(
    provider: Provider,
    client: Option<ClientSource>,
    first: SignInRoute,
) -> ProviderInfo {
    let has_oauth_client = client.is_some();
    let setup_url = provider.page_url(ProviderPage::Setup).map(str::to_string);

    let (display_name, setup_note) = match provider {
        Provider::Google => (
            "Google",
            Some(
                "Sign in happens in your browser. Halcyon never sees your Google password."
                    .to_string(),
            ),
        ),
        Provider::Microsoft => (
            "Microsoft",
            Some(
                "Sign in happens in your browser. If your work or school account fails, your \
                 administrator may have blocked IMAP for third-party apps."
                    .to_string(),
            ),
        ),
        // docs/05 §4: this is the flow to get right, because everyone gets stuck here.
        Provider::ICloud => (
            "iCloud",
            Some(
                "iCloud needs an app-specific password, not your Apple ID password. Sign in at \
                 appleid.apple.com, go to Sign-In and Security, choose App-Specific Passwords, \
                 and create one for Halcyon. Your Apple ID must have two-factor authentication \
                 turned on."
                    .to_string(),
            ),
        ),
        Provider::Yahoo => (
            "Yahoo",
            Some(
                "Yahoo needs an app password. Generate one under Account Security in your Yahoo \
                 account settings."
                    .to_string(),
            ),
        ),
        Provider::Other => ("Other Mail Account", None),
    };

    let app_password =
        provider.app_password_url().and_then(|_| {
            let (imap, smtp) = provider.servers()?;
            let link = |page: ProviderPage, label: &str| {
                Some(GuideLink {
                    page,
                    label: label.to_string(),
                })
            };

            // Google is the only provider with a route, so all of this may name it.
            Some(AppPasswordRoute {
                // Which password this is not comes first: the commonest mistake is to type the
                // Google password, and Google's refusal of it says nothing about why.
                note: "An app password is a 16-letter password that Google makes for one app. It \
                   is not your Google password, and you can delete it at any time."
                    .to_string(),
                steps: vec![
                // First, because without it Google's app passwords page is simply not there,
                // and the page that is there says nothing about why.
                GuideStep {
                    text: "Turn on 2-Step Verification for your Google account, if it is not on \
                           already. Google only makes app passwords for accounts that have it."
                        .to_string(),
                    picture: Some(GuidePicture::GoogleTwoStep),
                    link: link(ProviderPage::TwoStepVerification, "Open 2-Step Verification"),
                    aside: None,
                },
                GuideStep {
                    text: "Open Google's app passwords page. Type Halcyon as the name and press \
                           Create."
                        .to_string(),
                    picture: Some(GuidePicture::GoogleAppPasswordCreate),
                    link: link(ProviderPage::AppPassword, "Open App Passwords"),
                    // Google's own list, from its "Sign in with app passwords" help page.
                    // "Still", because the step before has dealt with the commonest reason.
                    // Here, because this is the step somebody without the page is stuck on.
                    aside: Some(
                        "If Google still has no app passwords page for your account, its 2-Step \
                         Verification uses only a security key, or the account belongs to a \
                         workplace or school, or it has Advanced Protection."
                            .to_string(),
                    ),
                },
                GuideStep {
                    text: "Google shows 16 letters, and shows them only once. Copy them."
                        .to_string(),
                    picture: Some(GuidePicture::GoogleAppPasswordShown),
                    link: None,
                    aside: None,
                },
                // The step done here. Google prints the letters in four groups;
                // `ipc::accounts::password_secret` takes them either way.
                GuideStep {
                    text: "Paste the 16 letters here. The spaces do not matter.".to_string(),
                    picture: None,
                    link: None,
                    aside: None,
                },
            ],
                // Said as a possibility, because that is all it is: nothing tells Halcyon why a
                // browser sign-in did not come back.
                after_failed_sign_in: "Google limits how many people can sign in to an app it has \
                                   not verified, and may show an error where the sign-in should \
                                   be. An app password has no such limit."
                    .to_string(),
                offered_first: first == SignInRoute::AppPassword,
                imap,
                smtp,
            })
        });

    // Only for the application this build carries. Someone who registered their own sees
    // whatever Google shows for that one, which for an application still in testing is a
    // different screen with different buttons, and directions for the wrong screen are worse
    // than none.
    let sign_in_warning = (provider == Provider::Google && client == Some(ClientSource::Builtin))
        .then(|| {
            let step = |text: &str, picture: GuidePicture| GuideStep {
                text: text.to_string(),
                picture: Some(picture),
                link: None,
                aside: None,
            };

            SignInWarning {
                heading: "Google hasn't verified this app".to_string(),
                // Follows the heading, which the window quotes first.
                explanation: "That is expected: Google verifies an app that reads Gmail only \
                              after a security audit that is paid for every year, and Halcyon \
                              is free and has not bought one. Your mail still goes only between \
                              Google and this PC."
                    .to_string(),
                // The words on Google's screens, checked against the recording made for
                // Google's own review on 2026-11-16.
                steps: vec![
                    // The address first. What is on the page varies: a list of accounts,
                    // a password box, or for somebody already signed in nothing at all.
                    step(
                        "Your browser opens on Google's sign-in page, at accounts.google.com. \
                         Choose your account or sign in, if Google asks.",
                        GuidePicture::GoogleAccount,
                    ),
                    // The button that is easy to press is the one that goes back. The way on
                    // is the plain link beside it, so the step names both.
                    step(
                        "Google shows this warning for every app it has not verified. Click \
                         Advanced, not \"BACK TO SAFETY\".",
                        GuidePicture::GoogleWarning,
                    ),
                    step(
                        "Click \"Go to Halcyon (unsafe)\". Google adds \"unsafe\" for every app \
                         it has not verified.",
                        GuidePicture::GoogleAdvanced,
                    ),
                    step(
                        "Google asks whether Halcyon may read and send your mail. Click \
                         Continue, at the foot of the page.",
                        GuidePicture::GoogleConsent,
                    ),
                ],
            }
        });

    ProviderInfo {
        id: provider.id().to_string(),
        display_name: display_name.to_string(),
        auth_kind: provider.auth_kind(),
        needs_manual_setup: provider.servers().is_none(),
        setup_note,
        setup_url,
        needs_oauth_client: provider.auth_kind() == AuthKind::OAuth2 && !has_oauth_client,
        requires_client_secret: provider.requires_client_secret(),
        app_password,
        sign_in_warning,
        help_url: provider.page_url(ProviderPage::Help).map(str::to_string),
    }
}

pub const ALL: &[Provider] = &[
    Provider::Google,
    Provider::Microsoft,
    Provider::ICloud,
    Provider::Yahoo,
    Provider::Other,
];

#[cfg(test)]
mod tests {
    use super::*;

    /// The sign-in application this build carries, and one the user registered themselves.
    const BUILT_IN: Option<ClientSource> = Some(ClientSource::Builtin);
    const OWN: Option<ClientSource> = Some(ClientSource::Custom);

    #[test]
    fn every_provider_round_trips_through_its_id() {
        for provider in ALL {
            assert_eq!(Provider::from_id(provider.id()), Some(*provider));
        }
    }

    #[test]
    fn common_aliases_resolve() {
        // A stored account row may say "gmail" or "outlook" from an earlier version, or from
        // a user typing what they call it.
        assert_eq!(Provider::from_id("gmail"), Some(Provider::Google));
        assert_eq!(Provider::from_id("outlook"), Some(Provider::Microsoft));
        assert_eq!(Provider::from_id("imap"), Some(Provider::Other));
        assert_eq!(Provider::from_id("nonsense"), None);
    }

    #[test]
    fn the_oauth_providers_are_exactly_the_ones_that_mandate_it() {
        // docs/05 §2 and §3. Getting this wrong means offering a password box for an account
        // whose provider has disabled password auth, which fails with no explanation.
        assert_eq!(Provider::Google.auth_kind(), AuthKind::OAuth2);
        assert_eq!(Provider::Microsoft.auth_kind(), AuthKind::OAuth2);
        assert_eq!(Provider::ICloud.auth_kind(), AuthKind::Password);
    }

    #[test]
    fn google_requests_the_restricted_scope_because_nothing_narrower_reads_mail() {
        assert_eq!(Provider::Google.scopes(), &["https://mail.google.com/"]);
    }

    #[test]
    fn microsoft_requests_offline_access_or_there_is_no_refresh_token() {
        // Without offline_access the token expires in an hour and the user is asked to sign
        // in again every time — which reads as the app being broken.
        assert!(Provider::Microsoft.scopes().contains(&"offline_access"));
    }

    #[test]
    fn every_scope_a_provider_requests_belongs_to_one_resource() {
        // Microsoft's identity platform issues a token for one resource at a time, and refuses
        // an authorise request that spans two with AADSTS28000 — before any sign-in page. The
        // Microsoft list shipped with `User.Read` (Microsoft Graph) beside two Exchange Online
        // scopes, so Microsoft sign-in could never have worked for anyone.
        //
        // A scope is either a full URL — its resource is the origin — or a bare name. Bare
        // OpenID Connect scopes belong to no resource and may sit beside anything. Any *other*
        // bare name is shorthand for Microsoft Graph, which is exactly how `User.Read` slipped
        // in: it does not look like it names a resource at all.
        const OPENID: &[&str] = &["openid", "profile", "email", "offline_access"];

        for provider in ALL {
            let resources: std::collections::BTreeSet<String> = provider
                .scopes()
                .iter()
                .filter(|scope| !OPENID.contains(scope))
                .map(|scope| match url::Url::parse(scope) {
                    Ok(url) => url.origin().ascii_serialization(),
                    Err(_) => "https://graph.microsoft.com (implicit)".to_string(),
                })
                .collect();

            assert!(
                resources.len() <= 1,
                "{provider:?} asks for scopes on {} resources in one request: {resources:?}",
                resources.len()
            );
        }
    }

    #[test]
    fn microsoft_asks_for_exactly_what_its_imap_and_smtp_guide_lists() {
        // learn.microsoft.com, "Authenticate an IMAP, POP or SMTP connection using OAuth". Pinned
        // whole, so a scope cannot be added back without this test being read.
        assert_eq!(
            Provider::Microsoft.scopes(),
            &[
                "https://outlook.office.com/IMAP.AccessAsUser.All",
                "https://outlook.office.com/SMTP.Send",
                "offline_access",
            ]
        );
    }

    #[test]
    fn icloud_ships_the_app_specific_password_instructions() {
        // docs/05 §4 calls this the single most common support issue for third-party
        // clients. An empty note here is a real regression.
        let info = describe(Provider::ICloud, None);

        assert!(info.setup_note.is_some());
        assert!(info.setup_url.is_some());
        assert!(!info.needs_oauth_client, "iCloud needs no OAuth client");
        assert!(
            info.setup_note.unwrap_or_default().contains("app-specific"),
            "the note must name what the user has to generate"
        );
    }

    #[test]
    fn only_the_other_provider_asks_the_user_for_servers() {
        for provider in ALL {
            let manual = describe(*provider, BUILT_IN).needs_manual_setup;
            assert_eq!(manual, *provider == Provider::Other, "{provider:?}");
        }
    }

    #[test]
    fn an_oauth_provider_reports_a_missing_client() {
        assert!(describe(Provider::Google, None).needs_oauth_client);
        assert!(!describe(Provider::Google, BUILT_IN).needs_oauth_client);
        assert!(!describe(Provider::Google, OWN).needs_oauth_client);
        assert!(!describe(Provider::Other, None).needs_oauth_client);
    }

    #[test]
    fn google_needs_a_client_secret_and_microsoft_does_not() {
        // Google issues one even for a "Desktop app" client and requires it on every token
        // exchange; a Microsoft public client has none and rejects one if sent. The settings
        // field is labelled from this, because "(optional)" for Google is a lie whose cost
        // arrives an hour later as a refresh failure that reads like a bad password.
        assert!(describe(Provider::Google, BUILT_IN).requires_client_secret);
        assert!(!describe(Provider::Microsoft, BUILT_IN).requires_client_secret);
        assert!(!describe(Provider::ICloud, BUILT_IN).requires_client_secret);
    }

    #[test]
    fn google_alone_offers_an_app_password_and_on_its_own_servers() {
        // docs/05 §2's third mitigation. The route has to carry Google's own servers: the
        // account is saved as Other, and Other takes its servers from the window.
        let route = describe(Provider::Google, BUILT_IN)
            .app_password
            .expect("Google takes an app password");

        assert_eq!(route.imap.host, "imap.gmail.com");
        assert_eq!(route.smtp.host, "smtp.gmail.com");

        // The route does not depend on a sign-in application, which is the point of it.
        assert!(describe(Provider::Google, None).app_password.is_some());

        // Microsoft has no basic authentication left to use one with, and the password
        // providers have nothing to be an alternative to.
        for provider in [
            Provider::Microsoft,
            Provider::ICloud,
            Provider::Yahoo,
            Provider::Other,
        ] {
            assert!(
                describe(provider, BUILT_IN).app_password.is_none(),
                "{provider:?}"
            );
            assert!(provider.app_password_url().is_none(), "{provider:?}");
        }
    }

    #[test]
    fn the_app_password_guide_says_which_password_and_what_to_turn_on_first() {
        // One note under the password box said all of this in a paragraph, and the order was
        // left to the reader. The order is the instruction: without 2-Step Verification,
        // Google's app passwords page does not exist, and nothing there says why.
        let route = describe(Provider::Google, BUILT_IN)
            .app_password
            .expect("Google takes an app password");

        assert!(
            route.note.contains("not your Google password"),
            "it must say which password this is not: {}",
            route.note
        );

        let pages: Vec<Option<ProviderPage>> = route
            .steps
            .iter()
            .map(|step| step.link.as_ref().map(|link| link.page))
            .collect();
        assert_eq!(
            pages,
            [
                Some(ProviderPage::TwoStepVerification),
                Some(ProviderPage::AppPassword),
                None,
                None,
            ],
            "2-Step Verification, the app password, the letters, the paste"
        );

        assert!(route.steps[0].text.contains("2-Step Verification"));
        assert!(route.steps[1].text.contains("Halcyon"));
        assert!(route.steps[2].text.contains("16 letters"));

        // Google's own three reasons the page can be missing, on the step that opens the
        // page: somebody without it never reaches a later one.
        let aside = route.steps[1].aside.as_deref().unwrap_or_default();
        for reason in ["security key", "workplace or school", "Advanced Protection"] {
            assert!(aside.contains(reason), "{reason}: {aside}");
        }

        // Why a browser sign-in may not have come back is not known, and must not be stated.
        assert!(
            route.after_failed_sign_in.contains("may"),
            "{}",
            route.after_failed_sign_in
        );
    }

    #[test]
    fn every_step_done_at_google_has_a_picture_and_the_one_done_here_has_none() {
        // The pictures are the instruction for someone who has never seen these screens. A
        // step at Google without one is a step described in words only, which is what there
        // was before. The last step of the app password guide is done in the assistant, where
        // the box itself is the picture.
        let info = describe(Provider::Google, BUILT_IN);
        let route = info.app_password.expect("Google takes an app password");
        let warning = info.sign_in_warning.expect("the build's own application");

        let pictured = |steps: &[GuideStep]| -> Vec<Option<GuidePicture>> {
            steps.iter().map(|step| step.picture).collect()
        };

        assert_eq!(
            pictured(&warning.steps),
            [
                Some(GuidePicture::GoogleAccount),
                Some(GuidePicture::GoogleWarning),
                Some(GuidePicture::GoogleAdvanced),
                Some(GuidePicture::GoogleConsent),
            ],
            "the four screens of the browser sign-in, in the order they appear"
        );
        assert_eq!(
            pictured(&route.steps),
            [
                Some(GuidePicture::GoogleTwoStep),
                Some(GuidePicture::GoogleAppPasswordCreate),
                Some(GuidePicture::GoogleAppPasswordShown),
                None,
            ],
        );

        // No picture is used twice: a repeated one would be a step that looks like another.
        let mut all: Vec<GuidePicture> = warning
            .steps
            .iter()
            .chain(route.steps.iter())
            .filter_map(|step| step.picture)
            .collect();
        let before = all.len();
        all.dedup();
        assert_eq!(all.len(), before);
    }

    #[test]
    fn every_page_the_assistant_can_be_asked_for_is_a_known_https_address() {
        // The window names a page and the core supplies the address. A step that links to a
        // page with no address would be a button that does nothing.
        const HOSTS: &[&str] = &[
            "myaccount.google.com",
            "appleid.apple.com",
            "login.yahoo.com",
            "halcyon.unikie1.com",
        ];

        for provider in ALL {
            for client in [None, BUILT_IN, OWN] {
                let info = describe(*provider, client);

                let linked = info
                    .app_password
                    .iter()
                    .flat_map(|route| route.steps.iter())
                    .filter_map(|step| step.link.as_ref())
                    .map(|link| link.page);

                for page in linked {
                    assert!(provider.page_url(page).is_some(), "{provider:?} {page:?}");
                }

                assert_eq!(
                    info.setup_url.as_deref(),
                    provider.page_url(ProviderPage::Setup),
                    "{provider:?}"
                );
                assert_eq!(
                    info.help_url.as_deref(),
                    provider.page_url(ProviderPage::Help),
                    "{provider:?}"
                );
            }

            for page in [
                ProviderPage::Setup,
                ProviderPage::AppPassword,
                ProviderPage::TwoStepVerification,
                ProviderPage::Help,
            ] {
                let Some(address) = provider.page_url(page) else {
                    continue;
                };
                let url = url::Url::parse(address).expect("an address");

                assert_eq!(url.scheme(), "https", "{address}");
                assert!(
                    HOSTS.contains(&url.host_str().unwrap_or_default()),
                    "{address}"
                );
            }
        }
    }

    #[test]
    fn googles_warning_is_described_only_for_the_application_this_build_carries() {
        let warning = describe(Provider::Google, BUILT_IN)
            .sign_in_warning
            .expect("the build's own application is unverified");

        // Google's words, so that the screen is recognised when it arrives.
        assert_eq!(warning.heading, "Google hasn't verified this app");
        assert!(warning.explanation.contains("expected"));

        // The two links nobody finds unaided, in the order they are pressed.
        let advanced = warning
            .steps
            .iter()
            .position(|step| step.text.contains("Advanced"))
            .expect("Advanced");
        let go_to = warning
            .steps
            .iter()
            .position(|step| step.text.contains("Go to Halcyon (unsafe)"))
            .expect("the link past the warning");
        assert!(advanced < go_to);

        // Someone's own application shows whatever Google shows for that one, and with no
        // application there is no browser sign-in to warn about.
        assert!(describe(Provider::Google, OWN).sign_in_warning.is_none());
        assert!(describe(Provider::Google, None).sign_in_warning.is_none());

        // Microsoft's sign-in has no such screen.
        assert!(describe(Provider::Microsoft, BUILT_IN)
            .sign_in_warning
            .is_none());
    }

    #[test]
    fn the_switch_puts_the_app_password_first_and_keeps_the_browser_sign_in() {
        let browser_first = describe_offering(Provider::Google, BUILT_IN, SignInRoute::Browser);
        let app_password_first =
            describe_offering(Provider::Google, BUILT_IN, SignInRoute::AppPassword);

        let offered_first =
            |info: &ProviderInfo| info.app_password.as_ref().map(|route| route.offered_first);
        assert_eq!(offered_first(&browser_first), Some(false));
        assert_eq!(offered_first(&app_password_first), Some(true));

        // Second, not gone: it is still the only way in for an account that cannot make an
        // app password, and it still needs its warning explained.
        assert!(!app_password_first.needs_oauth_client);
        assert!(app_password_first.sign_in_warning.is_some());
        assert_eq!(app_password_first.auth_kind, AuthKind::OAuth2);
    }

    #[test]
    fn google_is_offered_in_the_browser_first_while_the_count_is_low() {
        // Pinned, so that the switch cannot be thrown without this being read. Throw it when
        // the Audience page's count nears 100 (it was 3 on 2026-11-26), and change this with
        // it. See `GOOGLE_OFFERS_FIRST`.
        assert_eq!(GOOGLE_OFFERS_FIRST, SignInRoute::Browser);
        assert_eq!(Provider::Google.offers_first(), GOOGLE_OFFERS_FIRST);

        for provider in [
            Provider::Microsoft,
            Provider::ICloud,
            Provider::Yahoo,
            Provider::Other,
        ] {
            assert_eq!(
                provider.offers_first(),
                SignInRoute::Browser,
                "{provider:?}"
            );
        }
    }

    #[test]
    fn googles_mail_hosts_are_recognised_however_they_are_written() {
        assert!(is_google_host("imap.gmail.com"));
        assert!(is_google_host("SMTP.Gmail.com"));
        assert!(is_google_host(" imap.googlemail.com. "));

        assert!(!is_google_host("imap.gmail.com.example.test"));
        assert!(!is_google_host("gmail.com"));
        assert!(!is_google_host("imap.mail.me.com"));
    }

    #[test]
    fn yahoo_is_capped_lower_because_it_throttles() {
        // docs/05 §5. Being throttled looks exactly like the app being broken.
        assert_eq!(Provider::Yahoo.connection_limit(), 2);
        assert_eq!(Provider::Google.connection_limit(), 3);
    }
}
