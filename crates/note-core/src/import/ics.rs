//! iCalendar (`.ics`) files to calendar events.
//!
//! A small RFC 5545 reader for what Google Calendar, Apple Calendar and Outlook export:
//! the `VEVENT`s of a `VCALENDAR` with their title, start and end (or duration). Times
//! with a `TZID` are read in that zone (IANA names, the common Windows names Outlook
//! writes, a `VTIMEZONE`'s `X-LIC-LOCATION`, or a path ending in an IANA name); floating
//! times are in the importer's zone.
//!
//! The app has no repeating events, so an `RRULE` (plus `RDATE`, minus `EXDATE`) becomes
//! one event per occurrence, expanded in the event's own zone so wall-clock times survive
//! DST changes. Occurrences moved or cancelled with `RECURRENCE-ID` are replaced or
//! dropped. The first occurrence is always kept; later ones stop a year after `now` and
//! at [`MAX_PER_SERIES`].

use std::collections::{HashMap, HashSet};

use chrono::{
    DateTime, Datelike, LocalResult, Months, NaiveDate, NaiveDateTime, NaiveTime, Offset,
    TimeDelta, TimeZone, Utc, Weekday,
};
use chrono_tz::Tz;

use crate::api::{EventColor, EventInput};
use crate::calendar::validate_event;

/// Occurrences copied per repeating event.
pub const MAX_PER_SERIES: usize = 500;
/// Events copied per file.
pub const MAX_EVENTS: usize = 20_000;
/// Longest title the app accepts (in characters).
const MAX_TITLE: usize = 200;
/// Title of an event without a summary.
const UNTITLED: &str = "Untitled event";
/// Durations are clamped to about a century.
const MAX_DAYS: i64 = 36_600;
/// Rule periods looked at per series (a rule that rarely matches can't loop forever).
const MAX_PERIODS: i64 = 1_000_000;

#[derive(Clone, Debug, Default)]
pub struct IcsImport {
    pub events: Vec<EventInput>,
    /// Things left out or changed, for the person importing.
    pub warnings: Vec<String>,
}

/// Reads the events of an iCalendar file. Floating times are in `zone` (UTC when `None`);
/// repeating events are expanded up to a year after `now`.
pub fn parse_ics(text: &str, zone: Option<Tz>, now: DateTime<Utc>) -> IcsImport {
    let cal = read_components(text);
    if !cal.found {
        return IcsImport {
            events: Vec::new(),
            warnings: vec!["This file isn't an iCalendar (.ics) file.".into()],
        };
    }
    let mut r = Reader {
        floating: zone.unwrap_or(Tz::UTC),
        locations: cal.locations,
        warnings: Vec::new(),
        events: Vec::new(),
        capped: false,
    };
    let evs: Vec<Ev> = cal.events.iter().filter_map(|props| r.read_event(props)).collect();
    let horizon = now.checked_add_months(Months::new(12)).unwrap_or(now);

    // Overrides (RECURRENCE-ID) belong to the first event with their UID and no RECURRENCE-ID.
    let mut master_of: HashMap<&str, usize> = HashMap::new();
    for (i, ev) in evs.iter().enumerate() {
        if let (None, Some(uid)) = (&ev.recurrence_id, &ev.uid) {
            master_of.entry(uid.as_str()).or_insert(i);
        }
    }
    let mut overrides: HashMap<usize, Vec<(Key, usize)>> = HashMap::new();
    let mut standalone = HashSet::new();
    for (i, ev) in evs.iter().enumerate() {
        let Some(rid) = ev.recurrence_id else { continue };
        let master = ev.uid.as_deref().and_then(|uid| master_of.get(uid));
        match (master, rid.key()) {
            (Some(&m), Some(key)) => overrides.entry(m).or_default().push((key, i)),
            _ => {
                standalone.insert(i);
            }
        }
    }

    for (i, ev) in evs.iter().enumerate() {
        if ev.recurrence_id.is_some() {
            if standalone.contains(&i) && !ev.cancelled {
                r.emit(&ev.title, ev.start, ev.len);
            }
            continue;
        }
        if ev.cancelled {
            continue;
        }
        let ovs = overrides.get(&i).map_or(&[][..], Vec::as_slice);
        let x = expand(&mut r, ev, ovs, horizon);
        for local in &x.starts {
            r.emit(&ev.title, ev.start.at(*local), ev.len);
        }
        for (key, o) in ovs {
            let ov = &evs[*o];
            if !ov.cancelled && (x.matched.contains(o) || key.instant() <= x.limit) {
                r.emit(&ov.title, ov.start, ov.len);
            }
        }
    }

    let Reader { mut events, mut warnings, mut capped, .. } = r;
    sort_events(&mut events);
    if events.len() > MAX_EVENTS {
        events.truncate(MAX_EVENTS);
        capped = true;
    }
    if capped {
        warnings.push(format!("Only the first {} events were imported.", group_thousands(MAX_EVENTS)));
    }
    let mut seen = HashSet::new();
    warnings.retain(|w| seen.insert(w.clone()));
    IcsImport { events, warnings }
}

// ---------------------------------------------------------------------------
// Content lines and components

/// A content line: `NAME;PARAM=VALUE:value` (names upper-cased, parameter quotes removed).
#[derive(Clone, Debug)]
struct Prop {
    name: String,
    params: Vec<(String, String)>,
    value: String,
}

impl Prop {
    fn param(&self, name: &str) -> Option<&str> {
        self.params.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }
}

/// Splits the text into logical lines: a line starting with a space or tab continues the
/// previous one.
fn unfold(text: &str) -> Vec<String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let text = if text.contains('\r') { text.replace("\r\n", "\n").replace('\r', "\n") } else { text.to_string() };
    let mut lines: Vec<String> = Vec::new();
    for line in text.split('\n') {
        if let Some(rest) = line.strip_prefix([' ', '\t'])
            && let Some(last) = lines.last_mut()
        {
            last.push_str(rest);
            continue;
        }
        lines.push(line.to_string());
    }
    lines
}

/// Parses `NAME;P=V;P="quoted:value",V2:value`; `None` when the line isn't one.
fn parse_line(line: &str) -> Option<Prop> {
    let b = line.as_bytes();
    let mut i = 0;
    while i < b.len() && b[i] != b';' && b[i] != b':' {
        i += 1;
    }
    let name = line[..i].trim().to_ascii_uppercase();
    if name.is_empty() {
        return None;
    }
    let mut params = Vec::new();
    while i < b.len() && b[i] == b';' {
        i += 1;
        let start = i;
        while i < b.len() && !matches!(b[i], b'=' | b';' | b':') {
            i += 1;
        }
        let pname = line[start..i].trim().to_ascii_uppercase();
        let mut values: Vec<&str> = Vec::new();
        if i < b.len() && b[i] == b'=' {
            loop {
                i += 1; // past '=' or ','
                if i < b.len() && b[i] == b'"' {
                    let start = i + 1;
                    let end = start + line[start..].find('"')?;
                    values.push(&line[start..end]);
                    i = end + 1;
                } else {
                    let start = i;
                    while i < b.len() && !matches!(b[i], b',' | b';' | b':') {
                        i += 1;
                    }
                    values.push(&line[start..i]);
                }
                if i >= b.len() || b[i] != b',' {
                    break;
                }
            }
        }
        params.push((pname, values.join(",")));
    }
    if i >= b.len() || b[i] != b':' {
        return None;
    }
    Some(Prop { name, params, value: line[i + 1..].to_string() })
}

