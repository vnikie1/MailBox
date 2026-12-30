//! What the watcher has not been told: the Inbox as the server has it, against the Inbox here.
//!
//! IDLE reports what changes from the moment it begins, and nothing before that. So mail that came
//! while the line was down, or in the moment between a sync and the wait, was announced to nobody:
//! it stood on the server until the next change in the Inbox or the five-minute refresh. The
//! server's answer to SELECT has all it takes to notice, and it is there every time a wait begins.

use async_imap::imap_proto::Response;
use async_imap::types::UnsolicitedResponse;
use rusqlite::OptionalExtension as _;

use crate::db::{Db, DbError};

use super::fetch::Selected;

/// The Inbox as the server's answer to SELECT describes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct There {
    uid_validity: u32,
    uid_next: u32,
    exists: u32,
    modseq: Option<u64>,
}

impl From<&Selected> for There {
    fn from(selected: &Selected) -> Self {
        Self {
            uid_validity: selected.uid_validity,
            uid_next: selected.uid_next,
            exists: selected.exists,
            modseq: selected.highest_modseq,
        }
    }
}

/// The Inbox as the last sync left it here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Here {
    pub(crate) mailbox_id: i64,
    uid_validity: Option<u32>,
    uid_next: Option<u32>,
    modseq: Option<u64>,
    /// Messages with a number of the server's.
    held: u32,
}

/// Reads [`Here`]. `None` for an account whose folders have not been listed yet.
pub(crate) async fn here(db: &Db, account_id: i64) -> Result<Option<Here>, DbError> {
    db.read(move |conn| {
        Ok(conn
            .query_row(
                "SELECT id, uid_validity, uid_next, highest_modseq,
                        (SELECT COUNT(*) FROM message WHERE mailbox_id = mailbox.id AND uid > 0)
                   FROM mailbox
                  WHERE account_id = ?1 AND UPPER(remote_path) = 'INBOX'",
                [account_id],
                |row| {
                    Ok(Here {
                        mailbox_id: row.get(0)?,
                        uid_validity: row.get(1)?,
                        uid_next: row.get(2)?,
                        modseq: row.get::<_, Option<i64>>(3)?.map(|value| value as u64),
                        held: row.get(4)?,
                    })
                },
            )
            .optional()?)
    })
    .await
}

/// What there is to catch up on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Missed {
    Nothing,
    /// Only the server's count of changes has moved on: a message was read or flagged elsewhere.
    /// Or not even that. Gmail has one such count for the whole account, so anything in any label
    /// moves it. Reading this mailbox (its id) is enough, and costs little when it was nothing.
    Marks(i64),
    /// Mail has come or gone, which is what a notice from the server would have said.
    Mail,
}

pub(crate) fn missed(there: &There, here: Option<&Here>) -> Missed {
    // Never read: nothing to compare with, and everything to read.
    let Some(here) = here else {
        return Missed::Mail;
    };
    let (Some(validity), Some(uid_next)) = (here.uid_validity, here.uid_next) else {
        return Missed::Mail;
    };

    if there.uid_validity != 0 && there.uid_validity != validity {
        return Missed::Mail;
    }

    // Some servers do not say, which reads as 0.
    if there.uid_next > uid_next {
        return Missed::Mail;
    }

    // Read again since the server was asked, so what it said then is old news. What has happened
    // after it is announced: see `is_news`.
    if there.uid_next != 0 && there.uid_next < uid_next {
        return Missed::Nothing;
    }

    // The Inbox is held whole, so a different count is mail that went, or a first download that
    // was cut off.
    if there.exists != here.held {
        return Missed::Mail;
    }

    match (there.modseq, here.modseq) {
        (Some(there), Some(known)) if there > known => Missed::Marks(here.mailbox_id),
        _ => Missed::Nothing,
    }
}

