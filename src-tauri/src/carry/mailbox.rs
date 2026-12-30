//! One of the user's own mailboxes as the place the settings are kept in.
//! docs/settings-format.md, "In a mailbox".
//!
//! A mailbox called `Halcyon Settings` with a message in it and the file attached. The app does
//! not take it for mail: `sync::engine` leaves it out of what it downloads, so no rule, no junk
//! filter, no notification and no count ever sees it. Everything that touches it is here.

use std::collections::HashMap;

use base64::{engine::general_purpose::STANDARD, Engine as _};
use futures::StreamExt;

use crate::accounts::store;
use crate::db::Db;
use crate::sync::mailboxes::{self, Discovered};
use crate::sync::session::{self, Caps, ImapSession, SyncError};
use crate::sync::{engine, fetch, ops};

use super::exchange::{Copy, Place, PlaceError};
use super::here::new_id;

/// The mailbox's name, without whatever it is inside of.
pub const NAME: &str = "Halcyon Settings";

const FILE_NAME: &str = "Halcyon.halcyonsettings";
const FILE_ENDING: &str = ".halcyonsettings";

/// More than any settings come to, and little enough to read into memory without a thought.
const LARGEST_MESSAGE: u32 = 8 * 1024 * 1024;

/// How many messages of the bin are looked at for one copy.
const LOOKED_AT: u32 = 50;

/// Whether this is the mailbox the settings are kept in, by its name without its parents.
pub fn is_settings_mailbox(mailbox: &Discovered) -> bool {
    mailbox.display_name == NAME
}

/// The settings mailbox of one account, over a connection of its own.
pub struct SettingsMailbox {
    session: ImapSession,
    caps: Caps,
    address: String,
    listed: Vec<Discovered>,
    /// The `Message-ID` of what has been read, by UID. Gmail needs it to delete anything.
    names: HashMap<String, String>,
}

impl SettingsMailbox {
    pub async fn open(db: &Db, account_id: i64) -> Result<Self, PlaceError> {
        Self::connect(db, account_id).await.map_err(sentence)
    }

    async fn connect(db: &Db, account_id: i64) -> Result<Self, SyncError> {
        let account = db
            .read(move |conn| store::get(conn, account_id))
            .await?
            .ok_or(SyncError::ShuttingDown)?;
        let imap = account
            .imap
            .clone()
            .ok_or_else(|| SyncError::NotConfigured {
                email: account.email.clone(),
            })?;

        let credential = engine::credential_for(db, &account).await?;
        let (mut session, caps) = session::connect(&imap, &account.email, &credential).await?;
        let listed = mailboxes::discover(&mut session).await?;

        Ok(Self {
            session,
            caps,
            address: account.email,
            listed,
            names: HashMap::new(),
        })
    }

    /// Whether the account has such a mailbox.
    pub fn is_there(&self) -> bool {
        self.path().is_some()
    }

    pub async fn close(mut self) {
        let _ = self.session.logout().await;
    }

    fn path(&self) -> Option<String> {
        self.listed
            .iter()
            .find(|mailbox| mailbox.selectable && is_settings_mailbox(mailbox))
            .map(|mailbox| mailbox.remote_path.clone())
    }

    async fn read(&mut self) -> Result<Vec<Copy>, SyncError> {
        let Some(path) = self.path() else {
            return Ok(Vec::new());
        };
        if self.session.select(&path).await?.exists == 0 {
            return Ok(Vec::new());
        }

        // Not with SEARCH: Yahoo finds a new message only some time after it came.
        let mut uids = Vec::new();
        {
            let mut stream = self
                .session
                .uid_fetch("1:*", "(UID FLAGS RFC822.SIZE)")
                .await?;
            while let Some(item) = stream.next().await {
                let message = item?;
                let deleted = message
                    .flags()
                    .any(|flag| matches!(flag, async_imap::types::Flag::Deleted));
                let small = message.size.is_none_or(|size| size <= LARGEST_MESSAGE);

                if let Some(uid) = message.uid.filter(|_| small && !deleted) {
                    uids.push(uid);
                }
            }
        }
        // The lowest first, for every computer alike.
        uids.sort_unstable();
        uids.dedup();

        let mut copies = Vec::new();
        for uid in uids {
            let raw = fetch::body(&mut self.session, uid).await?;
            let Some((name, bytes)) = take_out(&raw) else {
                continue;
            };
            self.names.insert(uid.to_string(), name.clone());
            copies.push(Copy {
                id: uid.to_string(),
                name,
                bytes,
            });
        }

        Ok(copies)
    }

