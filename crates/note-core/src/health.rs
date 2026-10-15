//! Health tracker rules: sleep, meals, workouts and foods. Input validation (with the
//! messages the log dialog shows), meal totals, food search, the stats charts, workout
//! streaks and the one-line summaries of entries.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Datelike, Days, NaiveDate, TimeDelta, TimeZone, Utc};

use crate::api::{
    Food, FoodInput, FoodUnit, HealthData, HealthEntry, HealthInput, Id, MealData, MealItem,
    Nutrients, SleepData, WorkoutData,
};

/// Hours between bedtime and waking.
pub fn sleep_hours(s: &SleepData) -> f64 {
    (s.wake_at - s.bed_at).num_seconds() as f64 / 3600.0
}

/// "7h 30m", or "7h" on the hour.
pub fn format_hours(hours: f64) -> String {
    let total = (hours * 60.0).round() as i64;
    let (h, m) = (total.div_euclid(60), total.rem_euclid(60));
    if m == 0 {
        format!("{h}h")
    } else {
        format!("{h}h {m}m")
    }
}

/// "25:30" under an hour, "1:02:03" from an hour up.
pub fn format_clock(total_seconds: i64) -> String {
    let s = total_seconds.max(0);
    let (h, m, sec) = (s / 3600, (s % 3600) / 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{sec:02}")
    } else {
        format!("{m}:{sec:02}")
    }
}

