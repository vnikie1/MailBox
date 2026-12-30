# How Halcyon carries settings between computers

This is the format both apps read and write: Halcyon for Mac and Halcyon for Windows. It is version 1. If the two ever disagree with this page, one of them has a bug.

Both have Auto-Delete by now, and take turns at it; see there. A version without it keeps the items `autodelete`, `sender`, `keep` and `cleaned` as it found them, and says `"cleans": []` of itself.

## The idea

There is no server of ours. The settings are one encrypted file, and the file is kept in a place that is the user's own:

| Place | What it looks like |
| --- | --- |
| One of their mailboxes | A mailbox named `Halcyon Settings` with one message in it, the file attached |
| Google Drive | A file in the app's own hidden folder (`appDataFolder`) |
| A backup | A file wherever they put it, ending in `.halcyonsettings` |

The file is the same in all three. In a mailbox or in Drive it is locked with a **recovery code** that Halcyon makes, and a backup is locked with a **password** the user chooses.

Never in it: passwords, tokens, the recovery code, mail (of what Auto-Delete has moved there are only hashes), or the names of anybody the user has not made a VIP, blocked or named in a rule themselves.

## The locked file

JSON, UTF-8. The order of the fields and the spaces between them do not matter.

```json
{
  "halcyon": "settings",
  "version": 1,
  "lock": "code",
  "kdf": "pbkdf2-sha256",
  "rounds": 600000,
  "salt": "AAECAwQFBgcICQoLDA0ODw==",
  "cipher": "aes-256-gcm",
  "nonce": "AAAAAAAAAAAAAAAB",
  "data": "…"
}
```

| Field | Meaning |
| --- | --- |
| `halcyon` | Always `settings`. Without it, this is some other file: leave it alone. |
| `version` | A higher one than you know: stop, say that Halcyon needs an update, and **do not write over it**. |
| `lock` | `code` or `password` |
| `kdf` | Always `pbkdf2-sha256`, with HMAC-SHA256 |
| `rounds` | Write 600,000. Refuse anything under 100,000 or over 5,000,000 before deriving a key. |
| `salt` | Base64, at least 16 random bytes. One salt for each code, and a new salt for every new code. |
| `cipher` | Always `aes-256-gcm` |
| `nonce` | Base64, 12 random bytes, new each time anything is written |
| `data` | Base64: what is encrypted, followed by the 16-byte tag |

**The key** is 32 bytes, from PBKDF2 over the secret in UTF-8:

- a recovery code: its 24 letters and digits, in capitals and without dashes;
- a password: put into Unicode NFC first, because an accented letter can be typed as one character or as two.

**Authenticated along with it** (the AAD) are these seven lines, joined by `\n` with none at the end:

```
halcyon-settings
1
<lock>
<kdf>
<rounds>
<salt, in base64>
<cipher>
```

### The recovery code

24 characters from `0123456789ABCDEFGHJKMNPQRSTVWXYZ`, which is 120 random bits. Shown in fours: `5247-S7DZ-54RG-…`. When it is typed: ignore spaces and any kind of dash, make it capitals, read `O` as `0`, and `I` and `L` as `1`. A password has at least 8 characters.

### An example to test against

Made with Node's own cryptography, not with either app.

| | |
| --- | --- |
| Recovery code | `0123-4567-89AB-CDEF-GHJK-MNPQ` |
| Key, in hex | `1fef9f8f70d92641dbdb7faaccf8ad1595758639f6036fbb5784dfc0af763207` |
| The file | as above, with this as `data`: |

```
24/3sgpbh99LJVaKJDoAIBMExA/qsVMlYY1hEy0UXJF+LoiPXCCVxK7MXXngMdLYdebg923xLkNESEE+GbafXlcFj5fQReiqVsJsGSCC+nKZ8zrxrtwRtJhBFuczSuwI7Lu/B/R3Txw6gRucJwd489JtkpZ9OWti3RxdG/eRrY8VBVsvQcgtlRE+yQUDLqs=
```

It opens to:

```json
{"format":"halcyon-settings","items":{"vip/ada@example.org":{"by":"example","changed":1798502400000,"value":true}},"version":1}
```

## What is inside

