//! The workspace data of a Notes (or personal-note) export, read back: `Calendar.md` and
//! the health tables under `Health/` (see `crate::export`).

use chrono::{DateTime, Duration, NaiveDate, NaiveTime, TimeZone, Utc};

use crate::api::{EventColor, EventInput, HealthData, HealthInput, Intensity, MealData, MealType, SleepData, WorkoutData};

/// An event of `Calendar.md`, with the link to its page as written (relative to the file).
#[derive(Clone, Debug, PartialEq)]
pub struct CalendarRow {
    pub input: EventInput,
    pub link: Option<String>,
}

/// A health log row and the name in its "Member" column.
#[derive(Clone, Debug, PartialEq)]
pub struct HealthRow {
    pub member: String,
    pub input: HealthInput,
}

/// Undoes the exporter's backslash escapes.
fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\'
            && let Some(next) = chars.next()
        {
            out.push(next);
        } else {
            out.push(c);
        }
    }
    out
}

/// `2026-10-09T09:00Z`.
fn utc_minute(s: &str) -> Option<DateTime<Utc>> {
    let s = s.trim().strip_suffix('Z')?;
    let naive = chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M").ok()?;
    Some(Utc.from_utc_datetime(&naive))
}

fn date(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").ok()
}

/// Splits `**title** rest` (the title's `*` are escaped) into the title and the rest.
fn bold_title(s: &str) -> Option<(String, &str)> {
    let body = s.strip_prefix("**")?;
    let mut escaped = false;
    for (i, c) in body.char_indices() {
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if body[i..].starts_with("**") {
            return Some((unescape(&body[..i]), &body[i + 2..]));
        }
    }
    None
}

/// The link target of a trailing `[label](target)`.
fn trailing_link(s: &str) -> Option<String> {
    let s = s.trim_end();
    let inner = s.strip_suffix(')')?;
    let open = inner.rfind("](")?;
    Some(inner[open + 2..].to_owned())
}

/// The events listed in `Calendar.md`. Lines that don't read as events are skipped.
pub fn parse_calendar(md: &str) -> Vec<CalendarRow> {
    let mut out = Vec::new();
    for line in md.lines() {
        let Some(item) = line.strip_prefix("- ") else { continue };
        let Some((when, rest)) = item.split_once(" · ") else { continue };
        let Some((title, after)) = bold_title(rest) else { continue };
        let link = after.strip_prefix(" — ").and_then(trailing_link);
        let mut input = EventInput { title, all_day: false, starts_at: None, ends_at: None, start_date: None, end_date: None, page_id: None, color: EventColor::Default };
        if let Some(days) = when.strip_suffix(" (all day)") {
            let (start, end) = days.split_once(" – ").unwrap_or((days, days));
            input.all_day = true;
            input.start_date = date(start);
            input.end_date = date(end);
        } else if let Some((start, end)) = when.split_once(" – ") {
            input.starts_at = utc_minute(start);
            input.ends_at = utc_minute(end);
        }
        if crate::calendar::validate_event(&input).is_ok() {
            out.push(CalendarRow { input, link });
        }
    }
    out
}

/// Cells of a `| a | b \| c |` row, unescaped; `None` for the separator and other lines.
fn cells(line: &str) -> Option<Vec<String>> {
    let inner = line.trim().strip_prefix('|')?.strip_suffix('|')?;
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut chars = inner.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'|') => {
                cur.push('|');
                chars.next();
            }
            '|' => out.push(std::mem::take(&mut cur).trim().to_owned()),
            _ => cur.push(c),
        }
    }
    out.push(cur.trim().to_owned());
    (!out.iter().all(|c| !c.is_empty() && c.chars().all(|ch| ch == '-' || ch == ':'))).then_some(out)
}

/// `8h`, `7h 30m`, `45m` as minutes.
fn hours_minutes(s: &str) -> Option<i64> {
    let mut total = 0;
    let mut any = false;
    for part in s.split_whitespace() {
        if let Some(h) = part.strip_suffix('h') {
            total += h.parse::<i64>().ok()? * 60;
        } else {
            total += part.strip_suffix('m')?.parse::<i64>().ok()?;
        }
        any = true;
    }
    any.then_some(total)
}

/// `25:30` or `1:02:03` as seconds.
fn clock(s: &str) -> Option<i64> {
    let parts: Vec<i64> = s.split(':').map(|p| p.trim().parse().ok()).collect::<Option<_>>()?;
    match parts.as_slice() {
        [m, sec] => Some(m * 60 + sec),
        [h, m, sec] => Some(h * 3600 + m * 60 + sec),
        _ => None,
    }
}

fn number(s: &str) -> Option<i64> {
    s.trim().parse().ok()
}

