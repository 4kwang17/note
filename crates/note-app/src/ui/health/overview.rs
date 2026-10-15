//! The Overview tab: per-member totals over the chosen span, the three daily charts and the
//! recent entries.

use chrono::NaiveDate;
use egui::{Align2, CornerRadius, Frame, Margin, Sense, Stroke, Ui, pos2, vec2};
use note_core::api::{HealthEntry, HealthKind};
use note_core::health::{self as rules, Metric};

use super::{Act, View, chart, elided, fields, list, paint_avatar, quiet, section_title};
use crate::theme::{bold, font};

/// The Overview tab: each member's totals, the daily charts and the recent entries.
pub(super) fn overview(ui: &mut Ui, v: &View<'_>, acts: &mut Vec<Act>) {
    let p = &v.p;
    let days = rules::day_range(v.today, v.h.span);
    section_title(ui, &format!("Last {} days", v.h.span), p);
    member_stats(ui, v, &days);
    ui.add_space(20.0);
    charts(ui, v, &days, None);
    ui.add_space(30.0);
    section_title(ui, "Recent", p);
    let first = days.first().copied().unwrap_or(v.today);
    let recent: Vec<&HealthEntry> = v.visible().filter(|e| e.date >= first).collect();
    if recent.is_empty() {
        let hint = if v.can_log { " Use Log to add a night's sleep, a meal or a workout." } else { "" };
        quiet(ui, &format!("Nothing in the last {} days.{hint}", v.h.span), p);
    } else {
        list::entry_list(ui, v, recent, None, acts);
    }
}

/// The overview's numbers for each member over `days`.
fn member_stats(ui: &mut Ui, v: &View<'_>, days: &[NaiveDate]) {
    let p = &v.p;
    let mut summaries = rules::member_summaries(&v.h.entries, days);
    if let Some(member) = v.h.member {
        summaries.retain(|s| s.user_id == member);
    }
    if summaries.is_empty() {
        quiet(ui, &format!("Nothing logged in the last {} days.", v.h.span), p);
        return;
    }
    summaries.sort_by_key(|s| (!v.is_me(s.user_id), v.person(s.user_id).label.to_lowercase()));
    Frame::new().stroke(Stroke::new(1.0, p.border)).corner_radius(CornerRadius::same(10)).inner_margin(Margin::symmetric(16, 6)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        for (i, s) in summaries.iter().enumerate() {
            if i > 0 {
                let y = ui.cursor().top();
                ui.painter().hline(ui.max_rect().x_range(), y, Stroke::new(1.0, p.border));
            }
            stat_row(ui, v, s);
        }
    });
}

/// One member's line: avatar and name, then the four numbers (under the name when narrow).
fn stat_row(ui: &mut Ui, v: &View<'_>, s: &rules::MemberSummary) {
    let p = &v.p;
    let person = v.person(s.user_id);
    let stats = [
        (s.avg_sleep_hours.map_or_else(|| "—".to_owned(), rules::format_hours), "avg sleep"),
        (s.meals.to_string(), if s.meals == 1 { "meal logged" } else { "meals logged" }),
        (format!("{} min", fields::thousands(s.workout_minutes)), "workouts"),
        (if s.run_km > 0.0 { rules::format_km(s.run_km) } else { "—".to_owned() }, "running"),
    ];
    let width = ui.available_width();
    let narrow = width < 520.0;
    let height = if narrow { 98.0 } else { 58.0 };
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let painter = ui.painter();
    let name_y = if narrow { rect.top() + 20.0 } else { rect.center().y };
    paint_avatar(painter, pos2(rect.left() + 13.0, name_y), 13.0, &person.name, person.color);
    let name_w = if narrow { width - 40.0 } else { width * 0.3 - 40.0 };
    painter.galley(pos2(rect.left() + 34.0, name_y - 9.0), elided(ui, person.label.clone(), font(14.5), p.text, name_w), p.text);
    let (x0, top) = if narrow { (rect.left(), rect.top() + 44.0) } else { (rect.left() + width * 0.3, rect.top() + 11.0) };
    let cell = (rect.right() - x0) / stats.len() as f32;
    for (i, (value, label)) in stats.iter().enumerate() {
        let x = x0 + cell * i as f32;
        let color = if value == "—" { p.faint } else { p.text };
        painter.galley(pos2(x, top), elided(ui, value.clone(), bold(15.0), color, cell - 8.0), color);
        painter.text(pos2(x, top + 22.0), Align2::LEFT_TOP, *label, font(11.5), p.muted);
    }
}

/// One chart: which metric, its title and how its numbers read.
struct ChartSpec {
    kind: HealthKind,
    metric: Metric,
    title: &'static str,
    value: fn(f64) -> String,
    tick: fn(f64) -> String,
}

/// "1,850 kcal"
pub(super) fn kcal(v: f64) -> String {
    format!("{} kcal", fields::thousands(v.round() as i64))
}

/// "45 min"
fn minutes(v: f64) -> String {
    format!("{} min", v.round())
}

/// "8h"
fn hours_tick(v: f64) -> String {
    format!("{}h", fields::plain_number(v))
}

/// "2,000"
fn count_tick(v: f64) -> String {
    fields::thousands(v.round() as i64)
}

const CHARTS: [ChartSpec; 3] = [
    ChartSpec { kind: HealthKind::Sleep, metric: Metric::SleepHours, title: "Sleep per night", value: rules::format_hours, tick: hours_tick },
    ChartSpec { kind: HealthKind::Meal, metric: Metric::Calories, title: "Calories per day", value: kcal, tick: count_tick },
    ChartSpec { kind: HealthKind::Workout, metric: Metric::WorkoutMinutes, title: "Workout minutes per day", value: minutes, tick: count_tick },
];

/// The daily charts over `days`: all three side by side (stacked when narrow), or one.
pub(super) fn charts(ui: &mut Ui, v: &View<'_>, days: &[NaiveDate], only: Option<HealthKind>) {
    let specs: Vec<&ChartSpec> = CHARTS.iter().filter(|c| only.is_none_or(|k| c.kind == k)).collect();
    let series: Vec<Vec<(NaiveDate, Option<f64>)>> = specs.iter().map(|c| rules::daily_series(&v.h.entries, c.metric, days, v.h.member)).collect();
    let make = |i: usize| chart::Chart { title: specs[i].title, days: &series[i], value: specs[i].value, tick: specs[i].tick, today: v.today };
    if specs.len() == 1 {
        chart::show(ui, &make(0), 150.0, &v.p);
    } else if ui.available_width() >= 700.0 {
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            ui.columns(specs.len(), |cols| {
                for (i, col) in cols.iter_mut().enumerate() {
                    chart::show(col, &make(i), 112.0, &v.p);
                }
            });
        });
    } else {
        for i in 0..specs.len() {
            chart::show(ui, &make(i), 112.0, &v.p);
            ui.add_space(10.0);
        }
    }
}
