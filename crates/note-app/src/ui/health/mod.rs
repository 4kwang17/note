//! Health view (spec: calendar, graph and health §4.3; workout streaks and food database
//! §4.2–4.4): everyone's sleep, meals and workouts in the workspace. The overview shows
//! each member's totals and daily charts; a tab per kind lists its entries by date. Editors
//! log and edit their own entries (owners may delete anyone's) and keep the shared food
//! database; viewers see everything but change nothing.

mod chart;
mod fields;
mod foods;
mod list;
mod log;
mod overview;

use std::collections::HashSet;
use std::sync::Arc;

use chrono::{Days, Local, NaiveDate};
use egui::text::{LayoutJob, TextWrapping};
use egui::{Align, Align2, Color32, CornerRadius, FontId, Galley, Layout, Rect, RichText, ScrollArea, Sense, Stroke, Ui, WidgetInfo, WidgetType, pos2, vec2};
use egui_material_icons::MaterialIcon;
use egui_material_icons::icons::*;
use note_core::api::{Food, HealthEntry, HealthKind, Id, Member, Role, User};
use note_core::calendar::date_key;
use note_core::health as rules;

use crate::app::State;
use crate::theme::{Palette, bold, font};
use crate::ui::{Confirm, widgets};
use fields::Look;

/// Days of entries fetched at first, and how many more each "Show earlier" adds.
const HISTORY_DAYS: u64 = 60;
/// Entries dated after today (planned, or a slip of the date) still show.
const FUTURE_DAYS: u64 = 366;
/// Widest the content gets, and the least room beside it.
const MAX_COLUMN: f32 = 920.0;
const SIDE: f32 = 40.0;

/// A section of the view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tab {
    #[default]
    Overview,
    Sleep,
    Diet,
    Workouts,
}

impl Tab {
    pub const ALL: [Tab; 4] = [Tab::Overview, Tab::Sleep, Tab::Diet, Tab::Workouts];

    pub fn label(self) -> &'static str {
        match self {
            Tab::Overview => "Overview",
            Tab::Sleep => "Sleep",
            Tab::Diet => "Diet",
            Tab::Workouts => "Workouts",
        }
    }

    /// The kind of entries the tab is about (`None`: all of them).
    pub fn kind(self) -> Option<HealthKind> {
        match self {
            Tab::Overview => None,
            Tab::Sleep => Some(HealthKind::Sleep),
            Tab::Diet => Some(HealthKind::Meal),
            Tab::Workouts => Some(HealthKind::Workout),
        }
    }
}

/// The days and workspace the entries were fetched for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Range {
    workspace: Id,
    from: NaiveDate,
    to: NaiveDate,
}

pub struct HealthState {
    tab: Tab,
    /// Days the charts and the overview cover (7 or 30).
    span: usize,
    /// Only this member's entries (`None`: everyone's).
    member: Option<Id>,
    /// Days of history to fetch, back from today.
    history: u64,
    entries: Vec<HealthEntry>,
    /// What `entries` holds, or is being fetched for.
    range: Option<Range>,
    loaded: bool,
    fetching: bool,
    load_error: Option<String>,
    /// Numbers the fetches, so only the latest reply lands.
    request: u64,
    stale: bool,
    /// Entries deleted here whose deletion the server hasn't confirmed: a fetch answered
    /// before it mustn't bring them back.
    deleting: HashSet<Id>,
    foods: Vec<Food>,
    foods_for: Option<Id>,
    foods_loaded: bool,
    foods_request: u64,
    foods_fetching: bool,
    foods_stale: bool,
    /// Foods deleted here whose deletion the server hasn't confirmed.
    foods_deleting: HashSet<Id>,
    foods_error: Option<String>,
    log: Option<log::LogDialog>,
    foods_dialog: Option<foods::FoodsDialog>,
    /// The frame (pass) the dialogs were last drawn in, so they're drawn once per frame.
    dialogs_pass: Option<u64>,
}

