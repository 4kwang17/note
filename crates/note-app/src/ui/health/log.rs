//! The dialog to log or edit a sleep, a meal or a workout. Fields keep the text as typed;
//! saving turns them into a `HealthInput` checked by `note_core::health::validate_input`,
//! with the first problem shown in the dialog.

use std::hash::{DefaultHasher, Hash, Hasher};

use chrono::{DateTime, Local, NaiveDate, NaiveTime, Timelike, Utc};
use egui::{Align, Key, Layout, Modifiers, RichText, Ui};
use note_core::api::{Food, FoodInput, HealthData, HealthEntry, HealthInput, HealthKind, Id, Intensity, MealData, MealItem, MealType, SleepData, WorkoutData};
use note_core::calendar::{date_key, local_instant, to_local};
use note_core::health::{self as rules};

use super::fields::{self, Look, caption, pair, parse_count, parse_number, parse_time};
use super::foods::{self, FoodForm, FormOutcome, ItemRow};
use crate::app::State;
use crate::theme::Palette;

/// Activities offered under the activity field.
const ACTIVITIES: [&str; 8] = ["Walk", "Run", "Cycling", "Swim", "Gym", "Yoga", "걷기", "러닝"];

/// A log or edit dialog, with every field as typed.
pub struct LogDialog {
    /// Tells this dialog's replies from those of one opened later.
    token: Id,
    kind: HealthKind,
    /// The entry being changed (`None` when logging a new one).
    editing: Option<HealthEntry>,
    date: String,
    note: String,
    bed: String,
    wake: String,
    quality: Option<u8>,
    meal: MealType,
    description: String,
    calories: String,
    protein: String,
    items: Vec<ItemRow>,
    query: String,
    /// The food form, while adding a new food to the meal.
    new_food: Option<FoodForm>,
    activity: String,
    duration: String,
    distance: String,
    intensity: Intensity,
    busy: bool,
    error: Option<String>,
    /// Focus the first field on the first frame.
    focus: bool,
}

/// The meal that fits the time of day.
fn meal_for(time: NaiveTime) -> MealType {
    match time.hour() {
        4..=10 => MealType::Breakfast,
        11..=15 => MealType::Lunch,
        16..=21 => MealType::Dinner,
        _ => MealType::Snack,
    }
}

/// A workout's time as it's typed back: a clock for runs and odd seconds, else minutes.
fn duration_text(activity: &str, seconds: i64) -> String {
    if rules::is_run(activity) || seconds % 60 != 0 { rules::format_clock(seconds) } else { (seconds / 60).to_string() }
}

fn clock(t: DateTime<Utc>) -> String {
    to_local(t, &Local).format("%H:%M").to_string()
}

impl LogDialog {
    /// What is being logged, and on which day (as typed).
    pub fn what(&self) -> (HealthKind, &str, bool) {
        (self.kind, &self.date, self.editing.is_some())
    }

    pub fn new(kind: HealthKind, date: NaiveDate) -> LogDialog {
        LogDialog {
            token: Id::new_v4(),
            kind,
            editing: None,
            date: date_key(date),
            note: String::new(),
            bed: "23:00".into(),
            wake: "07:00".into(),
            quality: None,
            meal: meal_for(Local::now().time()),
            description: String::new(),
            calories: String::new(),
            protein: String::new(),
            items: Vec::new(),
            query: String::new(),
            new_food: None,
            activity: String::new(),
            duration: "30".into(),
            distance: String::new(),
            intensity: Intensity::Medium,
            busy: false,
            error: None,
            focus: true,
        }
    }

