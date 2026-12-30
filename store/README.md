# Microsoft Store submission — Halcyon Mail 1.0.0

Everything Partner Center asks for, in the order it asks, ready to paste. `docs/07-distribution.md`
is the reasoning behind each answer; this file is the answers.

Partner Center: <https://partner.microsoft.com/dashboard> → **Apps and games** → **Halcyon Mail**
→ **Start submission**.

**State on 2026-10-03: live in the Microsoft Store** —
<https://apps.microsoft.com/detail/9ND14F638LPJ>. Submitted for certification at 00:55 local time
(19:25 UTC on 2 October) and approved by the morning. Where Partner Center's form had changed since
this guide was written, the sections below say what it actually asked; follow them again for
1.0.1, which carries the fix for downloaded mail left on disk.

**State on 2026-12-30: 1.0.5 is the version in the Store.** Submission 7 passed the same day; the public
catalogue changed at 17:42 local time (12:12 UTC), about 15 minutes after it was sent.

Before that, on 2026-12-26, 1.0.4: submission 6 passed the same day; the
public catalogue changed at 14:04 local time (08:34 UTC), 24 minutes after it was sent.

---

## Before you submit — four things only you can do

Each of these changes what the listing may truthfully say, so settle them first.

1. **Gmail — publish the Google sign-in application. Done on 2026-10-02.** The project
   (`halcyon-506618`) is **In production**, unverified: any Google account can add Gmail, through
   Google's _"hasn't verified this app"_ screen (**Advanced → Go to Halcyon**), and refresh tokens
   no longer expire after seven days. The cap is 100 new users over the project's lifetime;
   verification (`src-tauri/oauth/README.md`, route B, weeks) removes the warning and the cap, and
   is worth starting once the listing is live. The Gmail lines below can stay.

2. **Outlook.com — register a Microsoft sign-in application, or say nothing about Outlook.** This
   build carries no Microsoft client (`HALCYON_MICROSOFT_CLIENT_ID` is empty in
   `src-tauri/oauth/clients.env`), so the Outlook tile asks the user to bring their own. Registering
   one is free and takes about fifteen minutes — `src-tauri/oauth/README.md`, "Registering the
   Microsoft application" — then put the ID in `clients.env` and rebuild the package. The text below
   does not mention Outlook; add it only once that works.

3. **A test account for the reviewers — a new Gmail address (decided 2026-10-02).** The most
   common rejection for a mail client is a reviewer who cannot get past the welcome screen, and a
   Gmail account has two ways to stop one:
   - Google's _"hasn't verified this app"_ screen, until the app is verified. Expected; the notes
     below tell the reviewer what to click.
   - Google's _"Verify it's you"_ challenge, which a sign-in from an unfamiliar PC can trigger, with
     a code the reviewer cannot receive. So: **no 2-Step Verification** on this account, and sign
     it in to Halcyon once from this PC before submitting, so Google has seen it used.

   Send it three or four messages from another address so the reviewer has mail to read. The
   address and password go into Partner Center **only** — the _Credentials_ table beside the Notes
   for certification (§6) — never into this file, which is public. If a reviewer is blocked
   anyway, the fallback is a mailbox that signs in with a password and no browser at all: a Yahoo
   address with an _app password_.

   **Reversed for 1.0.2 (2026-11-25).** The account now has 2-Step Verification, turned on to
   make an app password for testing 1.0.2's new route, and the browser sign-in above would ask a
   reviewer for a code they cannot receive. So from 1.0.2 the reviewer adds the account with an
   **app password** instead: no browser, no _"hasn't verified this app"_ screen and no
   _"Verify it's you"_. The Credentials table needs a second row for it, made at
   `myaccount.google.com/apppasswords` for this purpose and entered there by the publisher.
   Deleting that app password, or turning 2-Step Verification off (which deletes every app
   password), locks the reviewers out; change the notes in §6 first.

4. **Your public name — Unikie1 (decided 2026-10-02).** It is what Partner Center holds and what
   `<PublisherDisplayName>` in `src-tauri/msix/AppxManifest.xml` already says, so nothing changes.
   The two must match exactly, capital U included: any other spelling has to be changed in Partner
   Center first and then copied into the manifest, or the upload is refused.

