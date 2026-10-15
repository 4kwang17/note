//! Pure helpers behind the grids: which line each event's bar takes in a week, how many
//! fit in a day, and the short labels the calendar shows.

use chrono::{Datelike, NaiveDate, NaiveTime, TimeDelta, TimeZone, Timelike};
use note_core::api::CalendarEvent;
use note_core::calendar::{CalendarView, event_day_range, visible_range};

/// An event's bar in one week: its line and the columns (0 = Monday) it covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bar {
    /// Index into the events the bars were made from.
    pub event: usize,
    pub slot: usize,
    pub first: usize,
    pub last: usize,
    /// The event began before this week.
    pub open_start: bool,
    /// The event goes on after this week.
    pub open_end: bool,
}

/// Bars for the events touching the week from `monday`. Earlier events come first, then
/// longer ones, all-day before timed, then by start and title; each takes the first line
/// that is free on all of its days, so a multi-day event stays on one line. The first line
/// of a `reserved` day is kept for something else (your workout).
pub fn week_bars<Tz: TimeZone>(events: &[CalendarEvent], monday: NaiveDate, tz: &Tz, reserved: [bool; 7], include: impl Fn(&CalendarEvent) -> bool) -> Vec<Bar> {
    let sunday = monday + TimeDelta::days(6);
    let mut spans: Vec<(usize, NaiveDate, NaiveDate)> = events
        .iter()
        .enumerate()
        .filter(|(_, e)| include(e))
        .filter_map(|(i, e)| {
            let (first, last) = event_day_range(e, tz);
            (first <= sunday && last >= monday).then_some((i, first, last))
        })
        .collect();
    spans.sort_by(|a, b| {
        let (ea, eb) = (&events[a.0], &events[b.0]);
        a.1.max(monday)
            .cmp(&b.1.max(monday))
            .then((b.2 - b.1).cmp(&(a.2 - a.1)))
            .then(eb.all_day.cmp(&ea.all_day))
            .then((ea.starts_at, ea.start_date).cmp(&(eb.starts_at, eb.start_date)))
            .then_with(|| ea.title.to_lowercase().cmp(&eb.title.to_lowercase()))
    });
    let mut taken: Vec<[bool; 7]> = vec![reserved];
    spans
        .into_iter()
        .map(|(event, start, end)| {
            let first = (start.max(monday) - monday).num_days() as usize;
            let last = (end.min(sunday) - monday).num_days() as usize;
            let mut slot = 0;
            while slot < taken.len() && taken[slot][first..=last].iter().any(|t| *t) {
                slot += 1;
            }
            if slot == taken.len() {
                taken.push([false; 7]);
            }
            for t in &mut taken[slot][first..=last] {
                *t = true;
            }
            Bar { event, slot, first, last, open_start: start < monday, open_end: end > sunday }
        })
        .collect()
}

/// For each day of a week: how many lines show bars, and how many events are left for a
/// "+N more" line under them. A day shows at most `max_bars` lines of bars (one more on a
/// `reserved` day, whose first line holds something else) within `lines` lines in all;
/// when some don't fit, the last line that fits says how many are hidden.
pub fn day_limits(bars: &[Bar], lines: usize, max_bars: usize, reserved: [bool; 7]) -> [(usize, usize); 7] {
    let mut out = [(0, 0); 7];
    for (col, slot) in out.iter_mut().enumerate() {
        let cap = lines.min(max_bars + usize::from(reserved[col]));
        let on_day: Vec<usize> = bars.iter().filter(|b| b.first <= col && col <= b.last).map(|b| b.slot).collect();
        let fits = on_day.iter().all(|s| *s < cap);
        let limit = if fits || lines > cap { cap } else { lines.saturating_sub(1) };
        *slot = (limit, on_day.iter().filter(|s| **s >= limit).count());
    }
    out
}

