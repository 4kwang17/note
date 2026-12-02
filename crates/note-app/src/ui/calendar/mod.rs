//! Calendar: a month or a week of the workspace's events, with your daily notes, your
//! workouts (a streak badge and green days) and the members' health entries on each day.
//! A click on a day opens its panel; the event dialog creates and edits events, and
//! editors drag chips to other days.

mod dialog;
mod header;
mod layout;
mod month;
mod paint;
mod panel;
mod week;

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use chrono::{DateTime, Datelike, Local, NaiveDate, NaiveTime, SecondsFormat, Utc};
use egui::{Align, Align2, Color32, CornerRadius, CursorIcon, Frame, Id as EguiId, Key, Layout, Margin, Modifiers, Order, Rect, Sense, Stroke, Ui, UiBuilder, pos2, vec2};
use egui_material_icons::MaterialIcon;
use note_core::api::{CalendarEvent, EventInput, HealthData, HealthEntry, HealthKind, Id};
use note_core::calendar::{self as cal, CalendarView, EventTiming};
use note_core::health::{self, DayCounts};

use crate::app::{Route, State};
use crate::prefs::CalendarMode;
use crate::theme::{Palette, font};
use crate::ui::search::encode_query;
use paint::{ChipLook, kind_look, one_line, paint_chip};

/// Height of an event chip, and of a line of chips (the chip and the gap under it).
const CHIP: f32 = 18.0;
const LINE: f32 = 20.0;
/// Width of the day panel beside the grid, and the narrowest main area that has room for
/// it (narrower ones show the panel as a sheet over the grid).
const PANEL: f32 = 320.0;
const WIDE: f32 = 860.0;

/// Room either side of the grid, for a main area `width` wide.
fn side(width: f32) -> f32 {
    if width < 720.0 { 16.0 } else { 28.0 }
}

/// Room right of what's at the window's right edge: the grid's, or inside the day panel.
fn right_edge(width: f32, panel: bool) -> f32 {
    if panel && width >= WIDE { 16.0 } else { side(width) }
}

/// The calendar's state: what is shown, the loaded data, the open dialog and any drag.
#[derive(Default)]
pub struct CalendarState {
    /// A day in the shown month or week (today until the user moves).
    anchor: Option<NaiveDate>,
    /// The day the panel shows.
    selected: Option<NaiveDate>,
    events: Vec<CalendarEvent>,
    health: Vec<HealthEntry>,
    /// Your own workout days (for the streak and the month's count).
    workout_days: HashSet<NaiveDate>,
    /// What the last request was for: workspace, first and last day.
    requested: Option<(Id, NaiveDate, NaiveDate)>,
    /// The answer to the first request arrived.
    loaded: bool,
    /// A request is on its way.
    fetching: bool,
    stale: bool,
    /// Numbers requests: only the latest answer counts.
    seq: u64,
    /// Changes sent but not confirmed, which win over fetched lists: event → (change
    /// number, its state; `None` when deleted).
    pending: HashMap<Id, (u64, Option<CalendarEvent>)>,
    changes: u64,
    dialog: Option<dialog::EventDialog>,
    drag: Option<Drag>,
    /// The week whose time grid was scrolled, and to which hour.
    week_scroll: Option<(NaiveDate, u32)>,
}

impl CalendarState {
    /// The server says events or health entries changed: refetch.
    pub fn invalidate(&mut self) {
        self.stale = true;
    }

    /// Shows the month or week containing `day`.
    pub fn go_to(&mut self, day: NaiveDate) {
        self.anchor = Some(day);
    }

    /// Opens the day panel on `day`, or closes it.
    pub fn select(&mut self, day: Option<NaiveDate>) {
        self.selected = day;
    }

    /// The day the panel shows.
    pub fn selected(&self) -> Option<NaiveDate> {
        self.selected
    }

    /// The events of the shown range.
    pub fn events(&self) -> &[CalendarEvent] {
        &self.events
    }

