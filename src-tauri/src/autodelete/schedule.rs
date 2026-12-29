//! When a run is due, and how far back it looks. docs/settings-format.md, "When".
//!
//! Always worked out from what has happened and never from a timer: a computer that slept through
//! the night has the right answer on its first look.

use chrono::{DateTime, Days, LocalResult, NaiveTime, TimeZone};

pub const MINUTE: i64 = 60_000;
pub const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

/// A shorter interval than this is no interval, however it was written.
pub const SHORTEST: i64 = 5;
/// A time of day is made up for this long.
const MISSED: i64 = 6 * HOUR;
/// A run reaches back this much further than the one before it. Mail can come into the store after
/// a run that is newer than it, by the server's clock.
const OVERLAP: i64 = HOUR;

const RETRY: i64 = 10 * MINUTE;
pub const TRIES: i64 = 6;

/// When mail is to be cleared, as the user set it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Schedule {
    /// Minutes after midnight.
    pub times: Vec<i64>,
    /// Minutes.
    pub every: Option<i64>,
}

impl Schedule {
    pub fn is_empty(&self) -> bool {
        self.times.is_empty() && self.every.is_none()
    }

    /// The next run after one at `since`, in milliseconds. It may be long over.
    ///
    /// An interval counts from the whole minute: the look for work comes a little after it each
    /// time, and the runs would be a minute later every hour otherwise.
    pub fn next<Tz: TimeZone>(&self, since: i64, now: &DateTime<Tz>) -> Option<i64> {
        let millis = now.timestamp_millis();
        // The clock was ahead, and has been put right.
        let since = since.min(millis);

        let interval = self
            .every
            .map(|every| since.div_euclid(MINUTE) * MINUTE + every.max(SHORTEST) * MINUTE);

        self.times
            .iter()
            .flat_map(|time| around(now, *time))
            .filter(|at| *at > since && *at >= millis - MISSED)
            .chain(interval)
            .min()
    }
}

/// A time of day yesterday, today and tomorrow. On the day the clocks change there may be none or
/// two of them; of two it is the first.
fn around<Tz: TimeZone>(now: &DateTime<Tz>, minutes: i64) -> Vec<i64> {
    let Some(time) = u32::try_from(minutes)
        .ok()
        .and_then(|minutes| NaiveTime::from_hms_opt(minutes / 60, minutes % 60, 0))
    else {
        return Vec::new();
    };

    let today = now.date_naive();
    [
        today.checked_sub_days(Days::new(1)),
        Some(today),
        today.checked_add_days(Days::new(1)),
    ]
    .into_iter()
    .flatten()
    .filter_map(
        |day| match now.timezone().from_local_datetime(&day.and_time(time)) {
            LocalResult::Single(at) | LocalResult::Ambiguous(at, _) => Some(at.timestamp_millis()),
            LocalResult::None => None,
        },
    )
    .collect()
}

/// When to try again after a run that did not work, or `None` once it has been tried often enough.
pub fn retry(tried_at: i64, failures: i64) -> Option<i64> {
    (failures < TRIES).then_some(tried_at + RETRY)
}

/// Mail that came before this, in milliseconds, is left alone. `None`: any mail.
///
/// The user says "mail that arrived in the last day". When the last run was longer ago than that,
/// what came since would otherwise never go. But not what came while Auto-Delete was off.
pub fn cut_off(
    hours: Option<i64>,
    switched_on: Option<i64>,
    last_run: Option<i64>,
    now: i64,
) -> Option<i64> {
    let usual = now - hours?.max(1).saturating_mul(HOUR);

    Some(match (switched_on, last_run) {
        (Some(switched_on), Some(last_run)) => usual.min((last_run - OVERLAP).max(switched_on)),
        _ => usual,
    })
}

/// The oldest mail any computer could still clear, in milliseconds. Unlike [`cut_off`] it is the
/// same on all of them, so that they agree on what the shared list has to hold.
///
/// An `at` of 0 is no run at all.
pub fn oldest_anywhere(hours: Option<i64>, at: i64, now: i64) -> Option<i64> {
    let usual = now - hours?.max(1).saturating_mul(HOUR);
    Some(if at > 0 {
        usual.min(at - OVERLAP)
    } else {
        usual
    })
}

/// What is a day older than that is of no use any more.
pub fn forgotten(oldest: i64) -> i64 {
    oldest - DAY
}

#[cfg(test)]
mod tests {
    use chrono::FixedOffset;

    use super::*;

    /// A day in India, whose clocks are never changed.
    fn at(day: u32, hour: u32, minute: u32, second: u32) -> DateTime<FixedOffset> {
        FixedOffset::east_opt(5 * 3600 + 1800)
            .expect("offset")
            .with_ymd_and_hms(2026, 12, day, hour, minute, second)
            .single()
            .expect("time")
    }