impl Default for HealthState {
    fn default() -> Self {
        HealthState {
            tab: Tab::Overview,
            span: 7,
            member: None,
            history: HISTORY_DAYS,
            entries: Vec::new(),
            range: None,
            loaded: false,
            fetching: false,
            load_error: None,
            request: 0,
            stale: false,
            deleting: HashSet::new(),
            foods: Vec::new(),
            foods_for: None,
            foods_loaded: false,
            foods_request: 0,
            foods_fetching: false,
            foods_stale: false,
            foods_deleting: HashSet::new(),
            foods_error: None,
            log: None,
            foods_dialog: None,
            dialogs_pass: None,
        }
    }
}

impl HealthState {
    /// The entries changed on the server: fetch them again.
    pub fn invalidate(&mut self) {
        self.stale = true;
    }

    /// The food database changed on the server: fetch it again.
    pub fn invalidate_foods(&mut self) {
        self.foods_stale = true;
    }

    pub fn tab(&self) -> Tab {
        self.tab
    }

    pub fn set_tab(&mut self, tab: Tab) {
        self.tab = tab;
    }

    /// The entries fetched so far (the last 60 days and up, everyone's).
    pub fn entries(&self) -> &[HealthEntry] {
        &self.entries
    }

    /// The workspace's food database.
    pub fn foods(&self) -> &[Food] {
        &self.foods
    }

    /// Whether the entries and the foods have arrived.
    pub fn is_loaded(&self) -> bool {
        self.loaded && self.foods_loaded
    }

    /// Whether the log or the Foods dialog is open.
    pub fn dialog_open(&self) -> bool {
        self.log.is_some() || self.foods_dialog.is_some()
    }

    /// The open log dialog's kind, day and whether it changes an existing entry.
    pub fn log_dialog(&self) -> Option<(HealthKind, &str, bool)> {
        self.log.as_ref().map(|d| d.what())
    }

    /// Drops a fetch still on its way (its answer may predate a change made here) for a
    /// fresh one.
    fn refetch_if_fetching(&mut self) {
        if self.fetching {
            self.request += 1;
            self.fetching = false;
            self.stale = true;
        }
    }

    /// The same for the food database.
    fn refetch_foods_if_fetching(&mut self) {
        if self.foods_fetching {
            self.foods_request += 1;
            self.foods_fetching = false;
            self.foods_stale = true;
        }
    }
}

/// Opens the dialog to log a `kind` of entry on `date` (editors only).
pub fn open_log(st: &mut State, kind: HealthKind, date: NaiveDate) {
    if st.can_edit_workspace() {
        st.ui.health.log = Some(log::LogDialog::new(kind, date));
    }
}

/// Opens the dialog to change one of the caller's own entries.
pub fn open_edit(st: &mut State, entry: &HealthEntry) {
    if st.can_edit_workspace() && st.me.as_ref().is_some_and(|m| m.id == entry.user_id) {
        st.ui.health.log = Some(log::LogDialog::edit(entry));
    }
}

/// Opens the workspace's food database.
pub fn open_foods(st: &mut State) {
    st.ui.health.foods_dialog = Some(foods::FoodsDialog::new());
}

// ---------------------------------------------------------------------------
// Data
// ---------------------------------------------------------------------------

/// Fetches the entries when they're stale or the wanted days changed (a new day, "Show
/// earlier", another workspace).
fn ensure_entries(st: &mut State, today: NaiveDate) {
    let Some(workspace) = st.workspace else { return };
    let h = &mut st.ui.health;
    let range = Range {
        workspace,
        from: today.checked_sub_days(Days::new(h.history.saturating_sub(1))).unwrap_or(today),
        to: today.checked_add_days(Days::new(FUTURE_DAYS)).unwrap_or(today),
    };
    if !h.stale && h.range == Some(range) {
        return;
    }
    h.stale = false;
    h.range = Some(range);
    h.fetching = true;
    h.request += 1;
    let request = h.request;
    let api = st.net.api.clone();
    let path = format!("/api/workspaces/{workspace}/health?from={}&to={}", date_key(range.from), date_key(range.to));
    st.net.spawn(async move { api.get::<Vec<HealthEntry>>(&path).await }, move |st, res| {
        if st.workspace != Some(workspace) || st.ui.health.request != request {
            return;
        }
        let h = &mut st.ui.health;
        h.fetching = false;
        match res {
            Ok(mut list) => {
                list.retain(|e| !h.deleting.contains(&e.id));
                h.entries = list;
                h.loaded = true;
                h.load_error = None;
            }
            Err(e) if e.status == 401 => st.fail(e),
            Err(e) => h.load_error = Some(e.message),
        }
    });
}

