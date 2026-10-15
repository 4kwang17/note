//! Calendar date math: month and week grids, the days an event covers, moving events and
//! placing them on the week view's time grid, and the rules for event input.
//!
//! Days are plain dates and weeks start on Monday. Timed events are instants shown in the
//! viewer's time zone `tz` (the app passes [`chrono::Local`]); all-day events are inclusive
//! date ranges. A local time that a DST change skips or repeats resolves like JavaScript's
//! `Date`: a skipped time moves forward by the gap (02:30 becomes 03:30), a repeated one is
//! its first occurrence.

use std::cmp::Ordering;

use chrono::{
    DateTime, Datelike, Months, NaiveDate, NaiveDateTime, NaiveTime, Offset, TimeDelta, TimeZone,
    Timelike, Utc,
};
use serde::{Deserialize, Serialize};

use crate::api::{CalendarEvent, EventInput, EventRange};

/// Title of the page that holds a member's daily notes.
pub const DAILY_NOTES_TITLE: &str = "Daily notes";
/// Icon of the daily notes page.
pub const DAILY_NOTES_ICON: &str = "📅";

/// What the calendar shows: a month (six weeks) or a week.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CalendarView {
    #[default]
    Month,
    Week,
}

/// When an event happens: the timing fields shared by [`CalendarEvent`] and [`EventInput`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EventTiming {
    pub all_day: bool,
    pub starts_at: Option<DateTime<Utc>>,
    pub ends_at: Option<DateTime<Utc>>,
    pub start_date: Option<NaiveDate>,
    pub end_date: Option<NaiveDate>,
}

impl From<&CalendarEvent> for EventTiming {
    fn from(e: &CalendarEvent) -> Self {
        EventTiming {
            all_day: e.all_day,
            starts_at: e.starts_at,
            ends_at: e.ends_at,
            start_date: e.start_date,
            end_date: e.end_date,
        }
    }
}

impl EventTiming {
    /// Gives an event this timing.
    pub fn apply_to(self, e: &mut CalendarEvent) {
        e.all_day = self.all_day;
        e.starts_at = self.starts_at;
        e.ends_at = self.ends_at;
        e.start_date = self.start_date;
        e.end_date = self.end_date;
    }
}

/// An event's dates (all-day) or instants (timed).
enum Span {
    Dates(NaiveDate, NaiveDate),
    Instants(DateTime<Utc>, DateTime<Utc>),
}

/// `None` when the event lacks the dates or instants its kind needs.
fn span(t: EventTiming) -> Option<Span> {
    if t.all_day {
        Some(Span::Dates(t.start_date?, t.end_date?))
    } else {
        Some(Span::Instants(t.starts_at?, t.ends_at?))
    }
}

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