/// Seconds per km, or `None` without a distance.
pub fn pace_sec_per_km(duration_sec: i64, distance_km: Option<f64>) -> Option<i64> {
    match distance_km {
        Some(km) if km > 0.0 => Some((duration_sec as f64 / km).round() as i64),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Workouts
// ---------------------------------------------------------------------------

const RUN_WORDS: [&str; 4] = ["run", "running", "jog", "jogging"];
const RUN_WORDS_KO: [&str; 4] = ["러닝", "런닝", "달리기", "조깅"];

/// Whether an activity is a run (and gets a distance and a pace): "run", "running", "jog"
/// or "jogging" as a word in any case, or 러닝, 런닝, 달리기 or 조깅 anywhere.
pub fn is_run(activity: &str) -> bool {
    let text = activity.to_ascii_lowercase();
    let bytes = text.as_bytes();
    let word_at = |i: Option<usize>| {
        i.and_then(|i| bytes.get(i))
            .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
    };
    let english = RUN_WORDS.iter().any(|w| {
        text.match_indices(w)
            .any(|(i, _)| !word_at(i.checked_sub(1)) && !word_at(Some(i + w.len())))
    });
    english || RUN_WORDS_KO.iter().any(|w| activity.contains(w))
}

/// Seconds from "45" (minutes), "25:30" (m:ss) or "1:02:03" (h:mm:ss); `None` when the text
/// is none of those, or zero.
pub fn parse_duration(text: &str) -> Option<i64> {
    let parts: Vec<&str> = text.trim().split(':').collect();
    if parts.len() > 3
        || parts
            .iter()
            .any(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    let n: Vec<i64> = parts
        .iter()
        .map(|p| p.parse().ok())
        .collect::<Option<_>>()?;
    if parts[1..]
        .iter()
        .zip(&n[1..])
        .any(|(p, &v)| v >= 60 || p.len() != 2)
    {
        return None;
    }
    let seconds = match n[..] {
        [m] => m.checked_mul(60)?,
        [m, s] => m.checked_mul(60)?.checked_add(s)?,
        [h, m, s] => h.checked_mul(3600)?.checked_add(m * 60 + s)?,
        _ => return None,
    };
    (seconds > 0).then_some(seconds)
}

/// "5:06 /km"
pub fn format_pace(sec_per_km: i64) -> String {
    format!("{} /km", format_clock(sec_per_km))
}

/// `x` to two decimals as JavaScript's `Number(x.toFixed(2))`: exact ties round away from zero.
fn to_hundredths(x: f64) -> f64 {
    let eighths = x * 8.0;
    let tie = eighths.fract() == 0.0 && eighths % 2.0 != 0.0;
    let rounded = if tie {
        (x * 100.0).round() / 100.0
    } else {
        format!("{x:.2}").parse().unwrap_or(x)
    };
    rounded + 0.0
}

/// "5 km", "5.2 km", "10.55 km": at most two decimals, without trailing zeros.
pub fn format_km(km: f64) -> String {
    format!("{} km", to_hundredths(km))
}

/// Workout time: a clock for runs ("25:30"), whole minutes for everything else ("45 min").
pub fn format_workout_time(activity: &str, duration_sec: i64) -> String {
    if is_run(activity) {
        format_clock(duration_sec)
    } else {
        format!("{} min", (duration_sec as f64 / 60.0).round() as i64)
    }
}

/// The parts that are present and not empty, joined with " · ".
fn join_parts(parts: impl IntoIterator<Item = Option<String>>) -> String {
    parts
        .into_iter()
        .flatten()
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

/// "Run · 5 km · 25:30 · 5:06 /km · medium · 320 kcal", or "Swim · 45 min · high".
pub fn workout_summary(w: &WorkoutData) -> String {
    let run = is_run(&w.activity);
    join_parts([
        Some(w.activity.clone()),
        w.distance_km.filter(|&km| run && km > 0.0).map(format_km),
        Some(format_workout_time(&w.activity, w.duration_sec)),
        if run {
            pace_sec_per_km(w.duration_sec, w.distance_km).map(format_pace)
        } else {
            None
        },
        Some(w.intensity.as_str().to_string()),
        w.calories.map(|c| format!("{c} kcal")),
    ])
}

/// One line for an entry, as the health log lists it, with sleep times in `tz`:
/// "8h 30m · ★★★★ · 23:00 → 07:30", "Lunch · Salad · 450 kcal · 32 g protein" (a meal of
/// foods names them), or the [`workout_summary`].
pub fn entry_summary_in<Tz: TimeZone>(e: &HealthEntry, tz: &Tz) -> String {
    match &e.data {
        HealthData::Sleep(s) => {
            let clock = |t: DateTime<Utc>| {
                t.with_timezone(tz)
                    .naive_local()
                    .format("%H:%M")
                    .to_string()
            };
            join_parts([
                Some(format_hours(sleep_hours(s))),
                s.quality.map(|q| "★".repeat(q.into())),
                Some(format!("{} → {}", clock(s.bed_at), clock(s.wake_at))),
            ])
        }
        HealthData::Meal(m) => join_parts([
            Some(m.meal.label().to_string()),
            Some(if m.items.is_empty() {
                m.description.clone()
            } else {
                item_names(&m.items)
            }),
            m.calories.map(|c| format!("{c} kcal")),
            m.protein_g.map(|p| format!("{p} g protein")),
        ]),
        HealthData::Workout(w) => workout_summary(w),
    }
}

/// [`entry_summary_in`] with the computer's time zone ([`chrono::Local`]).
pub fn entry_summary(e: &HealthEntry) -> String {
    entry_summary_in(e, &chrono::Local)
}

fn item_names(items: &[MealItem]) -> String {
    items
        .iter()
        .map(|i| i.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

// ---------------------------------------------------------------------------
// Streaks
// ---------------------------------------------------------------------------

/// Consecutive days with a workout ending today, or yesterday while today has none yet (so
/// the streak doesn't drop at midnight). Later days don't count.
pub fn workout_streak(days: &HashSet<NaiveDate>, today: NaiveDate) -> u32 {
    let mut day = if days.contains(&today) {
        Some(today)
    } else {
        today.pred_opt()
    };
    let mut streak = 0;
    while let Some(d) = day.filter(|d| days.contains(d)) {
        streak += 1;
        day = d.pred_opt();
    }
    streak
}

/// Days with a workout in a month (`month` 1–12).
pub fn workout_days_in_month(days: &HashSet<NaiveDate>, year: i32, month: u32) -> usize {
    days.iter()
        .filter(|d| d.year() == year && d.month() == month)
        .count()
}

/// The toast after logging the day's first workout.
pub fn streak_message(streak: u32) -> String {
    if streak <= 1 {
        "Workout logged — streak started!".into()
    } else {
        format!("🔥 {streak}-day streak — nice!")
    }
}

/// The calendar chip for a day with the user's own workout: "Walk 7 km", "Swim 45 min" or
/// "2 workouts"; `None` without one.
pub fn workout_highlight(entries: &[HealthEntry], user: Id, day: NaiveDate) -> Option<String> {
    let own: Vec<&WorkoutData> = entries
        .iter()
        .filter(|e| e.user_id == user && e.date == day)
        .filter_map(|e| match &e.data {
            HealthData::Workout(w) => Some(w),
            _ => None,
        })
        .collect();
    match own[..] {
        [] => None,
        [w] => {
            let amount = match w.distance_km {
                Some(km) if km > 0.0 => format_km(km),
                _ => format_workout_time(&w.activity, w.duration_sec),
            };
            Some(format!("{} {amount}", w.activity))
        }
        _ => Some(format!("{} workouts", own.len())),
    }
}

// ---------------------------------------------------------------------------
// Stats
// ---------------------------------------------------------------------------

/// What a daily chart shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Metric {
    SleepHours,
    /// Meal calories (a meal without calories counts as 0).
    Calories,
    WorkoutMinutes,
}

/// What an entry adds to a metric; `None` when it doesn't count toward it.
fn amount(e: &HealthEntry, metric: Metric) -> Option<f64> {
    match (metric, &e.data) {
        (Metric::SleepHours, HealthData::Sleep(s)) => Some(sleep_hours(s)),
        (Metric::Calories, HealthData::Meal(m)) => Some(m.calories.unwrap_or(0) as f64),
        (Metric::WorkoutMinutes, HealthData::Workout(w)) => Some(w.duration_sec as f64 / 60.0),
        _ => None,
    }
}

/// The `days` days ending with `last_day`, oldest first.
pub fn day_range(last_day: NaiveDate, days: usize) -> Vec<NaiveDate> {
    (0..days as u64)
        .rev()
        .filter_map(|back| last_day.checked_sub_days(Days::new(back)))
        .collect()
}

/// The value of `metric` on each day: each member's total for the day, averaged over the
/// members who logged something that counts (`None` when nobody did). `user` limits it to
/// one member.
pub fn daily_series(
    entries: &[HealthEntry],
    metric: Metric,
    days: &[NaiveDate],
    user: Option<Id>,
) -> Vec<(NaiveDate, Option<f64>)> {
    let mut per_day: HashMap<NaiveDate, Vec<(Id, f64)>> = HashMap::new();
    for e in entries {
        if user.is_some_and(|u| u != e.user_id) {
            continue;
        }
        let Some(value) = amount(e, metric) else {
            continue;
        };
        let members = per_day.entry(e.date).or_default();
        match members.iter_mut().find(|(id, _)| *id == e.user_id) {
            Some((_, total)) => *total += value,
            None => members.push((e.user_id, value)),
        }
    }
    days.iter()
        .map(|day| {
            let members = per_day.get(day).filter(|m| !m.is_empty());
            (
                *day,
                members.map(|m| m.iter().map(|(_, v)| v).sum::<f64>() / m.len() as f64),
            )
        })
        .collect()
}

/// One member's totals over some days.
#[derive(Clone, Debug, PartialEq)]
pub struct MemberSummary {
    pub user_id: Id,
    /// Average hours per logged night; `None` without sleep.
    pub avg_sleep_hours: Option<f64>,
    pub meals: usize,
    pub workout_minutes: i64,
    /// Kilometres run, to 0.01 km.
    pub run_km: f64,
}

/// Each member's totals over the given days, members in the order of their first entry.
pub fn member_summaries(entries: &[HealthEntry], days: &[NaiveDate]) -> Vec<MemberSummary> {
    struct Totals {
        user_id: Id,
        meals: usize,
        workout_sec: i64,
        run_km: f64,
        nights: Vec<(NaiveDate, f64)>,
    }
    let in_range: HashSet<&NaiveDate> = days.iter().collect();
    let mut members: Vec<Totals> = Vec::new();
    for e in entries.iter().filter(|e| in_range.contains(&e.date)) {
        let i = match members.iter().position(|m| m.user_id == e.user_id) {
            Some(i) => i,
            None => {
                members.push(Totals {
                    user_id: e.user_id,
                    meals: 0,
                    workout_sec: 0,
                    run_km: 0.0,
                    nights: Vec::new(),
                });
                members.len() - 1
            }
        };
        let m = &mut members[i];
        match &e.data {
            HealthData::Sleep(s) => match m.nights.iter_mut().find(|(date, _)| *date == e.date) {
                Some((_, hours)) => *hours += sleep_hours(s),
                None => m.nights.push((e.date, sleep_hours(s))),
            },
            HealthData::Meal(_) => m.meals += 1,
            HealthData::Workout(w) => {
                m.workout_sec += w.duration_sec;
                if is_run(&w.activity) {
                    m.run_km += w.distance_km.unwrap_or(0.0);
                }
            }
        }
    }
    members
        .into_iter()
        .map(|m| MemberSummary {
            user_id: m.user_id,
            avg_sleep_hours: (!m.nights.is_empty())
                .then(|| m.nights.iter().map(|(_, h)| h).sum::<f64>() / m.nights.len() as f64),
            meals: m.meals,
            workout_minutes: (m.workout_sec as f64 / 60.0).round() as i64,
            run_km: (m.run_km * 100.0).round() / 100.0,
        })
        .collect()
}

/// Entries of each kind on one day (the calendar's markers).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DayCounts {
    pub sleep: usize,
    pub meal: usize,
    pub workout: usize,
}

/// How many entries of each kind fall on `day`.
pub fn day_counts(entries: &[HealthEntry], day: NaiveDate) -> DayCounts {
    let mut counts = DayCounts::default();
    for e in entries.iter().filter(|e| e.date == day) {
        match e.data {
            HealthData::Sleep(_) => counts.sleep += 1,
            HealthData::Meal(_) => counts.meal += 1,
            HealthData::Workout(_) => counts.workout += 1,
        }
    }
    counts
}

// ---------------------------------------------------------------------------
// Foods
// ---------------------------------------------------------------------------

/// The keys of [`Nutrients`] (its JSON fields), in the food form's order. Values are per
/// 100 g or ml.
pub const NUTRIENT_KEYS: [&str; 15] = [
    "kcal",
    "kj",
    "protein",
    "carbs",
    "sugars",
    "fat",
    "saturated_fat",
    "fiber",
    "salt",
    "sodium_mg",
    "cholesterol_mg",
    "potassium_mg",
    "calcium_mg",
    "iron_mg",
    "vitamin_c_mg",
];

/// The food form's label for a nutrient key, e.g. "Protein (g)"; empty for an unknown key.
pub fn nutrient_label(key: &str) -> &'static str {
    match key {
        "kcal" => "Energy (kcal)",
        "kj" => "Energy (kJ)",
        "protein" => "Protein (g)",
        "carbs" => "Carbs (g)",
        "sugars" => "Sugars (g)",
        "fat" => "Fat (g)",
        "saturated_fat" => "Saturated fat (g)",
        "fiber" => "Fiber (g)",
        "salt" => "Salt (g)",
        "sodium_mg" => "Sodium (mg)",
        "cholesterol_mg" => "Cholesterol (mg)",
        "potassium_mg" => "Potassium (mg)",
        "calcium_mg" => "Calcium (mg)",
        "iron_mg" => "Iron (mg)",
        "vitamin_c_mg" => "Vitamin C (mg)",
        _ => "",
    }
}

/// The values in [`NUTRIENT_KEYS`] order.
fn nutrient_values(n: &Nutrients) -> [Option<f64>; 15] {
    [
        Some(n.kcal),
        n.kj,
        n.protein,
        n.carbs,
        n.sugars,
        n.fat,
        n.saturated_fat,
        n.fiber,
        n.salt,
        n.sodium_mg,
        n.cholesterol_mg,
        n.potassium_mg,
        n.calcium_mg,
        n.iron_mg,
        n.vitamin_c_mg,
    ]
}

/// A nutrient by key (`kcal` is always known); `None` when unknown or not a key.
pub fn nutrient(n: &Nutrients, key: &str) -> Option<f64> {
    NUTRIENT_KEYS
        .iter()
        .position(|k| *k == key)
        .and_then(|i| nutrient_values(n)[i])
}

/// Sets a nutrient by key; `None` clears an optional one (and makes `kcal` 0).
pub fn set_nutrient(n: &mut Nutrients, key: &str, value: Option<f64>) {
    let optional = [
        &mut n.kj,
        &mut n.protein,
        &mut n.carbs,
        &mut n.sugars,
        &mut n.fat,
        &mut n.saturated_fat,
        &mut n.fiber,
        &mut n.salt,
        &mut n.sodium_mg,
        &mut n.cholesterol_mg,
        &mut n.potassium_mg,
        &mut n.calcium_mg,
        &mut n.iron_mg,
        &mut n.vitamin_c_mg,
    ];
    if key == "kcal" {
        n.kcal = value.unwrap_or(0.0);
    } else if let Some(i) = NUTRIENT_KEYS[1..].iter().position(|k| *k == key) {
        *optional[i] = value;
    }
}

/// kcal is 0–10,000 per 100 g or ml, every other nutrient 0–100,000.
fn check_nutrients(n: &Nutrients) -> Result<(), String> {
    for (i, (key, value)) in NUTRIENT_KEYS.iter().zip(nutrient_values(n)).enumerate() {
        let (max, max_text) = if i == 0 {
            (10_000.0, "10,000")
        } else {
            (100_000.0, "100,000")
        };
        if let Some(v) = value
            && !(0.0..=max).contains(&v)
        {
            return Err(format!(
                "{} must be between 0 and {max_text}",
                nutrient_label(key)
            ));
        }
    }
    Ok(())
}

fn too_long(s: &str, max_chars: usize) -> bool {
    s.chars().count() > max_chars
}

/// Checks a food from the food form and returns it with its name and brand trimmed.
pub fn validate_food(input: &FoodInput) -> Result<FoodInput, String> {
    let name = input.name.trim();
    if name.is_empty() {
        return Err("Name is required".into());
    }
    if too_long(name, 100) {
        return Err("Name is too long".into());
    }
    let brand = input.brand.trim();
    if too_long(brand, 100) {
        return Err("Brand is too long".into());
    }
    if input.serving_amount.is_nan() || input.serving_amount <= 0.0 {
        return Err("Enter a serving size".into());
    }
    if input.serving_amount > 10_000.0 {
        return Err("Serving is too large".into());
    }
    check_nutrients(&input.nutrients)?;
    Ok(FoodInput {
        name: name.into(),
        brand: brand.into(),
        ..input.clone()
    })
}

/// A meal item for a food (with its own copy of the nutrients), one serving by default.
pub fn item_from_food(food: &Food, amount: Option<f64>) -> MealItem {
    MealItem {
        food_id: Some(food.id),
        name: food.name.clone(),
        brand: food.brand.clone(),
        unit: food.unit,
        amount: amount.unwrap_or(food.serving_amount),
        per100: food.nutrients.clone(),
    }
}

/// What the foods of a meal add up to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MealTotals {
    pub kcal: i64,
    /// Grams; `None` when no item knows it.
    pub protein: Option<i64>,
    pub carbs: Option<i64>,
    pub fat: Option<i64>,
}

/// Σ per-100 value × amount / 100 over the items, rounded. An item without a macro counts
/// as 0 toward it, unless no item has it.
pub fn meal_totals(items: &[MealItem]) -> MealTotals {
    let total = |value: fn(&Nutrients) -> Option<f64>| {
        let known: Vec<f64> = items
            .iter()
            .filter_map(|i| value(&i.per100).map(|v| v * i.amount / 100.0))
            .collect();
        (!known.is_empty()).then(|| known.iter().fold(0.0, |sum, x| sum + x).round() as i64)
    };
    MealTotals {
        kcal: items
            .iter()
            .fold(0.0, |sum, i| sum + i.per100.kcal * i.amount / 100.0)
            .round() as i64,
        protein: total(|n| n.protein),
        carbs: total(|n| n.carbs),
        fat: total(|n| n.fat),
    }
}

/// Lowercase, with Hangul written as separate jamo composed into syllables (the Korean part
/// of NFC; full NFC needs Unicode tables).
fn fold(s: &str) -> String {
    const S_BASE: u32 = 0xAC00;
    const L_BASE: u32 = 0x1100;
    const V_BASE: u32 = 0x1161;
    const T_BASE: u32 = 0x11A7;
    const L_COUNT: u32 = 19;
    const V_COUNT: u32 = 21;
    const T_COUNT: u32 = 28;
    let mut out: Vec<char> = Vec::with_capacity(s.len());
    for c in s.to_lowercase().chars() {
        let (last, cp) = (out.last().map_or(0, |&l| l as u32), c as u32);
        let syllable = if (L_BASE..L_BASE + L_COUNT).contains(&last)
            && (V_BASE..V_BASE + V_COUNT).contains(&cp)
        {
            char::from_u32(S_BASE + ((last - L_BASE) * V_COUNT + cp - V_BASE) * T_COUNT)
        } else if (S_BASE..S_BASE + L_COUNT * V_COUNT * T_COUNT).contains(&last)
            && (last - S_BASE).is_multiple_of(T_COUNT)
            && (T_BASE + 1..T_BASE + T_COUNT).contains(&cp)
        {
            char::from_u32(last + cp - T_BASE)
        } else {
            None
        };
        match (syllable, out.last_mut()) {
            (Some(s), Some(last)) => *last = s,
            _ => out.push(c),
        }
    }
    out.into_iter().collect()
}

/// Case-insensitive order, lowercase first when only case differs (close to `localeCompare`).
fn locale_cmp(a: &str, b: &str) -> Ordering {
    a.to_lowercase()
        .cmp(&b.to_lowercase())
        .then_with(|| b.cmp(a))
}

/// The foods whose name or brand contains the query (ignoring case), sorted by name; all of
/// them for an empty query.
pub fn search_foods<'a>(foods: &'a [Food], query: &str) -> Vec<&'a Food> {
    let q = fold(query.trim());
    let mut found: Vec<&Food> = foods
        .iter()
        .filter(|f| q.is_empty() || fold(&f.name).contains(&q) || fold(&f.brand).contains(&q))
        .collect();
    found.sort_by(|a, b| locale_cmp(&a.name, &b.name));
    found
}

