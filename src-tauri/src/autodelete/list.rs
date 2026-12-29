//! The list as text, for typing or pasting many senders at once and for copying it elsewhere. The
//! Mac app reads and writes the same:
//!
//! ```text
//! news@example.com
//! shop*.example.org
//! no-keep: ads.example.net
//! keep: your order
//! # a remark
//! ```

use super::pattern::{is_shared, typed, typed_keep_word};
use super::store::Settings;

/// What a text comes to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Read {
    /// And whether each goes in spite of the keep words.
    pub senders: Vec<(String, bool)>,
    pub keep: Vec<String>,
    /// What was left out, as sentences for the user.
    pub left_out: Vec<String>,
}

pub fn read(text: &str) -> Read {
    let mut read = Read::default();

    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        if let Some(words) = after(line, "keep:") {
            for word in words.split(',').filter(|word| !word.trim().is_empty()) {
                match typed_keep_word(word) {
                    Some(word) => push(&mut read.keep, word),
                    None => read.left_out.push(too_short(word)),
                }
            }
            continue;
        }

        let (sender, ignores_kept) = match after(line, "no-keep:") {
            Some(sender) => (sender, true),
            None => (line, false),
        };
        match typed(sender) {
            // One by one it is asked about; here nobody would notice it among fifty others.
            Ok(pattern) if is_shared(&pattern) => read.left_out.push(format!(
                "“{pattern}” was left out, because anybody can have an address there. Add it by itself if you mean everybody."
            )),
            Ok(pattern) => push(&mut read.senders, (pattern, ignores_kept)),
            Err(refused) => read.left_out.push(refused.to_string()),
        }
    }

    read
}

pub fn too_short(word: &str) -> String {
    format!("“{}” is too short. Use three letters or more.", word.trim())
}

pub fn write(settings: &Settings) -> String {
    let senders = settings.senders.iter().map(|sender| {
        if sender.ignores_kept {
            format!("no-keep: {}", sender.pattern)
        } else {
            sender.pattern.clone()
        }
    });
    let keep = settings.keep.iter().map(|word| format!("keep: {word}"));

    senders.chain(keep).map(|line| line + "\n").collect()
}

/// The rest of a line that begins with `word`, however that is written.
fn after<'a>(line: &'a str, word: &str) -> Option<&'a str> {
    line.get(..word.len())
        .filter(|start| start.eq_ignore_ascii_case(word))
        .map(|_| line[word.len()..].trim())
}

fn push<T: PartialEq>(all: &mut Vec<T>, one: T) {
    if !all.contains(&one) {
        all.push(one);
    }
}

#[cfg(test)]
mod tests {
    use super::super::store::{Sender, Times};
    use super::*;

    #[test]
    fn a_pasted_list_is_taken_line_by_line() {
        let read = read(
            "# my list\r\n\r\nNews <News@Example.com>\r\nshop*.example.org\nnews@example.com\n\
             No-Keep: ads.example.net\nKEEP: Your  Order, invoice\nkeep: ab\ngmail.com\n*.com\nhello\n",
        );

        assert_eq!(
            read.senders,
            [
                ("news@example.com".to_string(), false),
                ("shop*.example.org".to_string(), false),
                ("ads.example.net".to_string(), true),
            ]
        );
        assert_eq!(read.keep, ["your order", "invoice"]);
        assert_eq!(
            read.left_out,
            [
                "“ab” is too short. Use three letters or more.",
                "“gmail.com” was left out, because anybody can have an address there. Add it by itself if you mean everybody.",
                "“*.com” would match almost every sender.",
                "“hello” is not an email address or a domain.",
            ]
        );
    }

    #[test]
    fn a_copied_list_is_read_as_the_one_it_was_copied_from() {
        let settings = Settings {
            account_id: 1,
            address: "me@example.org".into(),
            enabled: false,
            switched_on_at: None,
            times: Times::default(),
            changed_at: None,
            senders: vec![
                Sender {
                    pattern: "ads.example.net".into(),
                    ignores_kept: true,
                },
                Sender {
                    pattern: "news@example.com".into(),
                    ignores_kept: false,
                },
            ],
            keep: vec!["your order".into()],
            last_run_at: None,
            last_moved: 0,
            tried_at: None,
            failures: 0,
            trouble: None,
        };

        let text = write(&settings);
        assert_eq!(
            text,
            "no-keep: ads.example.net\nnews@example.com\nkeep: your order\n"
        );
        let back = read(&text);
        assert_eq!(back.senders[0], ("ads.example.net".into(), true));
        assert_eq!(back.keep, settings.keep);
        assert!(back.left_out.is_empty());
    }
}