/// Fetches the food database once per workspace, and again when it changed.
fn ensure_foods(st: &mut State) {
    let Some(workspace) = st.workspace else { return };
    let h = &mut st.ui.health;
    if !h.foods_stale && h.foods_for == Some(workspace) {
        return;
    }
    h.foods_stale = false;
    h.foods_for = Some(workspace);
    h.foods_fetching = true;
    h.foods_request += 1;
    let request = h.foods_request;
    let api = st.net.api.clone();
    st.net.spawn(async move { api.get::<Vec<Food>>(&format!("/api/workspaces/{workspace}/foods")).await }, move |st, res| {
        if st.workspace != Some(workspace) || st.ui.health.foods_request != request {
            return;
        }
        let h = &mut st.ui.health;
        h.foods_fetching = false;
        match res {
            Ok(mut list) => {
                list.retain(|f| !h.foods_deleting.contains(&f.id));
                h.foods = list;
                h.foods_loaded = true;
                h.foods_error = None;
            }
            Err(e) if e.status == 401 => st.fail(e),
            Err(e) => h.foods_error = Some(e.message),
        }
    });
}

/// Adds or replaces an entry of the current workspace (after a save or an undo).
fn put_entry(st: &mut State, entry: HealthEntry) {
    if st.workspace != Some(entry.workspace_id) {
        return;
    }
    let h = &mut st.ui.health;
    match h.entries.iter_mut().find(|e| e.id == entry.id) {
        Some(e) => *e = entry,
        None => h.entries.push(entry),
    }
    h.refetch_if_fetching();
}

/// Adds or replaces a food of the current workspace.
fn put_food(st: &mut State, food: Food) {
    if st.workspace != Some(food.workspace_id) {
        return;
    }
    let h = &mut st.ui.health;
    match h.foods.iter_mut().find(|f| f.id == food.id) {
        Some(f) => *f = food,
        None => h.foods.push(food),
    }
    h.refetch_foods_if_fetching();
}

/// Deletes an entry: straight away with Undo for one's own, after asking for someone else's
/// (an owner's privilege — Undo would log it again as the owner).
fn delete_entry(st: &mut State, entry: HealthEntry) {
    if st.me.as_ref().is_some_and(|m| m.id == entry.user_id) {
        remove_entry(st, entry, true);
        return;
    }
    let name = st.members.iter().find(|m| m.user.id == entry.user_id).map_or_else(|| "this member".to_owned(), |m| m.user.display_name().to_owned());
    st.ui.confirm = Some(Confirm {
        title: format!("Delete {name}'s entry?"),
        body: format!("It will be gone for everyone, and only {name} can log it again."),
        confirm: "Delete".into(),
        danger: true,
        action: Box::new(move |st| remove_entry(st, entry, false)),
    });
}

fn remove_entry(st: &mut State, entry: HealthEntry, undo: bool) {
    let id = entry.id;
    st.ui.health.entries.retain(|e| e.id != id);
    st.ui.health.deleting.insert(id);
    let api = st.net.api.clone();
    st.net.spawn_in_order(async move { api.delete::<()>(&format!("/api/health/{id}")).await }, move |st, res| {
        st.ui.health.deleting.remove(&id);
        st.ui.health.refetch_if_fetching();
        match res {
            Ok(()) if undo => st.toast_with_action("Entry deleted", "Undo", move |st| restore_entry(st, entry)),
            Ok(()) => st.toast("Entry deleted"),
            Err(e) => {
                put_entry(st, entry);
                st.fail(e);
            }
        }
    });
}

/// Logs a deleted entry again (Undo).
fn restore_entry(st: &mut State, entry: HealthEntry) {
    let api = st.net.api.clone();
    let workspace = entry.workspace_id;
    let input = rules::entry_input(&entry);
    st.net.spawn_in_order(async move { api.post::<_, HealthEntry>(&format!("/api/workspaces/{workspace}/health"), &input).await }, |st, res| match res {
        Ok(entry) => put_entry(st, entry),
        Err(e) => st.fail(e),
    });
}