/// Name, brand, unit, serving and nutrients (per 100 g or ml, as JSON) of the default foods.
const DEFAULT_FOODS: [(&str, &str, FoodUnit, f64, &str); 11] = [
    (
        "마일드 가슴살",
        "홀리닭",
        FoodUnit::G,
        110.0,
        r#"{"kcal":100.4,"kj":420,"protein":20.9,"carbs":2.2,"sugars":0.1,"fat":0.9,"saturated_fat":0.5,"fiber":0,"salt":null,"sodium_mg":245,"cholesterol_mg":70,"potassium_mg":null,"calcium_mg":null,"iron_mg":null,"vitamin_c_mg":null}"#,
    ),
    (
        "신라면 건면",
        "농심",
        FoodUnit::G,
        97.0,
        r#"{"kcal":350,"kj":1464.4,"protein":9,"carbs":68,"sugars":4,"fat":4.6,"saturated_fat":1.4,"fiber":null,"salt":null,"sodium_mg":1790,"cholesterol_mg":0,"potassium_mg":null,"calcium_mg":null,"iron_mg":null,"vitamin_c_mg":null}"#,
    ),
    (
        "Boiled Egg (삶은 계란)",
        "",
        FoodUnit::G,
        60.0,
        r#"{"kcal":142.4,"kj":596,"protein":12.2,"carbs":1.3,"sugars":0.3,"fat":9.9,"saturated_fat":3.3,"fiber":0,"salt":null,"sodium_mg":136,"cholesterol_mg":373,"potassium_mg":138,"calcium_mg":50,"iron_mg":1.6,"vitamin_c_mg":null}"#,
    ),
    (
        "Bean sprout (콩나물 한 주먹)",
        "",
        FoodUnit::G,
        50.0,
        r#"{"kcal":29,"kj":121.3,"protein":3.6,"carbs":4.7,"sugars":1.84,"fat":0.48,"saturated_fat":null,"fiber":null,"salt":null,"sodium_mg":null,"cholesterol_mg":null,"potassium_mg":null,"calcium_mg":null,"iron_mg":null,"vitamin_c_mg":null}"#,
    ),
    (
        "메추리알 장조림 13알",
        "하모니마트",
        FoodUnit::G,
        130.0,
        r#"{"kcal":200,"kj":836.8,"protein":16,"carbs":9,"sugars":7,"fat":14,"saturated_fat":null,"fiber":null,"salt":null,"sodium_mg":null,"cholesterol_mg":null,"potassium_mg":null,"calcium_mg":null,"iron_mg":null,"vitamin_c_mg":null}"#,
    ),
    (
        "대파 2쪽",
        "하모니마트",
        FoodUnit::G,
        150.0,
        r#"{"kcal":23,"kj":96.2,"protein":1.5,"carbs":4.8,"sugars":2.63,"fat":0.15,"saturated_fat":null,"fiber":2,"salt":null,"sodium_mg":null,"cholesterol_mg":null,"potassium_mg":null,"calcium_mg":null,"iron_mg":null,"vitamin_c_mg":null}"#,
    ),
    (
        "순두부",
        "아워홈",
        FoodUnit::G,
        350.0,
        r#"{"kcal":189,"kj":790.8,"protein":5,"carbs":3,"sugars":9,"fat":1.5,"saturated_fat":null,"fiber":1,"salt":null,"sodium_mg":0,"cholesterol_mg":null,"potassium_mg":null,"calcium_mg":null,"iron_mg":null,"vitamin_c_mg":null}"#,
    ),
    (
        "순두부찌개 양념",
        "샘표",
        FoodUnit::G,
        110.0,
        r#"{"kcal":63.9,"kj":267.3,"protein":1.8,"carbs":3.6,"sugars":1.8,"fat":3.6,"saturated_fat":0,"fiber":null,"salt":null,"sodium_mg":2000,"cholesterol_mg":null,"potassium_mg":null,"calcium_mg":null,"iron_mg":null,"vitamin_c_mg":null}"#,
    ),
    (
        "차돌박이",
        "하모니마트",
        FoodUnit::G,
        200.0,
        r#"{"kcal":380,"kj":1589.9,"protein":16,"carbs":0,"sugars":0,"fat":40,"saturated_fat":10,"fiber":null,"salt":null,"sodium_mg":50,"cholesterol_mg":90,"potassium_mg":null,"calcium_mg":null,"iron_mg":null,"vitamin_c_mg":null}"#,
    ),
    (
        "Large Pepperoni Lovers pizza (whole)",
        "Pizza hut",
        FoodUnit::G,
        847.0,
        r#"{"kcal":230.2,"kj":963,"protein":12,"carbs":22,"sugars":1,"fat":10,"saturated_fat":null,"fiber":null,"salt":null,"sodium_mg":381,"cholesterol_mg":null,"potassium_mg":null,"calcium_mg":null,"iron_mg":null,"vitamin_c_mg":null}"#,
    ),
    (
        "Half & Half W&D, 18 pieces",
        "Nene Chicken Sydney CBD",
        FoodUnit::G,
        700.0,
        r#"{"kcal":320,"kj":1338.9,"protein":20,"carbs":10,"sugars":0,"fat":23,"saturated_fat":5,"fiber":null,"salt":null,"sodium_mg":null,"cholesterol_mg":null,"potassium_mg":null,"calcium_mg":null,"iron_mg":null,"vitamin_c_mg":null}"#,
    ),
];