/// A typed time: "9", "930", "0930", "9:30", "09.30" or "21:15".
pub fn parse_time(text: &str) -> Option<NaiveTime> {
    let t = text.trim();
    let (h, m) = match t.split_once([':', '.']) {
        Some((h, m)) => (h, m),
        None if t.len() > 2 => t.split_at(t.len() - 2),
        None => (t, "0"),
    };
    if h.is_empty() || h.len() > 2 || m.is_empty() || m.len() > 2 || !(h.bytes().chain(m.bytes())).all(|b| b.is_ascii_digit()) {
        return None;
    }
    NaiveTime::from_hms_opt(h.parse().ok()?, m.parse().ok()?, 0)
}

/// "HH:MM", how time fields show a time.
pub fn time_text(t: NaiveTime) -> String {
    t.format("%H:%M").to_string()
}

/// "9am", "9:30am", "12pm": a start time on a small chip.
pub fn short_time(t: NaiveTime) -> String {
    let (pm, hour) = t.hour12();
    let suffix = if pm { "pm" } else { "am" };
    if t.minute() == 0 { format!("{hour}{suffix}") } else { format!("{hour}:{:02}{suffix}", t.minute()) }
}

/// "1 AM" … "11 PM": an hour line of the week view.
pub fn hour_label(hour: u32) -> String {
    let (pm, h) = NaiveTime::from_hms_opt(hour, 0, 0).map(|t| t.hour12()).unwrap_or((false, 12));
    format!("{h} {}", if pm { "PM" } else { "AM" })
}

/// The title in two parts, the months and the year: ("October", "2026"), ("Sep – Oct",
/// "2026") for a week across two months, or ("Dec 2026 – Jan 2027", "") across a new
/// year. `short` abbreviates a lone month.
pub fn title_parts(view: CalendarView, anchor: NaiveDate, short: bool) -> (String, String) {
    let (first, last) = match view {
        CalendarView::Month => (anchor, anchor),
        CalendarView::Week => visible_range(anchor, view),
    };
    if first.year() != last.year() {
        (format!("{} – {}", first.format("%b %Y"), last.format("%b %Y")), String::new())
    } else if first.month() != last.month() {
        (format!("{} – {}", first.format("%b"), last.format("%b")), first.year().to_string())
    } else {
        (first.format(if short { "%b" } else { "%B" }).to_string(), first.year().to_string())
    }
}

#[cfg(test)]
mod tests {
    use chrono::FixedOffset;
    use note_core::api::EventColor;
    use uuid::Uuid;

    use super::*;

