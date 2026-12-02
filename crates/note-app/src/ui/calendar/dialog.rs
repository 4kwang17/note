//! The event dialog: title, all-day switch, start and end (a date picker and a time field
//! each), linked page and colour, with Delete for an existing event. Viewers get it
//! read-only.

use chrono::{Datelike, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta};
use egui::{
    Align, Align2, Color32, CornerRadius, Frame, Id as EguiId, Key, Layout, Margin, Modifiers, PopupCloseBehavior, Rect, Response, RichText, Sense, Stroke, StrokeKind, TextEdit, Ui, pos2, vec2,
};
use egui_material_icons::icons::*;
use note_core::api::{CalendarEvent, EventColor, EventInput, Id};
use note_core::calendar::{self as cal, CalendarView};

use super::PageRef;
use super::layout::{parse_time, time_text};
use super::paint::{on_accent, one_line, paint_icon, paint_page_icon};
use crate::app::State;
use crate::theme::{Palette, bold, font};
use crate::ui::widgets;

/// The dialog's fields, as typed.
pub(super) struct EventDialog {
    /// Tells this dialog from later ones when a save answers.
    pub nonce: u64,
    /// The event being edited; `None` for a new one.
    pub editing: Option<CalendarEvent>,
    title: String,
    all_day: bool,
    start_day: NaiveDate,
    end_day: NaiveDate,
    start_time: String,
    end_time: String,
    page: Option<Id>,
    color: EventColor,
    /// Why the server refused the last save.
    pub error: Option<String>,
    pub saving: bool,
    /// A save was tried: problems show (and update) as the user types.
    pub tried: bool,
    page_query: String,
    /// The month each date picker shows: start, end.
    months: [NaiveDate; 2],
    /// The start the end was last kept in step with.
    start_at: Option<NaiveDateTime>,
}

/// What the user asked of the dialog.
enum Outcome {
    Close,
    Save,
    Delete,
    OpenPage(Id),
}

/// A page the event can link to.
struct PageChoice {
    id: Id,
    title: String,
    label: String,
}

impl EventDialog {
    /// A new event on `day` lasting an hour from `time` (09:00 by default).
    pub fn create(day: NaiveDate, time: Option<NaiveTime>, nonce: u64) -> EventDialog {
        let start = day.and_time(time.unwrap_or(NaiveTime::from_hms_opt(9, 0, 0).unwrap_or(NaiveTime::MIN)));
        let end = start + TimeDelta::hours(1);
        EventDialog {
            nonce,
            editing: None,
            title: String::new(),
            all_day: false,
            start_day: day,
            end_day: end.date(),
            start_time: time_text(start.time()),
            end_time: time_text(end.time()),
            page: None,
            color: EventColor::Default,
            error: None,
            saving: false,
            tried: false,
            page_query: String::new(),
            months: [day, day],
            start_at: Some(start),
        }
    }

    /// The dialog of an existing event, in local time.
    pub fn edit(e: CalendarEvent, nonce: u64) -> EventDialog {
        let today = Local::now().date_naive();
        let local = |t: Option<chrono::DateTime<chrono::Utc>>| t.map(|t| cal::to_local(t, &Local));
        let (start, end) = if e.all_day {
            let at_nine = |d: NaiveDate| d.and_hms_opt(9, 0, 0).unwrap_or(d.and_time(NaiveTime::MIN));
            (at_nine(e.start_date.unwrap_or(today)), at_nine(e.end_date.or(e.start_date).unwrap_or(today)) + TimeDelta::hours(1))
        } else {
            let start = local(e.starts_at).unwrap_or(today.and_time(NaiveTime::MIN));
            (start, local(e.ends_at).unwrap_or(start))
        };
        let (start_day, end_day) = (start.date(), end.date());
        let mut d = EventDialog::create(start_day, Some(start.time()), nonce);
        d.title = e.title.clone();
        d.all_day = e.all_day;
        d.end_day = end_day;
        d.end_time = time_text(end.time());
        d.page = e.page_id;
        d.color = e.color;
        d.months = [start_day, end_day];
        d.start_at = d.start();
        d.editing = Some(e);
        d
    }