    pub fn edit(entry: &HealthEntry) -> LogDialog {
        let mut d = LogDialog::new(entry.data.kind(), entry.date);
        d.note = entry.note.clone();
        d.focus = false;
        match &entry.data {
            HealthData::Sleep(s) => {
                d.bed = clock(s.bed_at);
                d.wake = clock(s.wake_at);
                d.quality = s.quality;
            }
            HealthData::Meal(m) => {
                d.meal = m.meal;
                d.items = m.items.iter().cloned().map(ItemRow::new).collect();
                // A meal of foods was named after them unless it got its own description.
                let named_after_items = !m.items.is_empty() && m.description == m.items.iter().map(|i| i.name.as_str()).collect::<Vec<_>>().join(", ");
                d.description = if named_after_items { String::new() } else { m.description.clone() };
                d.calories = m.calories.map(|c| c.to_string()).unwrap_or_default();
                d.protein = m.protein_g.map(|g| g.to_string()).unwrap_or_default();
            }
            HealthData::Workout(w) => {
                d.activity = w.activity.clone();
                d.duration = duration_text(&w.activity, w.duration_sec);
                d.distance = w.distance_km.map(fields::plain_number).unwrap_or_default();
                d.intensity = w.intensity;
                d.calories = w.calories.map(|c| c.to_string()).unwrap_or_default();
            }
        }
        d.editing = Some(entry.clone());
        d
    }

    fn title(&self) -> String {
        let verb = if self.editing.is_some() { "Edit" } else { "Log" };
        let what = match self.kind {
            HealthKind::Sleep => "sleep",
            HealthKind::Meal => "meal",
            HealthKind::Workout => "workout",
        };
        format!("{verb} {what}")
    }

    /// Everything typed, to notice edits (which clear a problem shown earlier).
    fn fingerprint(&self) -> u64 {
        let mut h = DefaultHasher::new();
        (&self.date, &self.note, &self.bed, &self.wake, self.quality, self.meal, &self.description, &self.calories, &self.protein).hash(&mut h);
        (&self.items, &self.activity, &self.duration, &self.distance, self.intensity).hash(&mut h);
        h.finish()
    }

    /// The foods of the meal with their amounts as numbers (`NaN` when not one).
    fn meal_items(&self) -> Vec<MealItem> {
        self.items.iter().map(ItemRow::item).collect()
    }

    /// The entry as typed, checked; or the first problem.
    fn input(&self) -> Result<HealthInput, String> {
        let date = note_core::calendar::parse_date_key(self.date.trim()).ok_or("Enter the date as YYYY-MM-DD")?;
        let data = match self.kind {
            HealthKind::Sleep => {
                let bed = parse_time(&self.bed).ok_or("Enter the bedtime as HH:MM")?;
                let wake = parse_time(&self.wake).ok_or("Enter the wake time as HH:MM")?;
                let (bed_at, wake_at) = sleep_span(date, bed, wake);
                HealthData::Sleep(SleepData { bed_at, wake_at, quality: self.quality })
            }
            HealthKind::Meal => {
                let items = self.meal_items();
                let (calories, protein_g) = if items.is_empty() { (parse_count(&self.calories, "Calories")?, parse_count(&self.protein, "Protein")?) } else { (None, None) };
                HealthData::Meal(MealData { meal: self.meal, description: self.description.clone(), calories, protein_g, items })
            }
            HealthKind::Workout => {
                if self.activity.trim().is_empty() {
                    return Err("Activity is required".into());
                }
                if self.duration.trim().is_empty() {
                    return Err("Enter how long the workout took".into());
                }
                let duration_sec = rules::parse_duration(&self.duration).ok_or("Enter the time as minutes (45), m:ss (25:30) or h:mm:ss (1:02:03)")?;
                let distance_km = match parse_number(&self.distance) {
                    _ if !rules::is_run(&self.activity) => None,
                    None => None,
                    Some(Ok(km)) => Some(km),
                    Some(Err(())) => return Err("Distance must be a number".into()),
                };
                HealthData::Workout(WorkoutData { activity: self.activity.clone(), duration_sec, distance_km, intensity: self.intensity, calories: parse_count(&self.calories, "Calories")? })
            }
        };
        rules::validate_input(&HealthInput { date, note: self.note.clone(), data })
    }
}

