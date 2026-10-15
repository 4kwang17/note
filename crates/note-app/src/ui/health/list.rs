//! Entries as lists: a kind's tab, entries grouped by day, and one entry's row with its
//! edit and delete actions.

use std::cmp::Ordering;

use chrono::{Datelike, NaiveDate};
use egui::{Align, Color32, CornerRadius, Layout, Rect, RichText, Sense, Ui, WidgetInfo, WidgetType, pos2, vec2};
use egui_material_icons::MaterialIcon;
use egui_material_icons::icons::*;
use note_core::api::{HealthData, HealthEntry, HealthKind, MealType};
use note_core::health as rules;

use super::{Act, View, elided, fields, icon_lead, menu_row, overview, paint_avatar, quiet};
use crate::theme::{Palette, bold, font};
use fields::Look;

/// A kind's tab: its chart, then its entries by date, and older ones on request.
pub(super) fn kind_tab(ui: &mut Ui, v: &View<'_>, kind: HealthKind, acts: &mut Vec<Act>) {
    let p = &v.p;
    let days = rules::day_range(v.today, v.h.span);
    overview::charts(ui, v, &days, Some(kind));
    ui.add_space(28.0);
    let list: Vec<&HealthEntry> = v.visible().filter(|e| e.data.kind() == kind).collect();
    let empty = list.is_empty();
    if !empty {
        entry_list(ui, v, list, Some(kind), acts);
        ui.add_space(10.0);
    }
    ui.horizontal(|ui| {
        if empty {
            let what = match kind {
                HealthKind::Sleep => "No sleep logged",
                HealthKind::Meal => "No meals logged",
                HealthKind::Workout => "No workouts logged",
            };
            quiet(ui, &format!("{what} in the last {} days.", v.h.history), p);
        } else {
            ui.label(RichText::new(format!("Showing the last {} days.", v.h.history)).size(12.5).color(p.faint));
        }
        if v.h.fetching {
            ui.spinner();
        } else if fields::button(ui, Some(ICON_HISTORY), "Show earlier", Look::Ghost, true, p).clicked() {
            acts.push(Act::ShowEarlier);
        }
    });
}

/// Where an entry sits within its day: sleep, then meals in the order of the day, then
/// workouts.
fn rank(e: &HealthEntry) -> u8 {
    match &e.data {
        HealthData::Sleep(_) => 0,
        HealthData::Meal(m) => 1 + MealType::ALL.iter().position(|t| *t == m.meal).unwrap_or(0) as u8,
        HealthData::Workout(_) => 9,
    }
}

/// The order of entries within a day (see [`rank`]), earlier logged first.
pub(super) fn day_order(a: &&HealthEntry, b: &&HealthEntry) -> Ordering {
    rank(a).cmp(&rank(b)).then(a.created_at.cmp(&b.created_at))
}

/// "Today", "Yesterday", or e.g. "Monday, October 12".
fn day_title(day: NaiveDate, today: NaiveDate) -> String {
    match (day - today).num_days() {
        0 => "Today".into(),
        -1 => "Yesterday".into(),
        1 => "Tomorrow".into(),
        _ if day.year() == today.year() => day.format("%A, %B %-d").to_string(),
        _ => day.format("%A, %B %-d, %Y").to_string(),
    }
}

/// Entries grouped by date, newest day first.
pub(super) fn entry_list(ui: &mut Ui, v: &View<'_>, mut list: Vec<&HealthEntry>, kind: Option<HealthKind>, acts: &mut Vec<Act>) {
    list.sort_by(|a, b| b.date.cmp(&a.date).then_with(|| day_order(a, b)));
    for day in list.chunk_by(|a, b| a.date == b.date) {
        day_header(ui, v, day, kind);
        for e in day {
            entry_row(ui, v, e, acts);
        }
        ui.add_space(16.0);
    }
}

fn day_header(ui: &mut Ui, v: &View<'_>, day: &[&HealthEntry], kind: Option<HealthKind>) {
    let p = &v.p;
    let Some(first) = day.first() else { return };
    ui.horizontal(|ui| {
        ui.add_space(4.0);
        ui.label(RichText::new(day_title(first.date, v.today)).font(bold(12.5)).color(p.muted));
        // A day's meals of one person add up to that person's day.
        let one_person = day.iter().all(|e| e.user_id == first.user_id);
        if kind == Some(HealthKind::Meal) && one_person {
            let meals = day.iter().filter_map(|e| match &e.data {
                HealthData::Meal(m) => Some(m),
                _ => None,
            });
            let (kcal_total, protein): (i64, Option<i64>) = meals.fold((0, None), |(k, pr), m| (k + m.calories.unwrap_or(0), m.protein_g.map(|g| pr.unwrap_or(0) + g).or(pr)));
            let text = match protein {
                Some(g) => format!("{} · {g} g protein", overview::kcal(kcal_total as f64)),
                None => overview::kcal(kcal_total as f64),
            };
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(8.0);
                ui.label(RichText::new(text).size(12.5).color(p.muted));
            });
        }
    });
    ui.add_space(2.0);
}

/// The icon and tint of an entry's kind (a workout's icon follows its activity).
fn kind_look(e: &HealthEntry, p: &Palette) -> (MaterialIcon, Color32) {
    match &e.data {
        HealthData::Sleep(_) => (ICON_BEDTIME, p.text_color("purple")),
        HealthData::Meal(_) => (ICON_RESTAURANT, p.text_color("orange")),
        HealthData::Workout(w) => (workout_icon(&w.activity), p.workout_chip),
    }
}