```json
{
  "format": "halcyon-settings",
  "version": 1,
  "items": {
    "vip/ada@example.org": { "value": true, "changed": 1798502400000, "by": "6f1c…" },
    "blocked/old@example.org": { "changed": 1798502400000, "by": "6f1c…" }
  }
}
```

Every setting is an item of its own, so two computers can change different things without getting in each other's way.

- `value`: the setting. Left out (or null) once it has been **deleted**. Keep such items: the other computers have to hear of it.
- `changed`: when, in milliseconds since 1970.
- `by`: the id of the computer that changed it, a random UUID made once for each installation.

**Keep every item you do not understand, unchanged.** It is from a newer version, and it must still be there after you have written. This goes for a kind you do not know, a preference you do not have, and a rule with a part you do not know.

### Keys

A key is a kind, a slash, and what it is about. In every part but the last, `%` is written `%25` and `/` is written `%2F`; the last part is written as it is. An account goes by its address, and a mailbox by its path **as the server gives it** (in modified UTF-7, if that is what it uses).

| Key | Value |
| --- | --- |
| `account/<address>` | `name`, `color` (a flag colour or null), `order`, `provider` (`google`, `microsoft`, `yahoo`, `icloud`, `other`; read the older names `gmail`, `outlook` and `imap` too), `auth` (`password`, `oauth2`), `imap` and `smtp`: null or `{host, port, security}`, with security `tls` or `starttls` |
| `signature/<address>` | `html`, `belowQuote` |
| `notify/<address>` | `enabled`, `vipOnly`, `sound` |
| `autodelete/<address>` | `hours`: a number, or null for mail of any age; `times`: minutes after midnight; `every`: minutes or null |
| `sender/<address>/<pattern>` | One sender whose mail Auto-Delete clears: `ignoresKept` |
| `keep/<address>/<word>` | `true`. Mail with this word in its subject stays |
| `cleaned/<address>` | When Auto-Delete last ran, where, and what it moved. See "Taking turns" |
| `role/<address>/<role>` | `path`. The role is one the user has chosen: `drafts`, `sent`, `junk`, `trash`, `archive` |
| `favourite/<address>/<path>` | `position` |
| `favourite/builtin/<name>` | `position`. The names: `allInboxes`, `vips`, `flagged`, `allDrafts`, `allSent` |
| `vip/<address>`, `blocked/<address>` | `true` |
| `flag/<colour>` | The name the user has given it. Colours: `red`, `orange`, `yellow`, `green`, `blue`, `purple`, `gray` |
| `smart/<uuid>` | `name`, `icon` (or null), `order`, `when` |
| `rule/<uuid>` | `name`, `enabled`, `order`, `when`, `do` |
| `pref/<name>` | See below |
| `device/<id>` | `name`, `platform` (`mac`, `windows`), `cleans`: the addresses for which Auto-Delete is on there |

`when` and `do` are what both apps already keep in `predicate_json` and `actions_json`, with one difference. A mailbox has another number on every computer, so `moveTo` names it:

```json
{ "type": "moveTo", "account": "me@example.org", "path": "Receipts" }
```

Preferences: `theme` (`system`, `light`, `dark`), `density` (`compact`, `default`, `comfortable`), `sortOrder` (`newestFirst`, `oldestFirst`, `sender`, `subject`, `size`), `previewLines` (0 to 5), `photos`, `remoteImages`, `menuBar`, `undoSeconds`, `junkOnlyMarks`. Only one that somebody has chosen is written, never a default. One that makes no sense on a computer is kept and not used there.

### Putting them in place

- **An account is never added by itself and never removed.** A new computer lists the accounts it has heard of, and the user signs in to each. Removing an account from one computer says nothing about the others.
- **An account's servers are never changed** on a computer that has it already: its password is sent to them.
- **Auto-Delete never turns itself on.** The lists come along, and into a list that is in use already. Whether it runs is for each computer to be told, and `device/…/cleans` lets one say that another is doing it already. Check every pattern as if it had been typed: one that would take in everybody is refused. `hours` missing altogether is a mistake and means the usual 24, not "any age".
- **A signature is made safe** the same way as the HTML of a message.
- What needs something that is not there yet **waits**: a rule for the mailbox it files into, a signature for its account. It is not a deletion.
- A rule with a condition or an action you do not know is not put in place at all. With a part left out it would do something else.

## Auto-Delete

Both apps have to clear the same mail, whichever of them runs. So this is part of the format.