/// When a night started and ended: the wake-up day and two clock times, where a bedtime
/// later in the day than the wake time was the evening before.
pub fn sleep_span(wake_day: NaiveDate, bed: NaiveTime, wake: NaiveTime) -> (DateTime<Utc>, DateTime<Utc>) {
    let bed_day = if bed > wake { wake_day.pred_opt().unwrap_or(wake_day) } else { wake_day };
    (local_instant(bed_day, bed, &Local), local_instant(wake_day, wake, &Local))
}

/// What the dialog asks for this frame.
enum Outcome {
    None,
    Close,
    Save,
    NewFood(String),
    FoodCancel,
    SaveFood(Box<FoodInput>),
}

pub(super) fn show(ui: &mut Ui, st: &mut State) {
    let Some(mut d) = st.ui.health.log.take() else { return };
    let p = st.palette;
    let today = Local::now().date_naive();
    let can_create_food = st.can_edit_workspace();
    let foods = &st.ui.health.foods;
    let mut outcome = Outcome::None;
    let modal = egui::Modal::new(egui::Id::unique("health-log")).frame(crate::ui::widgets::dialog_frame(ui)).show(ui.ctx(), |ui| {
        fields::dialog_width(ui, 460.0);
        outcome = match &mut d.new_food {
            Some(form) => match foods::food_form(ui, form, &p) {
                FormOutcome::None => Outcome::None,
                FormOutcome::Cancel => Outcome::FoodCancel,
                FormOutcome::Save(input) => Outcome::SaveFood(input),
            },
            None => form(ui, &mut d, foods, can_create_food, today, &p),
        };
    });
    if matches!(outcome, Outcome::None) && modal.should_close() && !d.busy {
        outcome = if d.new_food.is_some() { Outcome::FoodCancel } else { Outcome::Close };
    }
    match outcome {
        Outcome::None => {}
        Outcome::Close => return,
        Outcome::Save => save(st, &mut d),
        Outcome::NewFood(name) => d.new_food = Some(FoodForm::new(&name)),
        Outcome::FoodCancel => d.new_food = None,
        Outcome::SaveFood(input) => save_food(st, &mut d, input),
    }
    st.ui.health.log = Some(d);
}

fn form(ui: &mut Ui, d: &mut LogDialog, foods: &[Food], can_create_food: bool, today: NaiveDate, p: &Palette) -> Outcome {
    let mut outcome = Outcome::None;
    if fields::dialog_title(ui, &d.title(), p) {
        return Outcome::Close;
    }
    ui.add_space(10.0);
    let before = d.fingerprint();
    fields::dialog_body(ui, ("health-log", d.token), 190.0, |ui| {
        ui.add_enabled_ui(!d.busy, |ui| {
            fields::date_field(ui, if d.kind == HealthKind::Sleep { "Woke up on" } else { "Date" }, &mut d.date, today, p);
            ui.add_space(14.0);
            match d.kind {
                HealthKind::Sleep => sleep_fields(ui, d, p),
                HealthKind::Meal => {
                    if let Some(name) = meal_fields(ui, d, foods, can_create_food, p) {
                        outcome = Outcome::NewFood(name);
                    }
                }
                HealthKind::Workout => workout_fields(ui, d, p),
            }
            ui.add_space(14.0);
            fields::area(ui, "Note", &mut d.note, "Anything to remember", 2, p);
            ui.add_space(4.0);
        });
    });
    if d.fingerprint() != before {
        d.error = None;
    }
    ui.add_space(12.0);
    if let Some(err) = &d.error {
        ui.label(RichText::new(err).size(13.0).color(p.danger));
        ui.add_space(6.0);
    }
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let label = match (d.busy, d.editing.is_some()) {
                (true, _) => "Saving…",
                (false, true) => "Save",
                (false, false) => "Log",
            };
            let submit = ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter));
            if fields::button(ui, None, label, Look::Accent, !d.busy, p).clicked() || (submit && !d.busy) {
                outcome = Outcome::Save;
            }
            if fields::button(ui, None, "Cancel", Look::Ghost, true, p).clicked() {
                outcome = Outcome::Close;
            }
        });
    });
    outcome
}