    /// Whether the shown range is loaded and every local change is confirmed.
    pub fn is_settled(&self) -> bool {
        self.loaded && !self.fetching && !self.stale && self.pending.is_empty() && self.dialog.as_ref().is_none_or(|d| !d.saving)
    }

    /// Opens the dialog of a loaded event.
    pub fn open_event(&mut self, id: Id) {
        if let Some(e) = self.events.iter().find(|e| e.id == id).cloned() {
            let nonce = self.next_change();
            self.dialog = Some(dialog::EventDialog::edit(e, nonce));
        }
    }

    /// Opens the dialog for a new event on `day` (at `time`, else 09:00).
    pub fn new_event(&mut self, day: NaiveDate, time: Option<NaiveTime>) {
        let nonce = self.next_change();
        self.dialog = Some(dialog::EventDialog::create(day, time, nonce));
    }

    /// Whether the event dialog is open.
    pub fn dialog_open(&self) -> bool {
        self.dialog.is_some()
    }

    fn next_change(&mut self) -> u64 {
        self.changes += 1;
        self.changes
    }

    fn put(&mut self, e: CalendarEvent) {
        match self.events.iter_mut().find(|x| x.id == e.id) {
            Some(slot) => *slot = e,
            None => self.events.push(e),
        }
    }

    fn remove(&mut self, id: Id) {
        self.events.retain(|e| e.id != id);
    }

    /// Applies a local change (`None` deletes) until the server confirms it; returns its
    /// number for [`Self::settle`].
    fn change(&mut self, id: Id, state: Option<CalendarEvent>) -> u64 {
        let n = self.next_change();
        match &state {
            Some(e) => self.put(e.clone()),
            None => self.remove(id),
        }
        self.pending.insert(id, (n, state));
        n
    }

    /// The server answered change `n`: forgets it, and tells whether it was the latest
    /// change of that event (so its answer may be shown).
    fn settle(&mut self, id: Id, n: u64) -> bool {
        let latest = self.pending.get(&id).is_some_and(|(m, _)| *m == n);
        if latest {
            self.pending.remove(&id);
        }
        latest
    }

    fn set_events(&mut self, list: Vec<CalendarEvent>) {
        self.events = list;
        for (id, (_, state)) in &self.pending {
            self.events.retain(|e| e.id != *id);
            if let Some(e) = state {
                self.events.push(e.clone());
            }
        }
    }
}

/// An event chip being dragged, and the day it was picked up on.
#[derive(Clone, Copy, Debug)]
struct Drag {
    event: Id,
    from: NaiveDate,
}

/// What the user did this frame.
enum Action {
    Select(NaiveDate),
    ClosePanel,
    OpenEvent(Id),
    NewEvent(NaiveDate, Option<NaiveTime>),
    Drag(Drag),
    Step(i32),
    Today,
    SetView(CalendarView),
    OpenPage(Id),
    DailyNote(NaiveDate),
    OpenHealth,
    /// Log sleep, a meal or a workout on a day (the panel's quick buttons).
    LogHealth(HealthKind, NaiveDate),
    /// Change one of your own entries.
    EditHealth(Id),
}

/// What drawing a frame produced: the user's actions, and where each day is on screen
/// (where a dragged chip may land).
#[derive(Default)]
struct Out {
    actions: Vec<Action>,
    days: Vec<(Rect, NaiveDate)>,
    week_scroll: Option<(NaiveDate, u32)>,
}

impl Out {
    fn act(&mut self, a: Action) {
        self.actions.push(a);
    }
}

/// An event's linked page as you see it: hidden pages show as "Private page".
#[derive(Clone, Debug)]
struct PageRef {
    id: Id,
    title: String,
    icon: Option<String>,
    known: bool,
}

impl PageRef {
    fn of(st: &State, id: Id) -> PageRef {
        match st.pages.get(&id) {
            Some(page) => PageRef { id, title: page.display_title().to_owned(), icon: page.icon.clone(), known: true },
            None => PageRef { id, title: "Private page".into(), icon: None, known: false },
        }
    }

    /// "🍕 Title", or the title alone.
    fn label(&self) -> String {
        format!("{}{}", note_core::icons::emoji_prefix(self.icon.as_deref()), self.title)
    }
}