**Deadline:** the name _Halcyon Mail_ was reserved on 2026-08-25, and a reservation lapses after
three months without a submission. Submit before **25 November 2026**, or re-reserve it.

---

## 1. Packages

| | |
| --- | --- |
| File | `src-tauri/target/msix/Halcyon_1.0.5.0_x64.msix` (11,315,013 bytes, built 2026-12-30 with Auto-Delete and Sync in it; **submission 7, sent for certification and live the same day**, see below). Before it: 1.0.4.0 (10,506,438 bytes, submission 6 on 2026-12-26, live the same day), 1.0.3.0 (10,505,384 bytes, submission 5 on 2026-11-27; passed, and installed from the Store on the publisher's PC on 2026-12-22), 1.0.2.0 (10,498,915 bytes, submission 4 on 2026-11-25, live in the Store by 2026-11-26), 1.0.1.0 and 1.0.0.0. All **unsigned**, which is what the Store wants: Microsoft signs it on ingestion |
| Built by | `powershell -ExecutionPolicy Bypass -File tools/make-msix.ps1` (updater compiled out, checked in the binary) |
| Identity | `Unikie1.HalcyonMail` · `CN=AFB09E9D-38C1-4779-9510-AF7E1F2C78F4` · `Unikie1` · `1.0.5.0` · x64 |
| Minimum OS | Windows 11 (10.0.22000.0) |

Every later submission needs a higher version: bump `version` in `src-tauri/tauri.conf.json` and
rebuild. `make-msix.ps1` reads it from there.

**Submission 7, for 1.0.5.0: submitted on 2026-12-30 at about 17:27 local time (11:57 UTC)**, on the publisher's word. It
publishes by itself when it passes. What went into it:

1. **First, outside Partner Center:** the source was pushed, because the privacy page says it is published. The page
   itself is version 1.5 since 2026-12-30 and covers Sync and Auto-Delete.
2. **The package**, dragged in by the publisher: `Halcyon_1.0.5.0_x64.msix`, 829,253 bytes over the 10 MiB
   the browser extension can upload. SHA-256
   `46DB4C9CE761373B50A0EA37A7B3C7274D4A6719A719952E7899AB17402D95E1`. If the page says it _didn't finish
   processing_, reload before removing anything.
3. **The release notes** for 1.0.5, **the description** and **the product features** (§5). The last two have
   Auto-Delete and Sync in them for the first time.
4. **The screenshots stay.** Nothing they show has changed.
5. **The reviewers' steps stay as they are** (§6, the 1.0.3 text). Every step was walked in this package on
   2026-12-30 up to the app password box. Both Credentials rows were there. Whether the test
   account's app password still works was not tried: only the publisher can.
6. **`runFullTrust`**: its text carried over, matched by hash, as were all the others after a reload. It is still true: Auto-Delete runs
   in the app while it is open, and not as a background service.

**Submission 6, for 1.0.4.0: submitted on 2026-12-26 at 13:40 local time (08:10 UTC)**, on the publisher's word. It
publishes by itself when it passes. What went into it:

1. **The package**, dragged in by the publisher: `Halcyon_1.0.4.0_x64.msix`, 20,678 bytes over the
   10 MiB the browser extension can upload. SHA-256
   `856D84530F2088C2AB6D8C13FBEA051AEA2BAF115F1C63D0C23EE27B6892D655`. If the page says it _didn't
   finish processing_, reload before removing anything.
2. **The release notes** for 1.0.4 (§5).
3. **All five screenshots**, replaced (§5): they show the new look and the ones in the listing do not.
4. **The reviewers' steps stay as they are** (§6, the 1.0.3 text). Every step was walked in this
   package on 2026-12-26 up to the app password box. Check that both Credentials rows are still there
   and that the test account's app password has not been deleted.
5. **`runFullTrust`**: check that its text carried over, once the package is in.

A screenshot is replaced by uploading over it: its slot keeps the caption and the place. The Packages
page has to be saved after the upload, which is what takes the old version out.

After it passes, and not before, the site's two pictures (§5).

**Submission 5, drafted and submitted on 2026-11-27 for 1.0.3.0.** What went into it:

- **The texts:** the 1.0.3 release notes (§5, 514 characters) and the reviewers' steps for 1.0.3
  (§6, 1,800 characters), each read back after a reload and matched to this file by hash. Both
  Credentials rows are there.
- **The package, dragged in by the publisher the same day.** A new draft starts with the last
  one's, `Halcyon_1.0.2.0_x64.msix`. The 1.0.3 file is 19,624 bytes over the 10 MiB that the
  browser extension driving Partner Center can upload, as 1.0.2 was 13 KB over, so it goes in by
  hand. It reads _Validated_, 1.0.3.0 x64, with the usual warning that `runFullTrust` needs
  approval; saving the page dropped 1.0.2.0 from the list.
- **Right after the upload the page said the package _"didn't finish processing. Remove it and
  upload it again"_.** It had not failed. A reload twenty seconds later showed it processed. Reload
  before removing anything.
- **_Submission options_**: the `runFullTrust` text carried over this time, 497 characters,
  matched to §6 by hash, and the page reads _Unchanged_. It is only on the page once a package
  that asks for the capability is in the draft: before the upload there was no field at all.
  Publishing is set to go out as soon as it passes.
- **Submitted for certification on 2026-11-27 at 10:28 local time (04:58 UTC)**, on the
  publisher's word. The overview read _Update in certification_, at _Pre-processing_, with
  1.0.2.0 (submission 4) still the one in the Store until this passes. Partner Center gives a few
  hours as usual and up to three business days.

`make-msix.ps1` also reads back the manifest it is about to pack, and stops if `MinVersion` is not
what the source says or is at or below the Store's floor of 10.0.17134.0. Until 2026-10-02 it
stamped `1.0.0.0` there by accident; Windows and the App Certification Kit accept that, and Partner
Center refused it on the first upload.

## 2. Pricing and availability

- **Markets:** all worldwide markets, and any future market.
- **Audience:** public. **Discoverability:** available and discoverable in the Microsoft Store.
- **Pricing:** free, which the form has no word for. Under _Market groups_ → _Default_ (240
  markets), set **Currency** to _USD - United States_ and **Retail price** to **0**; the price list
  is disabled until a currency is chosen. No free trial, no sale.
- **Schedule:** release as soon as it passes certification. The choice to hold it for a manual
  **Publish now** is on the _Submission options_ page, not this one.

## 3. Properties

| Field | Answer |
| --- | --- |
| Category | **Productivity** (no subcategory) |
| Privacy policy URL | <https://halcyon.unikie1.com/privacy.html> — in Partner Center, and in the description's last sentence, since submission 3 (2026-11-18). 1.0.0.0 and 1.0.1.0 went out with `https://vnikie1.github.io/halcyon-mail/privacy.html`, which redirects here |
| Website | <https://halcyon.unikie1.com/> — since submission 3 too; the github.io address before it redirects |
| Support contact | vnikie1@gmail.com (already public on the site) |
| Does your product access, collect or transmit personal information? | **Yes** — it stores the user's mail and credentials on their PC and talks to their mail provider. Hence the privacy policy. |

Product declarations, as the form listed them on 2026-10-03:

- _This product allows users to make purchases, but does not use the Microsoft Store commerce
  system_ — **no**.
- _This product has been tested to meet accessibility guidelines_ — **leave unticked** until the
  Narrator walkthrough Phase 10 still wants has been recorded. Ticking it is a claim.
- _Customers can install this product to alternate drives or removable storage_ — leave ticked.
- _Windows can include this product's data in automatic backups to OneDrive_ — leave ticked.
- _Customers can use Windows 10/11 features to record and broadcast clips of this product_ —
  **untick it.** It comes ticked, with a warning beneath that broadcast and recording are for the
  Games category only.
- _This product supports pen and ink input_ — no.
- _This product incorporates generative AI features_ — **no**; nothing in Halcyon generates content.

System requirements: nothing is required beyond Windows 11; a keyboard is "recommended" if you want
to tick something.

## 4. Age ratings (IARC questionnaire)

Answer honestly — misdeclaring here is a certification failure and can get the app pulled later
(docs/07 §2.7). IARC rewrote the questionnaire before the first submission; these are the questions
version 10.3 asked, and the answers given on 2026-10-03:

| Question | Answer |
| --- | --- |
| I'm ready to complete the IARC questionnaire / I already have a certificate ID | Ready to complete it |
| App type | **Social or Communication** — its examples include SMS and Gmail |
| Which best describes the app? | **Communication** — with people the user already knows, one to one or in small groups |
| Does the app share the user's current and precise physical location with other users? | No |
| Does the app allow users to purchase digital goods? | No |
| Does the app include the ability to block users or user-generated content? | **Yes** — _Block Sender_, in the message list's context menu |
| Does the app include the ability to report users or user-generated content? | No — _Move to Junk_ sorts mail and trains the filter on the PC; it reports nobody to anyone |
| Does the app include chat moderation? | No |
| Can interactions in the app be limited to invited friends only? | No — anyone can send mail to an address |
| Ratings obtained directly from a ratings board, or physical media in any region? | No |

The result, with _Users Interact_ throughout: **IARC 12+** and **Microsoft Store 12+**, PEGI _!_
(parental guidance recommended), ESRB _Everyone_, USK 0, and _All ages_ in Brazil, Chile and Russia.
Saving needs the box agreeing to IARC's Terms of Use and confirming the age of majority — the
publisher's agreement, given on 2026-10-03. IARC emails the certificate once the app is published.

## 5. Store listing — English (United Kingdom)

The package declares `en-gb`, so that is the listing language Partner Center offers.

### Product name

```text
Halcyon Mail
```

### Description

```text
Halcyon is an email app for Windows 11, made to feel like the Mail app on a Mac: three panes, clear type, and nothing asking to be noticed.

Your mail lives on your PC. There is no Halcyon account to create, no server of ours between you and your email provider, no adverts and no analytics of any kind. Halcyon connects only to your own mail servers.

WORKS WITH YOUR ACCOUNTS
Add any account that offers IMAP. iCloud and Yahoo Mail are set up for you; anything else needs only its server name. Gmail signs in through your own browser, never through a window this app drew.

READ AND SEARCH, EVEN OFFLINE
Mail is downloaded and indexed on your PC, so reading and searching work with no connection at all. Search every account at once, with from:, subject:, has:attachment and date ranges, and get answers immediately even in a mailbox of a hundred thousand messages.

STAY ORGANISED
Rules, smart mailboxes, VIPs, coloured flags and junk filtering: the organising tools Mail has, running on your PC rather than on somebody's server. With Auto-Delete, mail from the senders you choose goes to the Bin by itself, at the times you set. Flagged mail always stays.

THE SAME ON ALL YOUR COMPUTERS
Turn on Sync, and your rules, signatures and other settings follow you, in an encrypted file kept in your own mailbox. Passwords are never in it.

UNDO ALMOST ANYTHING
Archived, moved or deleted the wrong thing? Press Ctrl+Z. Sending waits a moment first, so you can take a message back.

BRING YOUR MAIL WITH YOU, AND TAKE IT AWAY
Import from Thunderbird, mbox files and Outlook .pst files. Export to mbox or to a folder of .eml files whenever you like. Your mail is yours.

MADE FOR WINDOWS 11
Light and dark themes, Mica, Snap Layouts, notifications, a taskbar badge and a jump list. Halcyon can open mailto: links and .eml files, works entirely from the keyboard, and can be driven by a screen reader.

PRIVATE BY DESIGN
Passwords and sign-in tokens are kept in Windows Credential Manager, never in a file. Messages are shown in a sandbox that cannot run code, and you can stop remote images from loading. The privacy policy says exactly what leaves your PC, which is very nearly nothing: https://halcyon.unikie1.com/privacy.html
```

### What's new in this version

Blank for 1.0.0.0, as the form says for a product's first submission. From 1.0.1 on, it is the
release notes. For 1.0.3.0 (built 2026-11-26; saved in the draft of submission 5 on 2026-11-27),
the Google sign-in explained:

```text
Version 1.0.3 makes adding a Gmail account easier to get right.

• Before your browser opens, Halcyon shows each of Google's screens in turn, with a picture and the thing to press marked. That includes Google's "Google hasn't verified this app" warning, and why it appears.
• The app password route is shown the same way: a picture of each of Google's pages, with a button that opens it.
• If the Google sign-in does not finish, Halcyon takes you to the app password steps instead of leaving you where you started.
```

For 1.0.4.0 (built and submitted on 2026-12-26), the visual refresh of `docs/08-visual-refresh.md`:

```text
Version 1.0.4 gives Halcyon a new look.

• A calmer window: your messages on one clear sheet, quieter folders, and text that is easier to read in light and dark.
• Press Ctrl+K to find any action or folder by typing.
• Point at a message to archive it, delete it or mark it read, without opening it.
• Reply from the end of the message you have just read.
• Wide tables in emails keep their figures whole and scroll sideways.
```

**The pictures go out with it and not before**: the screenshots below show the new look, and so will
the two pictures of Halcyon in the site's Gmail guide, which are made by
`node tools/guide-pictures.cjs <the site's img folder>` with `npm run dev` serving. Done
for 1.0.4 on 2026-12-26 (site commit `a82d16d`). The tool draws all nine of the guide's pictures; the
seven of Google's screens came out the same to the eye and were left as they were. If the two change
height, change it in `gmail.html` as well: it is `1172` now.

For 1.0.2.0 (2026-11-25), Gmail by app password:

```text
Version 1.0.2 adds a second way to add a Gmail account.

• Gmail with an app password: on the Google step, choose "Use an App Password Instead". Halcyon shows where to create one. Your Google account needs 2-Step Verification turned on.
• If Google refuses a password, Halcyon now says why and what to do about it.
```

For 1.0.1.0 (2026-11-15), the fixes from the 2026-11-14 audit:

```text
Version 1.0.1 fixes more than a hundred problems found in a full review of the app.

• Stability: a message built with very deeply nested parts can no longer close the app, and every message shows its own content.
• Your mail stays as you left it: rules, the junk filter and notifications act only on new mail in your Inbox.
• Drafts are saved, sent and deleted reliably, and Undo Send and Send Later behave as they say.
• Sync recovers from dropped connections, finds mail that went missing, and shows new mail promptly.
• Safety: saved attachments are marked as downloaded from the internet, and a link that goes somewhere other than it says asks before opening.
• Windows: the taskbar badge, notifications, the jump list and Run at login work as they should.
• Search, smart mailboxes and the message list are more accurate.
• Writing mail: names with commas, duplicate recipients, signatures and dragging recipients between To, Cc and Bcc.
```

For 1.0.5.0, Auto-Delete and Sync:

```text
Version 1.0.5 keeps your Inbox tidy and your computers in step.

• Auto-Delete: choose senders, and their mail goes to the Bin by itself, at the times you set. Flagged mail always stays, and nothing is erased. It is off until you turn it on in Settings.
• Sync: your rules, signatures and other settings are the same on all your computers, by way of an encrypted file in your own mailbox. Passwords are never in it.
• Save your settings to a file, locked with a password, and restore them from it.
• After a dropped connection, new mail shows within seconds of being connected again.
• Moved messages no longer show twice, or stay in the Bin after you have taken them back.
```

### Product features

One per box, in this order.

```text
A three-pane layout modelled on the Mail app on a Mac
Works with any IMAP account; iCloud and Yahoo Mail are set up for you
Gmail signs in through your own browser
Mail is stored and indexed on your PC, so reading and search work offline
Search every account at once, with from:, subject:, has:attachment and date ranges
Conversations grouped into threads
Rules, smart mailboxes, VIPs and coloured flags
Junk filtering that learns from you, on your PC
Auto-Delete: mail from the senders you choose goes to the Bin by itself
Settings that follow you to your other computers, encrypted, in your own mailbox
Undo with Ctrl+Z, and a moment to take back a sent message
Import from Thunderbird, mbox and Outlook .pst; export to mbox or .eml
Light and dark themes, Mica and Snap Layouts
Notifications, a taskbar badge and a jump list
Opens mailto: links and .eml files
Full keyboard control and screen-reader support
No account, no adverts, no telemetry
```


### Screenshots

In `store/screenshots/`, 3200 × 1800 each. All of the mail in them is invented, written by
`src-tauri/src/bin/storedemo.rs`; none of it is anybody's. Taken again on 2026-12-26 with the
visual refresh, for 1.0.4. Upload in this order — the first is the
one search results show:

| Order | File | Caption |
| --- | --- | --- |
| 1 | `02-conversation-light.png` | Your accounts, your messages and the whole conversation, side by side. |
| 2 | `01-conversation-dark.png` | Dark mode, following Windows or set by you. |
| 3 | `04-compose-dark.png` | Write in a separate window, with the message you are answering below. |
| 4 | `05-search-light.png` | Search every account at once, even offline. |
| 5 | `03-newsletter-dark.png` | Newsletters and receipts look as their senders designed them, in a sandbox that cannot run code. |

To take them again — after a visible change, or for a new version — close Halcyon and run
`node tools/store-screenshots.cjs`. It writes the invented store, starts the Store build against
it with every path redirected away from your own mail, and puts back your window position after. The
screen can be any size: Windows draws the windows into the files (`tools/print-window.ps1`).

### Store logos

In `store/logos/`:

| Slot | File |
| --- | --- |
| 1:1 Box art (1080 × 1080) | `BoxArt-1080x1080.png` — the designer's mark on the brand red, at the 300 px icon's proportions |
| 1:1 App tile icon (300 × 300) | `AppTileIcon-300x300.png` — the designer's own Store icon |

Optional for a Windows desktop app, but without box art the Store falls back to the package's
small logo, which reads poorly at listing sizes. The 9:16 poster art slot is left empty: it is for
Xbox, and the box art stands in for it as the main logo when it is missing.

### Search terms

Partner Center calls them **Keywords**: seven at most, 40 characters each and 21 words in all
(these are 10). Type each one and press Enter to make it a chip. The box keeps the last one's text
in its field afterwards; clear it before saving, and remember that Backspace in an empty field
deletes the last chip. Other products' names are left out on purpose: keyword-stuffing with someone
else's brand is a listing violation.

```text
email
mail
email client
IMAP
inbox
private email
offline email
```

### Copyright and trademark info

```text
© 2026 Vishal Singh
```

### Developed by

```text
Vishal Singh
```

(Shown publicly. Use the publisher name instead if you would rather not.)

### Additional system requirements

The listing no longer has this field. Windows 11 is already enforced by the package's
`MinVersion`, and WebView2 comes with Windows 11, so nothing is lost.

## 6. Submission options

Publishing hold: leave it on _Publish this submission as soon as it passes certification_, or pick
_Don't publish this submission until I select Publish now_ to press the button yourself.

### Restricted capabilities — why `runFullTrust`

The field takes **500 characters at most**; this is 497. The first draft was 535 and was refused.
It names Google alone because this build has no Microsoft client.

It does not always carry over to a new submission. For 1.0.1.0 it did; for 1.0.2.0 the field was
blank and _Submission options_ read _Incomplete_ until it was entered again (2026-11-25). Look
before submitting.

```text
Halcyon is a desktop (Win32) email client packaged with the Desktop Bridge. It needs runFullTrust to connect to the user's own IMAP and SMTP servers over TLS, to keep their mail in a local SQLite database under %LOCALAPPDATA%, to store passwords and OAuth tokens in Windows Credential Manager, and to open the default browser for OAuth sign-in, which Google requires instead of an embedded web view. It uses no other restricted capability, runs no background services and has no server of its own.
```

### Notes for certification

These are no longer on the _Submission options_ page, which only points to them. They live under
**Supplemental info → Additional Testing Information**, in two parts:

- **Description** — the text below, saved there on 2026-11-25 for 1.0.2 (1,434 of 6,000
  characters). The form asks for no credentials in it, so it names none and points to the second
  part. The text it replaced, saved on 2026-10-03 and used for 1.0.0.0 and 1.0.1.0, sent the
  reviewer through Google's browser sign-in and the _"hasn't verified this app"_ screen; it is in
  this file's history.
- **Credentials** — **+ New credential**, a name and a value per row. Entered by the publisher,
  in Partner Center only, never here: the reviewer account's address with its password
  (2026-10-03), and from 1.0.2 a second row holding an app password for the same account.
  Check the second row is there before submitting: on 2026-11-25 the table still held the one
  October row when the submission was otherwise ready. The _New credential_ panel has its own
  **Add** button; _Save description_ at the top is for the text. The second row was added later
  that day, named _App password for_ and the account's address, and the submission went in after
  it.

```text
Halcyon is an email client, so testing it needs a mailbox. Please use the Gmail test account in the Credentials section of this page, created for certification. The section holds its address and an app password.

To test:
1. Start Halcyon. With no account yet, the welcome screen opens. Choose "Add your account".
2. Choose Google and press Continue.
3. Choose "Use an App Password Instead". Enter the test account's address and the app password from the Credentials section, then press Continue.
4. Halcyon checks both mail servers and shows "Account Ready". Press Add Account, then Start reading.
5. The Inbox appears within a few seconds. Select a message to read it.
6. Press Ctrl+N, or the pencil button, to write a message. Send one to the same address to watch it arrive.
7. Type in the search field at the top right to search.

Please use the app password rather than Google's browser sign-in. The test account has 2-Step Verification turned on, so the browser sign-in asks for a code only the account's owner can receive. An app password is a 16-letter password that Google issues for one app. It is not the account's Google password, and Halcyon keeps it in Windows Credential Manager.

Halcyon has no server and collects no data. Everything it stores is on the PC, under %LOCALAPPDATA%\com.uniki.halcyon, and passwords go to Windows Credential Manager. No purchase, sign-up or account other than the test mailbox is needed.
```

**For 1.0.3 the steps change.** In 1.0.3 the app password is chosen one step later, on a page that
1.0.2 does not have, so each text is wrong for the other version. The Description is one field
for the whole product, not one per submission, and reviewers read it against whichever package
they have. So save the text below in the same sitting as the 1.0.3 package, not before. (1.0.2
passed certification and was live by 2026-11-26, so nothing is in review on the text above.) The
Credentials rows stay as they are.

**Saved on 2026-11-27**, when submission 5 was drafted, and a little ahead of the package, which
the publisher drags in. That order was chosen over the other: with nothing in review, nobody reads
the new steps against 1.0.2, while a 1.0.3 package submitted with the old steps would send a
reviewer looking for a button on the wrong page. 1.0.3 was submitted the same morning, so the
text and the package in review agree. If 1.0.3 is ever withdrawn and 1.0.2 resubmitted, put the
1.0.2 text above back.

```text
Halcyon is an email client, so testing it needs a mailbox. Please use the Gmail test account in the Credentials section of this page, created for certification. The section holds its address and an app password.

To test:
1. Start Halcyon. With no account yet, the welcome screen opens. Choose "Add your account".
2. Choose Google and press Continue.
3. Enter the test account's address and press Continue.
4. A page called "Before You Sign In to Google" appears, with pictures of Google's sign-in. Choose "Use an App Password Instead", at the bottom left.
5. Halcyon shows how to make an app password. One has been made already, so choose "I Already Have One". Paste the app password from the Credentials section into "App Password" and press Continue.
6. Halcyon checks both mail servers and shows "Account Ready". Press Add Account, then Start reading.
7. The Inbox appears within a few seconds. Select a message to read it.
8. Press Ctrl+N, or the pencil button, to write a message. Send one to the same address to watch it arrive.
9. Type in the search field at the top right to search.

Please use the app password rather than "Continue to Google". The test account has 2-Step Verification turned on, so Google's browser sign-in asks for a code only the account's owner can receive. If the browser sign-in is started by mistake, press Cancel in Halcyon, which goes to the app password step. An app password is a 16-letter password that Google issues for one app. It is not the account's Google password, and Halcyon keeps it in Windows Credential Manager.

Halcyon has no server and collects no data. Everything it stores is on the PC, under %LOCALAPPDATA%\com.uniki.halcyon, and passwords go to Windows Credential Manager. No purchase, sign-up or account other than the test mailbox is needed.
```

If the switch is ever thrown (`GOOGLE_OFFERS_FIRST`, see `src-tauri/oauth/README.md`), step 4 goes:
the app password step then follows the address with nothing to choose, and step 5 stands.

---

## After it is live

- **Updates:** bump the version, run `tools/make-msix.ps1`, upload, submit. Windows updates
  installed copies by itself.
- **Staged rollout and package flights** are in Partner Center for every later version — use the
  rollout percentage for anything risky.
- **Partner Center's analytics** are Microsoft's aggregate install and crash figures, not anything
  the app sends; `PRIVACY.md` already says so.