/// After the day's first workout: the streak, as a toast.
fn celebrate_streak(st: &mut State, workspace: Id, today: NaiveDate) {
    let api = st.net.api.clone();
    st.net.spawn(async move { api.get::<Vec<NaiveDate>>(&format!("/api/workspaces/{workspace}/workout-days")).await }, move |st, res| {
        if let Ok(days) = res {
            let mut days: HashSet<NaiveDate> = days.into_iter().collect();
            days.insert(today);
            st.toast(rules::streak_message(rules::workout_streak(&days, today)));
        }
    });
}

// ---------------------------------------------------------------------------
// The view
// ---------------------------------------------------------------------------

/// What the view asks for while drawing; applied once the frame's drawing is done.
enum Act {
    Tab(Tab),
    Span(usize),
    Member(Option<Id>),
    Log(HealthKind),
    Edit(HealthEntry),
    Delete(HealthEntry),
    Foods,
    ShowEarlier,
    Retry,
}

/// Who logged an entry, as the view shows them.
struct Person {
    /// "You" for the viewer.
    label: String,
    /// The real name, for the avatar's initial.
    name: String,
    color: Color32,
}

/// Everything one frame of the view reads.
struct View<'a> {
    p: Palette,
    today: NaiveDate,
    h: &'a HealthState,
    me: Option<&'a User>,
    members: &'a [Member],
    can_log: bool,
    owner: bool,
}

impl<'a> View<'a> {
    fn new(st: &'a State, today: NaiveDate) -> View<'a> {
        View {
            p: st.palette,
            today,
            h: &st.ui.health,
            me: st.me.as_ref(),
            members: &st.members,
            can_log: st.can_edit_workspace(),
            owner: st.role() == Some(Role::Owner),
        }
    }

    fn is_me(&self, id: Id) -> bool {
        self.me.is_some_and(|m| m.id == id)
    }

    fn person(&self, id: Id) -> Person {
        if let Some(me) = self.me.filter(|m| m.id == id) {
            return Person { label: "You".into(), name: me.display_name().to_owned(), color: widgets::person_color(self.members, &me.email) };
        }
        match self.members.iter().find(|m| m.user.id == id) {
            Some(m) => Person { label: m.user.display_name().to_owned(), name: m.user.display_name().to_owned(), color: widgets::person_color(self.members, &m.user.email) },
            None => {
                let label = if self.members.is_empty() { "Someone" } else { "Former member" };
                Person { label: label.into(), name: label.into(), color: self.p.faint }
            }
        }
    }

    /// The entries the member filter lets through.
    fn visible(&self) -> impl Iterator<Item = &'a HealthEntry> + 'a {
        let member = self.h.member;
        self.h.entries.iter().filter(move |e| member.is_none_or(|m| e.user_id == m))
    }

    fn can_edit(&self, e: &HealthEntry) -> bool {
        self.can_log && self.is_me(e.user_id)
    }

    fn can_delete(&self, e: &HealthEntry) -> bool {
        self.can_edit(e) || self.owner
    }

    /// The members to list: the viewer first, then by name.
    fn members_sorted(&self) -> Vec<&'a Member> {
        let mut list: Vec<&Member> = self.members.iter().collect();
        list.sort_by_key(|m| (!self.is_me(m.user.id), m.user.display_name().to_lowercase()));
        list
    }
}

/// Draws the Health view (and its dialogs).
pub fn show(ui: &mut Ui, st: &mut State) {
    let today = Local::now().date_naive();
    ensure_entries(st, today);
    ensure_foods(st);
    let p = st.palette;
    widgets::top_bar(ui, st, |ui, st| {
        ui.label(ICON_FAVORITE.rich_text().size(16.0).color(p.muted));
        ui.label(RichText::new("Health").font(font(13.5)).color(p.text));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_space(6.0);
            widgets::connection_dot(ui, st);
        });
    });
    let mut acts = Vec::new();
    // Each tab keeps its own scroll position.
    ScrollArea::vertical().id_salt(("health-scroll", st.ui.health.tab)).auto_shrink([false, false]).show(ui, |ui| {
        let full = ui.available_width();
        let column = (full - 2.0 * SIDE).clamp(260.0, MAX_COLUMN);
        let side = ((full - column) / 2.0).max(12.0);
        ui.horizontal(|ui| {
            ui.add_space(side);
            ui.vertical(|ui| {
                ui.set_width(column);
                content(ui, &View::new(st, today), &mut acts);
            });
        });
    });
    for act in acts {
        apply(st, act, today);
    }
    dialogs(ui, st);
}

