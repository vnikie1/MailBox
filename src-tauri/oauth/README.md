# Built-in sign-in applications

Google and Microsoft only let a **registered application** sign anyone in. A Halcyon build
can carry one for each, so that choosing Google or Microsoft in the account assistant just
works — nobody has to visit a cloud console.

The values are **build inputs, never committed**. The source is public, and a secret in
public source is not a secret (docs/05 §9). `build.rs` reads them from, in order:

1. environment variables of the same names — for CI;
2. `clients.env` in this directory — **gitignored**, for a developer machine.

A build with neither has no built-in client and behaves exactly as a build from a clean
checkout should: the Google and Microsoft tiles say they need setting up, and Settings →
Accounts → Sign-in applications takes a client the user registered themselves. A client
entered there always wins over a built-in one.

## Setting it up

```text
copy clients.env.example clients.env
```

Fill in `clients.env`, then build as usual (`npm run app:build`). Creating or editing the file
triggers a rebuild on its own. The build prints a warning if a value looks wrong; it never
prints the secret.

| Variable                       | Where it comes from                                                 |
| ------------------------------ | ------------------------------------------------------------------- |
| `HALCYON_GOOGLE_CLIENT_ID`     | Google Cloud → APIs & Services → Credentials → your **Desktop app** |
| `HALCYON_GOOGLE_CLIENT_SECRET` | The same client. **Required** — see below                           |
| `HALCYON_MICROSOFT_CLIENT_ID`  | Entra → App registrations → your app → Overview → Application ID    |

**Google needs both halves or neither.** Google refuses a Desktop client's token exchange
without its secret, so an ID on its own would light up the Google tile, send the user through
a full browser consent, and fail at the very last step. The build refuses to compile in half a
pair and warns instead.

**Microsoft has no secret.** A public client that sends one is rejected.

## Registering the Google application

