//! Whose mail Auto-Delete clears: what may be listed, and what it takes in.
//! docs/settings-format.md, "What it clears". The Mac app decides by the same rules, and it has to
//! stay that way: either of the two may be the one that runs.

/// Why something is not taken into the list. What it says is what the user reads.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    #[error("“{0}” is not an email address or a domain.")]
    NotOne(String),
    #[error("“{0}” would match almost every sender.")]
    TooBroad(String),
}

/// What a pattern takes in, for the words beside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, ts_rs::TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub enum SenderReach {
    /// `ada@example.org`
    Address,
    /// `example.org`, and what is under it.
    Domain,
    /// `news*@example.org`
    Addresses,
    /// `shop*.com`
    Domains,
}

/// The second-level part of a public suffix, where the last label is a country.
const SECOND_LEVEL: [&str; 20] = [
    "ac", "co", "com", "edu", "firm", "gen", "gov", "govt", "ind", "ltd", "mil", "ne", "net",
    "nic", "nhs", "or", "org", "plc", "res", "sch",
];

/// Where anybody can have an address. The Mac app has the same list.
const SHARED: [&str; 57] = [
    "126.com",
    "163.com",
    "aol.com",
    "att.net",
    "btinternet.com",
    "comcast.net",
    "fastmail.com",
    "gmail.com",
    "gmx.at",
    "gmx.com",
    "gmx.de",
    "gmx.net",
    "googlemail.com",
    "hey.com",
    "hotmail.co.uk",
    "hotmail.com",
    "hotmail.fr",
    "icloud.com",
    "live.co.uk",
    "live.com",
    "live.in",
    "mac.com",
    "mail.com",
    "mail.ru",
    "me.com",
    "msn.com",
    "naver.com",
    "outlook.com",
    "outlook.in",
    "pm.me",
    "proton.me",
    "protonmail.com",
    "qq.com",
    "rediffmail.com",
    "rocketmail.com",
    "sbcglobal.net",
    "tuta.com",
    "tutanota.com",
    "verizon.net",
    "web.de",
    "yahoo.ca",
    "yahoo.co.in",
    "yahoo.co.jp",
    "yahoo.co.uk",
    "yahoo.com",
    "yahoo.com.au",
    "yahoo.de",
    "yahoo.es",
    "yahoo.fr",
    "yahoo.in",
    "yahoo.it",
    "yandex.com",
    "yandex.ru",
    "ymail.com",
    "zoho.com",
    "zohomail.com",
    "zohomail.in",
];

/// An address or a pattern as the two are compared: `Ada <Ada@Example.org>` is `ada@example.org`,
/// and `@example.org` is `example.org`.
pub fn normalise(text: &str) -> String {
    let text = text.trim();
    let inner = text
        .rfind('<')
        .and_then(|start| {
            let rest = &text[start + 1..];
            rest.rfind('>').map(|end| &rest[..end])
        })
        .unwrap_or(text);

    let lowered = inner.trim().to_lowercase();
    lowered.strip_prefix('@').unwrap_or(&lowered).to_string()
}

/// What somebody has typed, as it goes into the list.
pub fn typed(text: &str) -> Result<String, Refused> {
    let pattern = normalise(text);
    let not_one = || Refused::NotOne(text.trim().to_string());

    let is_odd = |character: char| character.is_whitespace() || ",;:<>\"".contains(character);
    if !pattern.contains('.') || pattern.contains(is_odd) {
        return Err(not_one());
    }
    match pattern.split_once('@') {
        Some((name, domain)) if name.is_empty() || domain.is_empty() || domain.contains('@') => {
            return Err(not_one());
        }
        _ => {}
    }

    if is_too_broad(&pattern) {
        return Err(Refused::TooBroad(text.trim().to_string()));
    }
    Ok(pattern)
}

/// Whether a pattern that came from another computer is one this app would have taken itself.
pub fn is_usable(pattern: &str) -> bool {
    typed(pattern).is_ok_and(|same| same == pattern)
}

/// `*.com`, `co.uk`, `a@*.com`: a list with one of these clears nearly everything.
fn is_too_broad(pattern: &str) -> bool {
    if pattern.contains('@') && !pattern.contains('*') {
        return false;
    }

    let labels: Vec<&str> = domain_of(pattern)
        .split('.')
        .skip_while(|label| !label.is_empty() && label.chars().all(|character| character == '*'))
        .collect();
    let [.., before, last] = labels.as_slice() else {
        return true;
    };

    let is_double = last.chars().count() == 2 && SECOND_LEVEL.contains(before);
    let own = &labels[..labels.len() - if is_double { 2 } else { 1 }];
    if own.is_empty() {
        return true;
    }

    own.iter().any(|label| label.contains('*'))
        && !own
            .iter()
            .flat_map(|label| label.split('*'))
            .any(|run| run.chars().count() >= 3)
}

/// The part after the last `@`, or all of it.
pub fn domain_of(text: &str) -> &str {
    text.rsplit_once('@').map_or(text, |(_, domain)| domain)
}

/// Whether mail from `address` is meant. Both are as [`normalise`] makes them.
pub fn fits(pattern: &str, address: &str) -> bool {
    if pattern.contains('@') {
        return is_like(pattern, address);
    }

    // `example.org` takes in `news.example.org`, and not `notexample.org`.
    address.rsplit_once('@').is_some_and(|(_, domain)| {
        is_like(pattern, domain) || is_like(&format!("*.{pattern}"), domain)
    })
}