    async fn append(&mut self, bytes: &[u8]) -> Result<String, SyncError> {
        let path = match self.path() {
            Some(path) => path,
            None => self.create().await?,
        };

        let name = format!("<{}@halcyon.invalid>", new_id());
        let date = crate::clock::utc().to_rfc2822();
        let message = wrap_up(&self.address, &name, &date, bytes);

        // Read already, so that it is no unread mail in any app that shows the mailbox.
        self.session
            .append(
                session::append_name(&path),
                Some("(\\Seen)"),
                None,
                message.as_bytes(),
            )
            .await?;

        Ok(name)
    }

    /// Makes the mailbox: at the top, or inside the Inbox where the server wants everything there.
    async fn create(&mut self) -> Result<String, SyncError> {
        let inside = self
            .listed
            .iter()
            .find(|mailbox| mailbox.remote_path.eq_ignore_ascii_case("INBOX"))
            .and_then(|inbox| inbox.delimiter.clone())
            .filter(|delimiter| !delimiter.is_empty())
            .map(|delimiter| format!("INBOX{delimiter}{NAME}"));

        if let Err(refused) = self.session.create(NAME).await {
            if !ops::already_exists(&refused) {
                let refused = SyncError::from(refused);
                let (true, Some(inside)) = (ops::is_refusal(&refused), inside) else {
                    return Err(refused);
                };
                match self.session.create(&inside).await {
                    Err(error) if !ops::already_exists(&error) => return Err(error.into()),
                    _ => {}
                }
            }
        }

        // Where the server has put it, which may be under a name of its own making.
        self.listed = mailboxes::discover(&mut self.session).await?;
        self.path().ok_or(SyncError::ShuttingDown)
    }

    async fn delete(&mut self, ids: &[String]) -> Result<(), SyncError> {
        let Some(path) = self.path() else {
            return Ok(());
        };
        let uids: Vec<u32> = ids.iter().filter_map(|id| id.parse().ok()).collect();
        if uids.is_empty() {
            return Ok(());
        }

        let bin = if self.caps.gmail {
            self.bin().await?
        } else {
            None
        };
        let Some(bin) = bin else {
            self.session.select(&path).await?;
            return ops::delete_selected(&mut self.session, &uids).await;
        };

        // On Gmail, what is expunged from a mailbox only loses its label and stays in All Mail.
        // What is expunged from the Bin is gone.
        self.session.select(&path).await?;
        ops::move_selected(&mut self.session, &uids, &bin, self.caps.move_command).await?;
        let held = self.session.select(&bin).await?.exists;

        let names: Vec<String> = ids
            .iter()
            .filter_map(|id| self.names.get(id).cloned())
            .collect();
        for name in &names {
            let mut found = self.called(name).await?;
            if found.is_empty() {
                // A search may not know yet of what has only just come.
                found = self.newest_called(name, held).await?;
            }
            if found.is_empty() {
                tracing::warn!("an old copy of the settings was not found in the bin");
            }
            for uid in found {
                // This message and no other: the rest of the Bin is the user's.
                ops::delete_only(&mut self.session, uid).await?;
            }
        }

        Ok(())
    }

    /// Gmail's bin, by what the server says it is for and never by its name. It is called "Bin",
    /// "Trash" or a word in any language, and a label of the user's own may be called that too:
    /// `mailboxes::discover` takes such a label for it where Gmail lists no bin.
    async fn bin(&mut self) -> Result<Option<String>, SyncError> {
        let mut stream = self.session.list(Some(""), Some("*")).await?;
        let mut bin = None;
        while let Some(item) = stream.next().await {
            let mailbox = item?;
            if mailbox.attributes().iter().any(is_bin) {
                bin = Some(mailboxes::unescape(mailbox.name()));
            }
        }
        Ok(bin)
    }

    /// Looks for a message in the selected mailbox by its `Message-ID`.
    ///
    /// **What this returns is deleted for good, out of the user's own bin.** `SEARCH HEADER` finds
    /// every message whose header *contains* the text, and with an empty text every message that
    /// has one. So nothing is searched for without a name, and what is found is only a list of
    /// messages to look at: each has to have this very `Message-ID`.
    async fn called(&mut self, name: &str) -> Result<Vec<u32>, SyncError> {
        if name.is_empty() {
            return Ok(Vec::new());
        }

        let quoted = name.replace('\\', "\\\\").replace('"', "\\\"");
        let mut candidates: Vec<u32> = self
            .session
            .uid_search(format!("HEADER Message-ID \"{quoted}\""))
            .await?
            .into_iter()
            .collect();
        candidates.sort_unstable();
        // One copy has one name. Hundreds of candidates mean that the name is no name.
        candidates.truncate(LOOKED_AT as usize);
        if candidates.is_empty() {
            return Ok(Vec::new());
        }

        let set: Vec<String> = candidates.iter().map(u32::to_string).collect();
        let stream = self
            .session
            .uid_fetch(set.join(","), "(UID ENVELOPE)")
            .await?;
        those_called(name, stream).await
    }