/// The instant at `HH:MMZ` whose day in `zone` is `day` (the nearest one to that day's noon
/// in UTC when none is).
fn wake_instant(day: NaiveDate, at: &str, zone: Option<chrono_tz::Tz>) -> Option<DateTime<Utc>> {
    let time = NaiveTime::parse_from_str(at.trim().strip_suffix('Z')?, "%H:%M").ok()?;
    let candidates: Vec<DateTime<Utc>> = [-1, 0, 1].iter().map(|d| Utc.from_utc_datetime(&(day + Duration::days(*d)).and_time(time))).collect();
    if let Some(zone) = zone
        && let Some(hit) = candidates.iter().find(|c| c.with_timezone(&zone).date_naive() == day)
    {
        return Some(*hit);
    }
    let noon = Utc.from_utc_datetime(&day.and_hms_opt(12, 0, 0)?);
    candidates.into_iter().min_by_key(|c| (*c - noon).num_seconds().abs())
}

/// The last instant at `HH:MMZ` before `wake`.
fn bed_instant(wake: DateTime<Utc>, at: &str) -> Option<DateTime<Utc>> {
    let time = NaiveTime::parse_from_str(at.trim().strip_suffix('Z')?, "%H:%M").ok()?;
    let same_day = Utc.from_utc_datetime(&wake.date_naive().and_time(time));
    Some(if same_day < wake { same_day } else { same_day - Duration::days(1) })
}

