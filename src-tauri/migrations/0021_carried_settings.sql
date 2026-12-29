-- What this computer knows of the settings it shares with others. docs/settings-format.md.
--
-- One row for each item of the format, whether or not this app understands it: an item from a
-- newer version has to survive being read and written here.
--
-- Nothing tells this table when a setting changes. It is compared with the settings themselves
-- once a minute, so every way of changing one is covered, including ways added later by somebody
-- who has never heard of it. `local_json` is what makes that possible: what was here at the last
-- look. Different now means changed here; the same means whatever `value_json` says is still right.
CREATE TABLE carried (
  key        TEXT PRIMARY KEY,
  -- NULL once deleted. The row stays, because the other computers have to hear of the deletion.
  value_json TEXT,
  changed_at INTEGER NOT NULL,             -- milliseconds since 1970, as the format has it
  changed_by TEXT NOT NULL,                -- the id of the computer that changed it
  -- NULL when it is not here.
  local_json TEXT,
  -- Still to be put in place: a rule whose mailbox has not been seen yet, a signature whose
  -- account has not been added. Without this, "not here" would read as "deleted here".
  waiting    INTEGER NOT NULL DEFAULT 0,
  -- The rule or smart mailbox this is, by its number on this computer.
  local_id   INTEGER
) WITHOUT ROWID;