    /// The event to save, checked (`Err` is the message to show).
    pub fn input(&self) -> Result<EventInput, String> {
        let base = EventInput { title: self.title.clone(), all_day: self.all_day, starts_at: None, ends_at: None, start_date: None, end_date: None, page_id: self.page, color: self.color };
        let input = if self.all_day {
            EventInput { start_date: Some(self.start_day), end_date: Some(self.end_day), ..base }
        } else {
            let start = parse_time(&self.start_time).ok_or("Enter the start time as HH:MM")?;
            let end = parse_time(&self.end_time).ok_or("Enter the end time as HH:MM")?;
            EventInput { starts_at: Some(cal::local_instant(self.start_day, start, &Local)), ends_at: Some(cal::local_instant(self.end_day, end, &Local)), ..base }
        };
        cal::validate_event(&input)
    }

    fn start(&self) -> Option<NaiveDateTime> {
        Some(self.start_day.and_time(if self.all_day { NaiveTime::MIN } else { parse_time(&self.start_time)? }))
    }

    fn end(&self) -> Option<NaiveDateTime> {
        Some(self.end_day.and_time(if self.all_day { NaiveTime::MIN } else { parse_time(&self.end_time)? }))
    }

    /// After the start moved: moves the end as much, so the event keeps its length.
    fn carry_end(&mut self) {
        let start = self.start();
        if let (Some(old), Some(new), Some(end)) = (self.start_at, start, self.end()) {
            let end = end + (new - old);
            self.end_day = end.date();
            if !self.all_day {
                self.end_time = time_text(end.time());
            }
        }
        self.start_at = start;
    }
}

pub(super) fn show(ui: &mut Ui, st: &mut State) {
    let Some(mut d) = st.ui.calendar.dialog.take() else { return };
    let p = st.palette;
    let editable = st.can_edit_workspace();
    let choices = page_choices(st);
    let linked = d.page.map(|id| PageRef::of(st, id));
    let outcome = draw(ui, &mut d, &p, editable, &choices, linked.as_ref());
    st.ui.calendar.dialog = Some(d);
    match outcome {
        None => {}
        Some(Outcome::Close) => st.ui.calendar.dialog = None,
        Some(Outcome::Save) => super::save(st),
        Some(Outcome::Delete) => {
            if let Some(e) = st.ui.calendar.dialog.take().and_then(|d| d.editing) {
                super::delete(st, e);
            }
        }
        Some(Outcome::OpenPage(id)) => {
            st.ui.calendar.dialog = None;
            st.open_page(id);
        }
    }
}

/// The live pages of this workspace, by title.
fn page_choices(st: &State) -> Vec<PageChoice> {
    let mut list: Vec<PageChoice> = st
        .pages
        .values()
        .filter(|pg| pg.is_live() && Some(pg.workspace_id) == st.workspace)
        .map(|pg| PageChoice { id: pg.id, title: pg.display_title().to_lowercase(), label: format!("{}{}", note_core::icons::emoji_prefix(pg.icon.as_deref()), pg.display_title()) })
        .collect();
    list.sort_by(|a, b| a.title.cmp(&b.title));
    list
}