    /// Looks for it among the newest messages of the selected mailbox.
    async fn newest_called(&mut self, name: &str, held: u32) -> Result<Vec<u32>, SyncError> {
        if held == 0 {
            return Ok(Vec::new());
        }
        // To the end, whatever has come since the mailbox was selected.
        let from = held.saturating_sub(LOOKED_AT).max(1);
        let stream = self
            .session
            .fetch(format!("{from}:*"), "(UID ENVELOPE)")
            .await?;
        those_called(name, stream).await
    }

    /// Deletes as on Gmail, where that is another matter. For the tests: the rig is no Gmail.
    pub fn delete_through_the_bin(&mut self) {
        self.caps.gmail = true;
    }

    async fn delete_mailbox(&mut self) -> Result<(), SyncError> {
        let Some(path) = self.path() else {
            return Ok(());
        };
        // Whatever it is that somebody has put in here, it is not this app's to delete.
        if self.session.select(&path).await?.exists > 0 {
            return Ok(());
        }

        ops::leave_selected(&mut self.session).await;
        self.session.delete(&path).await?;
        self.listed.retain(|mailbox| mailbox.remote_path != path);
        Ok(())
    }
}

impl Place for SettingsMailbox {
    async fn read_all(&mut self) -> Result<Vec<Copy>, PlaceError> {
        self.read().await.map_err(sentence)
    }

    async fn add(&mut self, bytes: &[u8]) -> Result<String, PlaceError> {
        self.append(bytes).await.map_err(sentence)
    }

    async fn remove(&mut self, ids: &[String]) -> Result<(), PlaceError> {
        self.delete(ids).await.map_err(sentence)
    }

    async fn take_away(&mut self) -> Result<(), PlaceError> {
        self.delete_mailbox().await.map_err(sentence)
    }
}

/// The UIDs of the messages with exactly this `Message-ID`.
async fn those_called(
    name: &str,
    stream: impl futures::Stream<Item = async_imap::error::Result<async_imap::types::Fetch>>,
) -> Result<Vec<u32>, SyncError> {
    futures::pin_mut!(stream);

    let mut found = Vec::new();
    while let Some(item) = stream.next().await {
        let message = item?;
        let id = message
            .envelope()
            .and_then(|envelope| envelope.message_id.as_deref());
        if let Some(uid) = message.uid.filter(|_| is_called(id, name)) {
            found.push(uid);
        }
    }
    Ok(found)
}

/// A message without a `Message-ID` is called nothing, and so is a copy without one: the two are
/// not the same message.
fn is_called(id: Option<&[u8]>, name: &str) -> bool {
    !name.is_empty() && id == Some(name.as_bytes())
}

/// Whether an attribute of a mailbox is `\Trash` (RFC 6154), however the parser hands it over.
fn is_bin(attribute: &impl std::fmt::Debug) -> bool {
    let attribute = format!("{attribute:?}").to_ascii_lowercase();
    attribute.contains("trash")
}

fn sentence(error: SyncError) -> PlaceError {
    tracing::warn!(%error, "the settings mailbox could not be used");
    PlaceError(engine::describe(&error))
}

/* ---------------------------------------------------------------------------- the message */

const EXPLANATION: &str = "This message holds the settings of Halcyon, your mail app, so that your computers can share\r\n\
them. Halcyon put it here because you turned Sync on.\r\n\
\r\n\
Please leave it where it is. It is encrypted: nobody can read it without your recovery code,\r\n\
and there is no mail and no password in it.\r\n\
\r\n\
To remove it, turn Sync off in the settings of Halcyon.\r\n";

/// The file as a message. All of it is ASCII and every line is short, so that no server has a
/// reason to write it differently.
fn wrap_up(address: &str, name: &str, date: &str, bytes: &[u8]) -> String {
    let boundary = format!("halcyon-{}", new_id());
    let encoded = STANDARD.encode(bytes);

    let mut lines = String::with_capacity(encoded.len() + encoded.len() / 38 + 1024);
    for line in encoded.as_bytes().chunks(76) {
        lines.push_str(std::str::from_utf8(line).unwrap_or_default());
        lines.push_str("\r\n");
    }

    format!(
        "From: Halcyon <{address}>\r\n\
         To: <{address}>\r\n\
         Subject: Halcyon settings\r\n\
         Date: {date}\r\n\
         Message-ID: {name}\r\n\
         MIME-Version: 1.0\r\n\
         Content-Type: multipart/mixed; boundary=\"{boundary}\"\r\n\
         \r\n\
         --{boundary}\r\n\
         Content-Type: text/plain; charset=us-ascii\r\n\
         \r\n\
         {EXPLANATION}\r\n\
         --{boundary}\r\n\
         Content-Type: application/octet-stream; name=\"{FILE_NAME}\"\r\n\
         Content-Disposition: attachment; filename=\"{FILE_NAME}\"\r\n\
         Content-Transfer-Encoding: base64\r\n\
         \r\n\
         {lines}\
         --{boundary}--\r\n"
    )
}

