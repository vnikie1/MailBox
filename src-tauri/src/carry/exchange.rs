//! Keeping the file in a place that several computers write to, none of which knows when the
//! others do. docs/settings-format.md, "Keeping it in a place".
//!
//! Nothing there is ever changed. A new copy is added and read back, and only then are the old
//! ones removed: those this computer has read, and no others. So there is a whole copy there at
//! every moment, and one that somebody else has just added is never lost.
//!
//! What a place is, and what this computer is, are traits, because everything that matters here
//! is about what happens when a step fails, comes late or happens twice. The tests do all of that
//! to a made-up place with made-up computers.

use std::future::Future;

use crate::db::DbError;

use super::here::Computer;
use super::items::{self, ContentsError, Item, Items, Key as ItemKey};
use super::join::{Difference, Side};
use super::ledger::Looked;
use super::locked::{Key, Lock, LockError, LockedFile, Opener, RecoveryCode};

#[derive(Debug, thiserror::Error)]
pub enum Trouble {
    /// Nothing was written.
    #[error("the settings were written by a newer version of Halcyon")]
    Newer,

    /// There is a copy the code does not open: another computer has made a new one. Nothing was
    /// written.
    #[error("the settings are locked with another recovery code")]
    OtherCode,

    /// The code that was typed opens nothing there.
    #[error("the recovery code opens nothing there")]
    WrongCode,

    /// Sync was to be turned on where there are settings already.
    #[error("there are settings there already")]
    AlreadyThere,

    /// What was added has not turned up. The old copies are still there.
    #[error("the new copy cannot be seen yet")]
    NotSeenYet,

    /// What was added came back as something else, and was removed.
    #[error("the new copy did not arrive as it was sent")]
    Garbled,

    #[error("{0}")]
    Place(#[from] PlaceError),

    #[error(transparent)]
    Ledger(#[from] DbError),

    #[error(transparent)]
    Lock(#[from] LockError),

    #[error("the recovery code could not be saved on this computer")]
    NotSaved,
}

/// Why a place could not be reached, as a sentence for the user.
#[derive(Debug, Clone, thiserror::Error)]
#[error("{0}")]
pub struct PlaceError(pub String);

/// One file in a place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Copy {
    /// What it is removed by.
    pub id: String,
    /// What [`Place::add`] called it, if it was added that way.
    pub name: String,
    pub bytes: Vec<u8>,
}

/// Where the file is kept.
pub trait Place: Send {
    /// Every settings file there, in an order that is the same for every computer.
    fn read_all(&mut self) -> impl Future<Output = Result<Vec<Copy>, PlaceError>> + Send;

    /// Adds a file, and says what it is called.
    fn add(&mut self, bytes: &[u8]) -> impl Future<Output = Result<String, PlaceError>> + Send;

    fn remove(&mut self, ids: &[String]) -> impl Future<Output = Result<(), PlaceError>> + Send;

    /// Takes the place itself away, if there is nothing left in it.
    fn take_away(&mut self) -> impl Future<Output = Result<(), PlaceError>> + Send;
}

/// This computer: its ledger, and where it keeps its codes.
pub trait Home: Send {
    fn me(&self) -> &Computer;
    /// In milliseconds since 1970.
    fn now(&self) -> i64;
    /// Takes in what each of the copies says. One by one: of two that were written at the same
    /// moment, the one that is not right has something to say too.
    fn look(&mut self, heard: Vec<Items>) -> impl Future<Output = Result<Looked, DbError>> + Send;
    fn join(
        &mut self,
        theirs: Vec<Items>,
        side: Side,
    ) -> impl Future<Output = Result<Looked, DbError>> + Send;
    fn compare(
        &mut self,
        theirs: Items,
    ) -> impl Future<Output = Result<Vec<Difference>, DbError>> + Send;
    /// Whether that worked. `None` forgets them.
    fn save(&mut self, codes: Option<&Codes>) -> bool;
}

/// The code in use, and the one before it for as long as a copy may turn up under that.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Codes {
    pub current: RecoveryCode,
    pub before: Option<RecoveryCode>,
}

/// The keys that have been made, since making one takes a good part of a second.
#[derive(Debug, Clone)]
pub struct Keys {
    made: Vec<(RecoveryCode, Key)>,
    /// What a new key is made with. Only the tests have another number here.
    rounds: u32,
}

impl Default for Keys {
    fn default() -> Self {
        Self {
            made: Vec::new(),
            rounds: super::locked::ROUNDS,
        }
    }
}

impl Keys {
    #[cfg(test)]
    pub(super) fn rounds(&self) -> u32 {
        self.rounds
    }