### What it clears

- **A pattern** is trimmed, lower-cased, and loses one leading `@`. With an `@` in it, it has to fit the whole address; without one, the domain, or the domain has to end in `.` and the pattern. So `x.org` takes its subdomains and not `notx.org`. `*` stands for any run of characters, also none, and also `.` and `@`. Nothing else is a wildcard.
- It is held against the address of `From`, the first one if there are several. Never against a name, `Sender` or `Reply-To`.
- **Refused**: no `.` in it; white space or one of `, ; : < > "`; more than one `@`; nothing on one side of it. And a pattern that would take in almost everybody: take its domain, split at the points, and drop leading labels that are only `*`. It is too broad with fewer than two labels left, with none before the public suffix, or if one before it has a `*` and none there has three characters in a row without one. The suffix is the last label, or the last two where the last has two letters and the one before it is one of `ac co com edu firm gen gov govt ind ltd mil ne net nic nhs or org plc res sch`. A whole address without `*` is never too broad.
- **Where**: every mailbox of the account but Sent, Drafts, Junk, the bin and Gmail's All Mail, those that only have such a name, and the one these settings are in. A message Gmail shows under several labels is one message.
- **Which mail**, by `INTERNALDATE`: what is newer than the earlier of these two: `hours` ago; and the last good run less one hour, or when Auto-Delete was last switched on here if that was later. All of it if `hours` is null.
- **What stays**: flagged mail; mail with a reminder, also once it has come; mail with a `keep` word in its subject, unless its sender has `ignoresKept`; mail from the user's own address, unless exactly that address is listed; and what was cleared once and is back.
- A keep word is any part of the subject, without regard to case, and has three characters or more.
- Ask the server which of them are flagged just before moving them. If it does not answer, nothing goes.
- Mail is moved to the bin and never erased. What the server refuses to move was not cleared, and is tried again.

**What is back** is known from a list of everything that was moved: the same `Message-ID`, and the same subject or the same `INTERNALDATE`, because some senders give everything the same `Message-ID`. Without a `Message-ID`: the same address, subject and date.

### When

- A run is due at the earlier of these: `every` minutes (5 at least) after the last good run, cut to the whole minute; and the first of `times` after it that is not more than six hours ago. A change of the times, or switching it on, counts as a run here.
- After a failure it is tried again every 10 minutes, six tries in all, and then not before the next one is due.

### Taking turns

Where more than one computer has an address in the `cleans` of its `device` item, one of them runs and the others stand by. All of this is only between them. But a computer where it is off can be asked for a run too, so **what was moved is told as soon as there is any other `device` item that is not deleted**, whatever its `cleans` says. Only where there is none is there nobody to tell.

```json
{
  "at": 1798502400000,
  "device": "6f1c…",
  "moved": [{ "id": "57113c5c42ec0376", "from": "4a17202c0f720ed0", "subject": "239b26347845f8af", "date": 1798498800 }]
}
```

- `at`: when the last good run began, in milliseconds. It is the last good run **for every computer**, for what a run clears as well as for when one is due.
- `device`: who ran. That one **has the job**, for as long as its `device` item has the address in its `cleans`. Not `by`, which changes when settings are put together.
- `moved`: what no computer is to clear, because it was moved once and the user has taken it back, or because one of them has a reminder for it. The reminders themselves are not shared. The first 16 hex digits of the SHA-256 of the UTF-8 text: `id` of the `Message-ID` without its brackets, or null; `from` of the address in lower case; `subject` of the decoded subject, with every run of spaces, tabs and line ends made one space, none at the ends, **and its case left as it is**, because languages do not agree on lower case; without one, that of the empty text. `date` is `INTERNALDATE` in seconds. The entry above is for `<offer-1@news.example.com>`, `News@Example.com` and a subject that came as `Große ÄNDERUNG:`, a line end, a tab and `50 % off`.