    fn next(
        schedule: &Schedule,
        since: DateTime<FixedOffset>,
        now: DateTime<FixedOffset>,
    ) -> Option<String> {
        schedule.next(since.timestamp_millis(), &now).map(|next| {
            now.timezone()
                .timestamp_millis_opt(next)
                .single()
                .expect("time")
                .format("%d %H:%M:%S")
                .to_string()
        })
    }

    fn hourly() -> Schedule {
        Schedule {
            times: vec![420, 1260],
            every: Some(60),
        }
    }

    #[test]
    fn an_interval_counts_from_the_last_run_to_the_whole_minute() {
        let now = at(29, 21, 30, 0);
        assert_eq!(
            next(&hourly(), at(29, 21, 0, 51), now).as_deref(),
            Some("29 22:00:00")
        );
        // Whichever is sooner, and any run counts for both.
        assert_eq!(
            next(&hourly(), at(29, 20, 30, 10), now).as_deref(),
            Some("29 21:00:00")
        );
        assert_eq!(
            next(&hourly(), at(29, 20, 0, 5), now).as_deref(),
            Some("29 21:00:00")
        );
    }

    #[test]
    fn a_time_of_day_is_made_up_for_six_hours_and_not_longer() {
        let times = Schedule {
            times: vec![420, 1260],
            every: None,
        };
        let evening = at(28, 21, 0, 4);
        assert_eq!(
            next(&times, evening, at(29, 6, 0, 0)).as_deref(),
            Some("29 07:00:00")
        );
        assert_eq!(
            next(&times, evening, at(29, 13, 0, 0)).as_deref(),
            Some("29 07:00:00")
        );
        assert_eq!(
            next(&times, evening, at(29, 13, 0, 1)).as_deref(),
            Some("29 21:00:00")
        );
        // The one of last night, a little after midnight.
        assert_eq!(
            next(&times, at(28, 20, 0, 0), at(29, 0, 30, 0)).as_deref(),
            Some("28 21:00:00")
        );
        assert_eq!(
            next(&times, at(29, 21, 0, 3), at(29, 21, 5, 0)).as_deref(),
            Some("30 07:00:00")
        );
    }

    #[test]
    fn a_clock_that_was_ahead_does_not_stop_it() {
        let now = at(29, 12, 0, 0);
        assert_eq!(
            next(&hourly(), at(31, 12, 0, 0), now).as_deref(),
            Some("29 13:00:00")
        );
    }

    #[test]
    fn no_time_and_no_interval_is_never_and_a_very_short_one_is_five_minutes() {
        let now = at(29, 12, 0, 0);
        let never = Schedule {
            times: Vec::new(),
            every: None,
        };
        assert!(never.is_empty());
        assert_eq!(next(&never, now, now), None);

        let often = Schedule {
            times: vec![-5, 1440],
            every: Some(1),
        };
        assert_eq!(next(&often, now, now).as_deref(), Some("29 12:05:00"));
    }

    #[test]
    fn a_failure_is_tried_again_six_times_in_all() {
        assert_eq!(retry(1_000, 1), Some(1_000 + 10 * MINUTE));
        assert_eq!(retry(1_000, 5), Some(1_000 + 10 * MINUTE));
        assert_eq!(retry(1_000, 6), None);
    }

    #[test]
    fn it_looks_back_a_day_or_to_the_last_run_and_never_to_before_it_was_on() {
        let now = 1_000 * HOUR;
        let day = Some(24);

        assert_eq!(cut_off(day, None, Some(now - HOUR), now), Some(now - DAY));
        assert_eq!(cut_off(day, Some(0), None, now), Some(now - DAY));
        assert_eq!(
            cut_off(day, Some(0), Some(now - HOUR), now),
            Some(now - DAY)
        );
        // Off for three days: everything since, and an hour more.
        assert_eq!(
            cut_off(day, Some(0), Some(now - 3 * DAY), now),
            Some(now - 3 * DAY - HOUR)
        );
        // Switched on two days ago, after a last run long before.
        assert_eq!(
            cut_off(day, Some(now - 2 * DAY), Some(now - 30 * DAY), now),
            Some(now - 2 * DAY)
        );
        assert_eq!(
            cut_off(day, Some(now - HOUR), Some(now - 30 * DAY), now),
            Some(now - DAY)
        );
        assert_eq!(cut_off(None, Some(0), Some(now), now), None);

        assert_eq!(oldest_anywhere(day, now, now), Some(now - DAY));
        assert_eq!(
            oldest_anywhere(day, now - 3 * DAY, now),
            Some(now - 3 * DAY - HOUR)
        );
        assert_eq!(oldest_anywhere(day, 0, now), Some(now - DAY));
    }
}