fn workout_icon(activity: &str) -> MaterialIcon {
    let a = activity.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| a.contains(w));
    if rules::is_run(activity) {
        ICON_DIRECTIONS_RUN
    } else if has(&["walk", "hike", "걷기", "산책", "등산"]) {
        ICON_DIRECTIONS_WALK
    } else if has(&["cycl", "bike", "자전거"]) {
        ICON_DIRECTIONS_BIKE
    } else if has(&["swim", "수영"]) {
        ICON_POOL
    } else if has(&["yoga", "pilates", "stretch", "요가", "필라테스"]) {
        ICON_SELF_IMPROVEMENT
    } else {
        ICON_FITNESS_CENTER
    }
}

/// One entry: kind badge, summary, author and note; edit and delete on hover.
pub(super) fn entry_row(ui: &mut Ui, v: &View<'_>, e: &HealthEntry, acts: &mut Vec<Act>) {
    let p = &v.p;
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 50.0), Sense::click());
    let editable = v.can_edit(e);
    let deletable = v.can_delete(e);
    let hovered = ui.rect_contains_pointer(rect);
    if hovered {
        ui.painter().rect_filled(rect, CornerRadius::same(7), p.hover);
    }

    let (icon, tint) = kind_look(e, p);
    let badge = pos2(rect.left() + 22.0, rect.center().y);
    ui.painter().circle_filled(badge, 15.0, tint.gamma_multiply(if p.dark { 0.2 } else { 0.12 }));
    fields::paint_icon(ui.painter(), badge, icon, 17.0, tint);

    let actions = (editable as u8 + deletable as u8) as f32 * 30.0;
    let x = rect.left() + 48.0;
    let text_w = rect.right() - x - if hovered { actions + 10.0 } else { 10.0 };
    let text = rules::entry_summary(e);
    resp.widget_info(|| WidgetInfo::labeled(if editable { WidgetType::Button } else { WidgetType::Other }, true, &text));
    let summary = elided(ui, text.clone(), font(14.0), p.text, text_w);
    let cut = summary.elided;
    ui.painter().galley(pos2(x, rect.top() + 7.0), summary, p.text);

    let person = v.person(e.user_id);
    paint_avatar(ui.painter(), pos2(x + 7.0, rect.top() + 35.0), 7.0, &person.name, person.color);
    let meta = if e.note.trim().is_empty() { person.label.clone() } else { format!("{} · {}", person.label, e.note.trim().replace('\n', " ")) };
    let meta = elided(ui, meta, font(12.5), p.muted, text_w - 20.0);
    let cut = cut || meta.elided;
    ui.painter().galley(pos2(x + 19.0, rect.top() + 35.0 - meta.size().y / 2.0), meta, p.muted);

    let mut used = false;
    if hovered {
        let mut right = rect.right() - 6.0;
        for (allowed, icon, tip, delete) in [(deletable, ICON_DELETE, "Delete", true), (editable, ICON_EDIT, "Edit", false)] {
            if !allowed {
                continue;
            }
            let r = Rect::from_center_size(pos2(right - 14.0, rect.center().y), vec2(28.0, 28.0));
            right -= 30.0;
            let b = ui.interact(r, ui.id().with(("entry-action", e.id, tip)), Sense::click());
            b.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, tip));
            if b.hovered() {
                ui.painter().rect_filled(r, CornerRadius::same(6), p.hover);
            }
            let color = match (b.hovered(), delete) {
                (true, true) => p.danger,
                (true, false) => p.text,
                _ => p.muted,
            };
            fields::paint_icon(ui.painter(), r.center(), icon, 18.0, color);
            if b.on_hover_text(tip).clicked() {
                used = true;
                acts.push(if delete { Act::Delete(e.clone()) } else { Act::Edit(e.clone()) });
            }
        }
    }
    if !used && editable && resp.clicked() {
        acts.push(Act::Edit(e.clone()));
    }
    let resp = if cut {
        let full = if e.note.trim().is_empty() { text } else { format!("{text}\n{}", e.note.trim()) };
        resp.on_hover_text(full)
    } else {
        resp
    };
    if editable || deletable {
        resp.context_menu(|ui| {
            if editable && menu_row(ui, "Edit", false, p, icon_lead(ICON_EDIT, p)).clicked() {
                acts.push(Act::Edit(e.clone()));
                ui.close();
            }
            if deletable && menu_row(ui, "Delete", false, p, icon_lead(ICON_DELETE, p)).clicked() {
                acts.push(Act::Delete(e.clone()));
                ui.close();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    #[test]
    fn day_titles() {
        let today = day("2026-10-14");
        assert_eq!(day_title(today, today), "Today");
        assert_eq!(day_title(day("2026-10-13"), today), "Yesterday");
        assert_eq!(day_title(day("2026-10-12"), today), "Monday, October 12");
        assert_eq!(day_title(day("2025-12-31"), today), "Wednesday, December 31, 2025");
    }

    #[test]
    fn workout_icons_follow_the_activity() {
        assert_eq!(workout_icon("Morning run").codepoint, ICON_DIRECTIONS_RUN.codepoint);
        assert_eq!(workout_icon("걷기").codepoint, ICON_DIRECTIONS_WALK.codepoint);
        assert_eq!(workout_icon("Swim").codepoint, ICON_POOL.codepoint);
        assert_eq!(workout_icon("Gym").codepoint, ICON_FITNESS_CENTER.codepoint);
    }
}
