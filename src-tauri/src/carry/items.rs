//! What is inside the locked file: the items, what their keys mean, and which of two is right.
//! docs/settings-format.md, "What is inside" and "Merging".
//!
//! Nothing here knows the database or a mailbox. It is the part that has to give the same answer
//! on every computer, whatever order they hear of things in, so it is kept where that can be
//! tested by itself.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use serde_json::{Map, Value};

const FORMAT: &str = "halcyon-settings";
const VERSION: u64 = 1;

/// Every item by its key, understood or not.
pub type Items = BTreeMap<String, Item>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ContentsError {
    /// Not to be written over.
    #[error("the settings were written by a newer version of Halcyon")]
    Newer,

    #[error("the settings file does not hold settings")]
    Damaged,
}

/// One setting, as one computer left it.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    /// `None` once deleted. Such an item stays: the other computers have to hear of it.
    pub value: Option<Value>,
    /// Milliseconds since 1970.
    pub changed: i64,
    /// The id of the computer that changed it.
    pub by: String,
}

impl Item {
    /// A change made on this computer now.
    ///
    /// Later than what it replaces even when this computer's clock is behind, or it could not
    /// change anything that one with the right time has touched.
    pub fn stamped(value: Option<Value>, now: i64, by: &str, replaces: Option<&Item>) -> Self {
        let after = replaces.map_or(i64::MIN, |item| item.changed.saturating_add(1));

        Self {
            value,
            changed: now.max(after),
            by: by.to_string(),
        }
    }

    pub fn is_deleted(&self) -> bool {
        self.value.is_none()
    }

    /// Whether the two say the same, whoever said it and when.
    pub fn says_the_same(&self, other: &Item) -> bool {
        self.written() == other.written()
    }

    fn written(&self) -> String {
        self.value.as_ref().map_or_else(|| "null".into(), canonical)
    }

    /// The later is right; then the greater computer; then the greater value. The last two mean
    /// nothing, and are there so that every computer picks the same one.
    fn standing(&self, other: &Item) -> Ordering {
        self.changed
            .cmp(&other.changed)
            .then_with(|| self.by.cmp(&other.by))
            .then_with(|| self.written().cmp(&other.written()))
    }

    /// Whether the other of the two is the one that is right.
    pub fn gives_way_to(&self, other: &Item) -> bool {
        self.standing(other) == Ordering::Less
    }

    fn read(value: &Value) -> Option<Self> {
        let fields = value.as_object()?;

        Some(Self {
            value: fields
                .get("value")
                .filter(|value| !value.is_null())
                .cloned(),
            changed: whole_number(fields.get("changed")?)?,
            by: fields.get("by")?.as_str()?.to_string(),
        })
    }

    fn write(&self) -> Value {
        let mut fields = Map::new();
        if let Some(value) = &self.value {
            fields.insert("value".into(), value.clone());
        }
        fields.insert("changed".into(), self.changed.into());
        fields.insert("by".into(), self.by.clone().into());
        Value::Object(fields)
    }
}

/// Takes `from` into `into`, item by item. Returns whether that changed anything.
pub fn merge(into: &mut Items, from: &Items) -> bool {
    let mut changed = false;

    for (key, theirs) in from {
        match into.get(key) {
            Some(ours) if !ours.gives_way_to(theirs) => {}
            _ => {
                into.insert(key.clone(), theirs.clone());
                changed = true;
            }
        }
    }

    changed
}

/// Everything the copies say, taken together.
pub fn together(copies: &[Items]) -> Items {
    let mut all = Items::new();
    for copy in copies {
        merge(&mut all, copy);
    }
    all
}

/* ---------------------------------------------------------------------------- the contents */

/// Reads what a file opened to.
///
/// An item that is not one, with no time or no computer, is passed over: nothing could be decided
/// about it, and one such must not keep all the others out.
pub fn read(bytes: &[u8]) -> Result<Items, ContentsError> {
    let contents: Value = serde_json::from_slice(bytes).map_err(|_| ContentsError::Damaged)?;

    if contents.get("format").and_then(Value::as_str) != Some(FORMAT) {
        return Err(ContentsError::Damaged);
    }

    match contents.get("version").and_then(Value::as_u64) {
        Some(VERSION) => {}
        Some(version) if version > VERSION => return Err(ContentsError::Newer),
        _ => return Err(ContentsError::Damaged),
    }

    let items = contents
        .get("items")
        .and_then(Value::as_object)
        .ok_or(ContentsError::Damaged)?;

    Ok(items
        .iter()
        .filter_map(|(key, value)| Some((key.clone(), Item::read(value)?)))
        .collect())
}

pub fn write(items: &Items) -> Vec<u8> {
    let mut contents = Map::new();
    contents.insert("format".into(), FORMAT.into());
    contents.insert("version".into(), VERSION.into());
    contents.insert(
        "items".into(),
        Value::Object(
            items
                .iter()
                .map(|(key, item)| (key.clone(), item.write()))
                .collect(),
        ),
    );

    canonical(&Value::Object(contents)).into_bytes()
}

