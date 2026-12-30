# Privacy policy

**Version 1.5. Last updated 30 December 2026.**

> Published at <https://halcyon.unikie1.com/privacy.html>, which is the URL given to the Microsoft Store
> and to Google. That page covers Halcyon for Mac too and is the one that counts; this file has its
> words. The two must not drift.

Halcyon is a mail client that runs on your computer. It has no server, no account, and no business model that involves knowing anything about you.

This document says what leaves your computer and what does not. It covers Halcyon for Mac and Halcyon for Windows, and says so where they differ. What it says about Windows can be checked against [the source code](https://github.com/vnikie1/MailBox), which is published for that reason. The source code of the Mac version is not published.

**Nothing about you or your mail is sent to the makers of this application, ever.** There is nowhere for it to go. No analytics, no usage statistics, no crash reporting service, no telemetry of any description.

Your mail goes to and from your own email provider, over an encrypted connection, exactly as it would with any other mail client.

## What Halcyon connects to, and why

| Connection                                                                                           | When                                                                                                                          | What it carries                                             |
| ---------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------- |
| Your email provider's IMAP server                                                                    | While the app is running                                                                                                      | Your username, your password or access token, and your mail |
| Your email provider's SMTP server                                                                    | When you send                                                                                                                 | The message and its recipients                              |
| Your provider's sign-in page, in your own browser                                                    | When you add an account that uses OAuth                                                                                       | Whatever your provider's sign-in requires                   |
| Your provider's sign-in server                                                                       | For such an account, when you add it and then whenever its access token has run out, which is about once an hour              | The saved sign-in token, to get a new access token          |
| Mozilla's public list of mail servers, and autoconfiguration records for your email domain           | Once, while adding an account whose provider Halcyon does not know, to find the server settings                               | Your email domain — `example.com`, not your address         |
| GitHub: `github.com` on Windows, and on the Mac this site, `halcyon.unikie1.com`, which GitHub hosts | When you open **Settings → General**, or press **Check for updates**. Never from the Microsoft Store or Mac App Store version | Nothing about you. A request for a small public file        |
| Google Drive                                                                                         | Only if you turn on [Sync](#sync) and choose to keep your settings there                                                      | Your settings, encrypted                                    |
| Servers named in the messages you read                                                               | Only if you allow images to load                                                                                              | See [Remote images](#remote-images)                         |

There are no other connections. Nothing runs on a schedule except checking your own mail and, if you turn them on, Sync and Auto-Delete, which clears mail from the senders you choose out of your own mailbox.

## What is stored, and where

All of it is on your computer. None of it is uploaded, except your settings if you turn on [Sync](#sync).

| What                                                                               | On a Mac                                                          | On Windows                                                    |
| ---------------------------------------------------------------------------------- | ----------------------------------------------------------------- | ------------------------------------------------------------- |
| Your mail, its attachments, the search index, and what the junk filter has learned | `~/Library/Application Support/Halcyon`                           | `%LOCALAPPDATA%\com.uniki.halcyon`                            |
| Passwords and OAuth tokens, and your Sync recovery code                            | The Keychain, protected by your Mac's login                       | Windows Credential Manager, protected by your Windows account |
| Logs                                                                               | The log that macOS keeps for every app, which it clears by itself | `%LOCALAPPDATA%\com.uniki.halcyon\diagnostics`                |
| Crash reports, if the app ever stops unexpectedly                                  | `~/Library/Logs/DiagnosticReports`, written by macOS              | `%LOCALAPPDATA%\com.uniki.halcyon\diagnostics`                |
| Window size, theme, and your settings                                              | `~/Library/Preferences`, and with your mail                       | `%APPDATA%\com.uniki.halcyon`                                 |

The version from the Mac App Store keeps its mail and settings in a container of its own, `~/Library/Containers/com.uniki.halcyon`, instead of the first and last of the Mac folders above.

**Passwords are never written to the database, to a configuration file, to a log, or into an error message.** They are handed to the Keychain or to Windows Credential Manager and referenced by a name that is not itself a secret. Automated tests check that they cannot be printed by accident.

**The mail database is not encrypted.** Anything running as you can read it, which is equally true of most desktop mail clients. Full-disk encryption — FileVault on a Mac, BitLocker on Windows — is what protects it if your computer is lost or stolen, and turning it on is worthwhile.

## Sync

Sync carries your settings from one of your computers to another. **It is off until you turn it on.** There is no server of ours in it: the settings are kept in a place that is already yours, and you choose which.

- **One of your mailboxes.** Halcyon makes a mailbox called _Halcyon Settings_ in that account and keeps one message in it.
- **Your Google Drive, on a Mac.** Halcyon keeps one file in a hidden folder of its own. Google asks for your permission first, and it covers that folder only.

**What is in it.** The names, addresses and servers of your accounts, your signatures, rules, smart mailboxes and favourites with the names of the mailboxes they refer to, flag names, VIPs, blocked senders, Auto-Delete lists and times, notification choices and preferences, and the names of your computers. Never your mail, a password, or a sign-in token: on a new computer you sign in to each account yourself.

If you use Auto-Delete on more than one computer, the file also says which of them ran it last and when, so that only one does it at a time. With that it keeps fingerprints of the messages that were moved to the Trash or that you set a reminder for: short one-way codes made from the sender, subject and message number, not the words themselves, and the time the message arrived. They let your other computers leave alone what you have taken out of the Trash again.

**How it is protected.** The file is encrypted on your computer before it leaves it, with a recovery code that Halcyon makes and shows only to you. Whoever keeps the file for you, your email provider or Google, cannot read it. Neither can we, and we cannot recover the code if you lose it.

**How it is removed.** When you turn Sync off you can have the saved copy removed as well. A backup file you make yourself is encrypted in the same way, with a password you choose, and stays where you put it.

## Google accounts

Adding a Google account asks Google for one permission, which Google's own screen describes as "Read, compose, send and permanently delete all your email from Gmail" — the scope `https://mail.google.com/`. Halcyon asks for that one because it is the only one Google's IMAP and SMTP servers accept.

Only if you turn on [Sync](#sync) and choose Google Drive does Halcyon ask for a second one, the scope `https://www.googleapis.com/auth/drive.appdata`. It covers the hidden folder that Google Drive keeps for Halcyon's own data, and none of your files. There is no other.

**With an app password instead.** A Google account can also be added with an app password, which you create in your Google Account and paste into Halcyon. That way nothing is asked of Google on Halcyon's behalf: there is no permission screen, and the app password is what lets Halcyon reach your mail. What Halcyon accesses, how it uses it, who it is shared with and how long it is kept are the same either way, and are set out below.

**What it accesses.** Your Gmail messages — their headers, bodies and attachments — the names of your labels and mailboxes, each message's flags (read, starred, and so on), and your account's email address. With Sync in Google Drive, also the one settings file that Halcyon itself puts there. Nothing else in your Google Account: not your contacts, calendar, files or profile.

**How it uses it.** For what a mail client does, at your direction: downloading your mail to your computer so that you can read and search it, sending what you write, and moving, flagging and deleting messages when you ask, or by the rules and Auto-Delete lists you set up, and, if you turn on [Sync](#sync), keeping your settings the same on your computers. The junk filter also learns from the messages you mark, as described below.

**Who it is shared with.** No one. What Halcyon receives from Google is stored only on your computer, in the places listed above; mail you send goes to Google's mail server and on to the recipients you chose. If you turn on [Sync](#sync), its encrypted file has your account's address, the names of mailboxes and the fingerprints of messages in it, as described there. It goes only to the mailbox or the Google Drive you chose, which may be with another provider, and no one but you can read it. Halcyon does not send Google user data to us or to anyone else — none of it reaches us, so no one here can read it — and does not sell it or use it for advertising.

**How it is protected.** Every connection to Google is encrypted. The sign-in token, or the app password, is held by the Keychain on a Mac and by Windows Credential Manager on Windows, and is never written to the database, a file or a log. The mail database itself is not encrypted, as described above.

**How long it is kept, and how it is deleted.** Your mail stays on your computer for as long as the account is in Halcyon, and follows what is on Gmail: a message deleted there is deleted here at the next sync. Removing the account (**Settings → Accounts**) deletes that account's stored mail, its search entries and its sign-in token or app password from your computer. Uninstalling the Microsoft Store version removes the data Windows keeps for it. Moving Halcyon to the Trash on a Mac leaves its data behind. Removing your accounts first, or deleting the folders listed above, makes certain nothing is left. You can also withdraw Halcyon's access at any time at [myaccount.google.com/permissions](https://myaccount.google.com/permissions), which stops the stored token working, or, for an account added with an app password, by deleting that password at [myaccount.google.com/apppasswords](https://myaccount.google.com/apppasswords).

**Machine learning.** Halcyon's junk filter is a small statistical classifier. It learns only from the messages you mark as junk or not junk, it runs on your computer, and it is used only to sort your own mail. What it learns — counts of words — is kept in the mail database on your computer, is never sent anywhere, and is deleted with Halcyon's data. Halcyon does not use Google user data to develop, improve or train any other artificial-intelligence or machine-learning model, and sends none of it to any AI service.

Halcyon's use and transfer to any other app of information received from Google APIs will adhere to the [Google API Services User Data Policy](https://developers.google.com/terms/api-services-user-data-policy), including the Limited Use requirements.

## Remote images

Many messages contain images loaded from the sender's server. Requesting one tells that sender you opened the message, roughly when, and the network address you opened it from. This is the read receipt nobody agreed to, and it is how commercial mail tracks you.

Halcyon loads remote images **automatically by default**, because a mail client that shows broken pictures is one people stop using. This is the one default in the application chosen against the security advice, and it is a setting rather than a decision made for you: **Settings → Privacy → "Show images in messages automatically."** Turning it off shows a banner on each message instead, and images load only when you ask.

Whatever the setting, message content is stripped of scripts and displayed in a sandbox that cannot run code or reach your files.

## Crash reports

If Halcyon stops unexpectedly, a file is written that describes what it was doing — the error and the sequence of functions that led to it. On Windows Halcyon writes it, on a Mac macOS does. That file stays on your computer.

**Halcyon never uploads it.** There is no server to upload it to. You can read the reports under **Settings → Advanced**, open the folder, delete them, or ignore them, in which case old ones are eventually discarded automatically. The version from the Mac App Store may not look into the folder where macOS keeps them, and tells you where it is.

If you choose to send one to us to help with a problem, you do so yourself, deliberately, by attaching the file — and you can read exactly what is in it first.

## Updates

Opening **Settings → General** asks once whether there is a newer version, and so does pressing **Check for updates**. Each is one request for one small public file, which GitHub serves. On a Mac a new version is downloaded by your browser, and only when you press **Download**. Your address is visible to GitHub, as it is to any web server you contact; nothing identifying you, your accounts or your mail is sent, and nothing checks at any other time — not at start-up, and not on a timer. The versions from the Microsoft Store and the Mac App Store do not do this at all: the updater is not in them, and the stores handle their own updates.

For installs from a store, Microsoft and Apple give us aggregate install counts, ratings and crash figures. Apple includes crashes only from people who agreed, in the settings of macOS, to share them with app developers. That is the stores measuring their own platforms rather than this application reporting on you, and it cannot be turned off from here — but you should not have to discover it, so it is written down.

## Children

Halcyon is not directed at children and collects nothing from anyone, of any age.

## Your rights

Because we hold no data about you, there is nothing for us to disclose, correct, export or delete. Deleting your data means removing your accounts in Halcyon or deleting the folders listed above; on Windows the downloadable installer's uninstaller offers to do it for you.

Mail held by your email provider is governed by that provider's own privacy policy, not this one.

## Changes to this policy

Any change appears here, and this page has a public history. The version and date at the top say which one you are reading.

## Contact

Questions about this policy: [vnikie1@gmail.com](mailto:vnikie1@gmail.com)

To report a security problem, please follow [SECURITY.md](SECURITY.md) instead.