/// A health entry of the selected day, ready to list.
struct DayEntry {
    id: Id,
    /// Logged by the viewer (who may then change it).
    mine: bool,
    icon: MaterialIcon,
    color: Color32,
    summary: String,
    author: String,
    note: String,
}

/// What the grids and the panel draw, derived from the state once a frame.
struct Model {
    p: Palette,
    today: NaiveDate,
    view: CalendarView,
    anchor: NaiveDate,
    events: Vec<CalendarEvent>,
    selected: Option<NaiveDate>,
    editable: bool,
    /// Days with your daily note.
    note_days: HashSet<NaiveDate>,
    /// Health entries per day, your own workouts left out (they tint the day instead).
    markers: HashMap<NaiveDate, DayCounts>,
    /// Your workout per day: "Walk 7 km".
    highlights: HashMap<NaiveDate, String>,
    pages: HashMap<Id, PageRef>,
    day_health: Vec<DayEntry>,
    drag: Option<Drag>,
    week_scroll: Option<(NaiveDate, u32)>,
}

impl Model {
    fn new(st: &State, today: NaiveDate, view: CalendarView, anchor: NaiveDate) -> Model {
        let c = &st.ui.calendar;
        let me = st.me.as_ref().map(|u| u.id);
        let (first, last) = cal::visible_range(anchor, view);
        let note_days = st.pages.values().filter(|pg| pg.is_live() && Some(pg.workspace_id) == st.workspace && me.is_some() && pg.created_by == me).filter_map(|pg| pg.daily_date).collect();
        let others: Vec<HealthEntry> = c.health.iter().filter(|e| !(Some(e.user_id) == me && matches!(e.data, HealthData::Workout(_)))).cloned().collect();
        let mut markers = HashMap::new();
        let mut highlights = HashMap::new();
        for day in first.iter_days().take_while(|d| *d <= last) {
            let counts = health::day_counts(&others, day);
            if counts != DayCounts::default() {
                markers.insert(day, counts);
            }
            if let Some(me) = me
                && let Some(label) = health::workout_highlight(&c.health, me, day)
            {
                highlights.insert(day, label);
            }
        }
        Model {
            p: st.palette,
            today,
            view,
            anchor,
            events: c.events.clone(),
            selected: c.selected,
            editable: st.can_edit_workspace(),
            note_days,
            markers,
            highlights,
            pages: c.events.iter().filter_map(|e| e.page_id).map(|id| (id, PageRef::of(st, id))).collect(),
            day_health: c.selected.map(|day| day_entries(st, day, me)).unwrap_or_default(),
            drag: c.drag,
            week_scroll: c.week_scroll,
        }
    }

    fn page(&self, e: &CalendarEvent) -> Option<&PageRef> {
        e.page_id.and_then(|id| self.pages.get(&id))
    }

    fn dragging(&self, e: &CalendarEvent) -> bool {
        self.drag.is_some_and(|d| d.event == e.id)
    }

    /// The day under the pointer while a chip is dragged over `rect`.
    fn drop_hover(&self, ui: &Ui, rect: Rect) -> bool {
        self.drag.is_some() && ui.ctx().pointer_latest_pos().is_some_and(|pos| rect.contains(pos) && ui.clip_rect().contains(pos))
    }
}

fn day_entries(st: &State, day: NaiveDate, me: Option<Id>) -> Vec<DayEntry> {
    let author = |user: Id| {
        if Some(user) == me {
            return "You".to_owned();
        }
        st.members.iter().find(|m| m.user.id == user).map_or_else(|| "Former member".to_owned(), |m| m.user.display_name().to_owned())
    };
    st.ui
        .calendar
        .health
        .iter()
        .filter(|e| e.date == day)
        .map(|e| {
            let activity = match &e.data {
                HealthData::Workout(w) => Some(w.activity.as_str()),
                _ => None,
            };
            let (icon, color) = kind_look(e.data.kind(), activity, &st.palette);
            DayEntry { id: e.id, mine: Some(e.user_id) == me, icon, color, summary: health::entry_summary(e), author: author(e.user_id), note: e.note.clone() }
        })
        .collect()
}