fn sleep_fields(ui: &mut Ui, d: &mut LogDialog, p: &Palette) {
    pair(
        ui,
        |ui| {
            fields::field(ui, "Bedtime", &mut d.bed, "23:00", ui.available_width(), p);
        },
        |ui| {
            fields::field(ui, "Wake time", &mut d.wake, "07:00", ui.available_width(), p);
        },
    );
    let day = note_core::calendar::parse_date_key(d.date.trim());
    let feedback = match (day, parse_time(&d.bed), parse_time(&d.wake)) {
        (Some(day), Some(bed), Some(wake)) => {
            let (bed_at, wake_at) = sleep_span(day, bed, wake);
            let hours = (wake_at - bed_at).num_seconds() as f64 / 3600.0;
            if hours > 0.0 { format!("{} of sleep", rules::format_hours(hours)) } else { "Wake time must be after bedtime".to_owned() }
        }
        (_, None, _) | (_, _, None) => "Times are HH:MM, e.g. 23:30".to_owned(),
        _ => String::new(),
    };
    ui.label(RichText::new(feedback).size(12.5).color(p.muted));
    ui.add_space(12.0);
    caption(ui, "Quality", p);
    ui.horizontal(|ui| {
        fields::stars(ui, &mut d.quality, &QUALITY, p);
        ui.add_space(6.0);
        let text = d.quality.map_or("Not rated", |q| QUALITY[usize::from(q) - 1]);
        ui.label(RichText::new(text).size(12.5).color(p.muted));
    });
}

/// What each sleep quality means.
const QUALITY: [&str; 5] = ["Poor", "Fair", "Okay", "Good", "Great"];

/// The meal's fields; returns a name when the person asks to add it as a new food.
fn meal_fields(ui: &mut Ui, d: &mut LogDialog, foods: &[Food], can_create_food: bool, p: &Palette) -> Option<String> {
    caption(ui, "Meal", p);
    let labels: Vec<&str> = MealType::ALL.iter().map(|m| m.label()).collect();
    if let Some(i) = fields::chips(ui, &labels, MealType::ALL.iter().position(|m| *m == d.meal), p) {
        d.meal = MealType::ALL[i];
    }
    ui.add_space(14.0);
    caption(ui, "Foods", p);
    let focus = std::mem::take(&mut d.focus);
    let new_food = foods::meal_foods(ui, &mut d.items, &mut d.query, foods, can_create_food, focus, p);
    ui.add_space(14.0);
    let hint = if d.items.is_empty() { "e.g. Bibimbap and miso soup" } else { "Optional when foods are added" };
    fields::field(ui, "What did you eat?", &mut d.description, hint, ui.available_width(), p);
    ui.add_space(12.0);
    let totals = (!d.items.is_empty()).then(|| foods::totals(&d.items));
    pair(
        ui,
        |ui| match totals {
            Some(t) => {
                caption(ui, "Calories", p);
                fields::read_only(ui, &format!("{} kcal", fields::thousands(t.kcal)), ui.available_width(), p);
            }
            None => {
                fields::field(ui, "Calories", &mut d.calories, "kcal", ui.available_width(), p);
            }
        },
        |ui| match totals {
            Some(t) => {
                caption(ui, "Protein (g)", p);
                fields::read_only(ui, &t.protein.map_or_else(|| "—".to_owned(), |g| format!("{g} g")), ui.available_width(), p);
            }
            None => {
                fields::field(ui, "Protein (g)", &mut d.protein, "g", ui.available_width(), p);
            }
        },
    );
    if totals.is_some() {
        ui.label(RichText::new("Worked out from the foods above.").size(12.0).color(p.faint));
    }
    new_food
}

