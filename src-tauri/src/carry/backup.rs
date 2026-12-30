//! The settings as a file of the user's own, locked with a password they choose.
//! docs/settings-format.md. The same file as the one in a mailbox, and it needs no Sync.

use rusqlite::Transaction;

use crate::db::DbError;

use super::here::Computer;
use super::items::{self, ContentsError, Items, Key as ItemKey};
use super::join::{join, Side};
use super::ledger::{self, Looked};
use super::locked::{Key, Lock, LockError, LockedFile, Opener, Password};

/// Locks what is set here. Nothing that has been deleted is in it: that is not a setting, and a
/// backup says nothing of what is not in it.
pub fn write(items: &Items, password: &Password) -> Result<Vec<u8>, LockError> {
    let live: Items = items
        .iter()
        .filter(|(name, item)| !item.is_deleted() && !is_state(name))
        .map(|(name, item)| (name.clone(), item.clone()))
        .collect();

    let key = Key::fresh(&Opener::Password(password.clone()))?;
    Ok(key.seal(&items::write(&live))?.to_bytes())
}

/// When Auto-Delete last ran, and what it moved: that has happened, and nobody has set it.
fn is_state(name: &str) -> bool {
    name.starts_with("cleaned/")
}

/// Opens a backup with its password.
pub fn read(bytes: &[u8], password: &Password) -> Result<Items, LockError> {
    let file = LockedFile::read(bytes)?;
    // The file from the mailbox, which somebody has saved. It has a code and no password.
    if file.lock() != Lock::Password {
        return Err(LockError::NotSettings);
    }

    let key = Key::for_file(&Opener::Password(password.clone()), &file)?;
    items::read(&key.open(&file)?).map_err(|error| match error {
        ContentsError::Newer => LockError::Newer,
        ContentsError::Damaged => LockError::Damaged,
    })
}

/// Puts a backup in place. It is right about everything in it, and says nothing about the rest.
///
/// Joining with the backup's side chosen, which is what that comes to: what differs is as the
/// backup has it, what was deleted since is back, and what was made since stays.
pub fn restore(
    tx: &Transaction<'_>,
    me: &Computer,
    now: i64,
    backup: &Items,
) -> Result<Looked, DbError> {
    let ours = ledger::load(tx)?;
    let mut theirs = Items::new();

    for (name, item) in backup.iter().filter(|(_, item)| !item.is_deleted()) {
        let mut item = item.clone();
        // Which computers there are is not for a backup to say, nor when they last ran.
        if matches!(ItemKey::read(name), Some(ItemKey::Device(_))) || is_state(name) {
            continue;
        }
        // Said now, and later than anything known here, so that every computer believes it. That
        // goes for the senders of Auto-Delete too: the user has just asked for what is in the
        // file, and a list that was deleted by mistake would not come back otherwise.
        let after = ours
            .get(name)
            .map_or(i64::MIN, |row| row.item.changed.saturating_add(1));
        item.changed = item.changed.max(now).max(after);
        item.by.clone_from(&me.id);
        theirs.insert(name.clone(), item);
    }

    join(tx, me, now, &[theirs], Side::Theirs)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::testing::{furnished, Pc, ME};
    use super::*;

    fn restore_on(pc: &mut Pc, now: i64, backup: &Items) -> Items {
        let tx = pc.conn.transaction().expect("begin");
        let restored = restore(&tx, &pc.me, now, backup).expect("restore");
        tx.commit().expect("commit");
        restored.items
    }

    #[test]
    fn a_backup_opens_with_its_password_and_no_other() {
        let mut pc = furnished();
        pc.says(500);
        pc.run("DELETE FROM vip");
        let items = pc.says(1_000);

        let password = Password::typed("correct horse");
        let bytes = write(&items, &password).expect("written");
        let read_back = read(&bytes, &password).expect("opens");

        assert_eq!(read_back.get("flag/red"), items.get("flag/red"));
        assert!(items["vip/ada@example.org"].is_deleted());
        assert!(!read_back.contains_key("vip/ada@example.org"));

        assert_eq!(
            read(&bytes, &Password::typed("incorrect horse")),
            Err(LockError::DoesNotOpen)
        );
        assert_eq!(read(b"a letter", &password), Err(LockError::NotSettings));
    }

    #[test]
    fn a_backup_is_right_about_what_is_in_it_and_says_nothing_of_the_rest() {
        let mut pc = furnished();
        let backup = pc.says(1_000);

        pc.run(
            "UPDATE flag_name SET name = 'Changed since';
             INSERT INTO flag_name (color, name) VALUES ('blue', 'Made since');
             DELETE FROM vip; DELETE FROM rule;",
        );
        pc.says(2_000);

        let items = restore_on(&mut pc, 3_000, &backup);
        assert_eq!(
            pc.text("SELECT name FROM flag_name WHERE color = 'red'")
                .as_deref(),
            Some("Today")
        );
        assert_eq!(
            pc.text("SELECT name FROM flag_name WHERE color = 'blue'")
                .as_deref(),
            Some("Made since")
        );
        assert_eq!(
            pc.text("SELECT address FROM vip").as_deref(),
            Some("ada@example.org")
        );
        assert_eq!(
            pc.text("SELECT group_concat(name) FROM rule").as_deref(),
            Some("Shopping")
        );

        // The other computers are to believe it, whenever they last changed any of this.
        for name in ["flag/red", "vip/ada@example.org"] {
            assert!(items[name].changed >= 3_000, "{name}");
        }
    }

    #[test]
    fn a_backup_brings_back_a_sender_and_no_computer() {
        let sender = "sender/me@example.org/*@pest.example";
        let mut pc = Pc::new("a");
        let item = |value, changed| items::Item {
            value,
            changed,
            by: "mac".into(),
        };
        pc.look(10, &Items::from([(sender.to_string(), item(None, 2_000))]));

        let backup = Items::from([
            (
                sender.to_string(),
                item(Some(json!({ "ignoresKept": false })), 1_000),
            ),
            (
                "device/old".to_string(),
                item(Some(json!({ "name": "Old" })), 1_000),
            ),
        ]);
        let items = restore_on(&mut pc, 3_000, &backup);
        assert!(!items[sender].is_deleted());
        assert!(items[sender].changed >= 3_000);
        assert!(!items.contains_key("device/old"));
    }

    #[test]
    fn a_backup_does_not_say_when_auto_delete_last_ran() {
        let mut pc = furnished();
        let key = "cleaned/me@example.org".to_string();
        let ran = items::Item::stamped(Some(json!({ "at": 5 })), 1_000, "a", None);
        let items = pc.look(1_000, &Items::from([(key.clone(), ran)])).items;
        assert!(items.contains_key(&key));

        let password = Password::typed("correct horse");
        let read_back =
            read(&write(&items, &password).expect("written"), &password).expect("opens");
        assert!(!read_back.contains_key(&key));
        assert!(read_back.contains_key("sender/me@example.org/news@example.com"));

        // Nor does one that some other version has put it in.
        let mut new = Pc::new("b");
        assert!(!restore_on(&mut new, 2_000, &items).contains_key(&key));
    }

    #[test]
    fn a_backup_on_a_new_computer_waits_for_its_accounts() {
        let backup = furnished().says(1_000);
        let mut pc = Pc::new("b");
        restore_on(&mut pc, 2_000, &backup);
        assert_eq!(
            pc.text("SELECT COUNT(*) FROM account").as_deref(),
            Some("0")
        );

        pc.add_account(ME, ME);
        pc.says(3_000);
        assert_eq!(
            pc.text("SELECT display_name FROM account").as_deref(),
            Some("Home")
        );
    }
}
