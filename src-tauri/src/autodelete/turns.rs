//! Which of the user's computers runs. docs/settings-format.md, "Taking turns".
//!
//! Only decisions, made from what is known and changing nothing, so that both sides of every one
//! can be tried by itself. The Mac app decides by the same page.

use std::collections::{HashMap, HashSet};

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::carry::items::whole_number;

use super::schedule::{forgotten, oldest_anywhere, HOUR, MINUTE};

/// How long the one with the job may be late before another takes it.
const PATIENCE: i64 = 10 * MINUTE;
/// And how long it must not have been heard of. It says so at least once an hour.
const SILENCE: i64 = 70 * MINUTE;
/// How long after being switched on a computer takes no job from anybody.
const NEWCOMER: i64 = 30 * MINUTE;
/// A clock may be wrong by this much.
const AHEAD: i64 = 10 * MINUTE;
/// How old an exchange may be that a run relies on.
pub const FRESH: i64 = 5 * MINUTE;
/// How often one that has to wait for Sync tries it.
pub const TRY_AGAIN: i64 = 10 * MINUTE;
/// With mail of any age there is no end to what could come back.
const MOST: usize = 1_000;

/// One message that no computer is to clear, so that all of them know it again: it was moved once, or
/// the user wants to be reminded of it. Hashes: what is in the
/// settings is no copy of anybody's mail.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Mark {
    pub id: Option<String>,
    pub from: String,
    pub subject: String,
    /// `INTERNALDATE`, in seconds.
    pub date: i64,
}

impl Mark {
    pub fn of(message_id: Option<&str>, from: &str, subject: &str, date: i64) -> Self {
        Self {
            id: message_id
                .map(crate::sync::drafts::bare)
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .map(hash),
            from: hash(&from.trim().to_lowercase()),
            subject: hash(&folded(subject)),
            date,
        }
    }

    fn read(value: &Value) -> Option<Self> {
        let text = |name: &str| value.get(name)?.as_str().map(str::to_string);
        Some(Self {
            id: text("id"),
            from: text("from")?,
            subject: text("subject")?,
            date: value.get("date").and_then(whole_number)?,
        })
    }

    fn write(&self) -> Value {
        json!({ "id": self.id, "from": self.from, "subject": self.subject, "date": self.date })
    }

    /// Newest first, and the same order everywhere.
    fn order(&self) -> impl Ord {
        (
            std::cmp::Reverse(self.date),
            self.id.clone(),
            self.from.clone(),
            self.subject.clone(),
        )
    }
}