1. **Look first.** When a run is due, exchange the settings before it. The one that has the job may leave that out if it was done in the last five minutes; one that is about to take it never. **Exchange again when the mail has been read, before anything is moved. Always**: however short ago the last time was, and also where no other computer has the address in its `cleans`. The user may have asked another for a run a minute ago and taken something back since. The five minutes are only for the first look. If the run is not due here any more, because another has made it, it ends without doing anything and without counting as failed. If the exchange fails even then, the one that has the job, or is the only one, goes on, and one about to take it waits.
2. An `at` more than ten minutes ahead of one's own clock is treated as not there.
3. **Who has the job runs when it is due.** Afterwards it writes the item and exchanges at once, if it moved something, if it has only just got the job, or if `at` would be more than an hour old **when its next run is due**. Otherwise it writes nothing: every write is a message added and one removed.
4. **Another takes the job** once the run is ten minutes overdue and `at` is at least 70 minutes old. It exchanges, looks again, and runs if that is still so. Never in the first half hour after Auto-Delete was switched on there: the one that ran alone until then has to be heard first. And never in the first three minutes after the app was opened or the computer has woken up: the one that has the job may have been opened in the same moment, and it does not wait.
5. **The only one with the address in its `cleans`** writes the item after a run that moved something, with `at`, `device` and `moved`, and exchanges at once. After one that moved nothing it writes nothing. So there may be no item, or an old one that does not know when it last ran. As soon as it sees another in `cleans`, one whose own last good run is more than an hour later than `at`, or that finds no item, writes it from that run and exchanges at once. The same if it is the `device` itself, its last good run is later than `at` by however little, and `at` would be more than an hour old when its next run is due: it was the only one until now, had nothing to say after that run, and the other would take it for gone. If there is no item and nobody has a good run, the smaller id runs when it is ten minutes overdue and the others at twenty.
6. **If the exchange does not work**, the one that has the job runs all the same. Any other waits, tries again every ten minutes, and says so to the user: `at` stands still for it, and it would run beside the one that has the job every time. Nothing is lost by waiting, because the next run looks back to the last good one.
7. When the user asks for a run, exchange before anything is moved, as always. Then it is made, also if that did not work, and the item is written after it. **Where Auto-Delete is off** only `moved` is added to, and `at` and `device` stay as they are: such a run looks back no further than `hours`, and the one that has the job may have been off for longer. If there is no item, one is written with `at` 0 and oneself as `device`. 0 means that nobody has run, and what goes into `moved` is limited by `hours` alone then.

**Writing `moved`**: put together what is there and what one has moved oneself. Of what was moved **only what the server has moved**, never what is still waiting or was refused: another computer would take that for something the user has taken back. **A computer that finds the item without something it has moved itself adds it**, and leaves `at` and `device` alone. Also where Auto-Delete is off for this address. What is written is worked out from the item as it is at that moment, and not as it was when the run began: another may have been heard while mail was being moved. If it tells of a run that another computer began after this one, only `moved` is added to, and `at` and `device` stay.

What goes in and what is left out must not go back and forth between two computers. A run can clear nothing older than `hours` before now, or an hour before `at` if that is earlier. Add only what is newer than that, and leave out only what is a day older. With `hours` null, both lists together keep their newest 1,000, by date and then by `id`, and only what is among those is added.

**When two `cleaned` items meet**, in a merge or when a computer joins, the later `changed` is right about `at` and `device`. What the other has in `moved` and this one has not is added, by the limit above: an entry that was left out for its age is too old to be added again, which is why nothing goes back and forth. If anything was added, `changed` is one millisecond after the later one and `by` is this computer. Do it once all copies are taken in and before the new one is written, so that the same exchange carries it, and for every address, with the `hours` of its `autodelete` item, or 24 if there is none: also a computer without that account puts them together. A list that was simply dropped would be mail that is moved again after the user has taken it back, and the computer that wrote it may be closed by then.

`cleaned` is a state and not a setting. It is not in a backup, and it is never a difference when a computer joins.

**Its `changed` is the time of the run it tells of**, `at`, or one millisecond after the item it replaces if that is later. Where only `moved` grows, it is one millisecond after the item it replaces, and 1 if there is none. Never the time now: told late, after a crash or a night without a network, old news would overrule what another has said since. What it has to add to `moved` is not lost by that; it finds the newer item without it, and adds it there.

A computer that was stopped in the middle of a run finds out what became of it as soon as it is open again and has read the mail, and not only at its own next run: another may have the job by then, and has to be told what was moved.

## Merging

For each key the item with the later `changed` is right. (`cleaned` keeps the `moved` of both, see "Taking turns".) If that is the same, the greater `by`; if that is the same too, the greater value, written as JSON with its keys in order. So every computer comes to the same answer in whatever order it hears of things.