    /// As few rounds as a file may have: the tests make hundreds of these.
    #[cfg(test)]
    fn quick() -> Self {
        Self {
            made: Vec::new(),
            rounds: 100_000,
        }
    }

    fn for_file(&mut self, code: &RecoveryCode, file: &LockedFile) -> Result<Key, LockError> {
        if let Some((_, key)) = self
            .made
            .iter()
            .find(|(made_from, key)| made_from == code && key.fits(file))
        {
            return Ok(key.clone());
        }

        let key = Key::for_file(&Opener::Code(code.clone()), file)?;
        self.made.push((code.clone(), key.clone()));
        Ok(key)
    }

    /// The key to write with where there is no copy to take the salt from.
    fn any(&mut self, code: &RecoveryCode) -> Result<Key, LockError> {
        if let Some((_, key)) = self.made.iter().find(|(made_from, _)| made_from == code) {
            return Ok(key.clone());
        }

        let key = Key::with_rounds(&Opener::Code(code.clone()), self.rounds)?;
        self.made.push((code.clone(), key.clone()));
        Ok(key)
    }
}

/// What a round came to.
#[derive(Debug)]
pub struct Round {
    pub looked: Looked,
    /// Whether a new copy had to be added.
    pub wrote: bool,
}

/* ------------------------------------------------------------------------- what is there */

struct Opened {
    id: String,
    items: Items,
    key: Key,
    /// Which of the codes it opened with, by its place among them.
    code: usize,
}

/// A place, read and sorted out. What is no settings file, or is a backup somebody has put
/// there, is not in it and is left alone.
struct Found {
    opened: Vec<Opened>,
    /// Locked with one of the codes, and broken.
    damaged: Vec<String>,
    /// Locked with a code this computer does not have.
    foreign: Vec<String>,
    /// Locked with some code, and too broken for any to be tried. Left alone, except by somebody
    /// who starts afresh or takes the copy away: the next to join would stumble over it.
    broken: Vec<String>,
}

impl Found {
    async fn read<P: Place>(
        place: &mut P,
        codes: &[&RecoveryCode],
        keys: &mut Keys,
    ) -> Result<Self, Trouble> {
        Self::sort_out(place.read_all().await?, codes, keys)
    }

    fn sort_out(
        copies: Vec<Copy>,
        codes: &[&RecoveryCode],
        keys: &mut Keys,
    ) -> Result<Self, Trouble> {
        let mut files = Vec::new();
        let mut broken = Vec::new();
        for copy in copies {
            // Somebody has put a backup of theirs there. Whatever state it is in, and whatever
            // version wrote it, it is not one of the copies.
            let lock = LockedFile::claimed_lock(&copy.bytes);
            if lock == Some(Lock::Password) {
                continue;
            }

            match LockedFile::read(&copy.bytes) {
                Ok(file) => files.push((copy.id, file)),
                Err(LockError::Newer) => return Err(Trouble::Newer),
                Err(LockError::Damaged) if lock == Some(Lock::Code) => broken.push(copy.id),
                Err(_) => {}
            }
        }

        let mut found = Self {
            broken,
            opened: Vec::new(),
            damaged: Vec::new(),
            foreign: Vec::new(),
        };
        let mut shut = Vec::new();

        'files: for (id, file) in files {
            for (code, secret) in codes.iter().enumerate() {
                let Ok(key) = keys.for_file(secret, &file) else {
                    continue;
                };
                let Ok(contents) = key.open(&file) else {
                    continue;
                };

                match items::read(&contents) {
                    Ok(items) => found.opened.push(Opened {
                        id,
                        items,
                        key,
                        code,
                    }),
                    Err(ContentsError::Newer) => return Err(Trouble::Newer),
                    Err(ContentsError::Damaged) => found.damaged.push(id),
                }
                continue 'files;
            }
            shut.push((id, file));
        }

