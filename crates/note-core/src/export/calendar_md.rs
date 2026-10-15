//! The workspace calendar as Markdown.

use std::collections::HashMap;

use chrono::{DateTime, Datelike, NaiveDate, Utc};

use super::layout::relative_path;
use super::links::encode_link_path;
use super::{ExportPage, collate, is_js_space};
use crate::api::{CalendarEvent, Id};
use crate::icons::emoji_prefix;

/// The calendar's file, at the root of a workspace export.
pub const CALENDAR_FILE: &str = "Calendar.md";

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

fn date(d: Option<NaiveDate>) -> String {
    d.map(|d| d.to_string()).unwrap_or_default()
}

/// `2026-10-09T09:00Z`: minutes precision, always UTC so the file means the same everywhere.
fn utc(t: Option<DateTime<Utc>>) -> String {
    t.map(|t| t.format("%Y-%m-%dT%H:%MZ").to_string())
        .unwrap_or_default()
}

/// The start date of an all-day event, the start instant (ISO, UTC) of a timed one: an
/// all-day event sorts first on its day.
fn start_key(e: &CalendarEvent) -> String {
    if e.all_day {
        date(e.start_date)
    } else {
        e.starts_at
            .map(|t| t.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string())
            .unwrap_or_default()
    }
}

/// Year and month of the start, in UTC.
fn start_month(e: &CalendarEvent) -> Option<(i32, u32)> {
    if e.all_day {
        e.start_date.map(|d| (d.year(), d.month()))
    } else {
        e.starts_at.map(|t| (t.year(), t.month()))
    }
}