/// The log and Foods dialogs, when open. Any view may draw them (e.g. the calendar's day
/// panel after [`open_log`]); they're drawn once per frame whoever asks first.
pub fn dialogs(ui: &mut Ui, st: &mut State) {
    let pass = ui.ctx().cumulative_pass_nr();
    if st.ui.health.dialogs_pass == Some(pass) {
        return;
    }
    st.ui.health.dialogs_pass = Some(pass);
    if st.ui.health.dialog_open() {
        ensure_foods(st);
    }
    log::show(ui, st);
    foods::show(ui, st);
}

/// The health part of a calendar day: buttons to log on `day` (editors) and that day's
/// entries from `entries` (e.g. the calendar's own fetch), with edit and delete as in the
/// Health view. Draw [`dialogs`] in the same frame so the log dialog shows.
pub fn day_section(ui: &mut Ui, st: &mut State, day: NaiveDate, entries: &[HealthEntry]) {
    let mut acts = Vec::new();
    {
        let v = View::new(st, Local::now().date_naive());
        if v.can_log {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for (kind, _, label, icon) in KINDS {
                    if fields::button(ui, Some(icon), label, Look::Outline, true, &v.p).on_hover_text(format!("Log {} on this day", kind_name(kind))).clicked() {
                        acts.push(Act::Log(kind));
                    }
                }
            });
            ui.add_space(6.0);
        }
        let mut list: Vec<&HealthEntry> = entries.iter().filter(|e| e.date == day).collect();
        if list.is_empty() {
            quiet(ui, "Nothing logged.", &v.p);
        } else {
            list.sort_by(list::day_order);
            for e in list {
                list::entry_row(ui, &v, e, &mut acts);
            }
        }
    }
    for act in acts {
        apply(st, act, day);
    }
}

/// Applies what the view asked for; `log_date` is the day a new entry defaults to.
fn apply(st: &mut State, act: Act, log_date: NaiveDate) {
    let h = &mut st.ui.health;
    match act {
        Act::Tab(tab) => h.tab = tab,
        Act::Span(days) => h.span = days,
        Act::Member(member) => h.member = member,
        Act::Log(kind) => open_log(st, kind, log_date),
        Act::Edit(entry) => open_edit(st, &entry),
        Act::Delete(entry) => delete_entry(st, entry),
        Act::Foods => open_foods(st),
        Act::ShowEarlier => h.history += HISTORY_DAYS,
        Act::Retry => {
            h.stale = true;
            h.load_error = None;
        }
    }
}

fn content(ui: &mut Ui, v: &View<'_>, acts: &mut Vec<Act>) {
    ui.add_space(28.0);
    header(ui, v, acts);
    ui.add_space(18.0);
    tab_bar(ui, v, acts);
    ui.add_space(22.0);
    if !v.h.loaded {
        match &v.h.load_error {
            Some(err) => load_error(ui, err, &v.p, acts),
            None => {
                ui.add_space(40.0);
                ui.vertical_centered(|ui| ui.spinner());
            }
        }
        return;
    }
    match v.h.tab.kind() {
        None => overview::overview(ui, v, acts),
        Some(kind) => list::kind_tab(ui, v, kind, acts),
    }
    ui.add_space(96.0);
}

fn load_error(ui: &mut Ui, err: &str, p: &Palette, acts: &mut Vec<Act>) {
    ui.add_space(24.0);
    ui.vertical_centered(|ui| {
        ui.label(RichText::new("Couldn't load the health log").font(bold(15.0)).color(p.text));
        ui.label(RichText::new(err).size(13.0).color(p.muted));
        ui.add_space(8.0);
        if fields::button(ui, None, "Try again", Look::Outline, true, p).clicked() {
            acts.push(Act::Retry);
        }
    });
}

/// The kinds of entries with their names, labels and icons, in the order the view uses.
const KINDS: [(HealthKind, &str, &str, MaterialIcon); 3] = [
    (HealthKind::Sleep, "sleep", "Sleep", ICON_BEDTIME),
    (HealthKind::Meal, "meal", "Meal", ICON_RESTAURANT),
    (HealthKind::Workout, "workout", "Workout", ICON_FITNESS_CENTER),
];