        // A salt belongs to one code. So one that does not open, with the salt of one that does,
        // is under the same code and broken.
        for (id, file) in shut {
            if found.opened.iter().any(|copy| copy.key.fits(&file)) {
                found.damaged.push(id);
            } else {
                found.foreign.push(id);
            }
        }

        Ok(found)
    }

    /// What each copy under these codes says.
    fn heard(&self, of: impl Fn(usize) -> bool) -> Vec<Items> {
        self.opened
            .iter()
            .filter(|copy| of(copy.code))
            .map(|copy| copy.items.clone())
            .collect()
    }

    fn key_of(&self, code: usize) -> Option<Key> {
        self.opened
            .iter()
            .find(|copy| copy.code == code)
            .map(|copy| copy.key.clone())
    }

    /// Everything this computer has read, which is what it may remove.
    fn ids(&self) -> Vec<String> {
        self.opened
            .iter()
            .map(|copy| copy.id.clone())
            .chain(self.damaged.iter().cloned())
            .collect()
    }

    fn is_empty(&self) -> bool {
        self.opened.is_empty()
            && self.damaged.is_empty()
            && self.foreign.is_empty()
            && self.broken.is_empty()
    }
}

/// Makes the place say `items` under `key`, and removes what was read there before.
///
/// Returns whether a copy had to be added.
async fn publish<P: Place>(
    place: &mut P,
    found: &Found,
    code: usize,
    key: &Key,
    items: &Items,
) -> Result<bool, Trouble> {
    let contents = items::write(items);

    // The first of those that say it already. Every computer sees them in the same order, so two
    // that tidy up at the same moment keep the same one.
    let kept = found
        .opened
        .iter()
        .find(|copy| copy.code == code && items::write(&copy.items) == contents)
        .map(|copy| copy.id.clone());

    let wrote = kept.is_none();
    if wrote {
        add(place, key, &contents).await?;
    }

    let old: Vec<String> = found
        .ids()
        .into_iter()
        .filter(|id| Some(id) != kept.as_ref())
        .collect();
    if !old.is_empty() {
        place.remove(&old).await?;
    }

    Ok(wrote)
}

/// Adds a copy and reads it back. Returns everything that is there then, and which one is ours.
async fn add<P: Place>(
    place: &mut P,
    key: &Key,
    contents: &[u8],
) -> Result<(Vec<Copy>, String), Trouble> {
    let bytes = key.seal(contents)?.to_bytes();
    let name = place.add(&bytes).await?;

    let copies = place.read_all().await?;
    let Some(ours) = copies.iter().find(|copy| copy.name == name) else {
        return Err(Trouble::NotSeenYet);
    };

    if ours.bytes != bytes {
        let id = ours.id.clone();
        place.remove(&[id]).await?;
        return Err(Trouble::Garbled);
    }

    let id = ours.id.clone();
    Ok((copies, id))
}

/* ----------------------------------------------------------------------- what can be done */

/// Hears what the others have changed, and tells them what this computer has.
pub async fn round<H: Home, P: Place>(
    home: &mut H,
    place: &mut P,
    codes: &mut Codes,
    keys: &mut Keys,
) -> Result<Round, Trouble> {
    let secrets: Vec<&RecoveryCode> = std::iter::once(&codes.current)
        .chain(codes.before.as_ref())
        .collect();
    let found = Found::read(place, &secrets, keys).await?;
    if !found.foreign.is_empty() {
        return Err(Trouble::OtherCode);
    }

    let looked = home.look(found.heard(|_| true)).await?;
    let key = match found.key_of(0) {
        Some(key) => key,
        None => keys.any(&codes.current)?,
    };
    let wrote = publish(place, &found, 0, &key, &looked.items).await?;

    // Nothing under the code before this one, and this is a look after the one that changed it:
    // no computer is left that writes under that.
    if codes.before.is_some() && found.opened.iter().all(|copy| copy.code == 0) {
        let now = Codes {
            current: codes.current.clone(),
            before: None,
        };
        if home.save(Some(&now)) {
            *codes = now;
        }
    }

    Ok(Round { looked, wrote })
}