/// The rows of one health table (`kind` from its file name: Sleep, Diet or Workouts).
/// Rows that don't make a valid entry are counted in the second value.
pub fn parse_health(kind: &str, md: &str, zone: Option<chrono_tz::Tz>) -> (Vec<HealthRow>, usize) {
    let mut out = Vec::new();
    let mut bad = 0;
    let mut header: Option<Vec<String>> = None;
    for line in md.lines() {
        let Some(row) = cells(line) else { continue };
        let Some(head) = &header else {
            header = Some(row);
            continue;
        };
        let get = |name: &str| head.iter().position(|h| h == name).and_then(|i| row.get(i)).map(String::as_str).unwrap_or("");
        let Some(day) = date(get("Date")) else {
            bad += 1;
            continue;
        };
        let data = match kind {
            "Sleep" => (|| {
                let wake_at = wake_instant(day, get("Wake"), zone)?;
                let bed_at = match hours_minutes(get("Duration")) {
                    Some(m) if m > 0 => wake_at - Duration::minutes(m),
                    _ => bed_instant(wake_at, get("Bedtime"))?,
                };
                let quality = get("Quality").split('/').next().and_then(|q| q.trim().parse::<u8>().ok());
                Some(HealthData::Sleep(SleepData { bed_at, wake_at, quality }))
            })(),
            "Diet" => MealType::parse(get("Meal")).map(|meal| {
                HealthData::Meal(MealData { meal, description: get("Description").to_owned(), calories: number(get("Calories")), protein_g: number(get("Protein (g)")), items: Vec::new() })
            }),
            "Workouts" => clock(get("Duration")).map(|duration_sec| {
                HealthData::Workout(WorkoutData {
                    activity: get("Activity").to_owned(),
                    duration_sec,
                    distance_km: get("Distance (km)").trim().parse().ok(),
                    intensity: Intensity::parse(get("Intensity")).unwrap_or(Intensity::Medium),
                    calories: number(get("Calories")),
                })
            }),
            _ => None,
        };
        let Some(data) = data else {
            bad += 1;
            continue;
        };
        let input = HealthInput { date: day, note: get("Note").to_owned(), data };
        match crate::health::validate_input(&input) {
            Ok(input) => out.push(HealthRow { member: get("Member").to_owned(), input }),
            Err(_) => bad += 1,
        }
    }
    (out, bad)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::api::{CalendarEvent, HealthEntry, Id};
    use crate::export::{ExportExtras, ExportInput, ExportOutput, ExportPage, ExportSource, build_export};

    struct Empty;

    impl ExportSource for Empty {
        fn blocks(&self, _: Id) -> Result<Vec<crate::doc::Block>, String> {
            Ok(Vec::new())
        }
        fn asset(&self, _: &str) -> Option<(String, Vec<u8>)> {
            None
        }
    }

    /// The files a workspace export writes for these events and entries.
    fn export(events: Vec<CalendarEvent>, entries: Vec<HealthEntry>, names: &[(Id, &str)]) -> HashMap<String, String> {
        let page = ExportPage { id: Id::from_u128(1), parent_id: None, title: "Launch plan".into(), icon: Some("🚀".into()), position: "a".into() };
        let names = names.iter().map(|(id, n)| (*id, n.to_string())).collect();
        let input = ExportInput {
            pages: vec![page],
            root_ids: vec![Id::from_u128(1)],
            mode: crate::api::ExportScope::Workspace,
            archive_name: "W".into(),
            extras: Some(ExportExtras { events, health: Some((entries, names)) }),
        };
        let ExportOutput::Archive { files, .. } = build_export(&input, &Empty).unwrap() else { panic!("an archive") };
        files.into_iter().map(|f| (f.path, String::from_utf8(f.data).unwrap())).collect()
    }

    fn event(title: &str, all_day: bool, a: &str, b: &str, page: Option<u128>) -> CalendarEvent {
        let (mut starts_at, mut ends_at, mut start_date, mut end_date) = (None, None, None, None);
        if all_day {
            start_date = Some(a.parse().unwrap());
            end_date = Some(b.parse().unwrap());
        } else {
            starts_at = Some(a.parse().unwrap());
            ends_at = Some(b.parse().unwrap());
        }
        CalendarEvent { id: Id::nil(), workspace_id: Id::nil(), title: title.into(), all_day, starts_at, ends_at, start_date, end_date, page_id: page.map(Id::from_u128), color: EventColor::Blue, created_by: None }
    }

    #[test]
    fn calendar_round_trips() {
        let events = vec![
            event("Launch [v2] *big*", false, "2026-11-02T15:30:00Z", "2026-11-02T16:00:00Z", Some(1)),
            event("Offsite", true, "2026-10-30", "2026-10-31", None),
            event("Review", true, "2026-10-09", "2026-10-09", Some(99)),
        ];
        let files = export(events.clone(), Vec::new(), &[]);
        let rows = parse_calendar(&files["Calendar.md"]);
        assert_eq!(rows.len(), 3);
        let launch = rows.iter().find(|r| r.input.title == "Launch [v2] *big*").expect("launch");
        assert_eq!(launch.input.starts_at, events[0].starts_at);
        assert_eq!(launch.input.ends_at, events[0].ends_at);
        assert_eq!(launch.link.as_deref(), Some("Launch%20plan.md"));
        let offsite = rows.iter().find(|r| r.input.title == "Offsite").unwrap();
        assert!(offsite.input.all_day);
        assert_eq!(offsite.input.end_date, events[1].end_date);
        let review = rows.iter().find(|r| r.input.title == "Review").unwrap();
        assert_eq!(review.link, None, "a page that wasn't exported is plain text");
        assert!(parse_calendar("# Calendar\n\nNo events.\n").is_empty());
    }

    #[test]
    fn health_round_trips_in_the_members_time_zone() {
        let ann = Id::from_u128(7);
        let entry = |date: &str, note: &str, data: HealthData| HealthEntry { id: Id::nil(), workspace_id: Id::nil(), user_id: ann, date: date.parse().unwrap(), note: note.into(), created_at: Utc::now(), data };
        // Woke at 07:00 in Seoul on the 9th = 22:00 UTC on the 8th.
        let sleep = SleepData { bed_at: "2026-10-08T14:30:00Z".parse().unwrap(), wake_at: "2026-10-08T22:00:00Z".parse().unwrap(), quality: Some(4) };
        let meal = MealData { meal: MealType::Lunch, description: "Soup | bread".into(), calories: Some(450), protein_g: None, items: Vec::new() };
        let run = WorkoutData { activity: "Run".into(), duration_sec: 3723, distance_km: Some(10.5), intensity: Intensity::High, calories: Some(700) };
        let entries = vec![
            entry("2026-10-09", "line one\nline two", HealthData::Sleep(sleep.clone())),
            entry("2026-10-09", "", HealthData::Meal(meal.clone())),
            entry("2026-10-10", "felt good", HealthData::Workout(run.clone())),
        ];
        let files = export(Vec::new(), entries, &[(ann, "Ann")]);
        let seoul = Some(chrono_tz::Asia::Seoul);
        let (rows, bad) = parse_health("Sleep", &files["Health/Sleep.md"], seoul);
        assert_eq!(bad, 0);
        assert_eq!(rows[0].member, "Ann");
        assert_eq!(rows[0].input.note, "line one line two");
        assert_eq!(rows[0].input.data, HealthData::Sleep(sleep));
        let (rows, _) = parse_health("Diet", &files["Health/Diet.md"], seoul);
        assert_eq!(rows[0].input.data, HealthData::Meal(meal));
        let (rows, _) = parse_health("Workouts", &files["Health/Workouts.md"], seoul);
        assert_eq!(rows[0].input.data, HealthData::Workout(run));
        assert_eq!(rows[0].input.date.to_string(), "2026-10-10");
        assert_eq!(parse_health("Sleep", "# Sleep\n\nNo entries.\n", None), (Vec::new(), 0));
    }

    #[test]
    fn bad_rows_are_counted() {
        let md = "| Date | Member | Meal | Description | Calories | Protein (g) | Note |\n| --- | --- | --- | --- | --- | --- | --- |\n| soon | Ann | lunch | x |  |  |  |\n| 2026-10-09 | Ann | brunch | x |  |  |  |\n| 2026-10-09 | Ann | lunch |  |  |  |  |\n";
        assert_eq!(parse_health("Diet", md, None), (Vec::new(), 3));
    }
}