/// The foods every new workspace starts with.
pub fn default_foods() -> Vec<FoodInput> {
    DEFAULT_FOODS
        .iter()
        .map(
            |&(name, brand, unit, serving_amount, nutrients)| FoodInput {
                name: name.into(),
                brand: brand.into(),
                unit,
                serving_amount,
                nutrients: serde_json::from_str(nutrients).expect("default nutrients are valid"),
            },
        )
        .collect()
}

// ---------------------------------------------------------------------------
// Entries
// ---------------------------------------------------------------------------

/// Checks an entry from the log dialog and returns it as it is stored: text trimmed; a meal
/// of foods named after them when its description is empty, with its calories and protein
/// replaced by the foods' totals; a distance rounded to 0.01 km. The error is the message to
/// show for the first problem.
///
/// Sleep ends after it starts and lasts at most 24 hours, quality is 1–5. A meal has a
/// description or foods (at most 50) and at most 10,000 kcal and 1,000 g protein. A workout
/// has an activity and lasts 1 s to 24 hours; its distance, if any, is over 0 and at most
/// 1,000 km. Notes are at most 1,000 characters.
pub fn validate_input(input: &HealthInput) -> Result<HealthInput, String> {
    let note = input.note.trim();
    let check_note = || {
        if too_long(note, 1000) {
            Err("Note is too long".to_string())
        } else {
            Ok(())
        }
    };
    let data = match &input.data {
        HealthData::Sleep(s) => {
            if s.quality.is_some_and(|q| !(1..=5).contains(&q)) {
                return Err("Quality must be between 1 and 5".into());
            }
            check_note()?;
            if s.wake_at <= s.bed_at {
                return Err("Wake time must be after bedtime".into());
            }
            if s.wake_at - s.bed_at > TimeDelta::hours(24) {
                return Err("Sleep can be at most 24 hours".into());
            }
            HealthData::Sleep(s.clone())
        }
        HealthData::Meal(m) => {
            let description = m.description.trim();
            if too_long(description, 300) {
                return Err("Description is too long".into());
            }
            check_count(
                m.calories,
                10_000,
                "Calories",
                "A meal can be at most 10,000 kcal",
            )?;
            check_count(
                m.protein_g,
                1_000,
                "Protein",
                "A meal can have at most 1,000 g protein",
            )?;
            let items = m
                .items
                .iter()
                .map(validate_item)
                .collect::<Result<Vec<_>, _>>()?;
            if items.len() > 50 {
                return Err("A meal can have at most 50 foods".into());
            }
            check_note()?;
            if description.is_empty() && items.is_empty() {
                return Err("Describe the meal".into());
            }
            let totals = meal_totals(&items);
            if totals.kcal > 10_000 {
                return Err("A meal can be at most 10,000 kcal".into());
            }
            if totals.protein.unwrap_or(0) > 1_000 {
                return Err("A meal can have at most 1,000 g protein".into());
            }
            let description = if description.is_empty() {
                item_names(&items).chars().take(300).collect()
            } else {
                description.to_string()
            };
            let (calories, protein_g) = if items.is_empty() {
                (m.calories, m.protein_g)
            } else {
                (Some(totals.kcal), totals.protein)
            };
            HealthData::Meal(MealData {
                meal: m.meal,
                description,
                calories,
                protein_g,
                items,
            })
        }
        HealthData::Workout(w) => {
            let activity = w.activity.trim();
            if activity.is_empty() {
                return Err("Activity is required".into());
            }
            if too_long(activity, 100) {
                return Err("Activity is too long".into());
            }
            if w.duration_sec < 1 {
                return Err("Enter how long the workout took".into());
            }
            if w.duration_sec > 86_400 {
                return Err("A workout can be at most 24 hours".into());
            }
            match w.distance_km {
                Some(km) if km.is_nan() || km <= 0.0 => {
                    return Err("Distance must be more than 0".into());
                }
                Some(km) if km > 1000.0 => return Err("Distance is too long".into()),
                _ => {}
            }
            check_count(
                w.calories,
                10_000,
                "Calories",
                "A workout can be at most 10,000 kcal",
            )?;
            check_note()?;
            let distance_km = w.distance_km.map(|km| (km * 100.0).round() / 100.0);
            if distance_km == Some(0.0) {
                return Err("Distance must be more than 0".into());
            }
            HealthData::Workout(WorkoutData {
                activity: activity.into(),
                distance_km,
                ..w.clone()
            })
        }
    };
    Ok(HealthInput {
        date: input.date,
        note: note.into(),
        data,
    })
}

fn check_count(value: Option<i64>, max: i64, what: &str, too_big: &str) -> Result<(), String> {
    match value {
        Some(v) if v < 0 => Err(format!("{what} can't be negative")),
        Some(v) if v > max => Err(too_big.into()),
        _ => Ok(()),
    }
}