pub fn show(ui: &mut Ui, st: &mut State) {
    let today = Local::now().date_naive();
    let view = match st.prefs.calendar_mode {
        CalendarMode::Month => CalendarView::Month,
        CalendarMode::Week => CalendarView::Week,
    };
    let anchor = *st.ui.calendar.anchor.get_or_insert(today);
    load(st, cal::visible_range(anchor, view));

    let mut out = Out::default();
    header::show(ui, st, today, view, anchor, &mut out);
    let m = Model::new(st, today, view, anchor);
    body(ui, &m, &mut out);
    keys(ui, st, &mut out);
    if out.week_scroll.is_some() {
        st.ui.calendar.week_scroll = out.week_scroll;
    }
    finish_drag(ui, st, &m, &out.days);
    dialog::show(ui, st);
    for action in out.actions {
        apply(st, action, today, view, anchor);
    }
    // The health log dialog the day panel opens.
    crate::ui::health::dialogs(ui, st);
    // The current-time line moves, and today changes at midnight.
    ui.ctx().request_repaint_after(Duration::from_secs(30));
}

// ---------------------------------------------------------------------------
// Data
// ---------------------------------------------------------------------------

/// Fetches the shown days' events and health entries, and your workout days, when the
/// range changed or the server said they did.
fn load(st: &mut State, (first, last): (NaiveDate, NaiveDate)) {
    let Some(ws) = st.workspace else { return };
    let c = &mut st.ui.calendar;
    if c.requested == Some((ws, first, last)) && !c.stale {
        return;
    }
    c.requested = Some((ws, first, last));
    c.fetching = true;
    c.stale = false;
    c.seq += 1;
    let seq = c.seq;
    let range = cal::range_instants(first, last, &Local);
    let instant = |t: DateTime<Utc>| encode_query(&t.to_rfc3339_opts(SecondsFormat::Secs, true));
    let (from, to) = (cal::date_key(first), cal::date_key(last));
    let events = format!("/api/workspaces/{ws}/events?first_day={from}&last_day={to}&from={}&to={}", instant(range.from), instant(range.to));
    let entries = format!("/api/workspaces/{ws}/health?from={from}&to={to}");
    let days = format!("/api/workspaces/{ws}/workout-days");
    let api = st.net.api.clone();
    st.net.spawn(async move { tokio::join!(api.get::<Vec<CalendarEvent>>(&events), api.get::<Vec<HealthEntry>>(&entries), api.get::<Vec<NaiveDate>>(&days)) }, move |st, (events, entries, days)| {
        if st.ui.calendar.seq != seq || st.workspace != Some(ws) {
            return;
        }
        let c = &mut st.ui.calendar;
        c.loaded = true;
        c.fetching = false;
        let mut error = None;
        match events {
            Ok(list) => c.set_events(list),
            Err(e) => error = Some(e),
        }
        match entries {
            Ok(list) => c.health = list,
            Err(e) => error = error.or(Some(e)),
        }
        match days {
            Ok(list) => c.workout_days = list.into_iter().collect(),
            Err(e) => error = error.or(Some(e)),
        }
        if let Some(e) = error {
            st.fail(e);
        }
    });
}

/// The event as it will be once `input` is saved.
fn with_input(e: &CalendarEvent, input: &EventInput) -> CalendarEvent {
    CalendarEvent {
        title: input.title.clone(),
        all_day: input.all_day,
        starts_at: input.starts_at,
        ends_at: input.ends_at,
        start_date: input.start_date,
        end_date: input.end_date,
        page_id: input.page_id,
        color: input.color,
        ..e.clone()
    }
}