fn kind_name(kind: HealthKind) -> &'static str {
    KINDS.iter().find(|(k, ..)| *k == kind).map_or("entry", |(_, name, ..)| name)
}

fn header(ui: &mut Ui, v: &View<'_>, acts: &mut Vec<Act>) {
    let p = &v.p;
    ui.horizontal(|ui| {
        ui.label(RichText::new("Health").font(bold(28.0)).color(p.text));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if v.can_log {
                log_button(ui, v, acts);
            }
            if fields::button(ui, Some(ICON_RESTAURANT_MENU), "Foods", Look::Outline, true, p).on_hover_text("The workspace's food database").clicked() {
                acts.push(Act::Foods);
            }
        });
    });
    let subtitle = if v.can_log {
        "Sleep, meals and workouts, shared with everyone in this workspace."
    } else {
        "Sleep, meals and workouts, shared with everyone in this workspace. Viewers can look but not log."
    };
    ui.label(RichText::new(subtitle).size(13.0).color(p.muted));
}

/// "Log sleep" on a kind's tab; on the overview, "Log" with a menu of the kinds.
fn log_button(ui: &mut Ui, v: &View<'_>, acts: &mut Vec<Act>) {
    let p = &v.p;
    if let Some(kind) = v.h.tab.kind() {
        if fields::button(ui, Some(ICON_ADD), &format!("Log {}", kind_name(kind)), Look::Accent, true, p).clicked() {
            acts.push(Act::Log(kind));
        }
        return;
    }
    let resp = fields::button(ui, Some(ICON_ADD), "Log", Look::Accent, true, p);
    egui::Popup::menu(&resp).width(190.0).show(|ui| {
        for (kind, name, _, icon) in KINDS {
            if menu_row(ui, &format!("Log {name}"), false, p, icon_lead(icon, p)).clicked() {
                acts.push(Act::Log(kind));
                ui.close();
            }
        }
    });
}

/// A row of a popup menu: `lead` drawn at its start (an icon or an avatar), the label, and
/// a check when chosen.
fn menu_row(ui: &mut Ui, label: &str, chosen: bool, p: &Palette, lead: impl FnOnce(&egui::Painter, egui::Pos2)) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width().max(160.0), 30.0), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, chosen, label));
    if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(5), p.hover);
    }
    lead(ui.painter(), pos2(rect.left() + 16.0, rect.center().y));
    ui.painter().text(pos2(rect.left() + 34.0, rect.center().y), Align2::LEFT_CENTER, label, font(14.0), p.text);
    if chosen {
        fields::paint_icon(ui.painter(), pos2(rect.right() - 14.0, rect.center().y), ICON_CHECK, 16.0, p.text);
    }
    resp
}

/// A muted icon as a [`menu_row`]'s lead.
fn icon_lead(icon: MaterialIcon, p: &Palette) -> impl FnOnce(&egui::Painter, egui::Pos2) + '_ {
    move |painter, at| fields::paint_icon(painter, at, icon, 17.0, p.muted)
}

fn tab_bar(ui: &mut Ui, v: &View<'_>, acts: &mut Vec<Act>) {
    let p = &v.p;
    let wide = ui.available_width() >= 620.0;
    let left = ui.cursor().left();
    let width = ui.available_width();
    let row = ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let mut bottom = ui.cursor().top();
        for tab in Tab::ALL {
            let resp = tab_button(ui, tab, v.h.tab == tab, p);
            bottom = resp.rect.bottom();
            if resp.clicked() && v.h.tab != tab {
                acts.push(Act::Tab(tab));
            }
        }
        if wide {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| filters(ui, v, acts));
        }
        bottom
    });
    ui.painter().hline(left..=left + width, row.inner, Stroke::new(1.0, p.border));
    if !wide {
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| filters(ui, v, acts));
        });
    }
}

