//! The reader's time zone for the reports: their hours, days, weeks and months, also across a
//! change to or from summer time. `zone=Europe/Berlin` (an IANA name) follows the zone's rules;
//! `tz` (minutes east of UTC) is one offset for the whole report, for a caller that sends no
//! zone (and an admin talking to an older site server, which reads only `tz`).

use jiff::Timestamp;
use jiff::tz::TimeZone;

/// How far around the report the zone's changes are looked up: a month's bucket begins up to a
/// month before the report, and a cohort's week a week.
const MARGIN: i64 = 40 * 86_400;

/// An offset from UTC (seconds) that may change within the report: the one before the first
/// change, and each change after it (from when, the offset then), in time order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Zone {
    base: i64,
    changes: Vec<(i64, i64)>,
}

impl Zone {
    /// One offset (seconds east of UTC) all the time.
    pub fn fixed(offset: i64) -> Self {
        Self { base: offset, changes: Vec::new() }
    }

    /// A zone by its IANA name over `from`..`to` (unix seconds); `None` for a name the server
    /// does not know.
    pub fn named(name: &str, from: i64, to: i64) -> Option<Self> {
        let tz = TimeZone::get(name).ok()?;
        let lo = Timestamp::from_second(from.saturating_sub(MARGIN)).ok()?;
        let base = i64::from(tz.to_offset(lo).seconds());
        let mut changes = Vec::new();
        for t in tz.following(lo) {
            let at = t.timestamp().as_second();
            if at > to.saturating_add(MARGIN) || changes.len() >= 1000 {
                break;
            }
            changes.push((at, i64::from(t.offset().seconds())));
        }
        Some(Self { base, changes })
    }

    /// The offset at a moment.
    pub fn offset(&self, t: i64) -> i64 {
        match self.changes.partition_point(|(at, _)| *at <= t) {
            0 => self.base,
            i => self.changes[i - 1].1,
        }
    }

    /// A moment on the reader's clock (seconds since 1970-01-01 00:00 there).
    pub fn local(&self, t: i64) -> i64 {
        t + self.offset(t)
    }

    /// When the reader's clock shows `local`. A time the clock went through twice (the hour
    /// summer time ends) is the first one; a time it skipped (the hour it begins) is the moment
    /// of the jump, when the clock showed the next existing time.
    pub fn moment(&self, local: i64) -> i64 {
        // each span the clock kept one offset: from when, until when, the offset
        let spans = std::iter::once((i64::MIN, self.base)).chain(self.changes.iter().copied());
        let ends = self.changes.iter().map(|(at, _)| *at).chain(std::iter::once(i64::MAX));
        for ((start, offset), end) in spans.zip(ends) {
            let t = local - offset;
            if t >= start && t < end {
                return t;
            }
        }
        // skipped: the change whose jump went over it
        let mut before = self.base;
        for &(at, offset) in &self.changes {
            if local >= at + before && local < at + offset {
                return at;
            }
            before = offset;
        }
        local - self.base
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summer_time_in_berlin() {
        // 2026-03-29 01:00 UTC the clocks went from 02:00 to 03:00; 2026-10-25 01:00 UTC from
        // 03:00 back to 02:00
        let (spring, autumn) = (1_774_746_000, 1_792_890_000);
        let z = Zone::named("Europe/Berlin", spring - 86_400, autumn + 86_400).unwrap();
        assert_eq!((z.offset(spring - 1), z.offset(spring), z.offset(autumn - 1), z.offset(autumn)), (3600, 7200, 7200, 3600));
        // midnight of a summer day is 22:00 UTC the day before, of a winter day 23:00
        let day = |t: i64| z.local(t).div_euclid(86_400) * 86_400;
        assert_eq!(z.moment(day(spring + 3600)), spring - 2 * 3600);
        assert_eq!(z.moment(day(autumn + 3600)), autumn - 3 * 3600);
        assert_eq!(z.moment(day(autumn + 86_400)), autumn + 22 * 3600, "the next day: winter time");
        // 00:30 on a summer night is the day it says, not the day before
        let summer_night = spring + 86_400 * 30 + 21 * 3600 + 1800;
        assert_eq!(z.local(summer_night).rem_euclid(86_400), 1800);
        // 02:30 that never was: the jump; 02:30 that was twice: the first
        assert_eq!(z.moment(z.local(spring - 1) + 1 + 1800), spring);
        assert_eq!(z.moment(z.local(autumn) + 1800), autumn - 3600 + 1800);
        // a zone it does not know
        assert!(Zone::named("Mars/Olympus", 0, 1).is_none());
        // one offset
        let f = Zone::fixed(3 * 3600);
        assert_eq!((f.offset(spring), f.moment(f.local(spring))), (3 * 3600, spring));
    }
}