/// Whether something the server said before the wait had begun means that the Inbox has changed.
///
/// It says such things with the next answer it gives, and that may be the one that begins the wait.
/// async-imap puts them aside instead of reporting them, and the server does not say them twice.
pub(crate) fn is_news(notice: &UnsolicitedResponse, there: &There) -> bool {
    match notice {
        // Not every EXISTS is news: a server may repeat the count it has given already.
        UnsolicitedResponse::Exists(count) => *count != there.exists,
        UnsolicitedResponse::Expunge(_) => true,
        UnsolicitedResponse::Other(data) => matches!(
            data.parsed(),
            Response::Fetch(..) | Response::Vanished { .. }
        ),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const THERE: There = There {
        uid_validity: 7,
        uid_next: 100,
        exists: 40,
        modseq: Some(5_000),
    };
    const HERE: Here = Here {
        mailbox_id: 3,
        uid_validity: Some(7),
        uid_next: Some(100),
        modseq: Some(5_000),
        held: 40,
    };

    #[test]
    fn an_inbox_that_is_the_same_on_both_sides_asks_for_nothing() {
        assert_eq!(missed(&THERE, Some(&HERE)), Missed::Nothing);
    }

    #[test]
    fn mail_that_came_is_noticed() {
        let there = There {
            uid_next: 101,
            exists: 41,
            ..THERE
        };
        assert_eq!(missed(&there, Some(&HERE)), Missed::Mail);

        // One came and another went: the count alone would not tell.
        let there = There {
            uid_next: 101,
            ..THERE
        };
        assert_eq!(missed(&there, Some(&HERE)), Missed::Mail);
    }

    #[test]
    fn mail_that_went_is_noticed_and_no_number_tells_of_it() {
        let there = There {
            exists: 39,
            ..THERE
        };
        assert_eq!(missed(&there, Some(&HERE)), Missed::Mail);

        // On a server that has no count of changes just the same.
        let there = There {
            exists: 39,
            modseq: None,
            ..THERE
        };
        assert_eq!(missed(&there, Some(&HERE)), Missed::Mail);
    }

    #[test]
    fn a_count_of_changes_that_moved_on_reads_the_inbox_and_no_more() {
        // On Gmail this is any change in any label.
        let there = There {
            modseq: Some(5_001),
            ..THERE
        };
        assert_eq!(missed(&there, Some(&HERE)), Missed::Marks(3));
    }

    #[test]
    fn an_inbox_read_again_since_the_server_was_asked_is_not_behind() {
        // The app has just been opened: the wait and the first sync begin together, and the sync
        // is done by the time anybody compares.
        let here = Here {
            uid_next: Some(102),
            modseq: Some(5_010),
            held: 42,
            ..HERE
        };
        assert_eq!(missed(&THERE, Some(&here)), Missed::Nothing);
    }

    #[test]
    fn an_inbox_never_read_or_numbered_anew_is_read() {
        assert_eq!(missed(&THERE, None), Missed::Mail);

        let here = Here {
            uid_validity: None,
            uid_next: None,
            modseq: None,
            held: 0,
            ..HERE
        };
        assert_eq!(missed(&THERE, Some(&here)), Missed::Mail);

        let there = There {
            uid_validity: 8,
            ..THERE
        };
        assert_eq!(missed(&there, Some(&HERE)), Missed::Mail);
    }

    #[test]
    fn what_a_server_does_not_say_is_not_taken_for_a_change() {
        let there = There {
            uid_validity: 0,
            uid_next: 0,
            modseq: None,
            ..THERE
        };
        assert_eq!(missed(&there, Some(&HERE)), Missed::Nothing);
    }

    #[test]
    fn a_count_said_twice_is_no_news_and_a_new_one_is() {
        assert!(!is_news(&UnsolicitedResponse::Exists(40), &THERE));
        assert!(is_news(&UnsolicitedResponse::Exists(41), &THERE));
        assert!(is_news(&UnsolicitedResponse::Expunge(12), &THERE));
        assert!(!is_news(&UnsolicitedResponse::Recent(1), &THERE));
    }
}