/// The title of the daily note for `day`: its date key.
pub fn daily_note_title(day: NaiveDate) -> String {
    date_key(day)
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

/// Local midnight of `day`, as an instant.
pub fn local_midnight<Tz: TimeZone>(day: NaiveDate, tz: &Tz) -> DateTime<Utc> {
    local_instant(day, NaiveTime::MIN, tz)
}

/// The local date and time of an instant.
pub fn to_local<Tz: TimeZone>(t: DateTime<Utc>, tz: &Tz) -> NaiveDateTime {
    t.with_timezone(tz).naive_local()
}

/// The local day of an instant.
pub fn local_date<Tz: TimeZone>(t: DateTime<Utc>, tz: &Tz) -> NaiveDate {
    to_local(t, tz).date()
}

fn start_of_week(day: NaiveDate) -> NaiveDate {
    day - TimeDelta::days(day.weekday().num_days_from_monday().into())
}

fn start_of_month(day: NaiveDate) -> NaiveDate {
    day - TimeDelta::days(day.day0().into())
}

/// The 6×7 days shown for the month containing `anchor`, from the Monday on or before the 1st.
pub fn month_grid(anchor: NaiveDate) -> Vec<NaiveDate> {
    start_of_week(start_of_month(anchor))
        .iter_days()
        .take(42)
        .collect()
}

/// Monday to Sunday of the week containing `anchor`.
pub fn week_days(anchor: NaiveDate) -> Vec<NaiveDate> {
    start_of_week(anchor).iter_days().take(7).collect()
}

/// The anchor `step` months away (from the 1st, so no day overflows) or `step` weeks away.
pub fn step_anchor(anchor: NaiveDate, view: CalendarView, step: i32) -> NaiveDate {
    match view {
        CalendarView::Month => {
            let first = start_of_month(anchor);
            let months = Months::new(step.unsigned_abs());
            if step < 0 {
                first.checked_sub_months(months)
            } else {
                first.checked_add_months(months)
            }
            .unwrap_or(first)
        }
        CalendarView::Week => anchor + TimeDelta::weeks(step.into()),
    }
}

/// First and last day shown in the view.
pub fn visible_range(anchor: NaiveDate, view: CalendarView) -> (NaiveDate, NaiveDate) {
    let (first, days) = match view {
        CalendarView::Month => (start_of_week(start_of_month(anchor)), 42),
        CalendarView::Week => (start_of_week(anchor), 7),
    };
    (first, first + TimeDelta::days(days - 1))
}

/// The days `first..=last` with the instants that bound them: local midnight of `first` up
/// to local midnight after `last`.
pub fn range_instants<Tz: TimeZone>(first: NaiveDate, last: NaiveDate, tz: &Tz) -> EventRange {
    EventRange {
        first_day: first,
        last_day: last,
        from: local_midnight(first, tz),
        to: local_midnight(last + TimeDelta::days(1), tz),
    }
}

/// Whether an event belongs in a range (what the server lists): a timed event starts before
/// `to` and ends at or after `from`; an all-day event shares a day with it.
pub fn event_in_range(e: &CalendarEvent, range: &EventRange) -> bool {
    match span(e.into()) {
        Some(Span::Dates(start, end)) => start <= range.last_day && end >= range.first_day,
        Some(Span::Instants(start, end)) => start < range.to && end >= range.from,
        None => false,
    }
}

/// The local days an event covers, inclusive. A timed event ending exactly at midnight
/// doesn't cover the day it ends on. An event lacking its dates or instants covers none:
/// `(NaiveDate::MAX, NaiveDate::MIN)`.
pub fn event_day_range<Tz: TimeZone>(e: &CalendarEvent, tz: &Tz) -> (NaiveDate, NaiveDate) {
    match span(e.into()) {
        Some(Span::Dates(first, last)) => (first, last),
        Some(Span::Instants(start, end)) => {
            let first = local_date(start, tz);
            let end_local = to_local(end, tz);
            let mut last = end_local.date();
            let at_midnight =
                end_local.hour() == 0 && end_local.minute() == 0 && end_local.second() == 0;
            if at_midnight && end > start && last != first {
                last -= TimeDelta::days(1);
            }
            (first, last)
        }
        None => (NaiveDate::MAX, NaiveDate::MIN),
    }
}

/// Whether `day` is one of the event's days (see [`event_day_range`]).
pub fn event_covers_day<Tz: TimeZone>(e: &CalendarEvent, day: NaiveDate, tz: &Tz) -> bool {
    let (first, last) = event_day_range(e, tz);
    first <= day && day <= last
}

/// Case-insensitive order, lowercase first when only case differs (close to `localeCompare`).
fn locale_cmp(a: &str, b: &str) -> Ordering {
    a.to_lowercase()
        .cmp(&b.to_lowercase())
        .then_with(|| b.cmp(a))
}

/// The events on a day: all-day ones first, then by start, then by title.
pub fn events_on_day<'a, Tz: TimeZone>(
    events: &'a [CalendarEvent],
    day: NaiveDate,
    tz: &Tz,
) -> Vec<&'a CalendarEvent> {
    let mut on_day: Vec<&CalendarEvent> = events
        .iter()
        .filter(|e| event_covers_day(e, day, tz))
        .collect();
    on_day.sort_by(|a, b| {
        b.all_day
            .cmp(&a.all_day)
            .then_with(|| (a.starts_at, a.start_date).cmp(&(b.starts_at, b.start_date)))
            .then_with(|| locale_cmp(&a.title, &b.title))
    });
    on_day
}

