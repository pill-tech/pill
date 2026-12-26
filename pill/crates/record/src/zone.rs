//! The workspace's time zone: which day it is there.
//!
//! The days in a standing approval's limits are read in the workspace's
//! time zone, not in UTC, so that "weekdays" means the member's weekdays.

use chrono::{DateTime, Datelike};
use chrono_tz::Tz;
use pill_proto::{Millis, Weekday};

/// Whether `name` is a time zone the time zone database knows, or `auto`
/// (the hub's machine's). Spaces around it are not its own, as whoever
/// reads or keeps one trims it.
pub fn known(name: &str) -> bool {
    let name = name.trim();
    pill_proto::settings::is_auto_timezone(name) || name.parse::<Tz>().is_ok()
}

/// The zone a setting is read in: `auto` is the hub's machine's.
fn zone(name: &str) -> Result<Tz, ()> {
    pill_proto::settings::resolved_timezone(name).parse::<Tz>().map_err(|_| ())
}

/// The day of the week at `at`, in the time zone `name`. A name that is
/// not known is read as UTC; `workspace.set_timezone` lets none in.
pub(crate) fn weekday(name: &str, at: Millis) -> Weekday {
    let (Ok(zone), Some(time)) = (zone(name), DateTime::from_timestamp_millis(at)) else {
        return Weekday::of(at);
    };
    match time.with_timezone(&zone).weekday() {
        chrono::Weekday::Mon => Weekday::Mon,
        chrono::Weekday::Tue => Weekday::Tue,
        chrono::Weekday::Wed => Weekday::Wed,
        chrono::Weekday::Thu => Weekday::Thu,
        chrono::Weekday::Fri => Weekday::Fri,
        chrono::Weekday::Sat => Weekday::Sat,
        chrono::Weekday::Sun => Weekday::Sun,
    }
}

/// Minutes after midnight at `at`, in the time zone `name` (UTC for one
/// not known).
pub(crate) fn minute_of_day(name: &str, at: Millis) -> u32 {
    use chrono::Timelike;
    let Some(time) = DateTime::from_timestamp_millis(at) else { return 0 };
    match zone(name) {
        Ok(zone) => {
            let t = time.with_timezone(&zone);
            t.hour() * 60 + t.minute()
        }
        Err(_) => time.hour() * 60 + time.minute(),
    }
}

fn day_of(day: chrono::Weekday) -> Weekday {
    match day {
        chrono::Weekday::Mon => Weekday::Mon,
        chrono::Weekday::Tue => Weekday::Tue,
        chrono::Weekday::Wed => Weekday::Wed,
        chrono::Weekday::Thu => Weekday::Thu,
        chrono::Weekday::Fri => Weekday::Fri,
        chrono::Weekday::Sat => Weekday::Sat,
        chrono::Weekday::Sun => Weekday::Sun,
    }
}

/// The first of `times` (minutes after midnight) on one of `days` (every
/// day when empty) that comes after `after`, read in the time zone `name`
/// (UTC for one not known). A time a clock change skips that day is
/// skipped. None when no time is given.
pub(crate) fn next_at(name: &str, after: Millis, times: &[u32], days: &[Weekday]) -> Option<Millis> {
    use chrono::TimeZone;
    let zone = zone(name).unwrap_or(chrono_tz::UTC);
    let start = DateTime::from_timestamp_millis(after)?.with_timezone(&zone).date_naive();
    let mut times: Vec<u32> = times.iter().copied().filter(|t| *t < 24 * 60).collect();
    times.sort_unstable();
    times.dedup();
    // Over two weeks: a weekly time a clock change skips one week is found
    // the week after.
    for ahead in 0..16 {
        let date = start.checked_add_days(chrono::Days::new(ahead))?;
        if !days.is_empty() && !days.contains(&day_of(date.weekday())) {
            continue;
        }
        for t in &times {
            let Some(naive) = date.and_hms_opt(t / 60, t % 60, 0) else { continue };
            let Some(local) = zone.from_local_datetime(&naive).earliest() else { continue };
            let at = local.timestamp_millis();
            if at > after {
                return Some(at);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_next_slot_is_read_where_the_workspace_is() {
        // 12:00 UTC on Tuesday: 09:00 has gone, 13:00 is next.
        assert_eq!(next_at("UTC", NOON, &[9 * 60, 13 * 60], &[]), Some(NOON + 3_600_000));
        // Only 09:00: tomorrow's.
        assert_eq!(next_at("UTC", NOON, &[9 * 60], &[]), Some(NOON + 21 * 3_600_000));
        // Only on Mondays: six days on.
        assert_eq!(next_at("UTC", NOON, &[9 * 60], &[Weekday::Mon]), Some(NOON + 6 * 86_400_000 - 3 * 3_600_000));
        // 16:00 in Dubai is 12:00 UTC: not after now, so tomorrow's.
        assert_eq!(next_at("Asia/Dubai", NOON, &[16 * 60], &[]), Some(NOON + 86_400_000));
        assert_eq!(next_at("UTC", NOON, &[], &[]), None);
    }

    #[test]
    fn a_weekly_time_a_clock_change_skips_is_found_the_week_after() {
        use chrono::TimeZone;
        let berlin = chrono_tz::Europe::Berlin;
        // Sunday 21 Mar 2027, 03:00 in Berlin: that day's 02:30 has gone, and
        // the next Sunday's 02:30 is skipped as the clocks go forward.
        let after = berlin.with_ymd_and_hms(2027, 3, 21, 3, 0, 0).unwrap().timestamp_millis();
        let next = berlin.with_ymd_and_hms(2027, 4, 4, 2, 30, 0).unwrap().timestamp_millis();
        assert_eq!(next_at("Europe/Berlin", after, &[150], &[Weekday::Sun]), Some(next));
    }

    /// Tuesday 17 Nov 2026, 12:00 UTC.
    const NOON: Millis = 1_794_873_600_000 + 12 * 3_600_000;

    #[test]
    fn a_day_is_read_where_the_workspace_is() {
        assert_eq!(weekday("UTC", NOON), Weekday::Tue);
        assert_eq!(weekday("Europe/Paris", NOON), Weekday::Tue);
        // Thirteen hours ahead in November: already Wednesday.
        assert_eq!(weekday("Pacific/Auckland", NOON), Weekday::Wed);
        // Eleven hours behind: 01:00 on Tuesday.
        assert_eq!(weekday("Pacific/Pago_Pago", NOON), Weekday::Tue);
        assert_eq!(
            weekday("Pacific/Pago_Pago", NOON - 2 * 3_600_000),
            Weekday::Mon
        );
    }

    #[test]
    fn a_name_the_database_does_not_have_is_not_known() {
        assert!(known("Asia/Dubai"));
        assert!(known("UTC"));
        assert!(!known("Mars/Olympus"));
        // Empty or `auto`, any case: the hub's machine's.
        assert!(known("") && known("auto") && known("AUTO"));
        assert!(known(" Asia/Dubai ") && known(" auto ") && !known(" Mars/Olympus "));
    }
}