- A change is stamped with the time now, or one millisecond after the item it replaces if that is later. Otherwise a computer whose clock is behind could not change anything.
- The time of a change is when the app notices it. Notice at least once a minute, whether or not there is a connection. A change made shortly before the app closes or the computer sleeps must not get the time of the next start or waking: either notice once more at that moment, or keep the time of the last look and stamp what is found after a longer gap with the time just after that look. Whoever does the second has to look once at the start and once on waking, before the user can change anything; otherwise a change made just after waking is dated back and loses. Two changes made within a minute on two computers may come out in the other order.
- A backup that is restored is right about everything in it, and says nothing about the rest. All of it is stamped with the time now, `sender` items too: the user has just asked for it.
- The values are compared as JSON byte by byte in UTF-8, not by the rules of a language: keys in order, no spaces, `/` not escaped, other letters as they are, whole numbers without a point, a deleted value as `null`.

### When Halcyon is in use on both computers already

A computer that joins may be new, or may have had settings of its own for years. It joins when the user types the code of a place where others are. That is another thing than the merging above: a time says little about two computers that never knew of each other. For each key, "theirs" is what the place has and "ours" is what this computer has:

| Theirs | Ours | What both get |
| --- | --- | --- |
| there | not here | Theirs |
| not there | here | Ours. So nothing is lost that only one side has |
| there | the same | Theirs, with their stamp |
| there | different | **The side the user chooses.** Theirs, if nobody is asked |
| deleted | here | Ours comes back. Losing something is worse than having it back |
| there | deleted | Theirs comes back |

- **What nobody has set overrules nothing**, on either side and whatever side the user chooses. If one side has an item as the app comes and the other side has set it, both get what was set. "As it comes" means:
  - `signature`: `html` missing or empty;
  - `notify`: exactly `{"enabled":true,"vipOnly":false,"sound":false}`;
  - `autodelete`: exactly `{"hours":24,"times":[420,1260],"every":null}`;
  - `account`: only its `name`, when that is just the address. The rest of the account goes by the side the user chose, and only the name is taken from the other side.

  If both are as they come, or both have been set, the side the user chose counts.
- **`sender` and `cleaned` are the exception to the last two**: there the later `changed` counts, as usual. Bringing back a sender would delete mail.
- Whatever wins over something different is stamped **later than both**, so that it is right for every computer that has heard of either.
- **The same rule made by hand on both is one rule.** So is the same smart mailbox. They are the same if everything but `order` and `enabled` is, however the JSON is written: read `when` the way you read your own and compare that. It goes on under their key.
- **Somebody who is a VIP on one side and blocked on the other** is what the winning side says. The other item is deleted.
- **Order**: the rules and smart mailboxes that only this computer has come after the last of theirs, in the order they had. Two that have the same `order` later on go by name.

**Say beforehand what is different, and ask.** Open the file, compare, change nothing yet, and show what both sides have set to something else, with one question: use the settings from the other computers (suggested), or the ones here. Ask nothing if there is nothing of the kind, as on a new computer. These count as different:

- the name of an account, unless one of the two is just its address;
- a signature, `notify` or `autodelete`, if **both** sides have set it;
- a `role`, a `flag` name or a `pref` that both have set;
- a rule or a smart mailbox that both have, when it is on in one place and off in the other;
- a VIP who is blocked on the other side.

Order and colour do not count. If both have a list of senders for the same account, say that the two become one, and how many senders that adds, above all where Auto-Delete is on.

**Both have turned Sync on, each with a code of its own.** There are two copies then, and neither computer can open the other's. Each asks for the other's code, and typing it on one of them is enough. Open the copies that open with the typed code or with your own; if this computer is not among the `device` items of those that open with the typed one, it has never been there: take in the others first and then join as above. **Refuse a typed code that opens nothing there**, even if your own opens everything. Two computers that take on each other's code would go on doing so for ever.

**Each keeps its settings in another place.** They would never hear of each other. So look for a mailbox named `Halcyon Settings` in every account, also when Sync is on, and offer to use those settings instead. Join there first. Then leave the old place: take in what is new there, and if other computers still use it, add a copy that says this one has gone (its `device` item deleted) and remove nothing. If nobody else uses it, take it away.

