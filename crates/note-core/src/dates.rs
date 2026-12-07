//! Days and local times: `YYYY-MM-DD` keys, and local times as instants. A local time that a
//! DST change skips or repeats resolves like JavaScript's `Date`: a skipped time moves forward by
//! the gap (02:30 becomes 03:30), a repeated one is its first occurrence.

use chrono::{DateTime, NaiveDate, NaiveDateTime, NaiveTime, Offset, TimeDelta, TimeZone, Utc};

/// `YYYY-MM-DD`: how days are named in the API and in page titles.
pub fn date_key(day: NaiveDate) -> String {
    day.format("%Y-%m-%d").to_string()
}

/// A strict `YYYY-MM-DD` key (four-digit year, two-digit month and day) of a real date.
pub fn parse_date_key(key: &str) -> Option<NaiveDate> {
    let b = key.as_bytes();
    let digits = |from: usize, to: usize| b[from..to].iter().all(u8::is_ascii_digit);
    if b.len() != 10
        || b[4] != b'-'
        || b[7] != b'-'
        || !digits(0, 4)
        || !digits(5, 7)
        || !digits(8, 10)
    {
        return None;
    }
    NaiveDate::from_ymd_opt(
        key[0..4].parse().ok()?,
        key[5..7].parse().ok()?,
        key[8..10].parse().ok()?,
    )
}

/// The instant of a local date and time in `tz` (see the module docs for DST changes).
pub fn local_instant<Tz: TimeZone>(day: NaiveDate, time: NaiveTime, tz: &Tz) -> DateTime<Utc> {
    resolve(day.and_time(time), tz)
}

/// A local time as an instant; a time in a DST gap is read with the offset from before it.
fn resolve<Tz: TimeZone>(local: NaiveDateTime, tz: &Tz) -> DateTime<Utc> {
    match tz.from_local_datetime(&local).earliest() {
        Some(t) => t.with_timezone(&Utc),
        None => {
            let before = tz
                .offset_from_utc_datetime(&(local - TimeDelta::days(1)))
                .fix();
            (local - TimeDelta::seconds(before.local_minus_utc().into())).and_utc()
        }
    }
}

/// The local date and time of an instant.
pub fn to_local<Tz: TimeZone>(t: DateTime<Utc>, tz: &Tz) -> NaiveDateTime {
    t.with_timezone(tz).naive_local()
}

#[cfg(test)]
mod tests {
    use chrono::{FixedOffset, MappedLocalTime};

    use super::*;

    fn day(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    fn zone(hours: i32) -> FixedOffset {
        FixedOffset::east_opt(hours * 3600).unwrap()
    }

    /// Central European Time with its 2026 DST changes (no tz database here).
    #[derive(Clone, Copy, Debug)]
    struct Berlin;

    impl TimeZone for Berlin {
        type Offset = FixedOffset;

        fn from_offset(_: &FixedOffset) -> Self {
            Berlin
        }

        fn offset_from_local_date(&self, local: &NaiveDate) -> MappedLocalTime<FixedOffset> {
            self.offset_from_local_datetime(&local.and_time(NaiveTime::MIN))
        }

        fn offset_from_local_datetime(&self, local: &NaiveDateTime) -> MappedLocalTime<FixedOffset> {
            let fits = |hours: i32| (self.offset_from_utc_datetime(&(*local - TimeDelta::hours(hours.into()))) == zone(hours)).then(|| zone(hours));
            match (fits(2), fits(1)) {
                (Some(summer), Some(winter)) => MappedLocalTime::Ambiguous(summer, winter),
                (Some(offset), None) | (None, Some(offset)) => MappedLocalTime::Single(offset),
                (None, None) => MappedLocalTime::None,
            }
        }

        fn offset_from_utc_date(&self, utc: &NaiveDate) -> FixedOffset {
            self.offset_from_utc_datetime(&utc.and_time(NaiveTime::MIN))
        }

        fn offset_from_utc_datetime(&self, utc: &NaiveDateTime) -> FixedOffset {
            let summer = day(2026, 3, 29).and_hms_opt(1, 0, 0).unwrap()..day(2026, 10, 25).and_hms_opt(1, 0, 0).unwrap();
            zone(if summer.contains(utc) { 2 } else { 1 })
        }
    }

    #[test]
    fn date_keys() {
        assert_eq!(parse_date_key("2026-03-29").map(date_key).as_deref(), Some("2026-03-29"));
        assert_eq!(parse_date_key("2026-02-28"), Some(day(2026, 2, 28)));
        for bad in ["2026-02-30", "2026-2-3", "2026-02-3", "+2026-02-03", "2026/02/03", "2026-02-03T00:00", "", "2026-1٣-03"] {
            assert_eq!(parse_date_key(bad), None, "{bad}");
        }
    }

    #[test]
    fn local_times_skipped_or_repeated_by_dst_resolve_like_javascript() {
        let at = |(y, m, d), h, min| local_instant(day(y, m, d), NaiveTime::from_hms_opt(h, min, 0).unwrap(), &Berlin);
        let utc = |s: &str| s.parse::<DateTime<Utc>>().unwrap();
        assert_eq!(at((2026, 3, 29), 2, 30), utc("2026-03-29T01:30:00Z"));
        assert_eq!(to_local(at((2026, 3, 29), 2, 30), &Berlin).time(), NaiveTime::from_hms_opt(3, 30, 0).unwrap());
        assert_eq!(at((2026, 10, 25), 2, 30), utc("2026-10-25T00:30:00Z"));
        assert_eq!(at((2026, 7, 1), 12, 0), utc("2026-07-01T10:00:00Z"));
    }
}