/// Turns Sync on where nobody has it yet, with a new code.
///
/// `replace` is for somebody who no longer has the code of what is there: it goes, once the new
/// copy is in its place. What a newer version wrote stays even then.
pub async fn start<H: Home, P: Place>(
    home: &mut H,
    place: &mut P,
    keys: &mut Keys,
    replace: bool,
) -> Result<Codes, Trouble> {
    let found = Found::read(place, &[], keys).await?;
    if !replace && !found.is_empty() {
        return Err(Trouble::AlreadyThere);
    }

    let codes = Codes {
        current: RecoveryCode::random(),
        before: None,
    };
    // Before anything is written, or a computer that stops here leaves a copy nobody can open.
    if !home.save(Some(&codes)) {
        return Err(Trouble::NotSaved);
    }

    let old = [found.foreign, found.broken].concat();
    let started = begin(home, place, keys, &codes, &old).await;
    if started.is_err() {
        home.save(None);
    }
    started.map(|()| codes)
}

async fn begin<H: Home, P: Place>(
    home: &mut H,
    place: &mut P,
    keys: &mut Keys,
    codes: &Codes,
    old: &[String],
) -> Result<(), Trouble> {
    let looked = home.look(Vec::new()).await?;
    let key = keys.any(&codes.current)?;
    let (copies, ours) = add(place, &key, &items::write(&looked.items)).await?;

    // Another computer has turned Sync on at the same moment. The first there stays, and the
    // other asks for its code.
    let first = copies
        .iter()
        .filter(|copy| !old.contains(&copy.id))
        .find(|copy| LockedFile::read(&copy.bytes).is_ok_and(|file| file.lock() == Lock::Code));
    if first.is_some_and(|copy| copy.id != ours) {
        place.remove(&[ours]).await?;
        return Err(Trouble::AlreadyThere);
    }

    if !old.is_empty() {
        place.remove(old).await?;
    }
    Ok(())
}

/// What the user has to be asked before [`enter`]. Changes nothing, here or there.
pub async fn peek<H: Home, P: Place>(
    home: &mut H,
    place: &mut P,
    typed: &RecoveryCode,
    keys: &mut Keys,
) -> Result<Vec<Difference>, Trouble> {
    let found = Found::read(place, &[typed], keys).await?;
    if found.opened.is_empty() {
        return Err(Trouble::WrongCode);
    }

    let theirs = items::together(&found.heard(|_| true));
    if knows(&theirs, home.me()) {
        return Ok(Vec::new());
    }
    Ok(home.compare(theirs).await?)
}

/// Lets this computer in with the code of the others.
///
/// `own` are the codes it has already, when Sync was on: with a code of its own, or with the one
/// the others have since changed.
pub async fn enter<H: Home, P: Place>(
    home: &mut H,
    place: &mut P,
    typed: &RecoveryCode,
    own: Option<&Codes>,
    side: Side,
    keys: &mut Keys,
) -> Result<(Codes, Looked), Trouble> {
    let mut secrets = vec![typed];
    if let Some(own) = own {
        secrets.extend(
            std::iter::once(&own.current)
                .chain(own.before.as_ref())
                .filter(|code| *code != typed),
        );
    }
    let found = Found::read(place, &secrets, keys).await?;

    // Even if our own opens everything. Two computers that took on each other's code would go on
    // doing so for ever.
    let Some(key) = found.key_of(0) else {
        return Err(Trouble::WrongCode);
    };

    // First what is under our own code, where others may have written too.
    let theirs = found.heard(|code| code == 0);
    home.look(found.heard(|code| code != 0)).await?;
    let looked = if knows(&items::together(&theirs), home.me()) {
        home.look(theirs).await?
    } else {
        home.join(theirs, side).await?
    };

    let codes = Codes {
        current: typed.clone(),
        before: own
            .map(|own| own.current.clone())
            .filter(|before| before != typed),
    };
    if !home.save(Some(&codes)) {
        return Err(Trouble::NotSaved);
    }

    match publish(place, &found, 0, &key, &looked.items).await {
        // It is in: the settings are here and the code is kept. The next round does the rest.
        Ok(_) | Err(Trouble::NotSeenYet | Trouble::Garbled | Trouble::Place(_)) => {
            Ok((codes, looked))
        }
        Err(other) => Err(other),
    }
}

