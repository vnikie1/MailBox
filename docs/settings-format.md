# How Halcyon carries settings between computers

This is the format both apps read and write: Halcyon for Mac, which has it now, and Halcyon for Windows, which is to follow. It is version 1. If the two ever disagree with this page, one of them has a bug.

An app without Auto-Delete keeps the items `autodelete`, `sender` and `keep` as it found them, and says `"cleans": []` of itself.

## The idea

There is no server of ours. The settings are one encrypted file, and the file is kept in a place that is the user's own:

| Place | What it looks like |
| --- | --- |
| One of their mailboxes | A mailbox named `Halcyon Settings` with one message in it, the file attached |
| Google Drive | A file in the app's own hidden folder (`appDataFolder`) |
| A backup | A file wherever they put it, ending in `.halcyonsettings` |

The file is the same in all three. In a mailbox or in Drive it is locked with a **recovery code** that Halcyon makes, and a backup is locked with a **password** the user chooses.

Never in it: passwords, tokens, the recovery code, mail, or the names of anybody the user has not made a VIP, blocked or named in a rule themselves.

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

## Merging

For each key the item with the later `changed` is right. If that is the same, the greater `by`; if that is the same too, the greater value, written as JSON with its keys in order. So every computer comes to the same answer in whatever order it hears of things.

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
- **`sender` is the exception to the last two**: there the later `changed` counts, as usual. Bringing back a sender would delete mail.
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