/// Saves the dialog: creates the event, or updates it optimistically. A problem with the
/// input stays in the dialog, which shows it.
fn save(st: &mut State) {
    let Some(d) = &mut st.ui.calendar.dialog else { return };
    d.tried = true;
    d.error = None;
    let Ok(input) = d.input() else { return };
    match d.editing.clone() {
        None => {
            d.saving = true;
            let nonce = d.nonce;
            create(st, input, Some(nonce));
        }
        Some(prev) => {
            st.ui.calendar.dialog = None;
            let next = with_input(&prev, &input);
            if next != prev {
                update(st, prev, next);
            }
        }
    }
}

/// Creates an event. With the dialog's `nonce`, the dialog closes once it's saved (or
/// shows why not).
fn create(st: &mut State, input: EventInput, nonce: Option<u64>) {
    let Some(ws) = st.workspace else { return };
    let api = st.net.api.clone();
    st.net.spawn_in_order(async move { api.post::<_, CalendarEvent>(&format!("/api/workspaces/{ws}/events"), &input).await }, move |st, res| {
        if st.workspace != Some(ws) {
            return;
        }
        let c = &mut st.ui.calendar;
        let dialog = c.dialog.as_mut().filter(|d| nonce.is_some_and(|n| n == d.nonce));
        match res {
            Ok(e) => {
                if dialog.is_some() {
                    c.dialog = None;
                }
                c.put(e);
            }
            Err(e) => match dialog {
                Some(d) if e.status != 401 => {
                    d.saving = false;
                    d.error = Some(e.message);
                }
                _ => st.fail(e),
            },
        }
    });
}

/// Saves a changed event, showing the change at once and undoing it if the server refuses
/// (or dropping it when someone deleted it meanwhile).
fn update(st: &mut State, prev: CalendarEvent, next: CalendarEvent) {
    let id = next.id;
    let body = cal::event_input(&next);
    let n = st.ui.calendar.change(id, Some(next));
    let api = st.net.api.clone();
    st.net.spawn_in_order(async move { api.patch::<_, CalendarEvent>(&format!("/api/events/{id}"), &body).await }, move |st, res| {
        let latest = st.ui.calendar.settle(id, n);
        match res {
            Ok(saved) if latest => st.ui.calendar.put(saved),
            Ok(_) => {}
            Err(e) => {
                if latest && e.status == 404 {
                    st.ui.calendar.remove(id);
                } else if latest {
                    st.ui.calendar.put(prev);
                }
                st.fail(e);
            }
        }
    });
}

/// Moves an event so that its day `from` lands on `to`, keeping its length and time.
fn move_event(st: &mut State, id: Id, from: NaiveDate, to: NaiveDate) {
    let Some(prev) = st.ui.calendar.events.iter().find(|e| e.id == id).cloned() else { return };
    let mut next = prev.clone();
    cal::move_event(&EventTiming::from(&prev), from, to, &Local).apply_to(&mut next);
    update(st, prev, next);
}

/// Deletes an event at once; the toast offers to bring it back.
fn delete(st: &mut State, e: CalendarEvent) {
    let id = e.id;
    let n = st.ui.calendar.change(id, None);
    let api = st.net.api.clone();
    st.net.spawn_in_order(async move { api.delete::<()>(&format!("/api/events/{id}")).await }, move |st, res| {
        let latest = st.ui.calendar.settle(id, n);
        match res {
            Ok(()) => {
                let text = format!("Deleted \u{201c}{}\u{201d}", e.title);
                let input = cal::event_input(&e);
                st.toast_with_action(text, "Undo", move |st| create(st, input, None));
            }
            Err(err) => {
                if latest {
                    st.ui.calendar.put(e);
                }
                st.fail(err);
            }
        }
    });
}

// ---------------------------------------------------------------------------
// Frame
// ---------------------------------------------------------------------------