/// Whether the whole of `text` is what `pattern` says, where `*` is any run of characters, none
/// included. The usual way: on a mismatch the last `*` takes in one character more.
fn is_like(pattern: &str, text: &str) -> bool {
    let (pattern, text): (Vec<char>, Vec<char>) =
        (pattern.chars().collect(), text.chars().collect());
    let (mut at, mut seen) = (0, 0);
    let mut star: Option<(usize, usize)> = None;

    while seen < text.len() {
        if pattern.get(at) == Some(&'*') {
            star = Some((at, seen));
            at += 1;
        } else if pattern.get(at) == Some(&text[seen]) {
            at += 1;
            seen += 1;
        } else if let Some((after, taken)) = star {
            star = Some((after, taken + 1));
            at = after + 1;
            seen = taken + 1;
        } else {
            return false;
        }
    }

    pattern[at..].iter().all(|character| *character == '*')
}

/// Whether a pattern takes in everybody at a provider where anybody can have an address.
pub fn is_shared(pattern: &str) -> bool {
    let everybody = match pattern.rsplit_once('@') {
        Some((name, _)) => name.chars().all(|character| character == '*'),
        None => true,
    };

    everybody
        && SHARED
            .iter()
            .any(|domain| fits(pattern, &format!("a@{domain}")))
}

pub fn reach(pattern: &str) -> SenderReach {
    match (pattern.contains('@'), pattern.contains('*')) {
        (true, false) => SenderReach::Address,
        (false, false) => SenderReach::Domain,
        (true, true) => SenderReach::Addresses,
        (false, true) => SenderReach::Domains,
    }
}

/* ------------------------------------------------------------------------------ keep words */

/// A word that keeps mail, as it is stored and as a subject is searched for it.
pub fn keep_word(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// `None` for one that is too short to mean anything.
pub fn typed_keep_word(text: &str) -> Option<String> {
    Some(keep_word(text)).filter(|word| word.chars().count() >= 3)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_typed_is_taken_in_the_form_it_is_compared_in() {
        for (text, pattern) in [
            ("  Ada@Example.org ", "ada@example.org"),
            ("Ada Lovelace <Ada@Example.org>", "ada@example.org"),
            ("\"<odd>\" <ada@example.org>", "ada@example.org"),
            ("@example.org", "example.org"),
            ("Shop*.CO.uk", "shop*.co.uk"),
            ("*@news.example.org", "*@news.example.org"),
            ("info@co.uk", "info@co.uk"),
        ] {
            assert_eq!(typed(text).as_deref(), Ok(pattern), "{text}");
            assert!(is_usable(pattern));
        }
        assert!(!is_usable("Ada@example.org"));
        assert!(!is_usable("@example.org"));
    }

    #[test]
    fn what_is_no_sender_is_refused_with_what_was_typed() {
        for text in [
            "",
            "ada",
            "ada@example",
            "ada lovelace.org",
            "a@b@example.org",
            "ada@",
            "@@x.org",
            "a@x.org, b@x.org",
            "a:b.org",
        ] {
            assert_eq!(typed(text), Err(Refused::NotOne(text.into())), "{text}");
        }
        assert_eq!(
            typed(" Ada ").map_err(|refused| refused.to_string()),
            Err("“Ada” is not an email address or a domain.".into())
        );
    }

    #[test]
    fn a_pattern_for_nearly_everybody_is_refused() {
        for text in [
            "*.com", "*@*.*", "a@*.com", "co.uk", "*.co.in", "*.*.com", "*a.com", "a*.co.uk",
            "@com.au", "**.org",
        ] {
            assert_eq!(typed(text), Err(Refused::TooBroad(text.into())), "{text}");
        }
        for text in [
            "shop*.co.uk",
            "*shop.com",
            "x.org",
            "bbc.co.uk",
            "a*b*news.com",
        ] {
            assert!(typed(text).is_ok(), "{text}");
        }
    }

    #[test]
    fn a_domain_takes_in_its_subdomains_and_no_lookalike() {
        for (pattern, address, is_meant) in [
            ("x.org", "ada@x.org", true),
            ("x.org", "ada@news.x.org", true),
            ("x.org", "ada@notx.org", false),
            ("x.org", "x.org@example.com", false),
            ("ada@x.org", "ada@x.org", true),
            ("ada@x.org", "ada@news.x.org", false),
            ("ada@x.org", "lada@x.org", false),
            ("shop*.com", "a@shop.com", true),
            ("shop*.com", "a@shop-now.example.com", true),
            ("shop*.com", "a@mail.shopping.com", true),
            ("shop*.com", "a@myshop.com", false),
            ("news*@x.org", "news@x.org", true),
            ("news*@x.org", "newsletter@x.org", true),
            ("*@x.org", "ada@x.org", true),
            ("*@x.org", "ada@news.x.org", false),
            ("*a*b*c.org", "z@xaxbxbc.org", true),
            ("x.org", "nobody", false),
        ] {
            assert_eq!(fits(pattern, address), is_meant, "{pattern} and {address}");
        }
    }

    #[test]
    fn a_provider_anybody_can_use_is_known_however_it_is_written() {
        for pattern in [
            "gmail.com",
            "*@gmail.com",
            "yahoo.co.uk",
            "*mail.com",
            "*@*mail.com",
        ] {
            assert!(is_shared(pattern), "{pattern}");
        }
        for pattern in [
            "ada@gmail.com",
            "news*@gmail.com",
            "example.org",
            "notgmail.example",
        ] {
            assert!(!is_shared(pattern), "{pattern}");
        }
    }

    #[test]
    fn a_keep_word_is_folded_and_not_too_short() {
        assert_eq!(
            typed_keep_word("  Your\t ORDER ").as_deref(),
            Some("your order")
        );
        assert_eq!(typed_keep_word("Änd").as_deref(), Some("änd"));
        assert_eq!(typed_keep_word("ab"), None);
    }
}