fn workout_fields(ui: &mut Ui, d: &mut LogDialog, p: &Palette) {
    let activity = fields::field(ui, "Activity", &mut d.activity, "Walk, run, yoga…", ui.available_width(), p);
    if std::mem::take(&mut d.focus) {
        activity.request_focus();
    }
    ui.add_space(6.0);
    let chosen = ACTIVITIES.iter().position(|a| a.eq_ignore_ascii_case(d.activity.trim()));
    if let Some(i) = fields::chips(ui, &ACTIVITIES, chosen, p) {
        d.activity = ACTIVITIES[i].to_owned();
    }
    ui.add_space(14.0);
    let run = rules::is_run(&d.activity);
    let seconds = rules::parse_duration(&d.duration);
    pair(
        ui,
        |ui| {
            fields::field(ui, "Duration", &mut d.duration, "45 · 25:30 · 1:02:03", ui.available_width(), p);
        },
        |ui| {
            if run {
                fields::field(ui, "Distance (km)", &mut d.distance, "5.0", ui.available_width(), p);
            } else {
                fields::field(ui, "Calories", &mut d.calories, "kcal", ui.available_width(), p);
            }
        },
    );
    let feedback = match seconds {
        None if d.duration.trim().is_empty() => String::new(),
        None => "Minutes (45), m:ss (25:30) or h:mm:ss (1:02:03)".to_owned(),
        Some(sec) if run => {
            let km = parse_number(&d.distance).and_then(Result::ok);
            match rules::pace_sec_per_km(sec, km) {
                Some(pace) => format!("{} · pace {}", rules::format_clock(sec), rules::format_pace(pace)),
                None => format!("{} · add the distance to see your pace", rules::format_clock(sec)),
            }
        }
        Some(sec) if sec % 60 == 0 => format!("{} min", sec / 60),
        Some(sec) => rules::format_clock(sec),
    };
    ui.label(RichText::new(feedback).size(12.5).color(p.muted));
    if run {
        ui.add_space(10.0);
        let half = (ui.available_width() - ui.spacing().item_spacing.x) / 2.0;
        fields::field(ui, "Calories", &mut d.calories, "kcal", half, p);
    }
    ui.add_space(14.0);
    caption(ui, "Intensity", p);
    let labels = ["Low", "Medium", "High"];
    if let Some(i) = fields::chips(ui, &labels, Intensity::ALL.iter().position(|x| *x == d.intensity), p) {
        d.intensity = Intensity::ALL[i];
    }
}

/// Sends the entry; the dialog closes when the server has it. The day's first workout
/// celebrates the streak.
fn save(st: &mut State, d: &mut LogDialog) {
    let input = match d.input() {
        Ok(input) => input,
        Err(message) => {
            d.error = Some(message);
            return;
        }
    };
    let Some(workspace) = st.workspace else { return };
    d.busy = true;
    d.error = None;
    let token = d.token;
    let editing = d.editing.as_ref().map(|e| e.id);
    let today = Local::now().date_naive();
    let me = st.me.as_ref().map(|m| m.id);
    let first_workout_today = editing.is_none()
        && input.data.kind() == HealthKind::Workout
        && input.date == today
        && !st.ui.health.entries.iter().any(|e| Some(e.user_id) == me && e.date == today && e.data.kind() == HealthKind::Workout);
    let api = st.net.api.clone();
    st.net.spawn_in_order(
        async move {
            match editing {
                Some(id) => api.patch::<_, HealthEntry>(&format!("/api/health/{id}"), &input).await,
                None => api.post::<_, HealthEntry>(&format!("/api/workspaces/{workspace}/health"), &input).await,
            }
        },
        move |st, res| match res {
            Ok(entry) => {
                super::put_entry(st, entry);
                if st.ui.health.log.as_ref().is_some_and(|d| d.token == token) {
                    st.ui.health.log = None;
                }
                if first_workout_today {
                    super::celebrate_streak(st, workspace, today);
                }
            }
            Err(e) => match st.ui.health.log.as_mut().filter(|d| d.token == token) {
                Some(d) if e.status != 401 => {
                    d.busy = false;
                    d.error = Some(e.message);
                }
                _ => st.fail(e),
            },
        },
    );
}