fn apply(st: &mut State, action: Action, today: NaiveDate, view: CalendarView, anchor: NaiveDate) {
    let editable = st.can_edit_workspace();
    match action {
        Action::Select(day) => st.ui.calendar.selected = Some(day),
        Action::ClosePanel => st.ui.calendar.selected = None,
        Action::OpenEvent(id) => st.ui.calendar.open_event(id),
        Action::NewEvent(day, time) => {
            if editable {
                st.ui.calendar.new_event(day, time);
            }
        }
        Action::Drag(drag) => {
            if editable {
                st.ui.calendar.drag = Some(drag);
            }
        }
        Action::Step(n) => st.ui.calendar.anchor = Some(cal::step_anchor(anchor, view, n)),
        Action::Today => st.ui.calendar.anchor = Some(today),
        Action::SetView(v) => {
            st.prefs.calendar_mode = match v {
                CalendarView::Month => CalendarMode::Month,
                CalendarView::Week => CalendarMode::Week,
            };
            st.prefs.save();
        }
        Action::OpenPage(id) => st.open_page(id),
        Action::DailyNote(day) => st.open_daily_note(day),
        Action::OpenHealth => st.navigate(Route::Health),
        Action::LogHealth(kind, day) => crate::ui::health::open_log(st, kind, day),
        Action::EditHealth(id) => {
            if let Some(entry) = st.ui.calendar.health.iter().find(|e| e.id == id).cloned() {
                crate::ui::health::open_edit(st, &entry);
            }
        }
    }
}

/// ← → step, T jumps to today, M and W switch the view, Esc closes the panel (or drops
/// a drag) — while nothing else wants the keyboard.
fn keys(ui: &Ui, st: &mut State, out: &mut Out) {
    let c = &st.ui.calendar;
    if c.dialog.is_some()
        || st.ui.health.dialog_open()
        || st.ui.search.is_some()
        || st.ui.confirm.is_some()
        || ui.ctx().text_edit_focused()
        || egui::Popup::is_any_open(ui.ctx())
    {
        return;
    }
    let (left, right, today, month, week, esc) = ui.input_mut(|i| {
        (
            i.consume_key(Modifiers::NONE, Key::ArrowLeft),
            i.consume_key(Modifiers::NONE, Key::ArrowRight),
            i.consume_key(Modifiers::NONE, Key::T),
            i.consume_key(Modifiers::NONE, Key::M),
            i.consume_key(Modifiers::NONE, Key::W),
            i.consume_key(Modifiers::NONE, Key::Escape),
        )
    });
    for (pressed, action) in [(left, Action::Step(-1)), (right, Action::Step(1)), (today, Action::Today), (month, Action::SetView(CalendarView::Month)), (week, Action::SetView(CalendarView::Week))] {
        if pressed {
            out.act(action);
        }
    }
    if esc {
        if st.ui.calendar.drag.is_some() {
            st.ui.calendar.drag = None;
        } else if st.ui.calendar.selected.is_some() {
            out.act(Action::ClosePanel);
        }
    }
}

/// While a chip is dragged: the grabbing cursor and a ghost by the pointer. On release
/// over another day, the event moves there.
fn finish_drag(ui: &Ui, st: &mut State, m: &Model, days: &[(Rect, NaiveDate)]) {
    let Some(drag) = st.ui.calendar.drag else { return };
    let Some(event) = m.events.iter().find(|e| e.id == drag.event) else {
        st.ui.calendar.drag = None;
        return;
    };
    let pos = ui.ctx().pointer_latest_pos();
    if ui.input(|i| i.pointer.primary_down()) {
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        if let Some(pos) = pos {
            let p = m.p;
            egui::Area::new(EguiId::unique("cal-drag-ghost")).order(Order::Tooltip).interactable(false).fixed_pos(pos + vec2(12.0, 8.0)).show(ui.ctx(), |ui| {
                let g = one_line(ui, &[(event.title.as_str(), font(12.5), p.text)], 220.0);
                let (rect, _) = ui.allocate_exact_size(vec2(g.size().x + 18.0, 24.0), Sense::hover());
                let shadow = ui.visuals().popup_shadow;
                ui.painter().add(shadow.as_shape(rect, CornerRadius::same(5)));
                ui.painter().rect_filled(rect, CornerRadius::same(5), ui.visuals().window_fill);
                paint_chip(ui, rect, event, &p, ChipLook { starts: true, ends: true, ..Default::default() });
                ui.painter().galley(pos2(rect.left() + 10.0, rect.center().y - g.size().y / 2.0), g, p.text);
            });
        }
        return;
    }
    st.ui.calendar.drag = None;
    if let Some(to) = pos.and_then(|pos| days.iter().find(|(r, _)| r.contains(pos))).map(|(_, d)| *d)
        && to != drag.from
    {
        move_event(st, drag.event, drag.from, to);
    }
}