/// The `Message-ID` and the file of a message that has one. By its ending, whatever its name.
fn take_out(raw: &[u8]) -> Option<(String, Vec<u8>)> {
    fn attached(part: &mailparse::ParsedMail<'_>) -> Option<Vec<u8>> {
        let disposition = part.get_content_disposition();
        let is_it = disposition
            .params
            .get("filename")
            .or_else(|| part.ctype.params.get("name"))
            .is_some_and(|name| name.trim().to_ascii_lowercase().ends_with(FILE_ENDING));

        if is_it {
            return part.get_body_raw().ok();
        }
        part.subparts.iter().find_map(attached)
    }

    let message = mailparse::parse_mail(raw).ok()?;
    let bytes = attached(&message)?;
    let name = message
        .headers
        .iter()
        .find(|header| header.get_key().eq_ignore_ascii_case("Message-ID"))
        .map(|header| header.get_value().trim().to_string())
        .unwrap_or_default();

    Some((name, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_comes_out_of_the_message_as_it_went_in() {
        let bytes: Vec<u8> = (0..5_000u32).map(|number| (number % 251) as u8).collect();
        let message = wrap_up(
            "me@example.org",
            "<1@halcyon.invalid>",
            "Tue, 29 Dec 2026 10:00:00 +0000",
            &bytes,
        );

        assert!(message.is_ascii());
        assert!(message.split("\r\n").all(|line| line.len() <= 98));
        assert!(!message.replace("\r\n", "").contains(['\r', '\n']));

        assert_eq!(
            take_out(message.as_bytes()),
            Some(("<1@halcyon.invalid>".into(), bytes))
        );
    }

    #[test]
    fn the_file_is_found_by_its_ending_whatever_else_there_is() {
        let message = |name: &str| {
            format!(
                "Message-ID: <a@b>\r\nContent-Type: multipart/mixed; boundary=x\r\n\r\n\
                 --x\r\nContent-Type: text/plain\r\n\r\nHello\r\n\
                 --x\r\nContent-Type: multipart/mixed; boundary=y\r\n\r\n\
                 --y\r\nContent-Type: application/octet-stream\r\n\
                 Content-Disposition: attachment; filename=\"{name}\"\r\n\
                 Content-Transfer-Encoding: base64\r\n\r\naGk=\r\n--y--\r\n--x--\r\n"
            )
        };

        assert_eq!(
            take_out(message("Meine Einstellungen.HalcyonSettings").as_bytes()),
            Some(("<a@b>".into(), b"hi".to_vec()))
        );
        assert_eq!(take_out(message("holiday.jpg").as_bytes()), None);
        assert_eq!(take_out(b"Subject: Hello\r\n\r\nJust a letter\r\n"), None);
        assert_eq!(take_out(b""), None);
    }

    #[test]
    fn only_the_very_message_is_deleted_out_of_the_users_bin() {
        let name = "<1@halcyon.invalid>";
        assert!(is_called(Some(name.as_bytes()), name));

        // What SEARCH would have found for each of these is the whole bin.
        for (id, name) in [
            (Some(&b"<holiday@example.org>"[..]), ""),
            (Some(b""), ""),
            (None, ""),
            (Some(b"<holiday@example.org>"), "@"),
            (Some(b"<11@halcyon.invalid>"), "1@halcyon.invalid>"),
        ] {
            assert!(!is_called(id, name), "{name}");
        }
    }

    #[test]
    fn the_mailbox_is_known_by_its_name_without_its_parents() {
        let mailbox = |path: &str, delimiter: &str| Discovered {
            remote_path: path.into(),
            display_name: mailboxes::display_name(path, Some(delimiter)),
            delimiter: Some(delimiter.into()),
            role: None,
            declared: false,
            selectable: true,
        };

        assert!(is_settings_mailbox(&mailbox("Halcyon Settings", "/")));
        assert!(is_settings_mailbox(&mailbox("INBOX.Halcyon Settings", ".")));
        assert!(!is_settings_mailbox(&mailbox("Halcyon Settings/Old", "/")));
        assert!(!is_settings_mailbox(&mailbox("My Halcyon Settings", "/")));
    }
}