1. [console.cloud.google.com](https://console.cloud.google.com) → create or pick a project.
2. **APIs & Services → Library** → enable the **Gmail API**. IMAP does not use it — the scope
   is what grants IMAP — but enabling it is what makes the Gmail scopes selectable on the
   consent screen.
3. **OAuth consent screen** → External. Add the scope `https://mail.google.com/`.
4. **Credentials → Create credentials → OAuth client ID** → application type **Desktop app**.
   Not "Web application": Halcyon listens on a random loopback port, and only Desktop clients
   accept one.

`https://mail.google.com/` is a **restricted** scope. While the app's publishing status is
**Testing**, only the accounts listed under **Test users** (up to 100) can sign in, and Google
expires their refresh tokens after seven days — which looks, from inside the app, like being
signed out once a week. See [Publishing the Google application](#publishing-the-google-application).

## Publishing the Google application

Google's console calls the consent-screen settings **Google Auth Platform** (older consoles:
_APIs & Services → OAuth consent screen_), with pages named **Branding**, **Audience**,
**Clients**, **Data Access** and **Verification Center**. There are two ways out of Testing, and
they are very different amounts of work.

### A. Personal use — publish without verification (minutes)

For your own accounts and a handful of others. Google's _"When is verification not needed"_ page
lists personal use as an exception: the app keeps working unverified, and its users click
through a warning.

1. **Branding** → set the app name to **Halcyon** and fill in the support and developer contact
   emails. Leave the logo empty for now: Google does not show one until the brand is verified.
2. **Audience** → _Publishing status: Testing_ → **Publish app** → confirm. Google will say the
   app needs verification because of its restricted scope; it stays usable without it.
3. **Then** add the account in Halcyon. A refresh token issued while the app was still in
   Testing keeps its seven-day life, so an account added before publishing should be signed in
   again once afterwards.

What sign-in then looks like: _"Google hasn't verified this app"_ → **Advanced** →
**Go to Halcyon (unsafe)** → the normal consent screen.

| Limit                          | Testing                     | Published, unverified                                                   |
| ------------------------------ | --------------------------- | ----------------------------------------------------------------------- |
| Who can sign in                | Listed test users only      | Any Google account                                                      |
| Refresh tokens                 | Expire after 7 days         | Do not expire on that schedule                                          |
| Warning screen                 | Yes                         | Yes, at every consent                                                   |
| User cap                       | 100 test users              | 100 **new** users over the project's **lifetime** — it cannot be reset |
| Workspace accounts             | Per admin policy            | Blocked where the admin disallows unverified apps                       |

### B. Public distribution — verify the app (weeks)

Removes the warning screen and the 100-user cap.

**Submitted 2026-11-16; stopped at step 7 on 2026-11-26, when the assessment was declined.** So
route A's limits are permanent, and the app is built to live with them: see
[Living unverified](#living-unverified) below. The table is kept as the record of how far the
review went, and of what would have to be picked up again if the decision were ever reversed.

| Step | State |
| --- | --- |
| 1. Domain | **Moved to `unikie1.com` on 2026-11-16.** Google's brand check refused the github.io homepage twice ("homepage URL … is not registered to you"), as it does for other shared hosts. The site is now served at <https://halcyon.unikie1.com/> (GitHub Pages custom domain; a `halcyon` CNAME on Cloudflare, DNS only), and `unikie1.com` is a Search Console **Domain** property verified by a root TXT record — **never remove that record**. Branding names the new homepage and privacy links and `unikie1.com` as the only authorised domain. What follows is the earlier setup, kept because the old address still redirects: `https://vnikie1.github.io/` is verified in Search Console (URL-prefix property, account vnikie1@gmail.com) by the file `googlebf2615cb1c964bad.html` in the repository `vnikie1/vnikie1.github.io`, made for the purpose. **Do not delete that file**: Google re-checks it. A _Domain_ property was not possible — it needs a DNS record, and `github.io` is GitHub's. Homepage and privacy policy are live and say what Google asks for (privacy policy 1.2, _Google accounts_) |
| 2. Branding | **Logo uploaded 2026-11-16**: `consent-logo-120x120.png`, beside this file — the designer's 300 px Store icon, downscaled. An earlier brand check, probably run at publishing on 2026-10-02, failed with "homepage URL … is not registered to you", the day before the site was verified. Re-checking it is **Branding → View issues → "I have fixed the issues" → Proceed**, the publisher's to send; Google says to allow 24 hours after verifying ownership, long past |
| 3. Data Access | **Declared 2026-11-16**: `https://mail.google.com/` (restricted, _Gmail scopes_), feature _Email client_, the justification in step 3 below in fuller form (820 of 1,000 characters), and the video link. The only OAuth client in the project is the desktop one the builds carry, which the video shows |
| 4. Demo video | **Recorded 2026-11-16** with `tools/demo-video.cjs` and a test account, checked frame by frame, and **unlisted** at <https://youtu.be/jw6VUiP64i0> (4:54). The client ID is readable at 2:12–2:15 and the consent screen naming the Gmail permission at 2:20. **A second, unlisted at <https://youtu.be/EkSzE2tYN3o> (4:45, 2026-11-18)**, for the checklist's "changes reflected in the user's Google account": Halcyon beside the same account's Gmail, which finds the message in Inbox and Sent, then under Important, then in Bin, and after the permanent delete nowhere (`HALCYON_DEMO_SOURCE=1`) |
| 5. Submit | Branding **verified and published 2026-11-16** on the new domain. **Prepare for verification** filled the same day: its _Additional info_ states the local-only architecture for CASA (step 6), the Store product ID, the public source and the single Desktop client. **Submitted by the publisher the same day**; the questionnaire answered No to personal, internal, testing and WordPress use |
| 6. Checklist | Google's _Third Party Data Safety Team_ sent its checklist on 2026-11-17. Privacy policy 1.3 went live and the second video was made for it. **The reply went on 2026-11-18** to the sender only, in that thread. It covers the scope rationale, both videos, how to test, the five disclosures, the junk filter as the only (per-user) model, and CASA argued not to apply |
| 7. CASA | **Google asked on 2026-11-20** (new thread, "OAuth Verification Request Acknowledgement") for an ADA-CASA **AL1 (Tier 2)** assessment by an authorised lab, **due 17 February 2027** and annual. **Reply sent 2026-11-21** asking them to confirm it applies. It quotes their guide ("If you store or transmit restricted scope data on servers…", "from or through a server") and sets out that Halcyon has none. **Google answered on 2026-11-24 that it applies**, to "local client applications" by name. TAC Security, Google's preferred lab, quoted USD 675 (two rounds of revalidation) or USD 855 (unlimited) on 2026-11-26, the renewal bought again each year, with no rate for a free app. **The publisher declined on 2026-11-26.** Nothing was paid and no reply was sent, so the request stays open at Google's end until it lapses; what Google does with it after 17 February is not stated anywhere read |

What Google asks for:

1. **A domain you own**, verified in Google Search Console by an owner or editor of the Cloud
   project, hosting:
   - a **homepage** that describes Halcyon — not only a download or sign-in page;
   - a **privacy policy** (`PRIVACY.md` is the starting point). It must say how Google user data is
     accessed, used, stored and shared, and include the Limited Use statement: _"Halcyon's use and
     transfer of information received from Google APIs will adhere to the Google API Services User
     Data Policy, including the Limited Use requirements."_
   - terms of service (optional, recommended).
2. **Branding** → app name (it may not contain "Google" or "Gmail"), a 120×120 logo, the three
   links above, and the domain under **Authorized domains**. This goes to _brand verification_,
   typically a few business days.
3. **Data Access** → `https://mail.google.com/`, with a justification. Reviewers often push
   Gmail apps towards narrower Gmail **API** scopes such as `gmail.modify`; lead with why those
   cannot work here:
   > Halcyon is an IMAP and SMTP mail client. Google's IMAP and SMTP servers accept OAuth only
   > with the `https://mail.google.com/` scope (SASL XOAUTH2); the narrower Gmail API scopes grant
   > no IMAP or SMTP access. Halcyon also offers permanent deletion. All mail is downloaded to,
   > stored on and processed on the user's own computer; Halcyon has no server and sends no
   > telemetry.
4. **A demo video** — unlisted on YouTube, in English — showing: adding a Google account in
   Halcyon; the browser consent screen with **the client ID visible in the address bar** (it is
   the `client_id=` parameter); the app name matching the consent screen; and each use of the
   scope — reading, sending, moving, deleting and permanently deleting mail.

   A shot list that covers it, about three minutes, recorded with the Snipping Tool's screen
   recorder (Windows 11) and a test Google account rather than a personal one:

   1. Halcyon open with no Google account. **Settings → Accounts → Add Account → Google**, type
      the address, continue.
   2. The browser opens Google's sign-in. Before signing in, click into the address bar and
      scroll it slowly so the whole `client_id=…` parameter is readable; hold for a few seconds.
   3. Sign in. Google's unverified-app screen — the app name _Halcyon_ visible — then
      **Advanced → Go to Halcyon**, the consent screen naming the Gmail permission, **Continue**,
      and the browser's _Signed in_ page.
   4. Back in Halcyon: the Inbox fills. Open a message — **reading**.
   5. **Ctrl+N**, write to the account itself, **send**; show it arriving.
   6. Drag a message to another mailbox — **moving**. Delete one — **deleting**, into the Bin.
   7. Right-click the Bin → **Erase Deleted Items…** and confirm — **permanent deletion**, the
      reason the full scope is needed.
   8. Optionally, <https://myaccount.google.com/connections>, showing Halcyon among the
      third-party connections and how to remove its access.
5. **Verification Center** → submit, and expect questions by email. Budget weeks.
6. **Security assessment (CASA).** Google's policy says **local client applications — whose data
   is run, stored and processed only on the user's device — do not need one.** An app loses that
   status if it sends restricted-scope data to a developer's or third party's server without an
   explicit user action. Halcyon has no such server (standing rules 9 and 16), so state its local
   architecture plainly in the submission. Google decides; if it still asks, the assessment is done
   by an App Defense Alliance lab — Gmail usually lands at Tier 2 — and is renewed yearly. TAC
   Security lists Tier 2 at **$540–$1,800**.

   **That reading did not hold.** Google's guide still says "on servers", and the team that
   decides answered on 2026-11-24 that the assessment covers "local client applications" too.
   The rule goes by scope, and `https://mail.google.com/` is restricted. TAC's own figures on
   2026-11-26 were USD 675 and 855.

Once approved, anyone can add a Google account with no warning and no cap. Keep the same client —
the builds already carry it. Changing the approved name, logo, links, domains or scopes later
means submitting again (Google's _"Changes to approved app"_ page).

**Internal** user type skips all of this, but only for accounts inside one Google Workspace
organisation, and only if the Cloud project belongs to it. It cannot cover `@gmail.com`
addresses.

### Living unverified

Since 2026-11-26 this is where the published application stays: Google's warning in front of
every browser sign-in, and a hundred people over the life of the project. The app cannot count
them. It has no server and Google tells it nothing, so the number is only on the **Audience**
page of the Google Auth Platform, under _OAuth user cap_. It read **3 / 100** on 2026-11-26.

What the app does about it, all in the account assistant:

- **The warning is shown first.** A step called _Before You Sign In to Google_ comes before the
  browser opens. It quotes Google's heading, says why it appears, and then goes through Google's
  screens one at a time, a picture of each with the thing to press marked: the address,
  **Advanced**, **Go to Halcyon (unsafe)**, **Continue**. Only for the application the build
  carries: someone's own shows whatever Google shows for theirs.
- **An app password is the other way in**, with a step of its own that shows how to make one the
  same way, a screen and a picture at a time, ending on the box. It uses no sign-in application,
  so it meets no warning and counts against no cap.
- **The pictures are drawn**, in `src/features/accounts/GuidePictures.tsx`, not photographed: a
  photograph of Google's page shows somebody's account, or a live password. The site's
  `gmail.html` shows the same ones, exported by `node tools/guide-pictures.cjs <site>/img` with
  the browser build serving. Redraw one, run that, and commit both.
- **A browser sign-in that does not finish lands on the app password.** Cancelled, timed out,
  turned down, or no browser: none of them can be told from Google's limit, since Google shows
  its error to the person and nothing to the application. So reaching the cap strands nobody,
  whenever it happens.
- **A switch decides which is offered first**: `GOOGLE_OFFERS_FIRST` in
  `src/accounts/provider.rs`. It is `Browser`, the shorter road, while the count is low.

**Throwing the switch.** When the count nears the cap (about 80), or at once if Google ever closes
the browser sign-in:

1. Set `GOOGLE_OFFERS_FIRST` to `SignInRoute::AppPassword`, and change the test that pins it,
   `google_is_offered_in_the_browser_first_while_the_count_is_low`. Nothing else in the app
   changes: both positions are tested, in the core, the window and the browser suite
   (`?app-password-first=1`).
2. Rewrite the steps on the site's `gmail.html`, which describe the browser sign-in as the first
   thing offered, and the steps in the Store's notes for certification (`store/README.md`). The
   pictures do not change.
3. Bump the version, build with `tools/make-msix.ps1`, and submit.

The browser sign-in stays, second, because it is the only way in for an account that cannot make
an app password.

## Registering the Microsoft application

1. [entra.microsoft.com](https://entra.microsoft.com) → **App registrations → New
   registration**.
2. **Supported account types**: _Accounts in any organizational directory and personal
   Microsoft accounts_. Outlook.com, Hotmail and Live addresses are personal accounts.
3. Leave the redirect URI empty for now and register.
4. **Manifest** → add `http://127.0.0.1/callback` as a public-client redirect URI. The
   manifest comes in one of two formats, and which one you see depends on the account you
   registered with:
   - **Microsoft Graph format** (a work or school tenant — the usual case): under
     `publicClient`, set

     ```json
     "publicClient": { "redirectUris": ["http://127.0.0.1/callback"] }
     ```

   - **Azure AD Graph format** (still shown for apps registered with a personal Microsoft
     account): in `replyUrlsWithType`, add

     ```json
     { "url": "http://127.0.0.1/callback", "type": "InstalledClient" }
     ```

   The portal's redirect-URI box refuses an `http://127.0.0.1` address, so the manifest is the
   only way to add it. Entra ignores the port on loopback addresses, which is what lets
   Halcyon use a different one each time; the path still has to be `/callback`. Use
   `127.0.0.1`, not `localhost` — Entra does not treat the two as the same address, and
   Halcyon only listens on `127.0.0.1`.

5. **Authentication** → _Allow public client flows_ → **Yes**.
6. **API permissions → Add a permission → APIs my organization uses → Office 365 Exchange
   Online → Delegated** → `IMAP.AccessAsUser.All` and `SMTP.Send`.
7. Copy the **Application (client) ID** from **Overview**.

No secret, and no admin consent for personal accounts. A work or school tenant may still
block third-party IMAP, or SMTP AUTH per mailbox — that is the tenant's setting, not
something Halcyon can change (docs/05 §3).