fn tab_button(ui: &mut Ui, tab: Tab, chosen: bool, p: &Palette) -> egui::Response {
    let label = tab.label();
    let font_id = if chosen { bold(14.0) } else { font(14.0) };
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font_id, p.text);
    let (rect, resp) = ui.allocate_exact_size(vec2(galley.size().x + 20.0, 36.0), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, chosen, label));
    let color = if chosen || resp.hovered() { p.text } else { p.muted };
    if resp.hovered() && !chosen {
        ui.painter().rect_filled(rect.shrink2(vec2(0.0, 4.0)), CornerRadius::same(6), p.hover);
    }
    ui.painter().galley_with_override_text_color(pos2(rect.center().x - galley.size().x / 2.0, rect.center().y - galley.size().y / 2.0), galley, color);
    if chosen {
        let line = Rect::from_min_max(pos2(rect.left() + 6.0, rect.bottom() - 2.0), pos2(rect.right() - 6.0, rect.bottom()));
        ui.painter().rect_filled(line, CornerRadius::same(1), p.text);
    }
    resp
}

/// The member filter and the 7/30-day toggle (drawn right to left).
fn filters(ui: &mut Ui, v: &View<'_>, acts: &mut Vec<Act>) {
    let p = &v.p;
    ui.spacing_mut().item_spacing.x = 8.0;
    if let Some(days) = fields::segmented(ui, v.h.span, &[(7, "7 days"), (30, "30 days")], p) {
        acts.push(Act::Span(days));
    }
    member_filter(ui, v, acts);
}

fn member_filter(ui: &mut Ui, v: &View<'_>, acts: &mut Vec<Act>) {
    let p = &v.p;
    let current = v.h.member.map(|id| v.person(id));
    let label = current.as_ref().map_or("Everyone", |c| c.label.as_str()).to_owned();
    let galley = ui.painter().layout_no_wrap(label.clone(), font(13.5), p.text);
    let (rect, resp) = ui.allocate_exact_size(vec2(galley.size().x + 58.0, fields::CONTROL_H), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(WidgetType::ComboBox, true, format!("Member: {label}")));
    let fill = if resp.hovered() { p.hover } else { Color32::TRANSPARENT };
    ui.painter().rect(rect, CornerRadius::same(6), fill, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
    let lead = pos2(rect.left() + 17.0, rect.center().y);
    match &current {
        Some(person) => paint_avatar(ui.painter(), lead, 9.0, &person.name, person.color),
        None => fields::paint_icon(ui.painter(), lead, ICON_GROUP, 17.0, p.muted),
    }
    ui.painter().galley(pos2(rect.left() + 32.0, rect.center().y - galley.size().y / 2.0), galley, p.text);
    fields::paint_icon(ui.painter(), pos2(rect.right() - 14.0, rect.center().y), ICON_EXPAND_MORE, 17.0, p.muted);

    egui::Popup::menu(&resp).width(220.0).show(|ui| {
        if menu_row(ui, "Everyone", v.h.member.is_none(), p, icon_lead(ICON_GROUP, p)).clicked() {
            acts.push(Act::Member(None));
            ui.close();
        }
        for m in v.members_sorted() {
            let person = v.person(m.user.id);
            let chosen = v.h.member == Some(m.user.id);
            if menu_row(ui, &person.label, chosen, p, |painter, at| paint_avatar(painter, at, 9.0, &person.name, person.color)).clicked() {
                acts.push(Act::Member(Some(m.user.id)));
                ui.close();
            }
        }
    });
}

/// A round avatar with the person's initial, painted at `center`.
fn paint_avatar(painter: &egui::Painter, center: egui::Pos2, radius: f32, name: &str, color: Color32) {
    painter.circle_filled(center, radius, color);
    let initial: String = name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_else(|| "?".into());
    painter.text(center, Align2::CENTER_CENTER, initial, bold(radius * 0.95), Color32::WHITE);
}

fn section_title(ui: &mut Ui, text: &str, p: &Palette) {
    ui.label(RichText::new(text).font(bold(15.0)).color(p.text));
    ui.add_space(8.0);
}

fn quiet(ui: &mut Ui, text: &str, p: &Palette) {
    ui.label(RichText::new(text).size(13.5).color(p.muted));
}

/// Text on one line, cut with "…" when wider than `max_width`.
fn elided(ui: &Ui, text: String, font_id: FontId, color: Color32, max_width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(text, font_id, color);
    job.wrap = TextWrapping { max_width: max_width.max(12.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    ui.painter().layout_job(job)
}