/// Where new events go by default: the selected day, else today when it's shown, else
/// the first day of the shown month or week.
fn default_day(selected: Option<NaiveDate>, today: NaiveDate, view: CalendarView, anchor: NaiveDate) -> NaiveDate {
    let (first, last) = cal::visible_range(anchor, view);
    let start = match view {
        CalendarView::Month => anchor.with_day(1).unwrap_or(anchor),
        CalendarView::Week => first,
    };
    selected.unwrap_or(if (first..=last).contains(&today) && (view == CalendarView::Week || today.month() == anchor.month()) { today } else { start })
}

// ---------------------------------------------------------------------------
// Body
// ---------------------------------------------------------------------------

/// The grid, and the day panel beside it (or over it as a sheet when narrow).
fn body(ui: &mut Ui, m: &Model, out: &mut Out) {
    let full = ui.available_rect_before_wrap();
    let wide = full.width() >= WIDE;
    let side = side(full.width());
    let panel = if wide && m.selected.is_some() { PANEL } else { 0.0 };
    let grid = Rect::from_min_max(pos2(full.left() + side, full.top() + 6.0), pos2(full.right() - panel - side, full.bottom() - 20.0));
    let mut child = ui.new_child(UiBuilder::new().max_rect(grid).layout(Layout::top_down(Align::Min)));
    match m.view {
        CalendarView::Month => month::show(&mut child, m, out),
        CalendarView::Week => week::show(&mut child, m, out),
    }
    if let Some(day) = m.selected {
        if wide {
            let rect = Rect::from_min_max(pos2(full.right() - PANEL, full.top()), full.max);
            ui.painter().vline(rect.left(), rect.y_range(), Stroke::new(1.0, m.p.border));
            let inner = Rect::from_min_max(rect.min + vec2(20.0, 10.0), rect.max - vec2(right_edge(full.width(), true), 0.0));
            let mut child = ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::top_down(Align::Min)));
            egui::ScrollArea::vertical().id_salt("cal-panel").auto_shrink([false, false]).show(&mut child, |ui| panel::show(ui, m, day, out));
        } else {
            sheet(ui, m, day, full, out);
        }
    }
    ui.advance_cursor_after_rect(full);
}

/// The day panel as a sheet over the bottom of a narrow view.
fn sheet(ui: &Ui, m: &Model, day: NaiveDate, full: Rect, out: &mut Out) {
    let p = m.p;
    let width = (full.width() - 24.0).min(560.0);
    let left = full.center().x - width / 2.0;
    egui::Area::new(EguiId::unique("cal-day-sheet")).order(Order::Middle).pivot(Align2::LEFT_BOTTOM).fixed_pos(pos2(left, full.bottom())).show(ui.ctx(), |ui| {
        let r = CornerRadius { nw: 14, ne: 14, sw: 0, se: 0 };
        Frame::new()
            .fill(ui.visuals().window_fill)
            .stroke(Stroke::new(1.0, p.border))
            .corner_radius(r)
            .shadow(ui.visuals().window_shadow)
            .inner_margin(Margin { left: 18, right: 14, top: 8, bottom: 12 })
            .show(ui, |ui| {
                ui.set_width(width - 32.0);
                let (grip, _) = ui.allocate_exact_size(vec2(ui.available_width(), 10.0), Sense::hover());
                ui.painter().rect_filled(Rect::from_center_size(grip.center(), vec2(36.0, 4.0)), CornerRadius::same(2), p.border);
                egui::ScrollArea::vertical().id_salt("cal-sheet").max_height(full.height() * 0.5).auto_shrink([false, true]).show(ui, |ui| panel::show(ui, m, day, out));
            });
    });
}