/// JSON with its keys in order and nothing between them, so that two values which say the same
/// are written the same.
///
/// Sorted here and not left to `serde_json`, whose maps keep the order of insertion as soon as
/// any crate in the tree asks it to. A whole number is written without a point however it came:
/// another language may write 10 as `10.0`, and that is not a change.
pub fn canonical(value: &Value) -> String {
    match value {
        Value::Object(fields) => {
            let mut keys: Vec<&String> = fields.keys().collect();
            keys.sort();
            let fields: Vec<String> = keys
                .into_iter()
                .map(|key| {
                    format!(
                        "{}:{}",
                        Value::String(key.clone()),
                        canonical(&fields[key.as_str()])
                    )
                })
                .collect();
            format!("{{{}}}", fields.join(","))
        }
        Value::Array(values) => {
            let values: Vec<String> = values.iter().map(canonical).collect();
            format!("[{}]", values.join(","))
        }
        Value::Number(number) => {
            whole_number(value).map_or_else(|| number.to_string(), |whole| whole.to_string())
        }
        other => other.to_string(),
    }
}

/// A whole number, also when it was written with a point.
pub fn whole_number(value: &Value) -> Option<i64> {
    /// Up to here every whole number has a floating-point one of its own.
    const EXACT: f64 = 9_007_199_254_740_992.0;

    value.as_i64().or_else(|| {
        value
            .as_f64()
            .filter(|number| number.fract() == 0.0 && number.abs() <= EXACT)
            .map(|number| number as i64)
    })
}

/* -------------------------------------------------------------------------------- the keys */

/// A key this app knows the meaning of.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Key {
    Account(String),
    Signature(String),
    Notify(String),
    Role { address: String, role: String },
    Favourite { address: String, path: String },
    Builtin(String),
    Vip(String),
    Blocked(String),
    Flag(String),
    Smart(String),
    Rule(String),
    Pref(String),
    Device(String),
    AutoDelete(String),
    Sender { address: String, pattern: String },
    Keep { address: String, word: String },
}

impl Key {
    /// `None` for a kind this app has nothing for, one from a newer version. Its item is kept as it
    /// is. Also for `cleaned`: it is not a setting, and `autodelete` writes and reads it itself.
    pub fn read(key: &str) -> Option<Self> {
        let (kind, about) = key.split_once('/')?;
        if about.is_empty() {
            return None;
        }

        let whole = || about.to_string();

        Some(match kind {
            "account" => Key::Account(whole()),
            "signature" => Key::Signature(whole()),
            "notify" => Key::Notify(whole()),
            "vip" => Key::Vip(whole()),
            "blocked" => Key::Blocked(whole()),
            "flag" => Key::Flag(whole()),
            "smart" => Key::Smart(whole()),
            "rule" => Key::Rule(whole()),
            "pref" => Key::Pref(whole()),
            "device" => Key::Device(whole()),
            "autodelete" => Key::AutoDelete(whole()),
            "sender" => {
                let (address, pattern) = in_two(about)?;
                Key::Sender { address, pattern }
            }
            "keep" => {
                let (address, word) = in_two(about)?;
                Key::Keep { address, word }
            }
            "role" => {
                let (address, role) = in_two(about)?;
                Key::Role { address, role }
            }
            "favourite" => match in_two(about)? {
                (first, name) if first == "builtin" => Key::Builtin(name),
                (address, path) => Key::Favourite { address, path },
            },
            _ => return None,
        })
    }
}

impl std::fmt::Display for Key {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Key::Account(address) => write!(formatter, "account/{address}"),
            Key::Signature(address) => write!(formatter, "signature/{address}"),
            Key::Notify(address) => write!(formatter, "notify/{address}"),
            Key::Role { address, role } => write!(formatter, "role/{}/{role}", part(address)),
            Key::Favourite { address, path } => {
                write!(formatter, "favourite/{}/{path}", part(address))
            }
            Key::Builtin(name) => write!(formatter, "favourite/builtin/{name}"),
            Key::Vip(address) => write!(formatter, "vip/{address}"),
            Key::Blocked(address) => write!(formatter, "blocked/{address}"),
            Key::Flag(colour) => write!(formatter, "flag/{colour}"),
            Key::Smart(id) => write!(formatter, "smart/{id}"),
            Key::Rule(id) => write!(formatter, "rule/{id}"),
            Key::Pref(name) => write!(formatter, "pref/{name}"),
            Key::Device(id) => write!(formatter, "device/{id}"),
            Key::AutoDelete(address) => write!(formatter, "autodelete/{address}"),
            Key::Sender { address, pattern } => {
                write!(formatter, "sender/{}/{pattern}", part(address))
            }
            Key::Keep { address, word } => write!(formatter, "keep/{}/{word}", part(address)),
        }
    }
}

/// A part of a key that has another after it. The last part is written as it is.
fn part(text: &str) -> String {
    text.replace('%', "%25").replace('/', "%2F")
}

fn in_two(about: &str) -> Option<(String, String)> {
    let (first, last) = about.split_once('/')?;
    if first.is_empty() || last.is_empty() {
        return None;
    }

    // In this order: `%252F` is a `%2F` somebody typed, and not a slash.
    Some((
        first.replace("%2F", "/").replace("%25", "%"),
        last.to_string(),
    ))
}

#[cfg(test)]
#[path = "items_tests.rs"]
mod tests;