    fn day(m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, m, d).unwrap()
    }

    fn all_day(start: NaiveDate, end: NaiveDate, title: &str) -> CalendarEvent {
        CalendarEvent {
            id: Uuid::new_v4(),
            workspace_id: Uuid::nil(),
            title: title.into(),
            all_day: true,
            starts_at: None,
            ends_at: None,
            start_date: Some(start),
            end_date: Some(end),
            page_id: None,
            color: EventColor::Default,
            created_by: None,
        }
    }

    fn timed(d: NaiveDate, hour: u32, title: &str) -> CalendarEvent {
        let start = d.and_hms_opt(hour, 0, 0).unwrap().and_utc();
        CalendarEvent { all_day: false, start_date: None, end_date: None, starts_at: Some(start), ends_at: Some(start + TimeDelta::hours(1)), ..all_day(d, d, title) }
    }

    #[test]
    fn multi_day_events_keep_their_line() {
        let monday = day(10, 12);
        let utc = FixedOffset::east_opt(0).unwrap();
        let events = vec![
            timed(day(10, 12), 9, "Standup"),
            all_day(day(10, 13), day(10, 15), "Offsite"),
            all_day(day(10, 14), day(10, 20), "Trip"),
            timed(day(10, 14), 8, "Gym"),
            all_day(day(10, 5), day(10, 12), "Last week"),
        ];
        let bars = week_bars(&events, monday, &utc, [false; 7], |_| true);
        let of = |title: &str| *bars.iter().find(|b| events[b.event].title == title).unwrap();
        assert_eq!((of("Last week").slot, of("Last week").first, of("Last week").last), (0, 0, 0));
        assert!(of("Last week").open_start && !of("Last week").open_end);
        assert_eq!(of("Standup").slot, 1);
        assert_eq!((of("Offsite").slot, of("Offsite").first, of("Offsite").last), (0, 1, 3));
        assert_eq!((of("Trip").slot, of("Trip").first, of("Trip").last), (1, 2, 6));
        assert!(of("Trip").open_end);
        // On Wednesday the timed event comes under both bars.
        assert_eq!(of("Gym").slot, 2);
        assert_eq!(week_bars(&events, monday, &utc, [false; 7], |e| e.all_day).len(), 3);
        // With Tuesday's first line kept, the offsite (Tue–Thu) moves down a line.
        let mut reserved = [false; 7];
        reserved[1] = true;
        let bars = week_bars(&events, monday, &utc, reserved, |_| true);
        let offsite = bars.iter().find(|b| events[b.event].title == "Offsite").unwrap();
        assert_eq!(offsite.slot, 1);
    }

    #[test]
    fn hidden_events_are_counted() {
        let bar = |slot, first, last| Bar { event: 0, slot, first, last, open_start: false, open_end: false };
        let bars = [bar(0, 0, 6), bar(1, 0, 0), bar(2, 0, 0), bar(3, 0, 0), bar(1, 3, 3)];
        // Room for four lines: three bars, then "+1 more" on Monday.
        let limits = day_limits(&bars, 4, 3, [false; 7]);
        assert_eq!(limits[0], (3, 1));
        assert_eq!(limits[3], (3, 0));
        // Room for two lines: one bar and "+3 more" on Monday; Thursday shows both.
        let limits = day_limits(&bars, 2, 3, [false; 7]);
        assert_eq!(limits[0], (1, 3));
        assert_eq!(limits[3], (2, 0));
        assert_eq!(day_limits(&[], 0, 3, [false; 7])[0], (0, 0));
        // A reserved first line doesn't count against the three bars.
        let limits = day_limits(&bars, 5, 3, [true; 7]);
        assert_eq!(limits[0], (4, 0));
    }

    #[test]
    fn times() {
        let t = |h, m| NaiveTime::from_hms_opt(h, m, 0);
        assert_eq!(parse_time("9"), t(9, 0));
        assert_eq!(parse_time(" 09:30 "), t(9, 30));
        assert_eq!(parse_time("930"), t(9, 30));
        assert_eq!(parse_time("2115"), t(21, 15));
        assert_eq!(parse_time("7.05"), t(7, 5));
        for bad in ["", "24:00", "9:60", "abc", "9:3x", "12345", ":30", "9:"] {
            assert_eq!(parse_time(bad), None, "{bad}");
        }
        assert_eq!(time_text(NaiveTime::from_hms_opt(7, 5, 0).unwrap()), "07:05");
        assert_eq!(short_time(NaiveTime::from_hms_opt(9, 0, 0).unwrap()), "9am");
        assert_eq!(short_time(NaiveTime::from_hms_opt(12, 30, 0).unwrap()), "12:30pm");
        assert_eq!(short_time(NaiveTime::from_hms_opt(0, 15, 0).unwrap()), "12:15am");
        assert_eq!(hour_label(13), "1 PM");
        assert_eq!(hour_label(0), "12 AM");
    }

    #[test]
    fn titles() {
        assert_eq!(title_parts(CalendarView::Month, day(10, 14), false), ("October".into(), "2026".into()));
        assert_eq!(title_parts(CalendarView::Month, day(10, 14), true), ("Oct".into(), "2026".into()));
        assert_eq!(title_parts(CalendarView::Week, day(10, 14), false), ("October".into(), "2026".into()));
        assert_eq!(title_parts(CalendarView::Week, day(10, 1), false), ("Sep – Oct".into(), "2026".into()));
        assert_eq!(title_parts(CalendarView::Week, day(12, 31), false), ("Dec 2026 – Jan 2027".into(), String::new()));
    }
}