/// Undoes TEXT escaping (`\n`, `\,`, `\;`, `\\`).
fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n' | 'N') => out.push('\n'),
            Some(c @ (',' | ';' | '\\' | ':')) => out.push(c),
            Some(c) => {
                out.push('\\');
                out.push(c);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// The parts of the file the import uses.
#[derive(Default)]
struct Calendar {
    /// Whether a `VCALENDAR` was opened at all.
    found: bool,
    /// Properties of each `VEVENT` (without those of nested components such as `VALARM`).
    events: Vec<Vec<Prop>>,
    /// `VTIMEZONE` TZID → its `X-LIC-LOCATION`.
    locations: HashMap<String, String>,
}

fn read_components(text: &str) -> Calendar {
    let mut cal = Calendar::default();
    let mut stack: Vec<String> = Vec::new();
    let mut event: Option<Vec<Prop>> = None;
    let mut zone: Option<(Option<String>, Option<String>)> = None;
    let close = |cal: &mut Calendar, event: &mut Option<Vec<Prop>>, zone: &mut Option<(Option<String>, Option<String>)>| {
        if let Some(props) = event.take() {
            cal.events.push(props);
        }
        if let Some((Some(id), Some(loc))) = zone.take() {
            cal.locations.insert(id, loc);
        }
    };
    for line in unfold(text) {
        let Some(prop) = parse_line(&line) else { continue };
        match prop.name.as_str() {
            "BEGIN" => {
                stack.push(prop.value.trim().to_ascii_uppercase());
                match (stack.len(), stack[0].as_str(), stack.last().map(String::as_str)) {
                    (1, "VCALENDAR", _) => cal.found = true,
                    (2, "VCALENDAR", Some("VEVENT")) => event = Some(Vec::new()),
                    (2, "VCALENDAR", Some("VTIMEZONE")) => zone = Some((None, None)),
                    _ => {}
                }
            }
            "END" => {
                let comp = prop.value.trim().to_ascii_uppercase();
                if let Some(pos) = stack.iter().rposition(|c| *c == comp) {
                    stack.truncate(pos);
                    if stack.len() < 2 {
                        close(&mut cal, &mut event, &mut zone);
                    }
                }
            }
            _ if stack.len() == 2 => {
                if let Some(props) = &mut event {
                    props.push(prop);
                } else if let Some((id, loc)) = &mut zone {
                    match prop.name.as_str() {
                        "TZID" => *id = Some(prop.value.trim().to_string()),
                        "X-LIC-LOCATION" => *loc = Some(prop.value.trim().to_string()),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    // A file cut short still yields the event it was in.
    close(&mut cal, &mut event, &mut zone);
    cal
}

// ---------------------------------------------------------------------------
// Values

/// Windows time zone names (Outlook) → IANA zones.
const WINDOWS_ZONES: &[(&str, Tz)] = &[
    ("Korea Standard Time", Tz::Asia__Seoul),
    ("Tokyo Standard Time", Tz::Asia__Tokyo),
    ("China Standard Time", Tz::Asia__Shanghai),
    ("Taipei Standard Time", Tz::Asia__Taipei),
    ("Singapore Standard Time", Tz::Asia__Singapore),
    ("SE Asia Standard Time", Tz::Asia__Bangkok),
    ("India Standard Time", Tz::Asia__Kolkata),
    ("Arabian Standard Time", Tz::Asia__Dubai),
    ("Israel Standard Time", Tz::Asia__Jerusalem),
    ("Russian Standard Time", Tz::Europe__Moscow),
    ("Pacific Standard Time", Tz::America__Los_Angeles),
    ("Mountain Standard Time", Tz::America__Denver),
    ("US Mountain Standard Time", Tz::America__Phoenix),
    ("Central Standard Time", Tz::America__Chicago),
    ("Eastern Standard Time", Tz::America__New_York),
    ("Atlantic Standard Time", Tz::America__Halifax),
    ("Alaskan Standard Time", Tz::America__Anchorage),
    ("Hawaiian Standard Time", Tz::Pacific__Honolulu),
    ("Canada Central Standard Time", Tz::America__Regina),
    ("E. South America Standard Time", Tz::America__Sao_Paulo),
    ("GMT Standard Time", Tz::Europe__London),
    ("Greenwich Standard Time", Tz::Atlantic__Reykjavik),
    ("W. Europe Standard Time", Tz::Europe__Berlin),
    ("Central Europe Standard Time", Tz::Europe__Budapest),
    ("Central European Standard Time", Tz::Europe__Warsaw),
    ("Romance Standard Time", Tz::Europe__Paris),
    ("E. Europe Standard Time", Tz::Europe__Chisinau),
    ("FLE Standard Time", Tz::Europe__Kyiv),
    ("GTB Standard Time", Tz::Europe__Bucharest),
    ("South Africa Standard Time", Tz::Africa__Johannesburg),
    ("AUS Eastern Standard Time", Tz::Australia__Sydney),
    ("E. Australia Standard Time", Tz::Australia__Brisbane),
    ("New Zealand Standard Time", Tz::Pacific__Auckland),
    ("UTC", Tz::UTC),
    ("Coordinated Universal Time", Tz::UTC),
];

/// Resolves a TZID: an IANA name, a Windows name, a `VTIMEZONE`'s `X-LIC-LOCATION`, or a
/// path ending in an IANA name (`/mozilla.org/20050126_1/Europe/Berlin`).
fn resolve_tzid(tzid: &str, locations: &HashMap<String, String>) -> Option<Tz> {
    let id = tzid.trim().trim_matches('"').trim();
    if let Ok(tz) = id.parse::<Tz>() {
        return Some(tz);
    }
    if let Some((_, tz)) = WINDOWS_ZONES.iter().find(|(name, _)| name.eq_ignore_ascii_case(id)) {
        return Some(*tz);
    }
    if let Some(tz) = locations.get(id).and_then(|loc| loc.trim().parse::<Tz>().ok()) {
        return Some(tz);
    }
    let parts: Vec<&str> = id.split('/').filter(|p| !p.is_empty()).collect();
    (0..parts.len()).find_map(|k| parts[k..].join("/").parse::<Tz>().ok())
}

/// A DATE or DATE-TIME value before its zone is known.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Value {
    Date(NaiveDate),
    Floating(NaiveDateTime),
    Utc(NaiveDateTime),
}

fn parse_date(s: &str) -> Option<NaiveDate> {
    if s.len() != 8 || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    NaiveDate::from_ymd_opt(s[..4].parse().ok()?, s[4..6].parse().ok()?, s[6..].parse().ok()?)
}

fn parse_time(s: &str) -> Option<NaiveTime> {
    if !(s.len() == 6 || s.len() == 4) || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let sec: u32 = if s.len() == 6 { s[4..].parse().ok()? } else { 0 };
    NaiveTime::from_hms_opt(s[..2].parse().ok()?, s[2..4].parse().ok()?, sec.min(59))
}

/// `20241015`, `20241015T090000` or `20241015T090000Z` (dashes and colons tolerated).
fn parse_value(s: &str) -> Option<Value> {
    let s: String = s.trim().chars().filter(|c| *c != '-' && *c != ':').collect::<String>().to_ascii_uppercase();
    match s.split_once('T') {
        None => parse_date(&s).map(Value::Date),
        Some((d, t)) => {
            let d = parse_date(d)?;
            match t.strip_suffix('Z') {
                Some(t) => Some(Value::Utc(d.and_time(parse_time(t)?))),
                None => Some(Value::Floating(d.and_time(parse_time(t)?))),
            }
        }
    }
}

/// `[+-]P[nW][nD][T[nH][nM][nS]]` → (nominal days, exact seconds), clamped to a century.
fn parse_duration(s: &str) -> Option<(i64, i64)> {
    let s = s.trim().to_ascii_uppercase();
    let (neg, rest) = match s.as_bytes().first()? {
        b'-' => (true, &s[1..]),
        b'+' => (false, &s[1..]),
        _ => (false, &s[..]),
    };
    let rest = rest.strip_prefix('P')?;
    let (mut days, mut secs, mut in_time, mut any) = (0i64, 0i64, false, false);
    let mut num = String::new();
    for c in rest.chars() {
        match c {
            '0'..='9' => num.push(c),
            'T' if !in_time && num.is_empty() => in_time = true,
            _ => {
                let n: i64 = num.parse().ok()?;
                num.clear();
                match (c, in_time) {
                    ('W', false) => days = days.saturating_add(n.saturating_mul(7)),
                    ('D', false) => days = days.saturating_add(n),
                    ('H', true) => secs = secs.saturating_add(n.saturating_mul(3600)),
                    ('M', true) => secs = secs.saturating_add(n.saturating_mul(60)),
                    ('S', true) => secs = secs.saturating_add(n),
                    _ => return None,
                }
                any = true;
            }
        }
    }
    if !num.is_empty() || !any {
        return None;
    }
    let (days, secs) = (days.min(MAX_DAYS), secs.min(MAX_DAYS * 86_400));
    Some(if neg { (-days, -secs) } else { (days, secs) })
}

/// The instant of a local time; a time repeated by a DST change is its first occurrence,
/// a skipped one moves forward by the gap (02:30 becomes 03:30).
fn resolve(local: NaiveDateTime, tz: Tz) -> Option<DateTime<Utc>> {
    match tz.from_local_datetime(&local) {
        LocalResult::Single(t) => Some(t.with_timezone(&Utc)),
        LocalResult::Ambiguous(a, b) => Some(a.with_timezone(&Utc).min(b.with_timezone(&Utc))),
        LocalResult::None => {
            let before = local.checked_sub_signed(TimeDelta::try_days(1)?)?;
            let offset = tz.offset_from_utc_datetime(&before).fix().local_minus_utc();
            Some(local.checked_sub_signed(TimeDelta::try_seconds(i64::from(offset))?)?.and_utc())
        }
    }
}

fn add_days(d: NaiveDate, n: i64) -> Option<NaiveDate> {
    d.checked_add_signed(TimeDelta::try_days(n)?)
}

/// A start, end or recurrence date with its zone.
#[derive(Clone, Copy, Debug, PartialEq)]
enum When {
    Date(NaiveDate),
    Time(NaiveDateTime, Tz),
}

impl When {
    fn date(self) -> NaiveDate {
        match self {
            When::Date(d) => d,
            When::Time(t, _) => t.date(),
        }
    }

    /// Local start as a date-time (midnight for dates).
    fn local(self) -> NaiveDateTime {
        match self {
            When::Date(d) => d.and_time(NaiveTime::MIN),
            When::Time(t, _) => t,
        }
    }

    /// The same kind of value at another local start (an occurrence of a series).
    fn at(self, local: NaiveDateTime) -> When {
        match self {
            When::Date(_) => When::Date(local.date()),
            When::Time(_, tz) => When::Time(local, tz),
        }
    }

    fn key(self) -> Option<Key> {
        Some(match self {
            When::Date(d) => Key::Date(d),
            When::Time(t, tz) => Key::Instant(resolve(t, tz)?, t.date()),
        })
    }
}

/// Identifies an occurrence for EXDATE and RECURRENCE-ID: a date, or an instant (with its
/// local date, to match a DATE value).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Key {
    Date(NaiveDate),
    Instant(DateTime<Utc>, NaiveDate),
}

impl Key {
    fn matches(self, other: Key) -> bool {
        match (self, other) {
            (Key::Instant(a, _), Key::Instant(b, _)) => a == b,
            (Key::Date(a) | Key::Instant(_, a), Key::Date(b) | Key::Instant(_, b)) => a == b,
        }
    }

    fn instant(self) -> DateTime<Utc> {
        match self {
            Key::Date(d) => d.and_time(NaiveTime::MIN).and_utc(),
            Key::Instant(t, _) => t,
        }
    }

    fn after(self, horizon: DateTime<Utc>) -> bool {
        match self {
            Key::Date(d) => d > horizon.date_naive(),
            Key::Instant(t, _) => t > horizon,
        }
    }
}

/// Length of an event: nominal days (added to the local start) plus exact seconds. For
/// all-day events only the days count, and they are exclusive (1 = a single day).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Len {
    days: i64,
    secs: i64,
}

/// Title for the app: SUMMARY unescaped, on one line, trimmed, at most 200 characters.
fn clean_title(raw: &str) -> String {
    let s: String = unescape(raw).chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let s = s.trim();
    if s.is_empty() {
        return UNTITLED.to_string();
    }
    s.chars().take(MAX_TITLE).collect::<String>().trim_end().to_string()
}

fn group_thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

// ---------------------------------------------------------------------------
// Events

/// A `VEVENT` as read.
#[derive(Clone, Debug)]
struct Ev {
    title: String,
    uid: Option<String>,
    cancelled: bool,
    start: When,
    len: Len,
    rule: Option<String>,
    rdates: Vec<When>,
    exdates: Vec<When>,
    recurrence_id: Option<When>,
}

/// Reads values and collects the events and warnings of one import.
struct Reader {
    /// Zone of floating times and of unknown TZIDs.
    floating: Tz,
    locations: HashMap<String, String>,
    warnings: Vec<String>,
    events: Vec<EventInput>,
    /// Whether events were dropped for [`MAX_EVENTS`].
    capped: bool,
}

impl Reader {
    fn zone(&mut self, tzid: &str) -> Tz {
        resolve_tzid(tzid, &self.locations).unwrap_or_else(|| {
            self.warnings.push(format!(
                "The time zone “{}” isn't recognized, so its times were read as {}.",
                tzid.trim().trim_matches('"'),
                self.floating.name()
            ));
            self.floating
        })
    }

    /// One value of `prop`; floating times are in `floating`.
    fn when(&mut self, prop: &Prop, value: &str, floating: Tz) -> Option<When> {
        Some(match parse_value(value)? {
            Value::Date(d) => When::Date(d),
            Value::Utc(t) => When::Time(t, Tz::UTC),
            Value::Floating(t) => match prop.param("TZID") {
                Some(id) if !id.trim().is_empty() => When::Time(t, self.zone(id)),
                _ => When::Time(t, floating),
            },
        })
    }

    /// All values of the (repeatable, comma-separated) property `name`.
    fn whens(&mut self, props: &[Prop], name: &str, floating: Tz) -> Vec<When> {
        let mut out = Vec::new();
        for p in props.iter().filter(|p| p.name == name) {
            for v in p.value.split(',') {
                // RDATE periods: start/end or start/duration.
                let v = v.split('/').next().unwrap_or(v);
                if let Some(w) = self.when(p, v, floating) {
                    out.push(w);
                }
            }
        }
        out
    }

    fn read_event(&mut self, props: &[Prop]) -> Option<Ev> {
        let first = |name: &str| props.iter().find(|p| p.name == name);
        let title = clean_title(first("SUMMARY").map_or("", |p| p.value.as_str()));
        let cancelled = first("STATUS").is_some_and(|p| p.value.trim().eq_ignore_ascii_case("CANCELLED"));
        let floating = self.floating;
        let Some(start) = first("DTSTART").and_then(|p| self.when(p, &p.value, floating)) else {
            if !cancelled {
                self.warnings.push(format!("“{title}” was skipped because its start time couldn't be read."));
            }
            return None;
        };
        let tz = match start {
            When::Time(_, tz) => tz,
            When::Date(_) => floating,
        };
        let end = first("DTEND").and_then(|p| self.when(p, &p.value, tz));
        let duration = first("DURATION").and_then(|p| parse_duration(&p.value));
        let len = match start {
            When::Date(s) => {
                let days = match (end, duration) {
                    (Some(When::Date(e)), _) => (e - s).num_days(),
                    (Some(When::Time(t, _)), _) => {
                        let e = if t.time() == NaiveTime::MIN { t.date() } else { t.date().succ_opt().unwrap_or(t.date()) };
                        (e - s).num_days()
                    }
                    (None, Some((d, _))) => d,
                    (None, None) => 1,
                };
                Len { days, secs: 0 }
            }
            When::Time(t, tz) => match (end, duration) {
                (Some(e), _) => {
                    let end = match e {
                        When::Time(et, etz) => resolve(et, etz),
                        When::Date(ed) => resolve(ed.and_time(NaiveTime::MIN), tz),
                    };
                    let secs = match (resolve(t, tz), end) {
                        (Some(a), Some(b)) => (b - a).num_seconds().clamp(0, MAX_DAYS * 86_400),
                        _ => 0,
                    };
                    Len { days: 0, secs }
                }
                (None, Some((days, secs))) => Len { days, secs },
                (None, None) => Len { days: 0, secs: 0 },
            },
        };
        let recurrence_id = first("RECURRENCE-ID").and_then(|p| self.when(p, &p.value, tz));
        Some(Ev {
            uid: first("UID").map(|p| p.value.trim().to_string()).filter(|u| !u.is_empty()),
            cancelled,
            start,
            len,
            rule: first("RRULE").map(|p| p.value.clone()),
            rdates: self.whens(props, "RDATE", tz),
            exdates: self.whens(props, "EXDATE", tz),
            recurrence_id,
            title,
        })
    }

    /// Adds one event (an occurrence), or a warning when the app wouldn't accept it.
    fn emit(&mut self, title: &str, start: When, len: Len) {
        let Some(input) = event_input(title, start, len) else {
            self.warnings.push(format!("“{title}” was skipped because its dates couldn't be read."));
            return;
        };
        match validate_event(&input) {
            Ok(e) => self.events.push(e),
            Err(err) => self.warnings.push(format!("“{title}” was skipped ({err}).")),
        }
        if self.events.len() > 2 * MAX_EVENTS {
            sort_events(&mut self.events);
            self.events.truncate(MAX_EVENTS);
            self.capped = true;
        }
    }
}

fn event_input(title: &str, start: When, len: Len) -> Option<EventInput> {
    let base = EventInput {
        title: title.to_string(),
        all_day: false,
        starts_at: None,
        ends_at: None,
        start_date: None,
        end_date: None,
        page_id: None,
        color: EventColor::Default,
    };
    match start {
        When::Date(s) => {
            let end = add_days(s, len.days.clamp(1, MAX_DAYS) - 1)?;
            Some(EventInput { all_day: true, start_date: Some(s), end_date: Some(end), ..base })
        }
        When::Time(t, tz) => {
            let starts = resolve(t, tz)?;
            let days = len.days.clamp(-MAX_DAYS, MAX_DAYS);
            let end_local = t.checked_add_signed(TimeDelta::try_days(days)?)?;
            let ends = resolve(end_local, tz)?.checked_add_signed(TimeDelta::try_seconds(len.secs.clamp(-MAX_DAYS * 86_400, MAX_DAYS * 86_400))?)?;
            Some(EventInput { starts_at: Some(starts), ends_at: Some(ends.max(starts)), ..base })
        }
    }
}

/// By start (all-day events at midnight UTC, before timed ones), then title.
fn sort_events(events: &mut [EventInput]) {
    fn start(e: &EventInput) -> Option<DateTime<Utc>> {
        if e.all_day { e.start_date.map(|d| d.and_time(NaiveTime::MIN).and_utc()) } else { e.starts_at }
    }
    events.sort_by(|a, b| {
        (start(a), &a.title, !a.all_day, a.ends_at, a.end_date).cmp(&(start(b), &b.title, !b.all_day, b.ends_at, b.end_date))
    });
}

// ---------------------------------------------------------------------------
// Recurrence

#[derive(Clone, Copy, Debug, PartialEq)]
enum Freq {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

/// The supported subset of an RRULE.
#[derive(Clone, Debug)]
struct Rule {
    freq: Freq,
    interval: i64,
    count: Option<u64>,
    until: Option<When>,
    by_day: Vec<(Option<i64>, Weekday)>,
    by_month_day: Vec<i64>,
    by_month: Vec<u32>,
    wkst: Weekday,
}

fn weekday(s: &str) -> Option<Weekday> {
    Some(match s {
        "MO" => Weekday::Mon,
        "TU" => Weekday::Tue,
        "WE" => Weekday::Wed,
        "TH" => Weekday::Thu,
        "FR" => Weekday::Fri,
        "SA" => Weekday::Sat,
        "SU" => Weekday::Sun,
        _ => return None,
    })
}

/// Parses an RRULE; `None` when it uses parts the import can't expand. Floating UNTIL
/// values are in `tz`.
fn parse_rule(r: &mut Reader, raw: &str, tz: Tz) -> Option<Rule> {
    let mut rule = Rule {
        freq: Freq::Daily,
        interval: 1,
        count: None,
        until: None,
        by_day: Vec::new(),
        by_month_day: Vec::new(),
        by_month: Vec::new(),
        wkst: Weekday::Mon,
    };
    let mut freq = None;
    let list = |v: &str| v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect::<Vec<_>>();
    for part in raw.split(';').map(str::trim).filter(|p| !p.is_empty()) {
        let (k, v) = part.split_once('=')?;
        let (k, v) = (k.trim().to_ascii_uppercase(), v.trim().to_ascii_uppercase());
        match k.as_str() {
            "FREQ" => {
                freq = Some(match v.as_str() {
                    "DAILY" => Freq::Daily,
                    "WEEKLY" => Freq::Weekly,
                    "MONTHLY" => Freq::Monthly,
                    "YEARLY" => Freq::Yearly,
                    _ => return None,
                })
            }
            "INTERVAL" => rule.interval = v.parse::<i64>().ok().filter(|n| (1..=100_000).contains(n))?,
            "COUNT" => rule.count = Some(v.parse::<u64>().ok().filter(|n| *n >= 1)?),
            "UNTIL" => {
                let until = Prop { name: k.clone(), params: Vec::new(), value: v.clone() };
                rule.until = Some(r.when(&until, &v, tz)?);
            }
            "BYDAY" => {
                for item in list(&v) {
                    if !item.is_ascii() || item.len() < 2 {
                        return None;
                    }
                    let (n, wd) = item.split_at(item.len() - 2);
                    let n = match n {
                        "" => None,
                        n => Some(n.parse::<i64>().ok().filter(|n| *n != 0 && n.abs() <= 53)?),
                    };
                    rule.by_day.push((n, weekday(wd)?));
                }
            }
            "BYMONTHDAY" => {
                for item in list(&v) {
                    rule.by_month_day.push(item.parse::<i64>().ok().filter(|n| *n != 0 && n.abs() <= 31)?);
                }
            }
            "BYMONTH" => {
                for item in list(&v) {
                    rule.by_month.push(item.parse::<u32>().ok().filter(|n| (1..=12).contains(n))?);
                }
            }
            "WKST" => rule.wkst = weekday(&v)?,
            k if k.starts_with("X-") => {}
            _ => return None,
        }
    }
    rule.freq = freq?;
    let ordinals = rule.by_day.iter().any(|(n, _)| n.is_some());
    if ordinals && matches!(rule.freq, Freq::Daily | Freq::Weekly) {
        return None;
    }
    rule.by_month.sort_unstable();
    rule.by_month.dedup();
    Some(rule)
}

impl Rule {
    /// Whether `d` passes the BYMONTH, BYMONTHDAY and (plain) BYDAY filters.
    fn filter(&self, d: NaiveDate) -> bool {
        (self.by_month.is_empty() || self.by_month.contains(&d.month()))
            && (self.by_month_day.is_empty() || {
                let len = i64::from(days_in_month(d));
                self.by_month_day.iter().any(|&md| md == i64::from(d.day()) || len + 1 + md == i64::from(d.day()))
            })
            && (self.by_day.is_empty() || self.by_day.iter().any(|(_, wd)| *wd == d.weekday()))
    }

    /// Fills `out` with the candidate dates of the `i`-th period (sorted) and returns the
    /// period's first day; `None` past the calendar's range.
    fn period(&self, d0: NaiveDate, i: i64, out: &mut Vec<NaiveDate>) -> Option<NaiveDate> {
        out.clear();
        let step = i.checked_mul(self.interval)?;
        let first = match self.freq {
            Freq::Daily => {
                let d = add_days(d0, step)?;
                if self.filter(d) {
                    out.push(d);
                }
                d
            }
            Freq::Weekly => {
                let back = (7 + d0.weekday().num_days_from_monday() - self.wkst.num_days_from_monday()) % 7;
                let week = add_days(d0, step.checked_mul(7)? - i64::from(back))?;
                let days: Vec<Weekday> = if self.by_day.is_empty() { vec![d0.weekday()] } else { self.by_day.iter().map(|(_, wd)| *wd).collect() };
                for wd in days {
                    let d = add_days(week, i64::from((7 + wd.num_days_from_monday() - self.wkst.num_days_from_monday()) % 7))?;
                    if self.filter(d) {
                        out.push(d);
                    }
                }
                week
            }
            Freq::Monthly => {
                let total = i64::from(d0.year()).checked_mul(12)? + i64::from(d0.month0()) + step;
                let first = NaiveDate::from_ymd_opt(i32::try_from(total.div_euclid(12)).ok()?, u32::try_from(total.rem_euclid(12)).ok()? + 1, 1)?;
                if self.by_month.is_empty() || self.by_month.contains(&first.month()) {
                    self.days_in(first, month_end(first)?, d0.day(), out);
                }
                first
            }
            Freq::Yearly => {
                let y = i32::try_from(i64::from(d0.year()) + step).ok()?;
                let jan1 = NaiveDate::from_ymd_opt(y, 1, 1)?;
                let months: Vec<u32> = if !self.by_month.is_empty() {
                    self.by_month.clone()
                } else if !self.by_month_day.is_empty() {
                    (1..=12).collect()
                } else if !self.by_day.is_empty() {
                    // BYDAY alone counts weekdays through the whole year.
                    self.days_in(jan1, NaiveDate::from_ymd_opt(y, 12, 31)?, d0.day(), out);
                    Vec::new()
                } else {
                    vec![d0.month()]
                };
                for m in months {
                    let first = NaiveDate::from_ymd_opt(y, m, 1)?;
                    self.days_in(first, month_end(first)?, d0.day(), out);
                }
                jan1
            }
        };
        out.sort_unstable();
        out.dedup();
        Some(first)
    }

    /// Dates in `first..=last` (a month, or a year for BYDAY alone) chosen by BYMONTHDAY
    /// and BYDAY, else day `default_day` of the month.
    fn days_in(&self, first: NaiveDate, last: NaiveDate, default_day: u32, out: &mut Vec<NaiveDate>) {
        let len = i64::from(days_in_month(first));
        if !self.by_month_day.is_empty() {
            for &md in &self.by_month_day {
                let day = if md > 0 { md } else { len + 1 + md };
                if let Some(d) = u32::try_from(day).ok().and_then(|day| first.with_day(day))
                    && (self.by_day.is_empty() || self.by_day.iter().any(|&(n, wd)| nth_weekday_matches(d, first, last, n, wd)))
                {
                    out.push(d);
                }
            }
        } else if !self.by_day.is_empty() {
            for &(n, wd) in &self.by_day {
                weekdays_in(first, last, n, wd, out);
            }
        } else if let Some(d) = first.with_day(default_day) {
            out.push(d);
        }
    }
}

fn month_end(first: NaiveDate) -> Option<NaiveDate> {
    first.with_day(days_in_month(first))
}

fn days_in_month(d: NaiveDate) -> u32 {
    (28..=31).rev().find(|&day| d.with_day(day).is_some()).unwrap_or(28)
}

/// The `n`-th `wd` of `first..=last` (from the end when negative), or all of them.
fn weekdays_in(first: NaiveDate, last: NaiveDate, n: Option<i64>, wd: Weekday, out: &mut Vec<NaiveDate>) {
    let lead = i64::from((7 + wd.num_days_from_monday() - first.weekday().num_days_from_monday()) % 7);
    let trail = i64::from((7 + last.weekday().num_days_from_monday() - wd.num_days_from_monday()) % 7);
    let (Some(f), Some(l)) = (add_days(first, lead), add_days(last, -trail)) else { return };
    match n {
        None => {
            let mut d = f;
            while d <= l {
                out.push(d);
                match add_days(d, 7) {
                    Some(next) => d = next,
                    None => break,
                }
            }
        }
        Some(n) => {
            let d = if n > 0 { add_days(f, 7 * (n - 1)) } else { add_days(l, 7 * (n + 1)) };
            if let Some(d) = d.filter(|d| (f..=l).contains(d)) {
                out.push(d);
            }
        }
    }
}

fn nth_weekday_matches(d: NaiveDate, first: NaiveDate, last: NaiveDate, n: Option<i64>, wd: Weekday) -> bool {
    d.weekday() == wd
        && match n {
            None => true,
            Some(n) if n > 0 => (d - first).num_days() / 7 + 1 == n,
            Some(n) => (last - d).num_days() / 7 + 1 == -n,
        }
}

/// What expanding one event kept.
struct Expansion {
    /// Local starts of the occurrences to import, in order.
    starts: Vec<NaiveDateTime>,
    /// Overrides whose RECURRENCE-ID replaced an occurrence.
    matched: Vec<usize>,
    /// Overrides that match no occurrence are imported up to here.
    limit: DateTime<Utc>,
}

/// Collects occurrences, applying EXDATE, overrides and the caps.
struct Collector<'a> {
    start: When,
    exdates: Vec<Key>,
    overrides: &'a [(Key, usize)],
    horizon: DateTime<Utc>,
    starts: Vec<NaiveDateTime>,
    matched: Vec<usize>,
    cut: bool,
}

impl Collector<'_> {
    /// Considers an occurrence; `false` once nothing later can be kept.
    fn push(&mut self, local: NaiveDateTime, first: bool) -> bool {
        let Some(key) = self.start.at(local).key() else { return true };
        if !first && key.after(self.horizon) {
            self.cut = true;
            return false;
        }
        if self.exdates.iter().any(|k| k.matches(key)) {
            return true;
        }
        if let Some(&(_, o)) = self.overrides.iter().find(|(k, _)| k.matches(key)) {
            if !self.matched.contains(&o) {
                self.matched.push(o);
            }
            return true;
        }
        if self.starts.len() >= MAX_PER_SERIES {
            self.cut = true;
            return false;
        }
        self.starts.push(local);
        true
    }

    /// Whether `local` is after the rule's UNTIL.
    fn past(&self, local: NaiveDateTime, until: When) -> bool {
        match (self.start, until) {
            (When::Time(_, tz), When::Time(u, utz)) => match (resolve(local, tz), resolve(u, utz)) {
                (Some(a), Some(b)) => a > b,
                _ => false,
            },
            _ => local.date() > until.date(),
        }
    }
}

/// Occurrences of `ev` (just its start when it doesn't repeat).
fn expand(r: &mut Reader, ev: &Ev, overrides: &[(Key, usize)], horizon: DateTime<Utc>) -> Expansion {
    let mut c = Collector {
        start: ev.start,
        exdates: ev.exdates.iter().filter_map(|w| w.key()).collect(),
        overrides,
        horizon,
        starts: Vec::new(),
        matched: Vec::new(),
        cut: false,
    };
    let start = ev.start.local();
    c.push(start, true);

    let tz = match ev.start {
        When::Time(_, tz) => tz,
        When::Date(_) => r.floating,
    };
    let rule = match &ev.rule {
        None => None,
        Some(raw) => {
            let rule = parse_rule(r, raw, tz);
            if rule.is_none() {
                r.warnings.push(format!("“{}” repeats in a way that can't be copied, so only its first occurrence was imported.", ev.title));
            }
            rule
        }
    };
    if let Some(rule) = &rule {
        let d0 = start.date();
        let stop = add_days(horizon.date_naive(), 366 * 8).unwrap_or(NaiveDate::MAX);
        let mut made = 1u64; // DTSTART counts as the first occurrence
        let mut dates = Vec::new();
        'periods: for i in 0..MAX_PERIODS {
            let Some(first) = rule.period(d0, i, &mut dates) else { break };
            if first > stop || rule.until.is_some_and(|u| first > u.date()) {
                break;
            }
            for d in &dates {
                if *d <= d0 {
                    continue;
                }
                let local = d.and_time(start.time());
                if rule.until.is_some_and(|u| c.past(local, u)) || rule.count.is_some_and(|n| made >= n) {
                    break 'periods;
                }
                made += 1;
                if !c.push(local, false) {
                    break 'periods;
                }
            }
        }
    }
    if rule.is_some() || ev.rule.is_none() {
        for w in &ev.rdates {
            let local = match (ev.start, *w) {
                (When::Date(_), w) => w.date().and_time(NaiveTime::MIN),
                (When::Time(..), When::Date(d)) => d.and_time(start.time()),
                (When::Time(_, tz), When::Time(t, wtz)) => match resolve(t, wtz) {
                    Some(at) => at.with_timezone(&tz).naive_local(),
                    None => continue,
                },
            };
            if local != start {
                let cut = c.cut;
                c.push(local, false);
                c.cut |= cut;
            }
        }
    }

    let Collector { mut starts, matched, mut cut, .. } = c;
    starts.sort_unstable();
    starts.dedup();
    if starts.len() > MAX_PER_SERIES {
        starts.truncate(MAX_PER_SERIES);
        cut = true;
    }
    let mut limit = horizon;
    if cut {
        let last = starts.last().and_then(|l| ev.start.at(*l).key()).map_or(horizon, Key::instant);
        let day = starts.last().map_or(horizon.date_naive(), |l| l.date());
        r.warnings.push(format!("“{}” repeats beyond what was copied: occurrences up to {} were imported.", ev.title, day.format("%B %-d, %Y")));
        limit = last.min(horizon);
    }
    Expansion { starts, matched, limit }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2024, 10, 1, 0, 0, 0).unwrap()
    }

    fn utc(y: i32, m: u32, d: u32, h: u32, mi: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(y, m, d, h, mi, 0).unwrap()
    }

    fn date(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    fn cal(body: &str) -> String {
        format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Test//EN\r\n{}\r\nEND:VCALENDAR\r\n", body.trim().replace('\n', "\r\n"))
    }

    fn parse(body: &str) -> IcsImport {
        parse_ics(&cal(body), None, now())
    }

    fn starts(import: &IcsImport) -> Vec<DateTime<Utc>> {
        import.events.iter().map(|e| e.starts_at.unwrap()).collect()
    }

    fn dates(import: &IcsImport) -> Vec<NaiveDate> {
        import.events.iter().map(|e| e.start_date.unwrap()).collect()
    }

    #[test]
    fn google_export() {
        let text = "BEGIN:VCALENDAR
PRODID:-//Google Inc//Google Calendar 70.9054//EN
VERSION:2.0
CALSCALE:GREGORIAN
METHOD:PUBLISH
X-WR-CALNAME:Work
X-WR-TIMEZONE:Asia/Seoul
BEGIN:VTIMEZONE
TZID:Asia/Seoul
X-LIC-LOCATION:Asia/Seoul
BEGIN:STANDARD
TZOFFSETFROM:+0900
TZOFFSETTO:+0900
TZNAME:KST
DTSTART:19700101T000000
END:STANDARD
END:VTIMEZONE
BEGIN:VEVENT
DTSTART;TZID=Asia/Seoul:20241015T090000
DTEND;TZID=Asia/Seoul:20241015T103000
DTSTAMP:20241001T000000Z
UID:a1@google.com
SUMMARY:Standup
BEGIN:VALARM
ACTION:EMAIL
SUMMARY:Alarm notification
DTSTART:20990101T000000Z
TRIGGER:-P0DT0H10M0S
END:VALARM
END:VEVENT
BEGIN:VEVENT
DTSTART:20241016T030000Z
DTEND:20241016T040000Z
UID:a2@google.com
SUMMARY:Call with Sam
END:VEVENT
BEGIN:VEVENT
DTSTART;VALUE=DATE:20241015
DTEND;VALUE=DATE:20241016
UID:a3@google.com
SUMMARY:Holiday
END:VEVENT
BEGIN:VEVENT
DTSTART;VALUE=DATE:20241020
DTEND;VALUE=DATE:20241023
UID:a4@google.com
SUMMARY:Trip
END:VEVENT
BEGIN:VTODO
DTSTART:20241015T000000Z
SUMMARY:Not an event
END:VTODO
END:VCALENDAR
";
        let import = parse_ics(text, None, now());
        assert!(import.warnings.is_empty(), "{:?}", import.warnings);
        let titles: Vec<&str> = import.events.iter().map(|e| e.title.as_str()).collect();
        // All-day events sort at midnight UTC, before a timed event at the same instant.
        assert_eq!(titles, ["Holiday", "Standup", "Call with Sam", "Trip"]);
        let standup = &import.events[1];
        assert!(!standup.all_day);
        assert_eq!(standup.starts_at, Some(utc(2024, 10, 15, 0, 0)));
        assert_eq!(standup.ends_at, Some(utc(2024, 10, 15, 1, 30)));
        assert_eq!((standup.start_date, standup.end_date), (None, None));
        assert_eq!(standup.page_id, None);
        assert_eq!(standup.color, EventColor::Default);
        let holiday = &import.events[0];
        assert!(holiday.all_day);
        assert_eq!((holiday.start_date, holiday.end_date), (Some(date(2024, 10, 15)), Some(date(2024, 10, 15))));
        assert_eq!((holiday.starts_at, holiday.ends_at), (None, None));
        assert_eq!(import.events[2].starts_at, Some(utc(2024, 10, 16, 3, 0)));
        let trip = &import.events[3];
        assert_eq!((trip.start_date, trip.end_date), (Some(date(2024, 10, 20)), Some(date(2024, 10, 22))));
    }

    #[test]
    fn all_day_without_end_is_one_day() {
        let import = parse("BEGIN:VEVENT\nDTSTART;VALUE=DATE:20241015\nSUMMARY:Day\nEND:VEVENT");
        let e = &import.events[0];
        assert_eq!((e.start_date, e.end_date), (Some(date(2024, 10, 15)), Some(date(2024, 10, 15))));
        // A bare 8-digit value is a date even without VALUE=DATE.
        let import = parse("BEGIN:VEVENT\nDTSTART:20241015\nDTEND:20241017\nSUMMARY:Two\nEND:VEVENT");
        assert_eq!(import.events[0].end_date, Some(date(2024, 10, 16)));
    }

    #[test]
    fn outlook_windows_zones() {
        let import = parse(
            "BEGIN:VTIMEZONE
TZID:Korea Standard Time
BEGIN:STANDARD
DTSTART:16010101T000000
TZOFFSETFROM:+0900
TZOFFSETTO:+0900
END:STANDARD
END:VTIMEZONE
BEGIN:VEVENT
DTSTART;TZID=\"Korea Standard Time\":20241015T090000
DTEND;TZID=\"Korea Standard Time\":20241015T100000
SUMMARY:Seoul
END:VEVENT
BEGIN:VEVENT
DTSTART;TZID=Pacific Standard Time:20241015T090000
DTEND;TZID=Pacific Standard Time:20241015T100000
SUMMARY:Pacific
END:VEVENT
BEGIN:VEVENT
DTSTART;TZID=W. Europe Standard Time:20240115T090000
SUMMARY:Berlin winter
END:VEVENT",
        );
        assert!(import.warnings.is_empty(), "{:?}", import.warnings);
        assert_eq!(starts(&import), [utc(2024, 1, 15, 8, 0), utc(2024, 10, 15, 0, 0), utc(2024, 10, 15, 16, 0)]);
        assert_eq!(import.events[2].ends_at, Some(utc(2024, 10, 15, 17, 0)));
    }

    #[test]
    fn vtimezone_location_and_mozilla_paths() {
        let import = parse(
            "BEGIN:VTIMEZONE
TZID:My Zone
X-LIC-LOCATION:Asia/Tokyo
END:VTIMEZONE
BEGIN:VEVENT
DTSTART;TZID=My Zone:20241015T090000
SUMMARY:Tokyo
END:VEVENT
BEGIN:VEVENT
DTSTART;TZID=/mozilla.org/20050126_1/Europe/Berlin:20241015T090000
SUMMARY:Berlin
END:VEVENT",
        );
        assert!(import.warnings.is_empty(), "{:?}", import.warnings);
        assert_eq!(starts(&import), [utc(2024, 10, 15, 0, 0), utc(2024, 10, 15, 7, 0)]);
        // Without an end, a timed event has no length.
        assert_eq!(import.events[0].ends_at, import.events[0].starts_at);
    }

    #[test]
    fn floating_times_use_the_zone() {
        let body = cal("BEGIN:VEVENT\nDTSTART:20241015T090000\nDTEND:20241015T100000\nSUMMARY:Local\nEND:VEVENT");
        let import = parse_ics(&body, None, now());
        assert_eq!(starts(&import), [utc(2024, 10, 15, 9, 0)]);
        let import = parse_ics(&body, Some(Tz::Asia__Seoul), now());
        assert_eq!(starts(&import), [utc(2024, 10, 15, 0, 0)]);
        assert_eq!(import.events[0].ends_at, Some(utc(2024, 10, 15, 1, 0)));
        assert!(import.warnings.is_empty());
    }

    #[test]
    fn unknown_zone_warns_once() {
        let body = cal(
            "BEGIN:VEVENT\nDTSTART;TZID=Mars/Olympus:20241015T090000\nSUMMARY:A\nEND:VEVENT
BEGIN:VEVENT\nDTSTART;TZID=Mars/Olympus:20241016T090000\nSUMMARY:B\nEND:VEVENT",
        );
        let import = parse_ics(&body, Some(Tz::Asia__Seoul), now());
        assert_eq!(starts(&import), [utc(2024, 10, 15, 0, 0), utc(2024, 10, 16, 0, 0)]);
        assert_eq!(import.warnings, ["The time zone “Mars/Olympus” isn't recognized, so its times were read as Asia/Seoul."]);
        let import = parse_ics(&body, None, now());
        assert_eq!(starts(&import)[0], utc(2024, 10, 15, 9, 0));
    }

    #[test]
    fn durations() {
        let import = parse(
            "BEGIN:VEVENT\nDTSTART:20241015T090000Z\nDURATION:PT1H30M\nSUMMARY:A\nEND:VEVENT
BEGIN:VEVENT\nDTSTART:20241016T090000Z\nDURATION:P1W\nSUMMARY:B\nEND:VEVENT
BEGIN:VEVENT\nDTSTART:20241017T090000Z\nDURATION:P1DT2H\nSUMMARY:C\nEND:VEVENT
BEGIN:VEVENT\nDTSTART:20241018T090000Z\nDURATION:-PT1H\nSUMMARY:D\nEND:VEVENT
BEGIN:VEVENT\nDTSTART;VALUE=DATE:20241019\nDURATION:P2D\nSUMMARY:E\nEND:VEVENT
BEGIN:VEVENT\nDTSTART;VALUE=DATE:20241020\nDURATION:P1D\nSUMMARY:F\nEND:VEVENT
BEGIN:VEVENT\nDTSTART:20241021T090000Z\nDTEND:20241021T080000Z\nSUMMARY:G\nEND:VEVENT",
        );
        let ends: Vec<_> = import.events.iter().map(|e| e.ends_at.or(e.end_date.map(|d| d.and_time(NaiveTime::MIN).and_utc()))).collect();
        assert_eq!(
            ends,
            [
                Some(utc(2024, 10, 15, 10, 30)),
                Some(utc(2024, 10, 23, 9, 0)),
                Some(utc(2024, 10, 18, 11, 0)),
                Some(utc(2024, 10, 18, 9, 0)),
                Some(utc(2024, 10, 20, 0, 0)),
                Some(utc(2024, 10, 20, 0, 0)),
                Some(utc(2024, 10, 21, 9, 0)),
            ]
        );
        assert_eq!(parse_duration("+P1W2DT3H4M5S"), Some((9, 3 * 3600 + 4 * 60 + 5)));
        assert_eq!(parse_duration("P"), None);
        assert_eq!(parse_duration("PT1D"), None);
        assert_eq!(parse_duration("P99999999999999999999D"), None);
    }

    #[test]
    fn folding_escaping_and_quoted_params() {
        let text = "\u{feff}BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\ndtstart;X-NOTE=\"a:b;c\";TZID=\"Asia/Seoul\":20241015T090000\r\nSUMMARY;LANGUAGE=en:Lunch\\, then\r\n  a walk\\; maybe\\nlater \\\\ ok\r\n\twith tab\r\nDESCRIPTION:Not: the title\r\nEND:VEVENT\r\nEND:VCALENDAR";
        let import = parse_ics(text, None, now());
        assert!(import.warnings.is_empty(), "{:?}", import.warnings);
        assert_eq!(import.events[0].title, "Lunch, then a walk; maybe later \\ okwith tab");
        assert_eq!(import.events[0].starts_at, Some(utc(2024, 10, 15, 0, 0)));

        let line = parse_line("ATTENDEE;CN=\"Doe, J: x\";ROLE=REQ:mailto:j@x.org").unwrap();
        assert_eq!(line.name, "ATTENDEE");
        assert_eq!(line.param("CN"), Some("Doe, J: x"));
        assert_eq!(line.param("ROLE"), Some("REQ"));
        assert_eq!(line.value, "mailto:j@x.org");
        assert!(parse_line("BROKEN;CN=\"never closed:value").is_none());
        assert!(parse_line("no colon here").is_none());
    }

    #[test]
    fn titles_are_cleaned() {
        let long = "x".repeat(250);
        let import = parse(&format!(
            "BEGIN:VEVENT\nDTSTART:20241015T090000Z\nSUMMARY:   \nEND:VEVENT\nBEGIN:VEVENT\nDTSTART:20241016T090000Z\nEND:VEVENT\nBEGIN:VEVENT\nDTSTART:20241017T090000Z\nSUMMARY:{long}\nEND:VEVENT"
        ));
        assert_eq!(import.events[0].title, UNTITLED);
        assert_eq!(import.events[1].title, UNTITLED);
        assert_eq!(import.events[2].title.chars().count(), 200);
    }

    #[test]
    fn cancelled_and_unreadable_events_are_skipped() {
        let import = parse(
            "BEGIN:VEVENT\nDTSTART:20241015T090000Z\nSTATUS:CANCELLED\nSUMMARY:Gone\nEND:VEVENT
BEGIN:VEVENT\nDTSTART:2024-13-45\nSUMMARY:Broken\nEND:VEVENT
BEGIN:VEVENT\nSUMMARY:No start\nEND:VEVENT
BEGIN:VEVENT\nDTSTART:20241016T090000Z\nSUMMARY:Kept\nEND:VEVENT",
        );
        let titles: Vec<&str> = import.events.iter().map(|e| e.title.as_str()).collect();
        assert_eq!(titles, ["Kept"]);
        assert_eq!(
            import.warnings,
            ["“Broken” was skipped because its start time couldn't be read.", "“No start” was skipped because its start time couldn't be read."]
        );
    }

    #[test]
    fn weekly_byday_with_count() {
        let import = parse("BEGIN:VEVENT\nDTSTART:20241014T090000Z\nDTEND:20241014T100000Z\nRRULE:FREQ=WEEKLY;BYDAY=MO,WE,FR;COUNT=5\nSUMMARY:Gym\nEND:VEVENT");
        assert!(import.warnings.is_empty(), "{:?}", import.warnings);
        let days: Vec<u32> = starts(&import).iter().map(|t| t.day()).collect();
        assert_eq!(days, [14, 16, 18, 21, 23]);
        assert!(import.events.iter().all(|e| e.ends_at.unwrap() - e.starts_at.unwrap() == TimeDelta::hours(1)));
    }

    #[test]
    fn weekly_interval_uses_week_start() {
        // Every other week on Sunday and Tuesday, weeks starting on Sunday (Google's style).
        let import = parse("BEGIN:VEVENT\nDTSTART;VALUE=DATE:20241013\nRRULE:FREQ=WEEKLY;INTERVAL=2;WKST=SU;BYDAY=SU,TU;COUNT=4\nSUMMARY:Biweekly\nEND:VEVENT");
        assert_eq!(dates(&import), [date(2024, 10, 13), date(2024, 10, 15), date(2024, 10, 27), date(2024, 10, 29)]);
    }

    #[test]
    fn monthly_last_friday_and_month_days() {
        let import = parse("BEGIN:VEVENT\nDTSTART:20241025T090000Z\nRRULE:FREQ=MONTHLY;BYDAY=-1FR;COUNT=4\nSUMMARY:Review\nEND:VEVENT");
        assert_eq!(starts(&import), [utc(2024, 10, 25, 9, 0), utc(2024, 11, 29, 9, 0), utc(2024, 12, 27, 9, 0), utc(2025, 1, 31, 9, 0)]);

        let import = parse("BEGIN:VEVENT\nDTSTART;VALUE=DATE:20241031\nRRULE:FREQ=MONTHLY;BYMONTHDAY=-1;COUNT=3\nSUMMARY:Month end\nEND:VEVENT");
        assert_eq!(dates(&import), [date(2024, 10, 31), date(2024, 11, 30), date(2024, 12, 31)]);

        // Day 31 skips shorter months.
        let import = parse("BEGIN:VEVENT\nDTSTART;VALUE=DATE:20241031\nRRULE:FREQ=MONTHLY;COUNT=3\nSUMMARY:31st\nEND:VEVENT");
        assert_eq!(dates(&import), [date(2024, 10, 31), date(2024, 12, 31), date(2025, 1, 31)]);
    }

    #[test]
    fn yearly_rules() {
        let later = utc(2026, 1, 1, 0, 0);
        let import = parse_ics(&cal("BEGIN:VEVENT\nDTSTART;VALUE=DATE:20241128\nRRULE:FREQ=YEARLY;BYMONTH=11;BYDAY=4TH;COUNT=3\nSUMMARY:Thanksgiving\nEND:VEVENT"), None, later);
        assert!(import.warnings.is_empty(), "{:?}", import.warnings);
        assert_eq!(dates(&import), [date(2024, 11, 28), date(2025, 11, 27), date(2026, 11, 26)]);
        let import = parse_ics(&cal("BEGIN:VEVENT\nDTSTART;VALUE=DATE:20241015\nRRULE:FREQ=YEARLY\nSUMMARY:Birthday\nEND:VEVENT"), None, later);
        assert_eq!(dates(&import), [date(2024, 10, 15), date(2025, 10, 15), date(2026, 10, 15)]);
    }

    #[test]
    fn daily_until_and_exdates() {
        let import = parse(
            "BEGIN:VEVENT
DTSTART:20241001T090000Z
DTEND:20241001T093000Z
RRULE:FREQ=DAILY;UNTIL=20241007T090000Z
EXDATE:20241002T090000Z,20241004T090000Z
EXDATE;TZID=Asia/Seoul:20241005T180000
EXDATE;VALUE=DATE:20241006
SUMMARY:Daily
END:VEVENT",
        );
        assert!(import.warnings.is_empty(), "{:?}", import.warnings);
        let days: Vec<u32> = starts(&import).iter().map(|t| t.day()).collect();
        assert_eq!(days, [1, 3, 7]);

        let import = parse("BEGIN:VEVENT\nDTSTART;VALUE=DATE:20241001\nRRULE:FREQ=DAILY;INTERVAL=2;UNTIL=20241007\nSUMMARY:Every other day\nEND:VEVENT");
        assert_eq!(dates(&import), [date(2024, 10, 1), date(2024, 10, 3), date(2024, 10, 5), date(2024, 10, 7)]);
    }

    #[test]
    fn dst_keeps_wall_clock_time() {
        let import = parse(
            "BEGIN:VEVENT
DTSTART;TZID=America/New_York:20250302T090000
DTEND;TZID=America/New_York:20250302T100000
RRULE:FREQ=WEEKLY;COUNT=3
SUMMARY:Sync
END:VEVENT",
        );
        assert_eq!(starts(&import), [utc(2025, 3, 2, 14, 0), utc(2025, 3, 9, 13, 0), utc(2025, 3, 16, 13, 0)]);
        assert_eq!(import.events[1].ends_at, Some(utc(2025, 3, 9, 14, 0)));
    }

    #[test]
    fn dst_gap_and_overlap() {
        let ny = Tz::America__New_York;
        let gap = NaiveDate::from_ymd_opt(2025, 3, 9).unwrap().and_hms_opt(2, 30, 0).unwrap();
        assert_eq!(resolve(gap, ny), Some(utc(2025, 3, 9, 7, 30))); // 03:30 EDT
        let overlap = NaiveDate::from_ymd_opt(2025, 11, 2).unwrap().and_hms_opt(1, 30, 0).unwrap();
        assert_eq!(resolve(overlap, ny), Some(utc(2025, 11, 2, 5, 30))); // the EDT one
    }

    #[test]
    fn recurrence_id_overrides() {
        let import = parse(
            "BEGIN:VEVENT
UID:sync-1
DTSTART;TZID=Asia/Seoul:20241014T100000
DTEND;TZID=Asia/Seoul:20241014T110000
RRULE:FREQ=WEEKLY;COUNT=4
SUMMARY:Weekly sync
END:VEVENT
BEGIN:VEVENT
UID:sync-1
RECURRENCE-ID;TZID=Asia/Seoul:20241021T100000
DTSTART;TZID=Asia/Seoul:20241022T150000
DTEND;TZID=Asia/Seoul:20241022T160000
SUMMARY:Weekly sync (moved)
END:VEVENT
BEGIN:VEVENT
UID:sync-1
RECURRENCE-ID:20241028T010000Z
DTSTART:20241028T010000Z
STATUS:CANCELLED
SUMMARY:Weekly sync
END:VEVENT",
        );
        assert!(import.warnings.is_empty(), "{:?}", import.warnings);
        let got: Vec<(DateTime<Utc>, &str)> = import.events.iter().map(|e| (e.starts_at.unwrap(), e.title.as_str())).collect();
        assert_eq!(
            got,
            [
                (utc(2024, 10, 14, 1, 0), "Weekly sync"),
                (utc(2024, 10, 22, 6, 0), "Weekly sync (moved)"),
                (utc(2024, 11, 4, 1, 0), "Weekly sync"),
            ]
        );
    }

    #[test]
    fn override_without_master_is_kept() {
        let import = parse("BEGIN:VEVENT\nUID:lonely\nRECURRENCE-ID:20241021T010000Z\nDTSTART:20241021T020000Z\nSUMMARY:Invite\nEND:VEVENT");
        assert_eq!(starts(&import), [utc(2024, 10, 21, 2, 0)]);
    }

    #[test]
    fn one_year_window() {
        let import = parse("BEGIN:VEVENT\nDTSTART;VALUE=DATE:20240915\nRRULE:FREQ=WEEKLY\nSUMMARY:Weekly sync\nEND:VEVENT");
        let last = *dates(&import).last().unwrap();
        assert!(last <= date(2025, 10, 1) && last > date(2025, 9, 23), "{last}");
        assert_eq!(import.warnings, [format!("“Weekly sync” repeats beyond what was copied: occurrences up to {} were imported.", last.format("%B %-d, %Y"))]);
        assert_eq!(import.warnings[0], "“Weekly sync” repeats beyond what was copied: occurrences up to September 28, 2025 were imported.");

        // A single event far ahead is still imported.
        let import = parse("BEGIN:VEVENT\nDTSTART;VALUE=DATE:20300101\nSUMMARY:Far\nEND:VEVENT");
        assert_eq!(import.events.len(), 1);
        assert!(import.warnings.is_empty());

        // A rule that ends inside the window isn't reported as cut.
        let import = parse("BEGIN:VEVENT\nDTSTART;VALUE=DATE:20241001\nRRULE:FREQ=MONTHLY;COUNT=6\nSUMMARY:Six\nEND:VEVENT");
        assert_eq!(import.events.len(), 6);
        assert!(import.warnings.is_empty());
    }

    #[test]
    fn five_hundred_per_series() {
        let import = parse("BEGIN:VEVENT\nDTSTART:20200101T090000Z\nRRULE:FREQ=DAILY\nSUMMARY:Pills\nEND:VEVENT");
        assert_eq!(import.events.len(), MAX_PER_SERIES);
        assert_eq!(import.events[0].starts_at, Some(utc(2020, 1, 1, 9, 0)));
        // 2020 is a leap year: day 500 is May 14, 2021.
        assert_eq!(import.events[499].starts_at, Some(utc(2021, 5, 14, 9, 0)));
        assert_eq!(import.warnings, ["“Pills” repeats beyond what was copied: occurrences up to May 14, 2021 were imported."]);
    }

    #[test]
    fn unsupported_rule_keeps_the_first_occurrence() {
        let import = parse("BEGIN:VEVENT\nDTSTART:20241001T090000Z\nRRULE:FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1\nSUMMARY:Payday\nEND:VEVENT");
        assert_eq!(starts(&import), [utc(2024, 10, 1, 9, 0)]);
        assert_eq!(import.warnings, ["“Payday” repeats in a way that can't be copied, so only its first occurrence was imported."]);
        let import = parse("BEGIN:VEVENT\nDTSTART:20241001T090000Z\nRRULE:FREQ=HOURLY;COUNT=5\nSUMMARY:Ping\nEND:VEVENT");
        assert_eq!(import.events.len(), 1);
        assert_eq!(import.warnings.len(), 1);
    }

    #[test]
    fn rdate_adds_occurrences() {
        let import = parse("BEGIN:VEVENT\nDTSTART:20241001T090000Z\nRDATE:20241003T120000Z,20241005T090000Z\nSUMMARY:Extra\nEND:VEVENT");
        assert_eq!(starts(&import), [utc(2024, 10, 1, 9, 0), utc(2024, 10, 3, 12, 0), utc(2024, 10, 5, 9, 0)]);
    }

    #[test]
    fn output_is_sorted_by_start_then_title() {
        let import = parse(
            "BEGIN:VEVENT\nDTSTART:20241016T090000Z\nSUMMARY:B\nEND:VEVENT
BEGIN:VEVENT\nDTSTART:20241016T090000Z\nSUMMARY:A\nEND:VEVENT
BEGIN:VEVENT\nDTSTART:20241015T090000Z\nSUMMARY:C\nEND:VEVENT",
        );
        let titles: Vec<&str> = import.events.iter().map(|e| e.title.as_str()).collect();
        assert_eq!(titles, ["C", "A", "B"]);
    }

    #[test]
    fn not_a_calendar() {
        let import = parse_ics("hello world", None, now());
        assert!(import.events.is_empty());
        assert_eq!(import.warnings, ["This file isn't an iCalendar (.ics) file."]);
        // Events outside a VCALENDAR are ignored.
        let import = parse_ics("BEGIN:VEVENT\nDTSTART:20241015T090000Z\nEND:VEVENT", None, now());
        assert!(import.events.is_empty());
    }

    #[test]
    fn malformed_input_does_not_panic() {
        let samples = [
            "",
            "\u{feff}",
            "BEGIN:VCALENDAR",
            "BEGIN:VCALENDAR\nBEGIN:VEVENT\nDTSTART:20241015T090000Z\nSUMMARY:Cut short",
            "BEGIN:VCALENDAR\nEND:VEVENT\nEND:VEVENT\nBEGIN:VEVENT\nEND:VCALENDAR\nEND:VCALENDAR",
            "BEGIN:VCALENDAR\nBEGIN:VEVENT\nDTSTART;TZID=\"x:20241015T090000\nDTSTART:99999999T999999\nDURATION:P99999999999W\nRRULE:FREQ=DAILY;INTERVAL=0\nEND:VEVENT\nEND:VCALENDAR",
            "BEGIN:VCALENDAR\nBEGIN:VEVENT\nDTSTART:00010101T000000Z\nDURATION:-P99999D\nRRULE:FREQ=YEARLY;BYMONTH=2;BYMONTHDAY=30\nEND:VEVENT\nEND:VCALENDAR",
            "BEGIN:VCALENDAR\nBEGIN:VEVENT\nDTSTART:99991231T235959Z\nDURATION:P99999D\nRRULE:FREQ=DAILY;BYDAY=1MO\nEND:VEVENT\nEND:VCALENDAR",
            "BEGIN:VCALENDAR\nBEGIN:VEVENT\nDTSTART;VALUE=DATE:99991231\nRRULE:FREQ=MONTHLY;BYDAY=-5SU,53MO;BYMONTHDAY=-31\nEXDATE:é\nRDATE:/\nRECURRENCE-ID:\nUID:x\nEND:VEVENT\nEND:VCALENDAR",
            "BEGIN:VCALENDAR\n;;;:\n:\n\\\nBEGIN:\nX;=:\n\tfolded\nSUMMARY:\\\nEND:VCALENDAR",
        ];
        for s in samples {
            let _ = parse_ics(s, Some(Tz::Asia__Seoul), now());
        }
    }

    #[test]
    fn rules_that_rarely_match_finish() {
        let import = parse("BEGIN:VEVENT\nDTSTART;VALUE=DATE:00010101\nRRULE:FREQ=DAILY;BYMONTH=2;BYMONTHDAY=30\nSUMMARY:Never\nEND:VEVENT");
        assert_eq!(import.events.len(), 1);
        let import = parse("BEGIN:VEVENT\nDTSTART;VALUE=DATE:20240229\nRRULE:FREQ=YEARLY\nSUMMARY:Leap day\nEND:VEVENT");
        assert_eq!(dates(&import), [date(2024, 2, 29)]);
        assert_eq!(import.warnings, ["“Leap day” repeats beyond what was copied: occurrences up to February 29, 2024 were imported."]);
    }

    #[test]
    fn overall_cap() {
        let mut body = String::new();
        for i in 0..45 {
            body.push_str(&format!("BEGIN:VEVENT\nDTSTART:2024010{}T090000Z\nRRULE:FREQ=DAILY;COUNT=500\nSUMMARY:S{i}\nEND:VEVENT\n", i % 9 + 1));
        }
        let import = parse(&body);
        assert_eq!(import.events.len(), MAX_EVENTS);
        assert_eq!(import.warnings, ["Only the first 20,000 events were imported."]);
        assert!(import.events.windows(2).all(|w| w[0].starts_at <= w[1].starts_at));
    }
}