/// The first 16 hex digits of the SHA-256.
fn hash(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .take(8)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Spaces, tabs and line ends, and no other white space: the two apps are written in languages
/// that do not agree on what else is.
fn folded(text: &str) -> String {
    text.split([' ', '\t', '\r', '\n'])
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Messages that were moved once, for telling whether one that is here is one of them.
#[derive(Debug, Default)]
pub struct Moved {
    by_id: HashMap<String, Vec<Mark>>,
    without: HashSet<Mark>,
}

impl Moved {
    pub fn new(marks: impl IntoIterator<Item = Mark>) -> Self {
        let mut moved = Self::default();
        for mark in marks {
            match &mark.id {
                Some(id) => moved.by_id.entry(id.clone()).or_default().push(mark),
                None => {
                    moved.without.insert(mark);
                }
            }
        }
        moved
    }

    /// The same id is not enough: some senders put one on everything they send.
    pub fn has(&self, mark: &Mark) -> bool {
        match &mark.id {
            Some(id) => self.by_id.get(id).is_some_and(|known| {
                known
                    .iter()
                    .any(|known| known.subject == mark.subject || known.date == mark.date)
            }),
            None => self.without.contains(mark),
        }
    }
}

/// The item `cleaned/<address>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cleaned {
    /// When the last good run began, in milliseconds. 0 where nobody has run, and only said what was
    /// moved.
    pub at: i64,
    /// Who ran.
    pub device: String,
    pub moved: Vec<Mark>,
}

impl Cleaned {
    pub fn read(value: &Value) -> Option<Self> {
        Some(Self {
            at: value.get("at").and_then(whole_number)?,
            device: value.get("device")?.as_str()?.to_string(),
            moved: value
                .get("moved")
                .and_then(Value::as_array)
                .map(|marks| marks.iter().filter_map(Mark::read).collect())
                .unwrap_or_default(),
        })
    }

    pub fn write(&self) -> Value {
        json!({
            "at": self.at,
            "device": self.device,
            "moved": self.moved.iter().map(Mark::write).collect::<Vec<_>>(),
        })
    }
}

/// What is known of one account when a decision is due.
#[derive(Debug, Clone)]
pub struct Standing<'a> {
    pub me: &'a str,
    /// The other computers with Auto-Delete on for this account.
    pub others: &'a [String],
    pub cleaned: Option<&'a Cleaned>,
    /// When the last good run on this computer began.
    pub own_last: Option<i64>,
    pub switched_on: i64,
    pub now: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Turn {
    /// This computer has the job.
    Mine,
    /// It is another's, and that one has not been heard of.
    TakeOver,
    /// Another does it.
    Theirs,
}

impl Standing<'_> {
    pub fn is_alone(&self) -> bool {
        self.others.is_empty()
    }

    /// What the item says, unless it is from a clock that is ahead.
    pub fn believed(&self) -> Option<&Cleaned> {
        self.cleaned
            .filter(|cleaned| cleaned.at <= self.now + AHEAD)
    }

    /// The same, where it is about a run.
    pub fn said_run(&self) -> Option<&Cleaned> {
        self.believed().filter(|cleaned| cleaned.at > 0)
    }

    /// The last good run on any computer.
    pub fn last_run(&self) -> Option<i64> {
        self.said_run().map(|cleaned| cleaned.at).max(self.own_last)
    }

    /// Who has the job, if that one still does it at all.
    pub fn holder(&self) -> Option<&str> {
        self.said_run()
            .map(|cleaned| cleaned.device.as_str())
            .filter(|device| *device == self.me || self.others.iter().any(|other| other == device))
    }

    /// Whose turn it is, for a run that is `due` by now.
    pub fn turn(&self, due: i64) -> Turn {
        if self.is_alone() || self.holder() == Some(self.me) {
            return Turn::Mine;
        }

        let late = self.now - due;
        let is_new = self.now - self.switched_on < NEWCOMER;
        let is_free = if self.holder().is_some() {
            late >= PATIENCE
                && self
                    .said_run()
                    .is_none_or(|cleaned| self.now - cleaned.at >= SILENCE)
        } else {
            // Nobody has it. Not both at once.
            let is_first = self.others.iter().all(|other| self.me < other.as_str());
            late >= if is_first { PATIENCE } else { 2 * PATIENCE }
        };

        if is_free && !is_new {
            Turn::TakeOver
        } else {
            Turn::Theirs
        }
    }

    /// Whether this computer, alone until now, has to say when it last ran. The others know nothing
    /// of it, and nothing of what the user has taken back since.
    pub fn has_to_speak_up(&self) -> bool {
        !self.is_alone()
            && self.own_last.is_some_and(|last| {
                self.said_run()
                    .is_none_or(|cleaned| last - cleaned.at > HOUR)
            })
    }

    /// Whether a run that moved `moved` messages is worth a message in the settings mailbox. `next`
    /// is when the next one is due.
    pub fn is_worth_saying(&self, moved: usize, next: Option<i64>) -> bool {
        if self.is_alone() {
            return false;
        }

        moved > 0
            || self.holder() != Some(self.me)
            || self
                .said_run()
                .is_none_or(|cleaned| next.is_none_or(|next| next - cleaned.at > HOUR))
    }

    /// What to say after a run here that began `at`, or about an earlier one.
    pub fn after_a_run(&self, at: i64, own: &[Mark], hours: Option<i64>) -> Cleaned {
        let theirs = self.cleaned.map(|cleaned| cleaned.moved.as_slice());
        Cleaned {
            at,
            device: self.me.to_string(),
            moved: together(theirs.unwrap_or_default(), own, hours, at, self.now),
        }
    }

    /// What to say after a run the user asked for where Auto-Delete is off: only what it moved. It
    /// looked no further back than usual, so the one with the job must not take the time of it for
    /// its own last run, and it goes on having the job. `None` when there is nothing to say.
    pub fn after_a_run_aside(&self, own: &[Mark], hours: Option<i64>) -> Option<Cleaned> {
        if self.is_alone() {
            return None;
        }
        if self.cleaned.is_some() {
            return self.completed(own, hours);
        }

        let moved = together(&[], own, hours, 0, self.now);
        (!moved.is_empty()).then(|| Cleaned {
            at: 0,
            device: self.me.to_string(),
            moved,
        })
    }

    /// The item with what this computer has moved and the item does not say. `None` when there is
    /// nothing to add: two that wrote at the same moment leave only one of the two behind.
    pub fn completed(&self, own: &[Mark], hours: Option<i64>) -> Option<Cleaned> {
        let cleaned = self.cleaned.filter(|_| !self.is_alone())?;
        let moved = together(&cleaned.moved, own, hours, cleaned.at, self.now);
        let known: HashSet<&Mark> = cleaned.moved.iter().collect();

        moved
            .iter()
            .any(|mark| !known.contains(mark))
            .then(|| Cleaned {
                moved: moved.clone(),
                ..cleaned.clone()
            })
    }
}

/// Both lists in one. What is added is newer than what is left out, by a day, or two computers
/// whose clocks differ a little would add and leave out the same entry by turns.
fn together(theirs: &[Mark], own: &[Mark], hours: Option<i64>, at: i64, now: i64) -> Vec<Mark> {
    let oldest = oldest_anywhere(hours, at, now);
    let is_from = |mark: &Mark, since: Option<i64>| {
        since.is_none_or(|since| mark.date.saturating_mul(1_000) >= since)
    };

    let mut seen = HashSet::new();
    let mut all: Vec<Mark> = theirs
        .iter()
        .filter(|mark| is_from(mark, oldest.map(forgotten)))
        .chain(own.iter().filter(|mark| is_from(mark, oldest)))
        .filter(|mark| seen.insert((*mark).clone()))
        .cloned()
        .collect();

    all.sort_by_cached_key(Mark::order);
    if hours.is_none() {
        all.truncate(MOST);
    }
    all
}

#[cfg(test)]
#[path = "turns_tests.rs"]
mod tests;