fn draw(ui: &mut Ui, d: &mut EventDialog, p: &Palette, editable: bool, choices: &[PageChoice], linked: Option<&PageRef>) -> Option<Outcome> {
    let mut outcome = None;
    let problem = if d.tried { d.input().err() } else { None };
    let frame = Frame::new().fill(ui.visuals().window_fill).stroke(Stroke::new(1.0, p.border)).corner_radius(CornerRadius::same(12)).inner_margin(Margin::same(22)).shadow(ui.visuals().window_shadow);
    let backdrop = Color32::from_black_alpha(if p.dark { 110 } else { 50 });
    let modal = egui::Modal::new(EguiId::unique("cal-event-dialog")).frame(frame).backdrop_color(backdrop).show(ui.ctx(), |ui| {
        ui.set_width(392.0);
        ui.spacing_mut().item_spacing = vec2(8.0, 10.0);
        // Text fields get the same thin border as the date and page fields.
        let looks = &mut ui.visuals_mut().widgets;
        looks.inactive.bg_stroke = Stroke::new(1.0, p.border);
        looks.hovered.bg_stroke = Stroke::new(1.0, p.faint);
        ui.horizontal(|ui| {
            let heading = if d.editing.is_none() {
                "New event"
            } else if editable {
                "Edit event"
            } else {
                "Event"
            };
            ui.label(RichText::new(heading).font(bold(17.0)).color(p.text));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if widgets::icon_button(ui, ICON_CLOSE, "Close  Esc", p).clicked() {
                    outcome = Some(Outcome::Close);
                }
            });
        });
        ui.add_enabled_ui(editable, |ui| {
            let title = ui.add(TextEdit::singleline(&mut d.title).hint_text("Title").font(font(16.0)).desired_width(f32::INFINITY).margin(Margin::symmetric(10, 7)).char_limit(200));
            if editable && widgets::dialog_field_focus(ui, &title) {
                outcome = Some(Outcome::Save);
            }
            ui.add_space(2.0);
            row(ui, "All day", p, |ui| {
                if switch(ui, &mut d.all_day, p).changed() {
                    d.start_at = d.start();
                }
            });
            row(ui, "Starts", p, |ui| {
                let mut day = d.start_day;
                if date_field(ui, "start", &mut day, &mut d.months[0], p) {
                    d.start_day = day;
                    d.carry_end();
                }
                if !d.all_day {
                    let field = time_field(ui, &mut d.start_time, "Start time");
                    // The end follows the start as it's typed, keeping the length.
                    if field.changed() && d.start().is_some() {
                        d.carry_end();
                    }
                    if field.lost_focus()
                        && let Some(t) = parse_time(&d.start_time)
                    {
                        d.start_time = time_text(t);
                    }
                }
            });
            row(ui, "Ends", p, |ui| {
                date_field(ui, "end", &mut d.end_day, &mut d.months[1], p);
                if !d.all_day
                    && time_field(ui, &mut d.end_time, "End time").lost_focus()
                    && let Some(t) = parse_time(&d.end_time)
                {
                    d.end_time = time_text(t);
                }
            });
        });
        row(ui, "Page", p, |ui| {
            ui.add_enabled_ui(editable, |ui| page_field(ui, d, choices, linked, p));
            if let Some(page) = linked.filter(|pg| pg.known)
                && ui.add(egui::Button::new(RichText::new("Open").font(font(13.0)).color(p.link)).frame_when_inactive(false)).on_hover_text(format!("Open {}", page.label())).clicked()
            {
                outcome = Some(Outcome::OpenPage(page.id));
            }
        });
        ui.add_enabled_ui(editable, |ui| row(ui, "Color", p, |ui| swatches(ui, d, p)));
        if let Some(message) = problem.as_ref().or(d.error.as_ref()) {
            ui.label(RichText::new(message).font(font(13.0)).color(p.danger));
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if editable && d.editing.is_some() && ui.add(egui::Button::new(RichText::new("Delete").font(font(13.5)).color(p.danger)).frame_when_inactive(false)).clicked() {
                outcome = Some(Outcome::Delete);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if editable {
                    let label = if d.saving {
                        "Saving…"
                    } else if d.editing.is_none() {
                        "Add event"
                    } else {
                        "Save"
                    };
                    let fg = on_accent(p);
                    let save = egui::Button::new(RichText::new(label).font(font(13.5)).color(fg)).fill(p.accent).stroke(Stroke::NONE).min_size(vec2(88.0, 30.0));
                    if ui.add_enabled(!d.saving, save).clicked() {
                        outcome = Some(Outcome::Save);
                    }
                    if ui.add(egui::Button::new(RichText::new("Cancel").font(font(13.5))).min_size(vec2(0.0, 30.0))).clicked() {
                        outcome = Some(Outcome::Close);
                    }
                } else if ui.add(egui::Button::new(RichText::new("Close").font(font(13.5))).min_size(vec2(0.0, 30.0))).clicked() {
                    outcome = Some(Outcome::Close);
                }
            });
        });
        if editable && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter)) {
            outcome = Some(Outcome::Save);
        }
    });
    if outcome.is_none() && modal.should_close() {
        outcome = Some(Outcome::Close);
    }
    if matches!(outcome, Some(Outcome::Save)) && d.saving {
        outcome = None;
    }
    outcome
}