/// Escapes `\ [ ] * _` and backticks.
fn escape_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '\\' | '[' | ']' | '*' | '_' | '`') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// The workspace's events as Markdown: a list per month (UTC), sorted by start then title.
/// An event's linked page follows it, as a relative link when the page is exported.
pub(super) fn render_calendar_markdown(
    events: &[CalendarEvent],
    page_paths: &HashMap<Id, String>,
    pages: &HashMap<Id, &ExportPage>,
) -> String {
    let mut sorted: Vec<(String, &CalendarEvent)> =
        events.iter().map(|e| (start_key(e), e)).collect();
    sorted.sort_by(|(ka, a), (kb, b)| ka.cmp(kb).then_with(|| collate(&a.title, &b.title)));

    let mut lines = vec!["# Calendar".to_owned(), String::new()];
    let mut month = None;
    for (_, e) in &sorted {
        let key = start_month(e);
        if key != month {
            month = key;
            if let Some((year, m)) = key {
                lines.push(format!("## {} {year}", MONTHS[m as usize - 1]));
                lines.push(String::new());
            }
        }
        let when = if !e.all_day {
            format!("{} – {}", utc(e.starts_at), utc(e.ends_at))
        } else if e.start_date == e.end_date {
            format!("{} (all day)", date(e.start_date))
        } else {
            format!("{} – {} (all day)", date(e.start_date), date(e.end_date))
        };
        let mut line = format!("- {when} · **{}**", escape_text(&e.title));
        if let Some(page) = e.page_id.and_then(|id| pages.get(&id)) {
            let label = format!(
                "{}{}",
                emoji_prefix(page.icon.as_deref()),
                escape_text(page.display_title())
            );
            match page_paths.get(&page.id) {
                Some(path) => line.push_str(&format!(
                    " — [{label}]({})",
                    encode_link_path(&relative_path(CALENDAR_FILE, path))
                )),
                None => line.push_str(&format!(" — {label}")),
            }
        }
        lines.push(line);
    }
    if sorted.is_empty() {
        lines.push("No events.".into());
    }
    format!("{}\n", lines.join("\n").trim_end_matches(is_js_space))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::EventColor;

    fn id(n: u128) -> Id {
        Id::from_u128(n)
    }

    fn event(title: &str, page: Option<u128>) -> CalendarEvent {
        CalendarEvent {
            id: Id::nil(),
            workspace_id: Id::nil(),
            title: title.into(),
            all_day: false,
            starts_at: None,
            ends_at: None,
            start_date: None,
            end_date: None,
            page_id: page.map(id),
            color: EventColor::Default,
            created_by: None,
        }
    }

    fn timed(title: &str, start: &str, end: &str, page: Option<u128>) -> CalendarEvent {
        CalendarEvent {
            starts_at: Some(start.parse().unwrap()),
            ends_at: Some(end.parse().unwrap()),
            ..event(title, page)
        }
    }

    fn all_day(title: &str, start: &str, end: &str, page: Option<u128>) -> CalendarEvent {
        CalendarEvent {
            all_day: true,
            start_date: Some(start.parse().unwrap()),
            end_date: Some(end.parse().unwrap()),
            ..event(title, page)
        }
    }

    fn page(n: u128, title: &str, icon: Option<&str>) -> ExportPage {
        ExportPage {
            id: id(n),
            parent_id: None,
            title: title.into(),
            icon: icon.map(Into::into),
            position: "a".into(),
        }
    }

    #[test]
    fn groups_by_month_sorts_by_start_and_links_exported_pages() {
        let events = [
            timed(
                "Launch [v2]",
                "2026-11-02T15:30:00.000Z",
                "2026-11-02T16:00:00.000Z",
                Some(1),
            ),
            all_day("Offsite", "2026-10-30", "2026-10-31", None),
            all_day("Review", "2026-10-09", "2026-10-09", Some(99)),
            timed(
                "Plan",
                "2026-10-09T09:00:00.000Z",
                "2026-10-09T10:00:00.000Z",
                Some(2),
            ),
        ];
        let pages = [
            page(1, "Launch plan", Some("🚀")),
            page(2, "Not exported", None),
        ];
        let pages: HashMap<Id, &ExportPage> = pages.iter().map(|p| (p.id, p)).collect();
        let md = render_calendar_markdown(
            &events,
            &HashMap::from([(id(1), "Projects/Launch plan.md".to_owned())]),
            &pages,
        );
        assert_eq!(
            md,
            [
                "# Calendar",
                "",
                "## October 2026",
                "",
                "- 2026-10-09 (all day) · **Review**",
                "- 2026-10-09T09:00Z – 2026-10-09T10:00Z · **Plan** — Not exported",
                "- 2026-10-30 – 2026-10-31 (all day) · **Offsite**",
                "## November 2026",
                "",
                "- 2026-11-02T15:30Z – 2026-11-02T16:00Z · **Launch \\[v2\\]** — [🚀 Launch plan](Projects/Launch%20plan.md)",
                "",
            ]
            .join("\n")
        );
    }

    #[test]
    fn says_so_when_there_are_no_events() {
        assert_eq!(
            render_calendar_markdown(&[], &HashMap::new(), &HashMap::new()),
            "# Calendar\n\nNo events.\n"
        );
    }

    #[test]
    fn same_start_sorts_by_title_ignoring_case() {
        let at = "2026-10-09T09:00:00Z";
        let events = [
            timed("beta", at, at, None),
            timed("Gamma", at, at, None),
            timed("Alpha", at, at, None),
            timed("alpha", at, at, None),
        ];
        let md = render_calendar_markdown(&events, &HashMap::new(), &HashMap::new());
        let titles: Vec<&str> = md.lines().filter_map(|l| l.split("**").nth(1)).collect();
        assert_eq!(titles, ["alpha", "Alpha", "beta", "Gamma"]);
    }

    #[test]
    fn months_and_times_are_utc() {
        let md = render_calendar_markdown(
            &[timed(
                "Late",
                "2026-10-31T23:30:00-02:00",
                "2026-11-01T02:00:00Z",
                None,
            )],
            &HashMap::new(),
            &HashMap::new(),
        );
        assert_eq!(
            md,
            "# Calendar\n\n## November 2026\n\n- 2026-11-01T01:30Z – 2026-11-01T02:00Z · **Late**\n"
        );
    }

    #[test]
    fn escapes_titles_of_events_and_pages() {
        let pages = [page(1, "a_b*c", None)];
        let pages: HashMap<Id, &ExportPage> = pages.iter().map(|p| (p.id, p)).collect();
        let md = render_calendar_markdown(
            &[all_day("`x`", "2026-01-05", "2026-01-05", Some(1))],
            &HashMap::new(),
            &pages,
        );
        assert!(md.ends_with("- 2026-01-05 (all day) · **\\`x\\`** — a\\_b\\*c\n"));
    }
}