/// Adds a new food to the database and then to the meal.
fn save_food(st: &mut State, d: &mut LogDialog, input: Box<FoodInput>) {
    let Some(workspace) = st.workspace else { return };
    let Some(form) = &mut d.new_food else { return };
    form.busy = true;
    form.error = None;
    let token = d.token;
    let api = st.net.api.clone();
    st.net.spawn_in_order(async move { api.post::<_, Food>(&format!("/api/workspaces/{workspace}/foods"), &input).await }, move |st, res| match res {
        Ok(food) => {
            super::put_food(st, food.clone());
            if let Some(d) = st.ui.health.log.as_mut().filter(|d| d.token == token) {
                d.items.push(ItemRow::new(rules::item_from_food(&food, None)));
                d.new_food = None;
                d.query.clear();
            }
        }
        Err(e) => match st.ui.health.log.as_mut().filter(|d| d.token == token).and_then(|d| d.new_food.as_mut()) {
            Some(form) if e.status != 401 => {
                form.busy = false;
                form.error = Some(e.message);
            }
            _ => st.fail(e),
        },
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeDelta;

    fn time(s: &str) -> NaiveTime {
        parse_time(s).unwrap()
    }

    #[test]
    fn a_late_bedtime_was_the_evening_before() {
        let day = NaiveDate::from_ymd_opt(2026, 10, 14).unwrap();
        let (bed, wake) = sleep_span(day, time("23:30"), time("07:00"));
        assert_eq!(wake - bed, TimeDelta::minutes(450));
        assert_eq!(to_local(bed, &Local).date(), day.pred_opt().unwrap());
        let (bed, wake) = sleep_span(day, time("01:00"), time("07:00"));
        assert_eq!(wake - bed, TimeDelta::hours(6));
        assert_eq!(to_local(bed, &Local).date(), day);
    }

    #[test]
    fn workouts_read_back_as_typed() {
        assert_eq!(duration_text("Run", 1530), "25:30");
        assert_eq!(duration_text("Walk", 2700), "45");
        assert_eq!(duration_text("Walk", 2730), "45:30");
        assert_eq!(meal_for(NaiveTime::from_hms_opt(8, 0, 0).unwrap()), MealType::Breakfast);
        assert_eq!(meal_for(NaiveTime::from_hms_opt(23, 0, 0).unwrap()), MealType::Snack);
    }

    #[test]
    fn the_form_reports_the_first_problem() {
        let day = NaiveDate::from_ymd_opt(2026, 10, 14).unwrap();
        let mut d = LogDialog::new(HealthKind::Workout, day);
        assert_eq!(d.input().unwrap_err(), "Activity is required");
        d.activity = "Run".into();
        d.duration = "25:3".into();
        assert!(d.input().unwrap_err().starts_with("Enter the time"));
        d.duration = "25:30".into();
        d.distance = "5".into();
        let input = d.input().unwrap();
        assert!(matches!(input.data, HealthData::Workout(WorkoutData { duration_sec: 1530, distance_km: Some(5.0), .. })));
        d.activity = "Yoga".into();
        assert!(matches!(d.input().unwrap().data, HealthData::Workout(WorkoutData { distance_km: None, .. })), "only runs keep a distance");

        let mut m = LogDialog::new(HealthKind::Meal, day);
        assert_eq!(m.input().unwrap_err(), "Describe the meal");
        m.description = "Salad".into();
        m.calories = "lots".into();
        assert_eq!(m.input().unwrap_err(), "Calories must be a number");

        let mut s = LogDialog::new(HealthKind::Sleep, day);
        s.wake = "7".into();
        assert_eq!(s.input().unwrap_err(), "Enter the wake time as HH:MM");
    }
}