/// A labelled line of the form.
fn row(ui: &mut Ui, label: &str, p: &Palette, add: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(62.0, 28.0), Sense::hover());
        ui.painter().text(pos2(r.left(), r.center().y), Align2::LEFT_CENTER, label, font(13.0), p.muted);
        add(ui);
    });
}

/// An on/off switch.
fn switch(ui: &mut Ui, on: &mut bool, p: &Palette) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(vec2(36.0, 20.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let value = *on;
    let enabled = ui.is_enabled();
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, enabled, value, "All day"));
    let t = ui.ctx().animate_bool(resp.id, value);
    ui.painter().rect_filled(rect, CornerRadius::same(10), if value { p.accent } else { p.faint });
    let x = egui::lerp((rect.left() + 10.0)..=(rect.right() - 10.0), t);
    ui.painter().circle_filled(pos2(x, rect.center().y), 7.5, p.bg);
    resp
}

/// A field look, like the text fields': their fill, a thin border, a hover tint.
fn field(ui: &Ui, rect: Rect, hovered: bool, p: &Palette) {
    ui.painter().rect_filled(rect, CornerRadius::same(6), ui.visuals().text_edit_bg_color());
    if hovered {
        ui.painter().rect_filled(rect, CornerRadius::same(6), p.hover);
    }
    ui.painter().rect_stroke(rect, CornerRadius::same(6), Stroke::new(1.0, if hovered { p.faint } else { p.border }), StrokeKind::Inside);
}

/// A date that opens a small month to pick from; true when it changed.
fn date_field(ui: &mut Ui, salt: &str, date: &mut NaiveDate, month: &mut NaiveDate, p: &Palette) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(178.0, 28.0), Sense::click());
    let text = date.format("%a, %b %-d, %Y").to_string();
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &text));
    field(ui, rect, resp.hovered(), p);
    paint_icon(ui, ICON_CALENDAR_TODAY, pos2(rect.left() + 15.0, rect.center().y), 14.0, p.muted);
    ui.painter().text(pos2(rect.left() + 28.0, rect.center().y), Align2::LEFT_CENTER, text, font(13.5), p.text);
    if resp.clicked() {
        *month = *date;
    }
    let mut changed = false;
    egui::Popup::menu(&resp).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        if let Some(day) = mini_month(ui, salt, *date, month, p) {
            changed = day != *date;
            *date = day;
            ui.close();
        }
    });
    changed
}