fn validate_item(item: &MealItem) -> Result<MealItem, String> {
    let name = item.name.trim();
    if name.is_empty() {
        return Err("Food name is required".into());
    }
    if too_long(name, 100) {
        return Err("Food name is too long".into());
    }
    let brand = item.brand.trim();
    if too_long(brand, 100) {
        return Err("Brand is too long".into());
    }
    if item.amount.is_nan() || item.amount <= 0.0 {
        return Err("Enter an amount".into());
    }
    if item.amount > 10_000.0 {
        return Err("Amount is too large".into());
    }
    check_nutrients(&item.per100)?;
    Ok(MealItem {
        name: name.into(),
        brand: brand.into(),
        ..item.clone()
    })
}

/// The input that recreates an entry (Undo after a delete).
pub fn entry_input(e: &HealthEntry) -> HealthInput {
    HealthInput {
        date: e.date,
        note: e.note.clone(),
        data: e.data.clone(),
    }
}

#[cfg(test)]
mod tests {
    use chrono::FixedOffset;
    use serde_json::json;
    use uuid::Uuid;

    use super::*;
    use crate::api::{Intensity, MealType};

    const ANN: Id = Uuid::from_u128(1);
    const BOB: Id = Uuid::from_u128(2);

    fn day(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    fn utc(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }

    fn entry(user_id: Id, date: &str, data: HealthData) -> HealthEntry {
        HealthEntry {
            id: Uuid::nil(),
            workspace_id: Uuid::nil(),
            user_id,
            date: day(date),
            note: String::new(),
            created_at: utc("2026-10-01T00:00:00Z"),
            data,
        }
    }

    fn sleep(user: Id, date: &str, bed_at: &str, wake_at: &str) -> HealthEntry {
        entry(
            user,
            date,
            HealthData::Sleep(SleepData {
                bed_at: utc(bed_at),
                wake_at: utc(wake_at),
                quality: None,
            }),
        )
    }

    fn meal_data(description: &str, calories: Option<i64>, items: Vec<MealItem>) -> MealData {
        MealData {
            meal: MealType::Lunch,
            description: description.into(),
            calories,
            protein_g: None,
            items,
        }
    }

    fn meal(user: Id, date: &str, calories: Option<i64>) -> HealthEntry {
        entry(
            user,
            date,
            HealthData::Meal(meal_data("x", calories, Vec::new())),
        )
    }

    fn workout_data(activity: &str, duration_sec: i64, distance_km: Option<f64>) -> WorkoutData {
        WorkoutData {
            activity: activity.into(),
            duration_sec,
            distance_km,
            intensity: Intensity::Medium,
            calories: None,
        }
    }

    fn workout(
        user: Id,
        date: &str,
        activity: &str,
        duration_sec: i64,
        distance_km: Option<f64>,
    ) -> HealthEntry {
        entry(
            user,
            date,
            HealthData::Workout(workout_data(activity, duration_sec, distance_km)),
        )
    }

    fn entries() -> Vec<HealthEntry> {
        vec![
            sleep(
                ANN,
                "2026-10-09",
                "2026-10-08T23:00:00Z",
                "2026-10-09T07:30:00Z",
            ),
            sleep(
                BOB,
                "2026-10-09",
                "2026-10-09T01:00:00Z",
                "2026-10-09T07:00:00Z",
            ),
            sleep(
                ANN,
                "2026-10-08",
                "2026-10-07T22:00:00Z",
                "2026-10-08T05:00:00Z",
            ),
            meal(ANN, "2026-10-09", Some(600)),
            meal(ANN, "2026-10-09", Some(400)),
            meal(BOB, "2026-10-09", None),
            workout(BOB, "2026-10-09", "Run", 45 * 60, Some(8.5)),
            workout(BOB, "2026-10-01", "Run", 30 * 60, Some(5.0)),
            workout(ANN, "2026-10-05", "Yoga", 30 * 60 + 30, None),
        ]
    }

    fn nutrients(kcal: f64, protein: Option<f64>) -> Nutrients {
        Nutrients {
            kcal,
            protein,
            ..Default::default()
        }
    }

    fn item(name: &str, amount: f64, kcal: f64, protein: f64) -> MealItem {
        MealItem {
            food_id: None,
            name: name.into(),
            brand: String::new(),
            unit: FoodUnit::G,
            amount,
            per100: nutrients(kcal, Some(protein)),
        }
    }

    fn food(name: &str, brand: &str, serving_amount: f64, n: Nutrients) -> Food {
        Food {
            id: Uuid::new_v4(),
            workspace_id: Uuid::nil(),
            name: name.into(),
            brand: brand.into(),
            unit: FoodUnit::G,
            serving_amount,
            nutrients: n,
            created_by: None,
        }
    }

    fn chicken() -> Food {
        food(
            "마일드 가슴살",
            "홀리닭",
            110.0,
            Nutrients {
                carbs: Some(2.2),
                fat: Some(0.9),
                ..nutrients(100.4, Some(20.9))
            },
        )
    }

    fn ramen() -> Food {
        food(
            "신라면 건면",
            "농심",
            97.0,
            Nutrients {
                carbs: Some(68.0),
                fat: Some(4.6),
                ..nutrients(350.0, Some(9.0))
            },
        )
    }

    fn egg() -> Food {
        food(
            "Boiled Egg (삶은 계란)",
            "",
            60.0,
            nutrients(142.4, Some(12.2)),
        )
    }

    fn meal_input(items: Vec<MealItem>, description: &str) -> HealthInput {
        HealthInput {
            date: day("2026-10-09"),
            note: String::new(),
            data: HealthData::Meal(meal_data(description, None, items)),
        }
    }

    fn input(data: HealthData) -> HealthInput {
        HealthInput {
            date: day("2026-10-09"),
            note: String::new(),
            data,
        }
    }

    fn first_message(i: &HealthInput) -> String {
        validate_input(i).unwrap_err()
    }

    fn validated_meal(i: &HealthInput) -> MealData {
        match validate_input(i).unwrap().data {
            HealthData::Meal(m) => m,
            other => panic!("not a meal: {other:?}"),
        }
    }

    #[test]
    fn formats() {
        assert_eq!(format_hours(7.5), "7h 30m");
        assert_eq!(format_hours(8.0), "8h");
        assert_eq!(format_clock(1530), "25:30");
        assert_eq!(format_clock(3723), "1:02:03");
        assert_eq!(pace_sec_per_km(1530, Some(5.0)), Some(306));
        assert_eq!(pace_sec_per_km(1530, None), None);
    }

    #[test]
    fn sleep_hours_span_midnight() {
        let s = SleepData {
            bed_at: utc("2026-10-08T23:00:00Z"),
            wake_at: utc("2026-10-09T07:30:00Z"),
            quality: None,
        };
        assert_eq!(sleep_hours(&s), 8.5);
        assert_eq!(format_hours(8.5), "8h 30m");
        assert_eq!(format_hours(7.0), "7h");
    }

    #[test]
    fn day_ranges_end_on_the_given_day() {
        assert_eq!(
            day_range(day("2026-10-02"), 3),
            [day("2026-09-30"), day("2026-10-01"), day("2026-10-02")]
        );
        assert!(day_range(day("2026-10-02"), 0).is_empty());
    }

    #[test]
    fn daily_series_averages_members_who_logged_that_day() {
        let entries = entries();
        let days = [day("2026-10-08"), day("2026-10-09"), day("2026-10-10")];
        assert_eq!(
            daily_series(&entries, Metric::SleepHours, &days, None),
            [(days[0], Some(7.0)), (days[1], Some(7.25)), (days[2], None)]
        );
        // Calories: ann 1000, bob 0 (a meal without calories) → 500.
        assert_eq!(
            daily_series(&entries, Metric::Calories, &days, None)[1].1,
            Some(500.0)
        );
        assert_eq!(
            daily_series(&entries, Metric::Calories, &days, Some(ANN))[1].1,
            Some(1000.0)
        );
        assert_eq!(
            daily_series(&entries, Metric::WorkoutMinutes, &days, Some(ANN))[1].1,
            None
        );
        assert_eq!(
            daily_series(&entries, Metric::WorkoutMinutes, &days, None)[1].1,
            Some(45.0)
        );
    }

    #[test]
    fn member_summaries_over_a_range() {
        let summaries = member_summaries(&entries(), &day_range(day("2026-10-09"), 7));
        assert_eq!(
            summaries,
            [
                MemberSummary {
                    user_id: ANN,
                    avg_sleep_hours: Some(7.75),
                    meals: 2,
                    workout_minutes: 31,
                    run_km: 0.0
                },
                MemberSummary {
                    user_id: BOB,
                    avg_sleep_hours: Some(6.0),
                    meals: 1,
                    workout_minutes: 45,
                    run_km: 8.5
                },
            ]
        );
        assert!(member_summaries(&entries(), &[day("2026-09-01")]).is_empty());
    }

    #[test]
    fn day_counts_per_kind() {
        assert_eq!(
            day_counts(&entries(), day("2026-10-09")),
            DayCounts {
                sleep: 2,
                meal: 3,
                workout: 1
            }
        );
        assert_eq!(
            day_counts(&entries(), day("2026-10-10")),
            DayCounts::default()
        );
    }

    #[test]
    fn sleep_must_end_after_it_starts_and_last_at_most_a_day() {
        let ok = SleepData {
            bed_at: utc("2026-10-08T23:00:00Z"),
            wake_at: utc("2026-10-09T07:00:00Z"),
            quality: Some(4),
        };
        let night = |s: SleepData| input(HealthData::Sleep(s));
        assert!(validate_input(&night(ok.clone())).is_ok());
        assert_eq!(
            first_message(&night(SleepData {
                wake_at: utc("2026-10-08T22:00:00Z"),
                ..ok.clone()
            })),
            "Wake time must be after bedtime"
        );
        assert_eq!(
            first_message(&night(SleepData {
                wake_at: ok.bed_at,
                ..ok.clone()
            })),
            "Wake time must be after bedtime"
        );
        assert_eq!(
            first_message(&night(SleepData {
                wake_at: utc("2026-10-10T07:00:00Z"),
                ..ok.clone()
            })),
            "Sleep can be at most 24 hours"
        );
        assert!(
            validate_input(&night(SleepData {
                wake_at: utc("2026-10-09T23:00:00Z"),
                ..ok.clone()
            }))
            .is_ok()
        );
        assert_eq!(
            first_message(&night(SleepData {
                quality: Some(6),
                ..ok.clone()
            })),
            "Quality must be between 1 and 5"
        );
        assert_eq!(
            first_message(&night(SleepData {
                quality: Some(0),
                ..ok.clone()
            })),
            "Quality must be between 1 and 5"
        );
        let noted = HealthInput {
            note: format!("  {}  ", "n".repeat(1000)),
            ..night(ok.clone())
        };
        assert_eq!(validate_input(&noted).unwrap().note, "n".repeat(1000));
        assert_eq!(
            first_message(&HealthInput {
                note: "n".repeat(1001),
                ..night(ok)
            }),
            "Note is too long"
        );
    }

    #[test]
    fn meals_and_workouts_check_their_fields() {
        let salad = input(HealthData::Meal(MealData {
            description: " Salad ".into(),
            ..meal_data("", Some(450), Vec::new())
        }));
        assert_eq!(validated_meal(&salad).description, "Salad");
        assert_eq!(validated_meal(&salad).calories, Some(450));
        let brunch = json!({ "kind": "meal", "date": "2026-10-09", "meal": "brunch", "description": "x", "calories": null, "protein_g": null });
        assert!(serde_json::from_value::<HealthInput>(brunch).is_err());

        let run = workout_data("Run", 1800, None);
        let w = |w: WorkoutData| input(HealthData::Workout(w));
        assert!(validate_input(&w(run.clone())).is_ok());
        assert_eq!(
            first_message(&w(WorkoutData {
                duration_sec: 0,
                ..run.clone()
            })),
            "Enter how long the workout took"
        );
        assert_eq!(
            first_message(&w(WorkoutData {
                duration_sec: 86_401,
                ..run.clone()
            })),
            "A workout can be at most 24 hours"
        );
        assert_eq!(
            first_message(&w(WorkoutData {
                activity: "  ".into(),
                ..run.clone()
            })),
            "Activity is required"
        );
        assert_eq!(
            first_message(&w(WorkoutData {
                distance_km: Some(0.0),
                ..run.clone()
            })),
            "Distance must be more than 0"
        );
        assert_eq!(
            first_message(&w(WorkoutData {
                distance_km: Some(1000.5),
                ..run.clone()
            })),
            "Distance is too long"
        );
        assert_eq!(
            first_message(&w(WorkoutData {
                calories: Some(-1),
                ..run.clone()
            })),
            "Calories can't be negative"
        );
        let stored = validate_input(&w(WorkoutData {
            activity: " Run ".into(),
            distance_km: Some(5.004),
            ..run.clone()
        }))
        .unwrap();
        assert_eq!(
            stored.data,
            HealthData::Workout(WorkoutData {
                distance_km: Some(5.0),
                ..run
            })
        );
        let invalid_date = json!({ "kind": "workout", "date": "2026-02-30", "activity": "Run", "duration_sec": 1800, "distance_km": null, "intensity": "high", "calories": null });
        assert!(serde_json::from_value::<HealthInput>(invalid_date).is_err());
    }

    #[test]
    fn meals_of_foods_are_named_after_them_when_the_description_is_empty() {
        let (chicken, ramen) = (
            item("마일드 가슴살", 110.0, 100.4, 20.9),
            item("신라면 건면", 97.0, 350.0, 9.0),
        );
        assert_eq!(
            validated_meal(&meal_input(vec![chicken.clone(), ramen.clone()], "")).description,
            "마일드 가슴살, 신라면 건면"
        );
        assert_eq!(
            validated_meal(&meal_input(vec![chicken.clone()], "Lunch box")).description,
            "Lunch box"
        );
        let long = vec![item(&"가".repeat(100), 10.0, 100.0, 1.0); 4];
        assert_eq!(
            validated_meal(&meal_input(long, ""))
                .description
                .chars()
                .count(),
            300
        );
        let padded = MealItem {
            name: "  Rice ".into(),
            brand: " Brand ".into(),
            ..chicken
        };
        let m = validated_meal(&meal_input(vec![padded], ""));
        assert_eq!(
            (
                m.description.as_str(),
                m.items[0].name.as_str(),
                m.items[0].brand.as_str()
            ),
            ("Rice", "Rice", "Brand")
        );
    }

    #[test]
    fn meals_of_foods_store_the_foods_totals() {
        let items = vec![
            item("마일드 가슴살", 110.0, 100.4, 20.9),
            item("신라면 건면", 97.0, 350.0, 9.0),
        ];
        let mut typed = meal_input(items, "");
        if let HealthData::Meal(m) = &mut typed.data {
            (m.calories, m.protein_g) = (Some(9999), Some(999));
        }
        let m = validated_meal(&typed);
        assert_eq!((m.calories, m.protein_g), (Some(450), Some(32)));
        let unknown = MealItem {
            per100: nutrients(100.0, None),
            ..item("Tea", 100.0, 0.0, 0.0)
        };
        let m = validated_meal(&meal_input(vec![unknown], ""));
        assert_eq!((m.calories, m.protein_g), (Some(100), None));
    }

    #[test]
    fn meals_need_a_description_or_foods_and_take_at_most_50_foods() {
        assert_eq!(
            first_message(&meal_input(Vec::new(), "  ")),
            "Describe the meal"
        );
        // Rice keeps 50 servings inside the calorie and protein limits, so only the count is tested.
        let rice = item("Rice", 100.0, 130.0, 2.7);
        assert!(validate_input(&meal_input(vec![rice.clone(); 50], "Feast")).is_ok());
        assert_eq!(
            first_message(&meal_input(vec![rice; 51], "Feast")),
            "A meal can have at most 50 foods"
        );
        assert_eq!(
            first_message(&meal_input(Vec::new(), &"x".repeat(301))),
            "Description is too long"
        );
    }

    #[test]
    fn meal_validation_reports_the_real_problem() {
        let chicken = item("마일드 가슴살", 110.0, 100.4, 20.9);
        assert_eq!(
            first_message(&meal_input(
                vec![MealItem {
                    amount: 0.0,
                    ..chicken.clone()
                }],
                ""
            )),
            "Enter an amount"
        );
        assert_eq!(
            first_message(&meal_input(
                vec![MealItem {
                    amount: f64::NAN,
                    ..chicken.clone()
                }],
                ""
            )),
            "Enter an amount"
        );
        assert_eq!(
            first_message(&meal_input(
                vec![MealItem {
                    amount: 10_001.0,
                    ..chicken.clone()
                }],
                ""
            )),
            "Amount is too large"
        );
        assert_eq!(
            first_message(&meal_input(
                vec![MealItem {
                    name: " ".into(),
                    ..chicken.clone()
                }],
                ""
            )),
            "Food name is required"
        );
        let bad_nutrient = MealItem {
            per100: Nutrients {
                fat: Some(-1.0),
                ..chicken.per100.clone()
            },
            ..chicken
        };
        assert_eq!(
            first_message(&meal_input(vec![bad_nutrient], "")),
            "Fat (g) must be between 0 and 100,000"
        );
    }

    #[test]
    fn meals_of_foods_stay_within_the_calorie_and_protein_limits() {
        let pizza = item("Large Pepperoni Lovers pizza (whole)", 8470.0, 230.2, 12.0);
        assert_eq!(
            first_message(&meal_input(vec![pizza], "Pizza night")),
            "A meal can be at most 10,000 kcal"
        );
        assert_eq!(
            first_message(&meal_input(
                vec![item("Protein powder", 3000.0, 0.0, 40.0)],
                "Shake"
            )),
            "A meal can have at most 1,000 g protein"
        );
        let typed = input(HealthData::Meal(MealData {
            protein_g: Some(1001),
            ..meal_data("Steak", Some(10_001), Vec::new())
        }));
        assert_eq!(first_message(&typed), "A meal can be at most 10,000 kcal");
    }

    #[test]
    fn parses_every_kind() {
        let run = json!({ "kind": "workout", "date": "2026-10-09", "activity": "Run", "duration_sec": 1800, "distance_km": null, "intensity": "high", "calories": null });
        assert!(validate_input(&serde_json::from_value(run).unwrap()).is_ok());
        assert!(
            serde_json::from_value::<HealthInput>(json!({ "kind": "nap", "date": "2026-10-09" }))
                .is_err()
        );
    }

    #[test]
    fn summarises_entries() {
        let mut lunch = entry(
            ANN,
            "2026-10-09",
            HealthData::Meal(MealData {
                protein_g: Some(32),
                ..meal_data("whatever", Some(450), Vec::new())
            }),
        );
        if let HealthData::Meal(m) = &mut lunch.data {
            m.items = vec![
                item("마일드 가슴살", 110.0, 100.4, 20.9),
                item("신라면 건면", 97.0, 350.0, 9.0),
            ];
        }
        assert_eq!(
            entry_summary(&lunch),
            "Lunch · 마일드 가슴살, 신라면 건면 · 450 kcal · 32 g protein"
        );
        assert_eq!(entry_summary(&meal(ANN, "2026-10-09", None)), "Lunch · x");

        let mut night = sleep(
            ANN,
            "2026-10-09",
            "2026-10-08T23:00:00Z",
            "2026-10-09T07:30:00Z",
        );
        assert_eq!(entry_summary_in(&night, &Utc), "8h 30m · 23:00 → 07:30");
        if let HealthData::Sleep(s) = &mut night.data {
            s.quality = Some(4);
        }
        assert_eq!(
            entry_summary_in(&night, &FixedOffset::east_opt(9 * 3600).unwrap()),
            "8h 30m · ★★★★ · 08:00 → 16:30"
        );
        assert_eq!(
            entry_summary(&workout(ANN, "2026-10-09", "Swim", 2700, None)),
            "Swim · 45 min · medium"
        );
        assert_eq!(entry_input(&lunch).data, lunch.data);
    }

    #[test]
    fn meal_totals_sum_each_nutrient_per_100_over_the_amounts() {
        let (chicken, ramen) = (chicken(), ramen());
        let items = [item_from_food(&chicken, None), item_from_food(&ramen, None)];
        assert_eq!(
            meal_totals(&items),
            MealTotals {
                kcal: 450,
                protein: Some(32),
                carbs: Some(68),
                fat: Some(5)
            }
        );
        let mystery = food("Mystery", "", 100.0, nutrients(50.0, None));
        assert_eq!(
            meal_totals(&[
                item_from_food(&mystery, None),
                item_from_food(&chicken, None)
            ])
            .protein,
            Some(23)
        );
        assert_eq!(meal_totals(&[item_from_food(&mystery, None)]).protein, None);
        assert_eq!(
            meal_totals(&[]),
            MealTotals {
                kcal: 0,
                protein: None,
                carbs: None,
                fat: None
            }
        );
    }

    #[test]
    fn item_from_food_copies_the_food_and_defaults_to_a_serving() {
        let chicken = chicken();
        let item = item_from_food(&chicken, None);
        assert_eq!(
            item,
            MealItem {
                food_id: Some(chicken.id),
                name: "마일드 가슴살".into(),
                brand: "홀리닭".into(),
                unit: FoodUnit::G,
                amount: 110.0,
                per100: chicken.nutrients.clone(),
            }
        );
        assert_eq!(item_from_food(&chicken, Some(50.0)).amount, 50.0);
    }

    #[test]
    fn nutrients_keep_known_values_and_require_kcal() {
        let parsed: Nutrients =
            serde_json::from_value(json!({ "kcal": 29, "protein": 3.6, "extra": 1 })).unwrap();
        assert_eq!((parsed.protein, parsed.fat), (Some(3.6), None));
        assert!(serde_json::from_value::<Nutrients>(json!({ "protein": 1 })).is_err());
        let mut n = parsed;
        assert_eq!(
            NUTRIENT_KEYS
                .iter()
                .filter_map(|k| nutrient(&n, k))
                .collect::<Vec<_>>(),
            [29.0, 3.6]
        );
        set_nutrient(&mut n, "vitamin_c_mg", Some(12.0));
        set_nutrient(&mut n, "protein", None);
        set_nutrient(&mut n, "kcal", Some(30.0));
        assert_eq!(
            (n.vitamin_c_mg, n.protein, n.kcal),
            (Some(12.0), None, 30.0)
        );
        assert_eq!(nutrient(&n, "nope"), None);
        let json = serde_json::to_value(&n).unwrap();
        assert!(
            NUTRIENT_KEYS
                .iter()
                .all(|k| json.get(k).is_some() && !nutrient_label(k).is_empty())
        );
    }

    #[test]
    fn food_fields_are_checked() {
        let valid: FoodInput = serde_json::from_value(json!({ "name": " Kimchi ", "unit": "g", "serving_amount": 50, "nutrients": { "kcal": 20 } })).unwrap();
        assert_eq!(validate_food(&valid).unwrap().name, "Kimchi");
        let err = |f: FoodInput| validate_food(&f).unwrap_err();
        assert_eq!(
            err(FoodInput {
                name: " ".into(),
                ..valid.clone()
            }),
            "Name is required"
        );
        assert_eq!(
            err(FoodInput {
                name: "x".repeat(101),
                ..valid.clone()
            }),
            "Name is too long"
        );
        assert_eq!(
            err(FoodInput {
                brand: "x".repeat(101),
                ..valid.clone()
            }),
            "Brand is too long"
        );
        assert_eq!(
            err(FoodInput {
                serving_amount: 0.0,
                ..valid.clone()
            }),
            "Enter a serving size"
        );
        assert_eq!(
            err(FoodInput {
                serving_amount: 10_001.0,
                ..valid.clone()
            }),
            "Serving is too large"
        );
        assert_eq!(
            err(FoodInput {
                nutrients: nutrients(10_001.0, None),
                ..valid.clone()
            }),
            "Energy (kcal) must be between 0 and 10,000"
        );
        assert_eq!(
            err(FoodInput {
                nutrients: nutrients(1.0, Some(f64::NAN)),
                ..valid
            }),
            "Protein (g) must be between 0 and 100,000"
        );
        assert!(serde_json::from_value::<FoodInput>(json!({ "name": "Kimchi", "unit": "oz", "serving_amount": 50, "nutrients": { "kcal": 20 } })).is_err());
    }

    #[test]
    fn search_matches_name_or_brand_ignoring_case() {
        let foods = [ramen(), egg(), chicken()];
        let names = |q: &str| {
            search_foods(&foods, q)
                .iter()
                .map(|f| f.name.as_str())
                .collect::<Vec<_>>()
        };
        assert_eq!(names("가슴살"), ["마일드 가슴살"]);
        assert_eq!(names("홀리닭"), ["마일드 가슴살"]);
        assert_eq!(names(" egg "), ["Boiled Egg (삶은 계란)"]);
        assert_eq!(names(" EGG"), ["Boiled Egg (삶은 계란)"]);
        // The same words typed as separate jamo (NFD).
        assert_eq!(
            names("\u{1100}\u{1161}\u{1109}\u{1173}\u{11B7}"),
            ["마일드 가슴살"]
        );
        assert_eq!(
            names(""),
            ["Boiled Egg (삶은 계란)", "마일드 가슴살", "신라면 건면"]
        );
        assert!(names("pizza").is_empty());
    }

    #[test]
    fn default_foods_match_the_seed() {
        let foods = default_foods();
        assert_eq!(foods.len(), 11);
        assert!(foods.iter().all(|f| validate_food(f).as_ref() == Ok(f)));
        let chicken = &foods[0];
        assert_eq!(
            (
                chicken.name.as_str(),
                chicken.brand.as_str(),
                chicken.unit,
                chicken.serving_amount
            ),
            ("마일드 가슴살", "홀리닭", FoodUnit::G, 110.0)
        );
        assert_eq!(
            chicken.nutrients,
            Nutrients {
                kcal: 100.4,
                kj: Some(420.0),
                protein: Some(20.9),
                carbs: Some(2.2),
                sugars: Some(0.1),
                fat: Some(0.9),
                saturated_fat: Some(0.5),
                fiber: Some(0.0),
                sodium_mg: Some(245.0),
                cholesterol_mg: Some(70.0),
                ..Default::default()
            }
        );
        let last = &foods[10];
        assert_eq!(
            (last.name.as_str(), last.brand.as_str(), last.serving_amount),
            (
                "Half & Half W&D, 18 pieces",
                "Nene Chicken Sydney CBD",
                700.0
            )
        );
        assert_eq!(foods.iter().map(|f| f.serving_amount).sum::<f64>(), 2804.0);
    }

    #[test]
    fn workout_streaks() {
        let days = |keys: &[&str]| keys.iter().map(|k| day(k)).collect::<HashSet<_>>();
        let today = day("2026-10-09");
        assert_eq!(
            workout_streak(&days(&["2026-10-07", "2026-10-08", "2026-10-09"]), today),
            3
        );
        assert_eq!(
            workout_streak(&days(&["2026-10-07", "2026-10-08"]), today),
            2
        );
        assert_eq!(
            workout_streak(&days(&["2026-10-06", "2026-10-08", "2026-10-09"]), today),
            2
        );
        assert_eq!(workout_streak(&days(&[]), today), 0);
        assert_eq!(workout_streak(&days(&["2026-10-10"]), today), 0);
        assert_eq!(
            workout_streak(&days(&["2026-09-30", "2026-10-01"]), day("2026-10-01")),
            2
        );
        assert_eq!(
            workout_days_in_month(
                &days(&["2026-09-30", "2026-10-01", "2026-10-02", "2025-10-03"]),
                2026,
                10
            ),
            2
        );
    }

    #[test]
    fn streak_messages() {
        assert_eq!(streak_message(1), "Workout logged — streak started!");
        assert_eq!(streak_message(4), "🔥 4-day streak — nice!");
    }

    #[test]
    fn workout_highlights() {
        let me = Uuid::from_u128(7);
        let today = "2026-10-09";
        assert_eq!(
            workout_highlight(
                &[workout(me, today, "Walk", 98 * 60, Some(7.0))],
                me,
                day(today)
            )
            .as_deref(),
            Some("Walk 7 km")
        );
        assert_eq!(
            workout_highlight(&[workout(me, today, "Swim", 45 * 60, None)], me, day(today))
                .as_deref(),
            Some("Swim 45 min")
        );
        assert_eq!(
            workout_highlight(&[workout(me, today, "Run", 1530, None)], me, day(today)).as_deref(),
            Some("Run 25:30")
        );
        let two = [
            workout(me, today, "Swim", 1800, None),
            workout(me, today, "Yoga", 1800, None),
            meal(me, today, None),
        ];
        assert_eq!(
            workout_highlight(&two, me, day(today)).as_deref(),
            Some("2 workouts")
        );
        assert_eq!(
            workout_highlight(
                &[workout(BOB, today, "Run", 1800, Some(5.0))],
                me,
                day(today)
            ),
            None
        );
        assert_eq!(
            workout_highlight(
                &[workout(me, "2026-10-08", "Run", 1800, Some(5.0))],
                me,
                day(today)
            ),
            None
        );
        let mixed = [
            workout(BOB, today, "Run", 1800, Some(5.0)),
            workout(me, today, "Swim", 1800, None),
        ];
        assert_eq!(
            workout_highlight(&mixed, me, day(today)).as_deref(),
            Some("Swim 30 min")
        );
    }

    #[test]
    fn recognises_runs_in_english_and_korean() {
        for a in [
            "Run",
            "morning run",
            "Running",
            "Trail running",
            "jog",
            "Jogging",
            "러닝",
            "아침 달리기",
            "조깅",
            "런닝",
            "RUN!",
            "Run/walk",
            "아침run",
        ] {
            assert!(is_run(a), "{a}");
        }
        for a in [
            "Yoga", "Swim", "Brunch", "Rowing", "Weights", "", "rerun", "runner", "jogs",
            "run_club",
        ] {
            assert!(!is_run(a), "{a}");
        }
    }

    #[test]
    fn parses_durations() {
        assert_eq!(parse_duration("45"), Some(2700));
        assert_eq!(parse_duration(" 25:30 "), Some(1530));
        assert_eq!(parse_duration("1:02:03"), Some(3723));
        assert_eq!(parse_duration("90:00"), Some(5400));
        assert_eq!(parse_duration("0:05"), Some(5));
        for t in [
            "",
            "0",
            "0:00",
            "abc",
            "25:60",
            "1:60:00",
            "1:2",
            "25:",
            ":30",
            "1:02:03:04",
            "-5",
            "2.5",
            "٣",
            "99999999999999999999",
        ] {
            assert_eq!(parse_duration(t), None, "{t}");
        }
    }

    #[test]
    fn clocks_paces_and_distances() {
        assert_eq!(format_clock(65), "1:05");
        assert_eq!(format_clock(3600), "1:00:00");
        assert_eq!(pace_sec_per_km(3723, Some(10.55)), Some(353));
        assert_eq!(pace_sec_per_km(1530, Some(0.0)), None);
        assert_eq!(format_pace(306), "5:06 /km");
        assert_eq!(format_pace(353), "5:53 /km");
        assert_eq!(format_km(5.0), "5 km");
        assert_eq!(format_km(5.2), "5.2 km");
        assert_eq!(format_km(10.55), "10.55 km");
        assert_eq!(format_km(0.125), "0.13 km");
        assert_eq!(format_km(1.115), "1.11 km");
        assert_eq!(format_km(1.005), "1 km");
        assert_eq!(format_km(-0.001), "0 km");
    }

    #[test]
    fn workout_summaries() {
        let run = WorkoutData {
            calories: Some(320),
            ..workout_data("Run", 1530, Some(5.0))
        };
        assert_eq!(
            workout_summary(&run),
            "Run · 5 km · 25:30 · 5:06 /km · medium · 320 kcal"
        );
        assert_eq!(
            workout_summary(&workout_data("달리기", 3723, None)),
            "달리기 · 1:02:03 · medium"
        );
        let swim = WorkoutData {
            intensity: Intensity::High,
            ..workout_data("Swim", 2700, None)
        };
        assert_eq!(workout_summary(&swim), "Swim · 45 min · high");
        assert_eq!(
            workout_summary(&workout_data("Walk", 2700, Some(3.0))),
            "Walk · 45 min · medium"
        );
    }
}