/// The timing moved so that its day `from` lands on `to`, keeping its length and, for a
/// timed event, its local time of day (also across a DST change).
pub fn move_event<Tz: TimeZone>(
    timing: &EventTiming,
    from: NaiveDate,
    to: NaiveDate,
    tz: &Tz,
) -> EventTiming {
    let days = TimeDelta::days((to - from).num_days());
    if timing.all_day {
        let shift = |d: Option<NaiveDate>| d.map(|d| d + days);
        EventTiming {
            all_day: true,
            starts_at: None,
            ends_at: None,
            start_date: shift(timing.start_date),
            end_date: shift(timing.end_date),
        }
    } else {
        let shift = |t: Option<DateTime<Utc>>| {
            t.map(|t| {
                if days.is_zero() {
                    t
                } else {
                    resolve(to_local(t, tz) + days, tz)
                }
            })
        };
        EventTiming {
            all_day: false,
            starts_at: shift(timing.starts_at),
            ends_at: shift(timing.ends_at),
            start_date: None,
            end_date: None,
        }
    }
}

/// Where a timed event sits in one day of the week view: `(top, height)` in minutes from
/// local midnight on a 24-hour grid, clipped to the day and at least 15 minutes tall. Days
/// of 23 or 25 hours (DST changes) are scaled to the grid. `None` for all-day events and
/// days the event doesn't cover.
pub fn timed_slot<Tz: TimeZone>(e: &CalendarEvent, day: NaiveDate, tz: &Tz) -> Option<(f32, f32)> {
    if e.all_day || !event_covers_day(e, day, tz) {
        return None;
    }
    let day_start = local_midnight(day, tz);
    let day_end = local_midnight(day + TimeDelta::days(1), tz);
    let minutes = |t: DateTime<Utc>| (t - day_start).num_milliseconds() as f64 / 60_000.0;
    let scale = 1440.0 / minutes(day_end);
    let top = minutes(e.starts_at?.max(day_start));
    let end = minutes(e.ends_at?.min(day_end));
    Some(((top * scale) as f32, ((end - top) * scale).max(15.0) as f32))
}

/// Side-by-side columns for the overlapping timed events of one day. For each
/// `(top, height)` slot, in input order: its lane, and the number of lanes in its cluster of
/// overlapping slots. Slots are placed by top (the taller first on ties), each in the first
/// lane free by then.
pub fn layout_lanes(slots: &[(f32, f32)]) -> Vec<(usize, usize)> {
    let mut order: Vec<usize> = (0..slots.len()).collect();
    order.sort_by(|&a, &b| {
        slots[a]
            .0
            .total_cmp(&slots[b].0)
            .then(slots[b].1.total_cmp(&slots[a].1))
    });
    let mut out = vec![(0, 0); slots.len()];
    let mut cluster: Vec<usize> = Vec::new();
    let mut lane_ends: Vec<f32> = Vec::new();
    let mut cluster_end = f32::NEG_INFINITY;
    for i in order {
        let (top, height) = slots[i];
        if top >= cluster_end {
            for &j in &cluster {
                out[j].1 = lane_ends.len();
            }
            cluster.clear();
            lane_ends.clear();
            cluster_end = f32::NEG_INFINITY;
        }
        let lane = lane_ends
            .iter()
            .position(|&end| end <= top)
            .unwrap_or(lane_ends.len());
        if lane == lane_ends.len() {
            lane_ends.push(top + height);
        } else {
            lane_ends[lane] = top + height;
        }
        cluster_end = cluster_end.max(top + height);
        cluster.push(i);
        out[i].0 = lane;
    }
    for &j in &cluster {
        out[j].1 = lane_ends.len();
    }
    out
}

/// Checks an event from the dialog and returns it with the title trimmed. The error is the
/// message to show.
pub fn validate_event(input: &EventInput) -> Result<EventInput, String> {
    let title = input.title.trim();
    if title.is_empty() {
        return Err("Title is required".into());
    }
    if title.chars().count() > 200 {
        return Err("Title is too long".into());
    }
    if input.all_day {
        match (input.start_date, input.end_date) {
            (Some(start), Some(end)) if input.starts_at.is_none() && input.ends_at.is_none() => {
                if end < start {
                    return Err("End date is before the start date".into());
                }
            }
            _ => return Err("All-day events need a start and end date".into()),
        }
    } else {
        match (input.starts_at, input.ends_at) {
            (Some(start), Some(end)) if input.start_date.is_none() && input.end_date.is_none() => {
                if end < start {
                    return Err("End time is before the start time".into());
                }
            }
            _ => return Err("Timed events need a start and end time".into()),
        }
    }
    Ok(EventInput {
        title: title.to_string(),
        ..input.clone()
    })
}