/// Makes a new code, for the user to write down once this has worked.
///
/// The new one is saved before anything is written under it, with the old one beside it. Stopped
/// anywhere after that, this computer opens what is under either, and the next round finishes.
pub async fn new_code<H: Home, P: Place>(
    home: &mut H,
    place: &mut P,
    codes: &mut Codes,
    keys: &mut Keys,
) -> Result<Round, Trouble> {
    round(home, place, codes, keys).await?;

    let next = Codes {
        current: RecoveryCode::random(),
        before: Some(codes.current.clone()),
    };
    if !home.save(Some(&next)) {
        return Err(Trouble::NotSaved);
    }
    *codes = next;

    round(home, place, codes, keys).await
}

/// What to leave behind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Leaving {
    /// The copy, for the others or for another day.
    Copy,
    /// The copy if another computer still uses it, and otherwise nothing.
    CopyForOthers,
    /// Nothing.
    Nothing,
}

/// Leaves a place. Forgetting the codes is up to the caller, who may be going to another one.
pub async fn leave<H: Home, P: Place>(
    home: &mut H,
    place: &mut P,
    codes: &Codes,
    keys: &mut Keys,
    leaving: Leaving,
) -> Result<(), Trouble> {
    let secrets: Vec<&RecoveryCode> = std::iter::once(&codes.current)
        .chain(codes.before.as_ref())
        .collect();
    let found = Found::read(place, &secrets, keys).await?;

    let copies = found.heard(|_| true);
    let heard = items::together(&copies);
    let mut items = home.look(copies).await?.items;
    let me = home.me().clone();

    // Going by what is said there, and not by all this computer knows: it may have been let into
    // another place already, and the computers there have never been here.
    let used_by_others = heard.iter().any(|(name, item)| {
        !item.is_deleted()
            && matches!(ItemKey::read(name), Some(ItemKey::Device(id)) if id != me.id)
    });

    if leaving == Leaving::Nothing || (leaving == Leaving::CopyForOthers && !used_by_others) {
        let ids = [found.ids(), found.broken].concat();
        if !ids.is_empty() {
            place.remove(&ids).await?;
        }
        place.take_away().await?;
        return Ok(());
    }

    // Another computer has made a new code. Nothing is written where that has happened, so this
    // one goes without a word and stays on their list until somebody takes it off.
    if !found.foreign.is_empty() {
        return Ok(());
    }

    // Nor are the computers of another place to be brought here, where they would seem to be in
    // use for ever.
    items.retain(|name, _| {
        !matches!(ItemKey::read(name), Some(ItemKey::Device(_))) || heard.contains_key(name)
    });

    // Said in the copy and not in the ledger: this computer has not gone from itself.
    let device = ItemKey::Device(me.id.clone()).to_string();
    let gone = Item::stamped(None, home.now(), &me.id, items.get(&device));
    items.insert(device, gone);

    let key = match found.key_of(0) {
        Some(key) => key,
        None => keys.any(&codes.current)?,
    };
    add(place, &key, &items::write(&items)).await?;
    Ok(())
}

/// Whether these items know this computer: it has been there, and has not left.
fn knows(items: &Items, me: &Computer) -> bool {
    items
        .get(&ItemKey::Device(me.id.clone()).to_string())
        .is_some_and(|item| !item.is_deleted())
}

#[cfg(test)]
#[path = "exchange_tests.rs"]
mod tests;