/// A month to pick a day from, with ‹ › to change months.
fn mini_month(ui: &mut Ui, salt: &str, selected: NaiveDate, month: &mut NaiveDate, p: &Palette) -> Option<NaiveDate> {
    let today = Local::now().date_naive();
    let cell = vec2(30.0, 28.0);
    let width = cell.x * 7.0;
    let (head, _) = ui.allocate_exact_size(vec2(width, 28.0), Sense::hover());
    ui.painter().text(pos2(head.left() + 6.0, head.center().y), Align2::LEFT_CENTER, month.format("%B %Y").to_string(), bold(13.5), p.text);
    for (k, (icon, step, tip)) in [(ICON_CHEVRON_LEFT, -1, "Previous month"), (ICON_CHEVRON_RIGHT, 1, "Next month")].into_iter().enumerate() {
        let r = Rect::from_center_size(pos2(head.right() - 40.0 + k as f32 * 26.0, head.center().y), vec2(24.0, 24.0));
        let resp = ui.interact(r, EguiId::unique(("cal-mini-step", salt, k)), Sense::click());
        if resp.hovered() {
            ui.painter().rect_filled(r, CornerRadius::same(5), p.hover);
        }
        paint_icon(ui, icon, r.center(), 18.0, if resp.hovered() { p.text } else { p.muted });
        if resp.on_hover_text(tip).clicked() {
            *month = cal::step_anchor(*month, CalendarView::Month, step);
        }
    }
    let (names, _) = ui.allocate_exact_size(vec2(width, 20.0), Sense::hover());
    for (c, name) in ["M", "T", "W", "T", "F", "S", "S"].into_iter().enumerate() {
        ui.painter().text(pos2(names.left() + (c as f32 + 0.5) * cell.x, names.center().y), Align2::CENTER_CENTER, name, font(11.0), p.faint);
    }
    let mut picked = None;
    for week in cal::month_grid(*month).chunks(7) {
        let (row, _) = ui.allocate_exact_size(vec2(width, cell.y), Sense::hover());
        for (c, day) in week.iter().enumerate() {
            let r = Rect::from_min_size(pos2(row.left() + c as f32 * cell.x, row.top()), cell);
            let resp = ui.interact(r, EguiId::unique(("cal-mini", salt, *day)), Sense::click());
            let disc = Rect::from_center_size(r.center(), vec2(26.0, 26.0));
            let on = *day == selected;
            if on {
                ui.painter().rect_filled(disc, CornerRadius::same(13), p.accent);
            } else if resp.hovered() {
                ui.painter().rect_filled(disc, CornerRadius::same(13), p.hover);
            }
            if *day == today && !on {
                ui.painter().rect_stroke(disc, CornerRadius::same(13), Stroke::new(1.5, p.danger), StrokeKind::Inside);
            }
            let color = if on {
                on_accent(p)
            } else if day.month() != month.month() {
                p.faint
            } else {
                p.text
            };
            ui.painter().text(r.center(), Align2::CENTER_CENTER, day.day().to_string(), font(12.5), color);
            if resp.clicked() {
                picked = Some(*day);
            }
        }
    }
    picked
}

/// A time typed as HH:MM.
fn time_field(ui: &mut Ui, text: &mut String, label: &str) -> Response {
    let resp = ui.add(TextEdit::singleline(text).desired_width(56.0).font(font(14.0)).align(egui::Align2::CENTER_TOP).margin(Margin::symmetric(4, 5)).char_limit(5).hint_text("HH:MM"));
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, label));
    resp
}

/// The linked page, picked from a searchable list of the workspace's pages.
fn page_field(ui: &mut Ui, d: &mut EventDialog, choices: &[PageChoice], linked: Option<&PageRef>, p: &Palette) {
    let (rect, resp) = ui.allocate_exact_size(vec2(236.0, 28.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, "Linked page"));
    field(ui, rect, resp.hovered(), p);
    let center = pos2(rect.left() + 15.0, rect.center().y);
    let (label, color) = match linked {
        Some(page) => {
            paint_page_icon(ui, page, center, 14.0, p.muted, p);
            (page.title.clone(), if page.known { p.text } else { p.muted })
        }
        None => {
            paint_icon(ui, ICON_DESCRIPTION, center, 14.0, p.faint);
            ("No page".to_owned(), p.faint)
        }
    };
    let g = one_line(ui, &[(label.as_str(), font(13.5), color)], rect.width() - 52.0);
    ui.painter().galley(pos2(rect.left() + 28.0, rect.center().y - g.size().y / 2.0), g, color);
    paint_icon(ui, ICON_EXPAND_MORE, pos2(rect.right() - 13.0, rect.center().y), 16.0, p.muted);
    let opened = resp.clicked();
    if opened {
        d.page_query.clear();
    }
    egui::Popup::menu(&resp).close_behavior(PopupCloseBehavior::CloseOnClickOutside).width(rect.width().max(280.0)).show(|ui| {
        ui.set_min_width(rect.width().max(280.0) - 12.0);
        let search = ui.add(TextEdit::singleline(&mut d.page_query).hint_text("Search pages…").desired_width(f32::INFINITY).margin(crate::ui::widgets::FIELD_MARGIN));
        if opened {
            search.request_focus();
        }
        egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
            if ui.selectable_label(d.page.is_none(), "No page").clicked() {
                d.page = None;
                ui.close();
            }
            let query = d.page_query.trim().to_lowercase();
            let mut shown = 0;
            for c in choices.iter().filter(|c| query.is_empty() || c.title.contains(&query)).take(80) {
                shown += 1;
                if ui.selectable_label(d.page == Some(c.id), &c.label).clicked() {
                    d.page = Some(c.id);
                    ui.close();
                }
            }
            if shown == 0 {
                ui.label(RichText::new("No pages match").color(p.faint));
            }
        });
    });
}