**Turning Sync on where there was nothing a moment ago**, and finding a copy that your new code does not open: another computer has just done the same. Whichever copy comes first in the listing stays. The other computer removes its own, keeps nothing, not even its code, and asks for the first one's. If each saw only its own in time, both ask, and typing one code on one side settles it.

**A rule that is in place and is changed elsewhere to something that cannot be used here yet** goes on running as it was, and counts as waiting.

## Keeping it in a place

Nothing there is ever changed. **Add the new copy, look at it, and only then remove the old ones**, so that there is a whole one at every moment.

1. List what is there and read all of it. Leave alone whatever is not a settings file, or is locked with a password: that is somebody's backup, also when it is damaged or from a newer version.
2. Open each, merge all of them with what is here, and put in place what that brings.
3. If one of the copies already says exactly the same, keep that, and of several the **first in the listing**, or each computer would keep another and none would be left. The listing is by age: by UID in a mailbox, by `createdTime` and then `id` in Drive. Otherwise add a new one, with the same salt.
4. List again and **read the new copy back**. If it is not what was sent, remove it and say so. If it cannot be seen yet, leave the old ones and look again later, a little less often each time.
5. Remove the copies you have read, and no others. Two computers may write at the same moment; then there are two copies for a while, and the next to look merges them.

A computer looks every 15 minutes, and within a minute of a change of its own. After a failure: 2, 4, 8 and then 15 minutes.

**A copy that the code does not open** means that another computer has made a new code. Write nothing and ask for it. There are two exceptions:

- It has the same salt as one that does open. Then it is the same code and the copy is damaged: remove it.
- It opens with the code *before* this one. Keep that code until you have looked once more and found nothing under it. A change of code that was cut short leaves a copy under each, and a computer that has not heard of it may just have written. Take in what it says and remove it.

**A new code**: exchange once more with the old one, then add a copy under the new code with a new salt, then remove the rest. Show the user the new code only once that has worked.

**Turning it off for good** removes the copies, and then the mailbox if it is empty. So does **starting afresh**, for somebody who no longer has the code, once the new copy is there. Both also take away a copy that is locked with a code and damaged: the next computer to join would stumble over it. Neither touches what a newer version has written.

### In a mailbox

The mailbox is `Halcyon Settings`, at the top or inside `INBOX` where the server wants everything there. Recognise it by its name without its parents. Auto-Delete and rules must never touch it.

The message is marked as read. Its text says in plain words what it is, for somebody who comes across it in another mail app. The file is attached as `Halcyon.halcyonsettings`, in base64. Find it by that ending, whatever its name.

- Do not look for the messages with `SEARCH`: Yahoo finds a new message only some time after it came. `UID FETCH 1:* (FLAGS)` sees it.
- On Gmail, a message that is expunged from a mailbox stays in All Mail. Move it to the bin, find it there by its `Message-ID`, and expunge it there. **Everything else in the bin is the user's own, so expunge only what has exactly this `Message-ID`:**
  - `SEARCH HEADER Message-ID "x"` answers with every message whose header has `x` anywhere in it, and for an empty text with every message that has the header. So search for nothing without a name, read the envelopes of what was found, and keep only those whose `Message-ID`, without its angle brackets, is the same.
  - If that leaves nothing, compare the envelopes of the newest 50 in the bin in the same way. A search may not know yet of what has just come.
  - A copy without a `Message-ID`, or one that is still not found, stays in the bin. Gmail empties it in time.
  - The bin is the mailbox with the attribute `\Trash`, whatever its name, and never one that is only called so: that is a label of the user's. If there is none, because Gmail has been told not to show it, expunge the copy where it is.

### In Google Drive

Scope: `https://www.googleapis.com/auth/drive.appdata`, and nothing more. It gives access to a hidden folder of this app and to none of the user's files. The project has to have the Google Drive API turned on, and **both apps have to use OAuth clients of the same Google Cloud project**: the folder belongs to the project, and another does not see it.

- The user may leave the box for it empty and still finish signing in. Check that `scope` in the answer has it.
- List with `spaces=appDataFolder`, add with `parents: ["appDataFolder"]`. These files cannot be put in the trash, only deleted.
- When turning it off, throw the token away and do not revoke it. Google revokes a whole project's permission at once, and the user's mail would stop with it.
