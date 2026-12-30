//! What time it is, for Sync and Auto-Delete.
//!
//! Both are about hours: a run is due once an hour, another computer takes over after 70 minutes,
//! and what piled up over days has to go. To see that with two real apps in a day and not in a
//! month, **Halcyon Test** (`--features test-copy`) has a clock that can be told to run fast:
//!
//! ```text
//! HALCYON_CLOCK=R0,V0,K        shown = V0 + (now - R0) * K
//! ```
//!
//! in milliseconds since 1970, and `K` a whole number. The Mac app's test copy takes the same three
//! numbers. In every other build this is the clock of the computer, and there is nothing to set.
//!
//! Only what has to do with those two goes by it. A connection that does not answer is given up
//! after real seconds.

use std::time::Duration;

use chrono::{DateTime, Local, TimeZone, Utc};

/// Now, in milliseconds since 1970.
pub fn millis() -> i64 {
    fast::shown(Utc::now().timestamp_millis())
}

pub fn local() -> DateTime<Local> {
    at(millis()).with_timezone(&Local)
}

pub fn utc() -> DateTime<Utc> {
    at(millis())
}

fn at(millis: i64) -> DateTime<Utc> {
    Utc.timestamp_millis_opt(millis)
        .single()
        .unwrap_or_default()
}

/// How long this takes by the clock on the wall. For everything that is waited for.
pub fn real(shown: Duration) -> Duration {
    fast::real(shown)
}

#[cfg(not(feature = "test-copy"))]
mod fast {
    use std::time::Duration;

    pub fn shown(now: i64) -> i64 {
        now
    }

    pub fn real(shown: Duration) -> Duration {
        shown
    }
}

#[cfg(feature = "test-copy")]
mod fast {
    use std::sync::OnceLock;
    use std::time::Duration;

    static CLOCK: OnceLock<Option<(i64, i64, u32)>> = OnceLock::new();

    fn clock() -> Option<(i64, i64, u32)> {
        *CLOCK.get_or_init(|| {
            let text = std::env::var("HALCYON_CLOCK").ok()?;
            let mut parts = text.split(',').map(str::trim);
            Some((
                parts.next()?.parse().ok()?,
                parts.next()?.parse().ok()?,
                parts.next()?.parse().ok().filter(|factor| *factor > 0)?,
            ))
        })
    }

    pub fn shown(now: i64) -> i64 {
        clock().map_or(now, |(r0, v0, factor)| v0 + (now - r0) * i64::from(factor))
    }

    pub fn real(shown: Duration) -> Duration {
        clock().map_or(shown, |(.., factor)| shown / factor)
    }
}

#[cfg(all(test, not(feature = "test-copy")))]
mod tests {
    use super::*;

    #[test]
    fn it_is_the_clock_of_the_computer_in_every_build_but_the_test_copy() {
        // Set for this whole process, as somebody might set it for the real app.
        std::env::set_var("HALCYON_CLOCK", "0,0,30");
        let now = Utc::now().timestamp_millis();
        assert!((millis() - now).abs() < 5_000);
        assert!((local().timestamp_millis() - now).abs() < 5_000);
        assert_eq!(real(Duration::from_secs(60)), Duration::from_secs(60));
        std::env::remove_var("HALCYON_CLOCK");
    }
}