/// The input that saves an event as it is (after a move, or to recreate it on Undo).
pub fn event_input(e: &CalendarEvent) -> EventInput {
    EventInput {
        title: e.title.clone(),
        all_day: e.all_day,
        starts_at: e.starts_at,
        ends_at: e.ends_at,
        start_date: e.start_date,
        end_date: e.end_date,
        page_id: e.page_id,
        color: e.color,
    }
}

/// "9:30 AM – 10:00 AM" in the viewer's time zone (12-hour clock, as the web app shows it in
/// English); empty for all-day events.
pub fn time_label<Tz: TimeZone>(e: &CalendarEvent, tz: &Tz) -> String {
    let clock = |t: DateTime<Utc>| to_local(t, tz).format("%-I:%M %p").to_string();
    match span(e.into()) {
        Some(Span::Instants(start, end)) => format!("{} – {}", clock(start), clock(end)),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use chrono::{FixedOffset, MappedLocalTime};
    use uuid::Uuid;

    use super::*;
    use crate::api::EventColor;

    fn day(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    fn zone(hours: i32) -> FixedOffset {
        FixedOffset::east_opt(hours * 3600).unwrap()
    }

    /// Zones to run the local-time cases in ("whatever the test machine's zone").
    fn zones() -> [FixedOffset; 4] {
        [
            zone(0),
            zone(9),
            zone(-7),
            FixedOffset::east_opt(5 * 3600 + 1800).unwrap(),
        ]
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

        fn offset_from_local_datetime(
            &self,
            local: &NaiveDateTime,
        ) -> MappedLocalTime<FixedOffset> {
            let fits = |hours: i32| {
                (self.offset_from_utc_datetime(&(*local - TimeDelta::hours(hours.into())))
                    == zone(hours))
                .then(|| zone(hours))
            };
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
            let summer = day(2026, 3, 29).and_hms_opt(1, 0, 0).unwrap()
                ..day(2026, 10, 25).and_hms_opt(1, 0, 0).unwrap();
            zone(if summer.contains(utc) { 2 } else { 1 })
        }
    }

    fn at<Tz: TimeZone>(tz: &Tz, (y, m, d): (i32, u32, u32), h: u32, min: u32) -> DateTime<Utc> {
        local_instant(
            day(y, m, d),
            NaiveTime::from_hms_opt(h, min, 0).unwrap(),
            tz,
        )
    }

    fn utc(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }

    fn event(title: &str) -> CalendarEvent {
        CalendarEvent {
            id: Uuid::nil(),
            workspace_id: Uuid::nil(),
            title: title.into(),
            all_day: false,
            starts_at: None,
            ends_at: None,
            start_date: None,
            end_date: None,
            page_id: None,
            color: EventColor::Default,
            created_by: None,
        }
    }

    fn timed(start: DateTime<Utc>, end: DateTime<Utc>, title: &str) -> CalendarEvent {
        CalendarEvent {
            starts_at: Some(start),
            ends_at: Some(end),
            ..event(title)
        }
    }

    fn all_day(start: NaiveDate, end: NaiveDate, title: &str) -> CalendarEvent {
        CalendarEvent {
            all_day: true,
            start_date: Some(start),
            end_date: Some(end),
            ..event(title)
        }
    }

    #[test]
    fn date_keys() {
        assert_eq!(
            parse_date_key("2026-03-29").map(date_key).as_deref(),
            Some("2026-03-29")
        );
        assert_eq!(parse_date_key("2026-02-28"), Some(day(2026, 2, 28)));
        for bad in [
            "2026-02-30",
            "2026-2-3",
            "2026-02-3",
            "+2026-02-03",
            "2026/02/03",
            "2026-02-03T00:00",
            "",
            "2026-1٣-03",
        ] {
            assert_eq!(parse_date_key(bad), None, "{bad}");
        }
        assert_eq!(daily_note_title(day(2026, 10, 9)), "2026-10-09");
        for tz in zones() {
            assert_eq!(
                to_local(local_midnight(day(2026, 10, 9), &tz), &tz).time(),
                NaiveTime::MIN
            );
        }
    }

    #[test]
    fn month_grid_has_42_days_from_the_monday_on_or_before_the_1st() {
        let days = month_grid(day(2026, 10, 15));
        assert_eq!(days.len(), 42);
        assert_eq!(days[0], day(2026, 9, 28));
        assert_eq!(days[3], day(2026, 10, 1));
        assert_eq!(days[41], day(2026, 11, 8));
        assert_eq!(month_grid(day(2026, 6, 20))[0], day(2026, 6, 1));
    }

    #[test]
    fn week_runs_monday_to_sunday() {
        assert_eq!(
            week_days(day(2026, 10, 11)),
            (5..=11).map(|d| day(2026, 10, d)).collect::<Vec<_>>()
        );
        assert_eq!(week_days(day(2026, 10, 5))[0], day(2026, 10, 5));
    }

    #[test]
    fn steps_by_month_from_the_1st_and_by_week() {
        assert_eq!(
            step_anchor(day(2026, 1, 31), CalendarView::Month, 1),
            day(2026, 2, 1)
        );
        assert_eq!(
            step_anchor(day(2026, 1, 31), CalendarView::Month, -1),
            day(2025, 12, 1)
        );
        assert_eq!(
            step_anchor(day(2026, 3, 31), CalendarView::Month, 14),
            day(2027, 5, 1)
        );
        assert_eq!(
            step_anchor(day(2026, 1, 31), CalendarView::Week, -1),
            day(2026, 1, 24)
        );
        assert_eq!(
            step_anchor(day(2026, 1, 31), CalendarView::Week, 2),
            day(2026, 2, 14)
        );
    }

    #[test]
    fn visible_range_spans_the_grid() {
        assert_eq!(
            visible_range(day(2026, 10, 9), CalendarView::Week),
            (day(2026, 10, 5), day(2026, 10, 11))
        );
        assert_eq!(
            visible_range(day(2026, 10, 9), CalendarView::Month),
            (day(2026, 9, 28), day(2026, 11, 8))
        );
    }

    #[test]
    fn range_instants_run_from_local_midnight_to_the_midnight_after() {
        let r = range_instants(day(2026, 10, 5), day(2026, 10, 11), &zone(9));
        assert_eq!(
            (r.first_day, r.last_day),
            (day(2026, 10, 5), day(2026, 10, 11))
        );
        assert_eq!(r.from, utc("2026-10-04T15:00:00Z"));
        assert_eq!(r.to, utc("2026-10-11T15:00:00Z"));
        let dst = range_instants(day(2026, 3, 23), day(2026, 3, 29), &Berlin);
        assert_eq!(dst.from, utc("2026-03-22T23:00:00Z"));
        assert_eq!(dst.to, utc("2026-03-29T22:00:00Z"));
    }

    #[test]
    fn events_in_range() {
        let tz = zone(9);
        let r = range_instants(day(2026, 10, 5), day(2026, 10, 11), &tz);
        assert!(event_in_range(
            &timed(
                at(&tz, (2026, 10, 4), 23, 0),
                at(&tz, (2026, 10, 5), 0, 0),
                "edge"
            ),
            &r
        ));
        assert!(!event_in_range(
            &timed(
                at(&tz, (2026, 10, 12), 0, 0),
                at(&tz, (2026, 10, 12), 1, 0),
                "after"
            ),
            &r
        ));
        assert!(event_in_range(
            &all_day(day(2026, 9, 30), day(2026, 10, 5), "span"),
            &r
        ));
        assert!(!event_in_range(
            &all_day(day(2026, 10, 12), day(2026, 10, 12), "after"),
            &r
        ));
        assert!(!event_in_range(&event("no times"), &r));
    }

    #[test]
    fn timed_event_ending_at_midnight_does_not_spill_into_the_next_day() {
        for tz in zones() {
            let e = timed(
                at(&tz, (2026, 10, 9), 22, 0),
                at(&tz, (2026, 10, 10), 0, 0),
                "e",
            );
            assert_eq!(
                event_day_range(&e, &tz),
                (day(2026, 10, 9), day(2026, 10, 9))
            );
            let zero = timed(
                at(&tz, (2026, 10, 10), 0, 0),
                at(&tz, (2026, 10, 10), 0, 0),
                "e",
            );
            assert_eq!(
                event_day_range(&zero, &tz),
                (day(2026, 10, 10), day(2026, 10, 10))
            );
        }
    }

    #[test]
    fn overnight_event_covers_both_days() {
        for tz in zones() {
            let e = timed(
                at(&tz, (2026, 10, 9), 22, 0),
                at(&tz, (2026, 10, 10), 2, 0),
                "e",
            );
            assert_eq!(
                event_day_range(&e, &tz),
                (day(2026, 10, 9), day(2026, 10, 10))
            );
            assert!(event_covers_day(&e, day(2026, 10, 10), &tz));
            assert!(!event_covers_day(&e, day(2026, 10, 11), &tz));
        }
        assert!(!event_covers_day(
            &event("no times"),
            day(2026, 10, 9),
            &zone(0)
        ));
    }

    #[test]
    fn orders_all_day_first_then_by_start() {
        for tz in zones() {
            let late = timed(
                at(&tz, (2026, 10, 9), 15, 0),
                at(&tz, (2026, 10, 9), 16, 0),
                "late",
            );
            let early = timed(
                at(&tz, (2026, 10, 9), 8, 0),
                at(&tz, (2026, 10, 9), 9, 0),
                "early",
            );
            let same = timed(
                at(&tz, (2026, 10, 9), 8, 0),
                at(&tz, (2026, 10, 9), 9, 0),
                "Another",
            );
            let span = all_day(day(2026, 10, 8), day(2026, 10, 10), "span");
            let other = all_day(day(2026, 10, 11), day(2026, 10, 11), "other");
            let events = [late, early, span, other, same];
            let titles: Vec<&str> = events_on_day(&events, day(2026, 10, 9), &tz)
                .iter()
                .map(|e| e.title.as_str())
                .collect();
            assert_eq!(titles, ["span", "Another", "early", "late"]);
        }
    }

    #[test]
    fn moving_an_all_day_event_shifts_its_dates() {
        let e = all_day(day(2026, 10, 8), day(2026, 10, 10), "e");
        let moved = move_event(&(&e).into(), day(2026, 10, 9), day(2026, 10, 20), &zone(0));
        assert_eq!(
            (moved.start_date, moved.end_date),
            (Some(day(2026, 10, 19)), Some(day(2026, 10, 21)))
        );
        assert!(moved.all_day && moved.starts_at.is_none());
    }

    #[test]
    fn moving_keeps_the_local_time_of_day() {
        for tz in zones() {
            let e = timed(
                at(&tz, (2026, 3, 20), 9, 30),
                at(&tz, (2026, 3, 20), 10, 15),
                "e",
            );
            let moved = move_event(&(&e).into(), day(2026, 3, 20), day(2026, 4, 3), &tz);
            assert_eq!(moved.starts_at, Some(at(&tz, (2026, 4, 3), 9, 30)));
            assert_eq!(moved.ends_at, Some(at(&tz, (2026, 4, 3), 10, 15)));
        }
    }

    #[test]
    fn moving_keeps_the_local_time_of_day_across_a_dst_change() {
        let e = timed(
            at(&Berlin, (2026, 3, 20), 9, 30),
            at(&Berlin, (2026, 3, 20), 10, 15),
            "e",
        );
        assert_eq!(e.starts_at, Some(utc("2026-03-20T08:30:00Z")));
        let moved = move_event(&(&e).into(), day(2026, 3, 20), day(2026, 4, 3), &Berlin);
        assert_eq!(moved.starts_at, Some(utc("2026-04-03T07:30:00Z")));
        assert_eq!(
            to_local(moved.ends_at.unwrap(), &Berlin),
            day(2026, 4, 3).and_hms_opt(10, 15, 0).unwrap()
        );
        let back = move_event(&moved, day(2026, 4, 3), day(2026, 3, 20), &Berlin);
        assert_eq!((back.starts_at, back.ends_at), (e.starts_at, e.ends_at));
        let mut copy = e.clone();
        moved.apply_to(&mut copy);
        assert_eq!(
            event_day_range(&copy, &Berlin),
            (day(2026, 4, 3), day(2026, 4, 3))
        );
    }

    #[test]
    fn local_times_skipped_or_repeated_by_dst_resolve_like_javascript() {
        assert_eq!(
            at(&Berlin, (2026, 3, 29), 2, 30),
            utc("2026-03-29T01:30:00Z")
        );
        assert_eq!(
            to_local(at(&Berlin, (2026, 3, 29), 2, 30), &Berlin).time(),
            NaiveTime::from_hms_opt(3, 30, 0).unwrap()
        );
        assert_eq!(
            at(&Berlin, (2026, 10, 25), 2, 30),
            utc("2026-10-25T00:30:00Z")
        );
        assert_eq!(
            at(&Berlin, (2026, 7, 1), 12, 0),
            utc("2026-07-01T10:00:00Z")
        );
    }

    #[test]
    fn timed_slot_places_an_event_by_minutes_from_midnight() {
        for tz in zones() {
            let e = timed(
                at(&tz, (2026, 10, 9), 9, 30),
                at(&tz, (2026, 10, 9), 11, 0),
                "e",
            );
            assert_eq!(timed_slot(&e, day(2026, 10, 9), &tz), Some((570.0, 90.0)));
        }
    }

    #[test]
    fn timed_slot_clips_overnight_events_and_keeps_a_minimum_height() {
        for tz in zones() {
            let e = timed(
                at(&tz, (2026, 10, 9), 23, 0),
                at(&tz, (2026, 10, 10), 1, 0),
                "e",
            );
            assert_eq!(timed_slot(&e, day(2026, 10, 9), &tz), Some((1380.0, 60.0)));
            assert_eq!(timed_slot(&e, day(2026, 10, 10), &tz), Some((0.0, 60.0)));
            let tiny = timed(
                at(&tz, (2026, 10, 9), 9, 0),
                at(&tz, (2026, 10, 9), 9, 5),
                "e",
            );
            assert_eq!(
                timed_slot(&tiny, day(2026, 10, 9), &tz).map(|s| s.1),
                Some(15.0)
            );
        }
    }

    #[test]
    fn timed_slot_ignores_all_day_events_and_other_days() {
        let tz = zone(9);
        assert_eq!(
            timed_slot(
                &all_day(day(2026, 10, 9), day(2026, 10, 9), "e"),
                day(2026, 10, 9),
                &tz
            ),
            None
        );
        let e = timed(
            at(&tz, (2026, 10, 9), 9, 0),
            at(&tz, (2026, 10, 9), 10, 0),
            "e",
        );
        assert_eq!(timed_slot(&e, day(2026, 10, 12), &tz), None);
    }

    #[test]
    fn timed_slot_scales_short_and_long_dst_days_to_the_grid() {
        let close =
            |(a, b): (f32, f32), (c, d): (f32, f32)| (a - c).abs() < 1e-3 && (b - d).abs() < 1e-3;
        let noon = timed(
            at(&Berlin, (2026, 3, 29), 12, 0),
            at(&Berlin, (2026, 3, 29), 13, 0),
            "e",
        );
        let slot = timed_slot(&noon, day(2026, 3, 29), &Berlin).unwrap();
        assert!(
            close(slot, (660.0 * 1440.0 / 1380.0, 60.0 * 1440.0 / 1380.0)),
            "{slot:?}"
        );
        let last = timed(
            at(&Berlin, (2026, 3, 29), 23, 0),
            at(&Berlin, (2026, 3, 30), 0, 0),
            "e",
        );
        let (top, height) = timed_slot(&last, day(2026, 3, 29), &Berlin).unwrap();
        assert!((top + height - 1440.0).abs() < 1e-3);
        let long = timed(
            at(&Berlin, (2026, 10, 25), 23, 0),
            at(&Berlin, (2026, 10, 26), 0, 0),
            "e",
        );
        let slot = timed_slot(&long, day(2026, 10, 25), &Berlin).unwrap();
        assert!(
            close(
                slot,
                (1440.0 - 60.0 * 1440.0 / 1500.0, 60.0 * 1440.0 / 1500.0)
            ),
            "{slot:?}"
        );
    }

    #[test]
    fn lanes_put_overlapping_events_side_by_side_and_lone_events_full_width() {
        let slots = [(0.0, 60.0), (30.0, 60.0), (60.0, 30.0), (200.0, 30.0)];
        assert_eq!(layout_lanes(&slots), [(0, 2), (1, 2), (0, 2), (0, 1)]);
        let shuffled = [(200.0, 30.0), (60.0, 30.0), (30.0, 60.0), (0.0, 60.0)];
        assert_eq!(layout_lanes(&shuffled), [(0, 1), (0, 2), (1, 2), (0, 2)]);
        assert_eq!(
            layout_lanes(&[(0.0, 30.0), (0.0, 90.0), (0.0, 60.0)]),
            [(2, 3), (0, 3), (1, 3)]
        );
        assert!(layout_lanes(&[]).is_empty());
    }

    #[test]
    fn event_validation() {
        let tz = zone(0);
        let ok = event_input(&timed(
            at(&tz, (2026, 10, 9), 9, 0),
            at(&tz, (2026, 10, 9), 10, 0),
            "  Standup ",
        ));
        assert_eq!(validate_event(&ok).unwrap().title, "Standup");
        let err = |e: EventInput| validate_event(&e).unwrap_err();
        assert_eq!(
            err(EventInput {
                title: "   ".into(),
                ..ok.clone()
            }),
            "Title is required"
        );
        assert_eq!(
            err(EventInput {
                title: "x".repeat(201),
                ..ok.clone()
            }),
            "Title is too long"
        );
        assert!(
            validate_event(&EventInput {
                title: "가".repeat(200),
                ..ok.clone()
            })
            .is_ok()
        );
        assert_eq!(
            err(EventInput {
                ends_at: None,
                ..ok.clone()
            }),
            "Timed events need a start and end time"
        );
        assert_eq!(
            err(EventInput {
                start_date: Some(day(2026, 10, 9)),
                ..ok.clone()
            }),
            "Timed events need a start and end time"
        );
        assert_eq!(
            err(EventInput {
                ends_at: ok.starts_at.map(|t| t - TimeDelta::minutes(1)),
                ..ok.clone()
            }),
            "End time is before the start time"
        );
        assert!(
            validate_event(&EventInput {
                ends_at: ok.starts_at,
                ..ok.clone()
            })
            .is_ok()
        );

        let day_off = event_input(&all_day(day(2026, 10, 9), day(2026, 10, 10), "Off"));
        assert!(validate_event(&day_off).is_ok());
        assert_eq!(
            err(EventInput {
                end_date: None,
                ..day_off.clone()
            }),
            "All-day events need a start and end date"
        );
        assert_eq!(
            err(EventInput {
                starts_at: ok.starts_at,
                ..day_off.clone()
            }),
            "All-day events need a start and end date"
        );
        assert_eq!(
            err(EventInput {
                end_date: Some(day(2026, 10, 8)),
                ..day_off.clone()
            }),
            "End date is before the start date"
        );
        assert_eq!(
            err(EventInput {
                title: String::new(),
                end_date: None,
                ..day_off
            }),
            "Title is required"
        );
    }

    #[test]
    fn time_labels() {
        let tz = zone(9);
        let e = timed(
            at(&tz, (2026, 10, 9), 9, 30),
            at(&tz, (2026, 10, 9), 10, 0),
            "e",
        );
        assert_eq!(time_label(&e, &tz), "9:30 AM – 10:00 AM");
        let e = timed(
            at(&tz, (2026, 10, 9), 0, 15),
            at(&tz, (2026, 10, 9), 12, 0),
            "e",
        );
        assert_eq!(time_label(&e, &tz), "12:15 AM – 12:00 PM");
        assert_eq!(time_label(&e, &zone(0)), "3:15 PM – 3:00 AM");
        assert_eq!(
            time_label(&all_day(day(2026, 10, 9), day(2026, 10, 9), "e"), &tz),
            ""
        );
    }
}
