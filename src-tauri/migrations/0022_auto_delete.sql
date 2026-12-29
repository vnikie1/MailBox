-- Auto-Delete: whose mail goes to the Bin by itself, when, and what went. docs/settings-format.md.
--
-- Every time in here is in milliseconds since 1970, as in the format, but for `received_at`, which
-- is the message's own and in seconds like every other date of a message.
CREATE TABLE autodelete (
  account_id  INTEGER PRIMARY KEY REFERENCES account(id) ON DELETE CASCADE,
  -- Only ever switched on by the user, on this computer.
  enabled     INTEGER NOT NULL DEFAULT 0,
  switched_on_at INTEGER,
  -- Mail that arrived in the last so many hours. NULL is mail of any age.
  hours       INTEGER DEFAULT 24,
  times_json  TEXT NOT NULL DEFAULT '[420,1260]',   -- minutes after midnight
  every       INTEGER,                              -- minutes
  -- Somebody has set the three above. Without it they are as the app comes, and nothing to share.
  chosen      INTEGER NOT NULL DEFAULT 0,
  -- When the times were last changed. Counts as a run when the next one is worked out.
  changed_at  INTEGER,
  -- The last run without an error: when it began, and how many messages it moved.
  last_run_at INTEGER,
  last_moved  INTEGER NOT NULL DEFAULT 0,
  -- Since then: the last try, how many have failed, and why.
  tried_at    INTEGER,
  failures    INTEGER NOT NULL DEFAULT 0,
  trouble     TEXT
);

CREATE TABLE autodelete_sender (
  account_id   INTEGER NOT NULL REFERENCES account(id) ON DELETE CASCADE,
  pattern      TEXT NOT NULL,
  ignores_kept INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (account_id, pattern)
) WITHOUT ROWID;

CREATE TABLE autodelete_keep (
  account_id INTEGER NOT NULL REFERENCES account(id) ON DELETE CASCADE,
  word       TEXT NOT NULL,
  PRIMARY KEY (account_id, word)
) WITHOUT ROWID;

-- What was moved. Not only to be shown: a message that is in here and in a mailbox again was taken
-- back by the user, and is left alone from then on. So nothing is ever cleared out of it.
CREATE TABLE autodelete_log (
  id           INTEGER PRIMARY KEY,
  account_id   INTEGER NOT NULL REFERENCES account(id) ON DELETE CASCADE,
  moved_at     INTEGER NOT NULL,
  message_id   TEXT,
  from_name    TEXT,
  from_addr    TEXT NOT NULL,
  subject      TEXT NOT NULL,
  received_at  INTEGER NOT NULL,
  -- Where it was. Until the server has answered, this is what tells whether it went.
  mailbox      TEXT NOT NULL,
  uid          INTEGER NOT NULL,
  uid_validity INTEGER,
  -- moving: the server has not answered. moved. refused: it is still where it was. reminded: never
  -- asked for, because the user was reminded of it, and it stays.
  state        TEXT NOT NULL
);

CREATE INDEX ix_autodelete_log ON autodelete_log(account_id, moved_at);

-- The other computers' lists have been kept in `carried` without being understood. Now they are:
-- to be put in place at the next look.
UPDATE carried SET waiting = 1
 WHERE value_json IS NOT NULL
   AND (key LIKE 'autodelete/%' OR key LIKE 'sender/%' OR key LIKE 'keep/%');