/// The colour swatches.
fn swatches(ui: &mut Ui, d: &mut EventDialog, p: &Palette) {
    ui.spacing_mut().item_spacing.x = 4.0;
    for c in EventColor::ALL {
        let (rect, resp) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click());
        let (selected, enabled) = (d.color == c, ui.is_enabled());
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, enabled, selected, c.label()));
        let (_, swatch, _) = p.event_colors(c);
        ui.painter().circle_filled(rect.center(), 8.5, swatch);
        if selected {
            ui.painter().circle_stroke(rect.center(), 11.5, Stroke::new(2.0, swatch));
        } else if resp.hovered() {
            ui.painter().circle_stroke(rect.center(), 11.5, Stroke::new(1.0, p.border));
        }
        if resp.on_hover_text(c.label()).clicked() {
            d.color = c;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 10, d).unwrap()
    }

    #[test]
    fn a_new_event_lasts_an_hour_and_keeps_its_length() {
        let mut d = EventDialog::create(day(14), NaiveTime::from_hms_opt(23, 30, 0), 1);
        assert_eq!((d.end_day, d.end_time.as_str()), (day(15), "00:30"));
        d.title = "  Late call ".into();
        let input = d.input().unwrap();
        assert_eq!(input.title, "Late call");
        assert_eq!(input.starts_at, Some(cal::local_instant(day(14), NaiveTime::from_hms_opt(23, 30, 0).unwrap(), &Local)));
        // Moving the start carries the end along.
        d.start_time = "9:15".into();
        d.carry_end();
        assert_eq!((d.start_day, d.end_day, d.end_time.as_str()), (day(14), day(14), "10:15"));
        d.start_day = day(16);
        d.carry_end();
        assert_eq!((d.end_day, d.end_time.as_str()), (day(16), "10:15"));
    }

    #[test]
    fn problems_are_explained() {
        let mut d = EventDialog::create(day(14), None, 1);
        assert_eq!(d.input().unwrap_err(), "Title is required");
        d.title = "Standup".into();
        d.end_time = "8:00".into();
        assert_eq!(d.input().unwrap_err(), "End time is before the start time");
        d.end_time = "8:7x".into();
        assert_eq!(d.input().unwrap_err(), "Enter the end time as HH:MM");
        d.all_day = true;
        d.end_day = day(13);
        assert_eq!(d.input().unwrap_err(), "End date is before the start date");
        d.end_day = day(15);
        let input = d.input().unwrap();
        assert_eq!((input.start_date, input.end_date, input.starts_at), (Some(day(14)), Some(day(15)), None));
    }

    #[test]
    fn editing_reads_the_event_in_local_time() {
        let start = cal::local_instant(day(14), NaiveTime::from_hms_opt(9, 30, 0).unwrap(), &Local);
        let e = CalendarEvent {
            id: Id::new_v4(),
            workspace_id: Id::nil(),
            title: "Standup".into(),
            all_day: false,
            starts_at: Some(start),
            ends_at: Some(start + TimeDelta::minutes(30)),
            start_date: None,
            end_date: None,
            page_id: None,
            color: EventColor::Blue,
            created_by: None,
        };
        let d = EventDialog::edit(e.clone(), 2);
        assert_eq!((d.start_day, d.start_time.as_str(), d.end_time.as_str()), (day(14), "09:30", "10:00"));
        let input = d.input().unwrap();
        assert_eq!((input.starts_at, input.ends_at, input.color), (e.starts_at, e.ends_at, EventColor::Blue));
    }
}
