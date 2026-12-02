//! The workspace's food database: the Foods dialog (search, kcal and protein per serving;
//! editors add, edit and delete), the food form it shares with the meal form, and the meal
//! form's food picker with amounts and live totals.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{Align, Align2, CornerRadius, Frame, Galley, Key, Layout, Margin, Rect, RichText, Role, Sense, Stroke, Ui, WidgetInfo, pos2, vec2};
use egui_material_icons::icons::{ICON_ADD, ICON_CHEVRON_RIGHT, ICON_CLOSE, ICON_DELETE, ICON_EDIT, ICON_EXPAND_MORE};
use note_core::api::{Food, FoodInput, FoodUnit, Id, MealItem, Nutrients};
use note_core::health::{MealTotals, NUTRIENT_KEYS, item_from_food, meal_totals, nutrient, nutrient_label, search_foods, set_nutrient, validate_food};

use super::fields::{self, Look, caption, dialog_title, pair, parse_number};
use crate::app::State;
use crate::theme::{Palette, bold, font};
use crate::ui::{Confirm, widgets};

/// The nutrients the food form shows up front; the rest sit under "More nutrients".
const MAIN: [&str; 4] = ["kcal", "protein", "carbs", "fat"];

/// Most foods the meal search lists.
const MAX_RESULTS: usize = 8;

/// A food in a meal, with its amount as typed.
pub struct ItemRow {
    item: MealItem,
    amount: String,
}

impl ItemRow {
    pub fn new(item: MealItem) -> ItemRow {
        let amount = item.amount.to_string();
        ItemRow { item, amount }
    }

    /// The item with the typed amount (`NaN` when it isn't a number).
    pub fn item(&self) -> MealItem {
        MealItem { amount: parse_number(&self.amount).and_then(Result::ok).unwrap_or(f64::NAN), ..self.item.clone() }
    }
}

impl Hash for ItemRow {
    fn hash<H: Hasher>(&self, state: &mut H) {
        (&self.item.name, &self.item.brand, &self.amount).hash(state);
    }
}

/// What a meal's foods add up to, counting the amounts that are numbers above 0.
pub fn totals(items: &[ItemRow]) -> MealTotals {
    let items: Vec<MealItem> = items.iter().map(ItemRow::item).filter(|i| i.amount > 0.0).collect();
    meal_totals(&items)
}

/// A food as the form edits it: per-100 values as typed, in [`NUTRIENT_KEYS`] order.
pub struct FoodForm {
    /// Tells this form's replies from those of one opened later.
    token: Id,
    /// The food being changed (`None` for a new one).
    editing: Option<Id>,
    name: String,
    brand: String,
    unit: FoodUnit,
    serving: String,
    values: [String; NUTRIENT_KEYS.len()],
    more: bool,
    pub busy: bool,
    pub error: Option<String>,
    focus: bool,
}

/// What the food form asks for this frame.
pub enum FormOutcome {
    None,
    Cancel,
    Save(Box<FoodInput>),
}

impl FoodForm {
    pub fn new(name: &str) -> FoodForm {
        FoodForm {
            token: Id::new_v4(),
            editing: None,
            name: name.trim().to_owned(),
            brand: String::new(),
            unit: FoodUnit::G,
            serving: String::new(),
            values: Default::default(),
            more: false,
            busy: false,
            error: None,
            focus: true,
        }
    }

    pub fn edit(food: &Food) -> FoodForm {
        let values = NUTRIENT_KEYS.map(|k| nutrient(&food.nutrients, k).map(|v| v.to_string()).unwrap_or_default());
        let more = NUTRIENT_KEYS.iter().zip(&values).any(|(k, v)| !MAIN.contains(k) && !v.is_empty());
        FoodForm {
            editing: Some(food.id),
            name: food.name.clone(),
            brand: food.brand.clone(),
            unit: food.unit,
            serving: food.serving_amount.to_string(),
            values,
            more,
            focus: false,
            ..FoodForm::new("")
        }
    }

    /// Everything typed, to notice edits (which clear a problem shown earlier).
    fn fingerprint(&self) -> u64 {
        let mut h = DefaultHasher::new();
        (&self.name, &self.brand, self.unit, &self.serving, &self.values).hash(&mut h);
        h.finish()
    }

    /// The food as typed, checked; or the first problem.
    fn input(&self) -> Result<FoodInput, String> {
        let mut nutrients = Nutrients::default();
        let mut problem = None;
        for (key, text) in NUTRIENT_KEYS.iter().zip(&self.values) {
            match parse_number(text) {
                Some(Ok(v)) => set_nutrient(&mut nutrients, key, Some(v)),
                Some(Err(())) => {
                    problem.get_or_insert_with(|| format!("{} must be a number", nutrient_label(key)));
                }
                None if *key == "kcal" => {
                    problem.get_or_insert_with(|| format!("Enter the energy (kcal) per 100 {}", self.unit.as_str()));
                }
                None => {}
            }
        }
        let serving_amount = parse_number(&self.serving).and_then(Result::ok).unwrap_or(f64::NAN);
        let food = validate_food(&FoodInput { name: self.name.clone(), brand: self.brand.clone(), unit: self.unit, serving_amount, nutrients })?;
        problem.map_or(Ok(food), Err)
    }
}

/// The food form: name, brand, unit, serving and the nutrients per 100 g or ml.
pub fn food_form(ui: &mut Ui, form: &mut FoodForm, p: &Palette) -> FormOutcome {
    let title = if form.editing.is_some() { "Edit food" } else { "New food" };
    if dialog_title(ui, title, p) {
        return FormOutcome::Cancel;
    }
    ui.add_space(10.0);
    let before = form.fingerprint();
    fields::dialog_body(ui, ("food-form", form.token), 190.0, |ui| {
        ui.add_enabled_ui(!form.busy, |ui| food_fields(ui, form, p));
    });
    if form.fingerprint() != before {
        form.error = None;
    }
    ui.add_space(12.0);
    if let Some(err) = &form.error {
        ui.label(RichText::new(err).size(13.0).color(p.danger));
        ui.add_space(6.0);
    }
    let mut outcome = FormOutcome::None;
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let label = if form.busy { "Saving…" } else { "Save food" };
            if fields::button(ui, None, label, Look::Accent, !form.busy, p).clicked() {
                outcome = match form.input() {
                    Ok(input) => FormOutcome::Save(Box::new(input)),
                    Err(message) => {
                        form.error = Some(message);
                        FormOutcome::None
                    }
                };
            }
            if fields::button(ui, None, "Cancel", Look::Ghost, true, p).clicked() {
                outcome = FormOutcome::Cancel;
            }
        });
    });
    outcome
}

fn food_fields(ui: &mut Ui, form: &mut FoodForm, p: &Palette) {
    let focus = std::mem::take(&mut form.focus);
    pair(
        ui,
        |ui| {
            let name = fields::field(ui, "Food name", &mut form.name, "e.g. Greek yogurt", ui.available_width(), p);
            if focus && form.name.is_empty() {
                name.request_focus();
            }
        },
        |ui| {
            fields::field(ui, "Brand", &mut form.brand, "Optional", ui.available_width(), p);
        },
    );
    ui.add_space(12.0);
    let unit = form.unit;
    pair(
        ui,
        |ui| {
            caption(ui, "Unit", p);
            let units = [FoodUnit::G, FoodUnit::Ml];
            if let Some(i) = fields::chips(ui, &["g", "ml"], units.iter().position(|u| *u == form.unit), p) {
                form.unit = units[i];
            }
        },
        |ui| {
            let label = if unit == FoodUnit::G { "Serving size (g)" } else { "Serving size (ml)" };
            let serving = fields::field(ui, label, &mut form.serving, "e.g. 110", ui.available_width(), p);
            if focus && !form.name.is_empty() {
                serving.request_focus();
            }
        },
    );
    ui.add_space(16.0);
    ui.label(RichText::new(format!("Nutrients per 100 {}", form.unit.as_str())).font(bold(13.5)).color(p.text));
    ui.add_space(6.0);
    let main: Vec<usize> = (0..NUTRIENT_KEYS.len()).filter(|i| MAIN.contains(&NUTRIENT_KEYS[*i])).collect();
    let more: Vec<usize> = (0..NUTRIENT_KEYS.len()).filter(|i| !MAIN.contains(&NUTRIENT_KEYS[*i])).collect();
    nutrient_grid(ui, form, &main, p);
    ui.add_space(8.0);
    if disclosure(ui, "More nutrients", form.more, p).clicked() {
        form.more = !form.more;
    }
    if form.more {
        ui.add_space(4.0);
        nutrient_grid(ui, form, &more, p);
    }
}

/// Nutrient fields two to a row.
fn nutrient_grid(ui: &mut Ui, form: &mut FoodForm, keys: &[usize], p: &Palette) {
    for chunk in keys.chunks(2) {
        ui.columns(2, |cols| {
            for (col, &i) in cols.iter_mut().zip(chunk) {
                let key = NUTRIENT_KEYS[i];
                let width = col.available_width();
                fields::field(col, nutrient_label(key), &mut form.values[i], if key == "kcal" { "Required" } else { "" }, width, p);
            }
        });
        ui.add_space(8.0);
    }
}

/// A "▸ More nutrients" toggle.
fn disclosure(ui: &mut Ui, label: &str, open: bool, p: &Palette) -> egui::Response {
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font(13.0), p.muted);
    let (rect, resp) = ui.allocate_exact_size(vec2(galley.size().x + 30.0, 26.0), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::Button, true, open, label));
    if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(5), p.hover);
    }
    let icon = if open { ICON_EXPAND_MORE } else { ICON_CHEVRON_RIGHT };
    fields::paint_icon(ui.painter(), pos2(rect.left() + 11.0, rect.center().y), icon, 17.0, p.muted);
    let color = if resp.hovered() { p.text } else { p.muted };
    ui.painter().galley_with_override_text_color(pos2(rect.left() + 24.0, rect.center().y - galley.size().y / 2.0), galley, color);
    resp
}

/// "Name" then " · Brand" in muted text, on one line cut with "…".
fn name_and_brand(ui: &Ui, name: &str, brand: &str, size: f32, max_width: f32, p: &Palette) -> Arc<Galley> {
    let mut job = LayoutJob::default();
    job.append(name, 0.0, TextFormat::simple(font(size), p.text));
    if !brand.trim().is_empty() {
        job.append(&format!(" · {}", brand.trim()), 0.0, TextFormat::simple(font(size), p.muted));
    }
    job.wrap = TextWrapping { max_width: max_width.max(12.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    ui.painter().layout_job(job)
}

/// A per-100 value for one serving, rounded.
fn per_serving(food: &Food, per100: f64) -> i64 {
    (per100 * food.serving_amount / 100.0).round() as i64
}

/// The meal form's foods: a search over the workspace's foods (picking one adds it with a
/// serving), the chosen foods with editable amounts, and their totals. Returns a name when
/// the person asks to add it as a new food.
pub fn meal_foods(ui: &mut Ui, items: &mut Vec<ItemRow>, query: &mut String, foods: &[Food], can_create: bool, focus: bool, p: &Palette) -> Option<String> {
    let mut create = None;
    let search_id = ui.scope_id().with("food-search");
    let search = fields::text_field(ui, search_id, query, "Search foods to add…", ui.available_width(), p);
    if focus {
        search.request_focus();
    }
    let q = query.trim().to_owned();
    if !q.is_empty() {
        let matches: Vec<&Food> = search_foods(foods, &q).into_iter().take(MAX_RESULTS).collect();
        let exact = foods.iter().any(|f| f.name.trim().to_lowercase() == q.to_lowercase());
        let mut picked: Option<&Food> = None;
        ui.add_space(4.0);
        Frame::new().stroke(Stroke::new(1.0, p.border)).corner_radius(CornerRadius::same(8)).inner_margin(Margin::same(4)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            for food in &matches {
                if result_row(ui, food, p).clicked() {
                    picked = Some(food);
                }
            }
            if can_create && !exact && new_food_row(ui, &q, p).clicked() {
                create = Some(q.clone());
            }
            if matches.is_empty() && !can_create {
                ui.label(RichText::new("No foods found.").size(13.0).color(p.muted));
            }
        });
        if search.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            match matches.first() {
                Some(first) => picked = picked.or(Some(first)),
                None if can_create && !exact => create = Some(q.clone()),
                None => {}
            }
        }
        if let Some(food) = picked {
            items.push(ItemRow::new(item_from_food(food, None)));
            query.clear();
            ui.memory_mut(|m| m.request_focus(search_id));
        }
    }
    if !items.is_empty() {
        ui.add_space(8.0);
        item_rows(ui, items, p);
        let t = totals(items);
        let grams = |g: Option<i64>| g.map_or_else(|| "–".to_owned(), |g| format!("{g} g"));
        ui.add_space(4.0);
        Frame::new().fill(p.hover).corner_radius(CornerRadius::same(6)).inner_margin(Margin::symmetric(10, 6)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("Total").font(bold(13.0)).color(p.text));
                ui.add_space(4.0);
                let text = format!("{} kcal · protein {} · carbs {} · fat {}", fields::thousands(t.kcal), grams(t.protein), grams(t.carbs), grams(t.fat));
                ui.label(RichText::new(text).size(13.0).color(p.text));
            });
        });
    }
    create
}

fn result_row(ui: &mut Ui, food: &Food, p: &Palette) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, &food.name));
    if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(5), p.hover);
    }
    let serving = format!("{}{}", fields::plain_number(food.serving_amount), food.unit.as_str());
    let serving_w = ui.painter().layout_no_wrap(serving.clone(), font(12.0), p.muted).size().x;
    let name = name_and_brand(ui, &food.name, &food.brand, 14.0, rect.width() - serving_w - 30.0, p);
    ui.painter().galley(pos2(rect.left() + 8.0, rect.center().y - name.size().y / 2.0), name, p.text);
    ui.painter().text(pos2(rect.right() - 8.0, rect.center().y), Align2::RIGHT_CENTER, serving, font(12.0), p.muted);
    resp
}

fn new_food_row(ui: &mut Ui, name: &str, p: &Palette) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
    let label = format!("New food \u{201c}{name}\u{201d}");
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
    if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(5), p.hover);
    }
    fields::paint_icon(ui.painter(), pos2(rect.left() + 16.0, rect.center().y), ICON_ADD, 17.0, p.muted);
    let galley = super::elided(ui, label, font(14.0), p.text, rect.width() - 40.0);
    ui.painter().galley(pos2(rect.left() + 30.0, rect.center().y - galley.size().y / 2.0), galley, p.text);
    resp
}

/// The meal's foods: name, amount, unit, kcal for that amount, remove.
fn item_rows(ui: &mut Ui, items: &mut Vec<ItemRow>, p: &Palette) {
    let mut remove = None;
    for (i, row) in items.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let (amount_w, unit_w, kcal_w) = (76.0, 24.0, 74.0);
            let name_w = (ui.available_width() - amount_w - unit_w - kcal_w - 28.0 - 4.0 * 6.0).max(60.0);
            let (rect, _) = ui.allocate_exact_size(vec2(name_w, fields::CONTROL_H), Sense::hover());
            let name = name_and_brand(ui, &row.item.name, &row.item.brand, 14.0, name_w, p);
            let full = name.elided;
            ui.painter().galley(pos2(rect.left(), rect.center().y - name.size().y / 2.0), name, p.text);
            if full {
                ui.interact(rect, ui.scope_id().with(("item-name", i)), Sense::hover()).on_hover_text(format!("{} · {}", row.item.name, row.item.brand));
            }
            fields::text_field(ui, ui.scope_id().with(("amount", i, &row.item.name)), &mut row.amount, "0", amount_w, p);
            let (unit_rect, _) = ui.allocate_exact_size(vec2(unit_w, fields::CONTROL_H), Sense::hover());
            ui.painter().text(pos2(unit_rect.left(), unit_rect.center().y), Align2::LEFT_CENTER, row.item.unit.as_str(), font(13.0), p.muted);
            let item = row.item();
            let kcal = if item.amount > 0.0 { format!("{} kcal", fields::thousands((item.per100.kcal * item.amount / 100.0).round() as i64)) } else { "—".to_owned() };
            let (kcal_rect, _) = ui.allocate_exact_size(vec2(kcal_w, fields::CONTROL_H), Sense::hover());
            ui.painter().text(pos2(kcal_rect.right(), kcal_rect.center().y), Align2::RIGHT_CENTER, kcal, font(13.0), p.muted);
            if widgets::icon_button(ui, ICON_CLOSE, &format!("Remove {}", row.item.name), p).clicked() {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        items.remove(i);
    }
}

// ---------------------------------------------------------------------------
// The Foods dialog
// ---------------------------------------------------------------------------

/// The Foods dialog: the list, or the food form over it.
pub struct FoodsDialog {
    /// Gives each opening its own scroll position (the list starts at the top).
    token: Id,
    query: String,
    form: Option<FoodForm>,
}

impl FoodsDialog {
    pub fn new() -> FoodsDialog {
        FoodsDialog { token: Id::new_v4(), query: String::new(), form: None }
    }
}

enum Outcome {
    None,
    Close,
    Retry,
    New,
    Edit(Food),
    Delete(Food),
    Cancel,
    Save(Box<FoodInput>),
}

pub(super) fn show(ui: &mut Ui, st: &mut State) {
    let Some(mut d) = st.ui.health.foods_dialog.take() else { return };
    let p = st.palette;
    let editor = st.can_edit_workspace();
    let foods = &st.ui.health.foods;
    let loaded = st.ui.health.foods_loaded;
    let error = st.ui.health.foods_error.as_deref();
    let mut outcome = Outcome::None;
    let modal = egui::Modal::new(egui::Id::unique("health-foods")).frame(crate::ui::widgets::dialog_frame(ui)).show(ui.ctx(), |ui| {
        fields::dialog_width(ui, 520.0);
        outcome = match &mut d.form {
            Some(form) => match food_form(ui, form, &p) {
                FormOutcome::None => Outcome::None,
                FormOutcome::Cancel => Outcome::Cancel,
                FormOutcome::Save(input) => Outcome::Save(input),
            },
            None => food_list(ui, &mut d, foods, (loaded, error), editor, &p),
        };
    });
    let busy = d.form.as_ref().is_some_and(|f| f.busy);
    if matches!(outcome, Outcome::None) && modal.should_close() && !busy {
        outcome = if d.form.is_some() { Outcome::Cancel } else { Outcome::Close };
    }
    match outcome {
        Outcome::None => {}
        Outcome::Close => return,
        Outcome::Retry => {
            st.ui.health.foods_stale = true;
            st.ui.health.foods_error = None;
        }
        Outcome::New => d.form = Some(FoodForm::new(&d.query)),
        Outcome::Edit(food) => d.form = Some(FoodForm::edit(&food)),
        Outcome::Delete(food) => confirm_delete(st, food),
        Outcome::Cancel => d.form = None,
        Outcome::Save(input) => save(st, &mut d, input),
    }
    st.ui.health.foods_dialog = Some(d);
}

/// The list of foods with its search; `status` is whether they loaded and the problem if not.
fn food_list(ui: &mut Ui, d: &mut FoodsDialog, foods: &[Food], status: (bool, Option<&str>), editor: bool, p: &Palette) -> Outcome {
    let (loaded, error) = status;
    let query = &mut d.query;
    let mut outcome = Outcome::None;
    if dialog_title(ui, "Foods", p) {
        return Outcome::Close;
    }
    let hint = if editor { "Shared by everyone in this workspace — anyone who can edit may add or change foods." } else { "Shared by everyone in this workspace." };
    ui.label(RichText::new(hint).size(12.5).color(p.muted));
    ui.add_space(12.0);
    ui.horizontal(|ui| {
        let new_w = if editor { 118.0 } else { 0.0 };
        let search = fields::text_field(ui, ui.scope_id().with("foods-search"), query, "Search foods", ui.available_width() - new_w, p);
        widgets::dialog_field_focus(ui, &search);
        if editor && fields::button(ui, Some(ICON_ADD), "New food", Look::Outline, true, p).clicked() {
            outcome = Outcome::New;
        }
    });
    ui.add_space(8.0);
    let found = search_foods(foods, query);
    let chrome = (ui.ctx().content_rect().height() - 420.0).max(290.0);
    fields::dialog_body(ui, ("foods-list", d.token), chrome, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        if !loaded {
            ui.add_space(20.0);
            ui.vertical_centered(|ui| match error {
                Some(err) => {
                    ui.label(RichText::new(format!("Couldn't load the foods: {err}")).size(13.5).color(p.muted));
                    ui.add_space(8.0);
                    if fields::button(ui, None, "Try again", Look::Outline, true, p).clicked() {
                        outcome = Outcome::Retry;
                    }
                }
                None => {
                    ui.spinner();
                }
            });
            ui.add_space(20.0);
            return;
        }
        if found.is_empty() {
            ui.add_space(12.0);
            let text = if query.trim().is_empty() { "No foods yet.".to_owned() } else { format!("No foods match \u{201c}{}\u{201d}.", query.trim()) };
            ui.label(RichText::new(text).size(13.5).color(p.muted));
            ui.add_space(12.0);
        }
        for food in &found {
            if let Some(o) = food_row(ui, food, editor, p) {
                outcome = o;
            }
        }
    });
    ui.add_space(8.0);
    let count = match foods.len() {
        1 => "1 food".to_owned(),
        n => format!("{n} foods"),
    };
    ui.label(RichText::new(count).size(12.0).color(p.faint));
    outcome
}

/// One food: name and brand, then a serving with its kcal and protein; edit and delete on
/// hover for editors.
fn food_row(ui: &mut Ui, food: &Food, editor: bool, p: &Palette) -> Option<Outcome> {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, &food.name));
    let hovered = ui.rect_contains_pointer(rect);
    if hovered {
        ui.painter().rect_filled(rect, CornerRadius::same(6), p.hover);
    }
    let actions = if editor && hovered { 64.0 } else { 0.0 };
    let max_w = rect.width() - 20.0 - actions;
    let name = name_and_brand(ui, &food.name, &food.brand, 14.0, max_w, p);
    ui.painter().galley(pos2(rect.left() + 10.0, rect.top() + 6.0), name, p.text);
    let n = &food.nutrients;
    let mut detail = format!("{}{} · {} kcal", fields::plain_number(food.serving_amount), food.unit.as_str(), fields::thousands(per_serving(food, n.kcal)));
    if let Some(protein) = n.protein {
        detail.push_str(&format!(" · {} g protein", per_serving(food, protein)));
    }
    ui.painter().text(pos2(rect.left() + 10.0, rect.top() + 34.0), Align2::LEFT_CENTER, detail, font(12.5), p.muted);
    let mut outcome = None;
    if editor && hovered {
        let mut right = rect.right() - 6.0;
        for (icon, tip, delete) in [(ICON_DELETE, "Delete", true), (ICON_EDIT, "Edit", false)] {
            let r = Rect::from_center_size(pos2(right - 14.0, rect.center().y), vec2(28.0, 28.0));
            right -= 30.0;
            let b = ui.interact(r, ui.scope_id().with(("food-action", food.id, tip)), Sense::click());
            b.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("{tip} {}", food.name)));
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
                outcome = Some(if delete { Outcome::Delete(food.clone()) } else { Outcome::Edit(food.clone()) });
            }
        }
    }
    if outcome.is_none() && editor && resp.clicked() {
        outcome = Some(Outcome::Edit(food.clone()));
    }
    outcome
}

fn confirm_delete(st: &mut State, food: Food) {
    st.ui.confirm = Some(Confirm {
        title: format!("Delete \u{201c}{}\u{201d}?", food.name),
        body: "It leaves the food database; meals that used it keep their own copy.".into(),
        confirm: "Delete".into(),
        danger: true,
        action: Box::new(move |st| delete_food(st, food)),
    });
}

fn delete_food(st: &mut State, food: Food) {
    let id = food.id;
    let h = &mut st.ui.health;
    h.foods.retain(|f| f.id != id);
    h.foods_deleting.insert(id);
    let api = st.net.api.clone();
    st.net.spawn_in_order(async move { api.delete::<()>(&format!("/api/foods/{id}")).await }, move |st, res| {
        st.ui.health.foods_deleting.remove(&id);
        st.ui.health.refetch_foods_if_fetching();
        if let Err(e) = res {
            super::put_food(st, food);
            st.fail(e);
        }
    });
}

/// Saves the dialog's food form; the list comes back when the server has it.
fn save(st: &mut State, d: &mut FoodsDialog, input: Box<FoodInput>) {
    let Some(workspace) = st.workspace else { return };
    let Some(form) = &mut d.form else { return };
    form.busy = true;
    form.error = None;
    let (token, editing) = (form.token, form.editing);
    let api = st.net.api.clone();
    st.net.spawn_in_order(
        async move {
            match editing {
                Some(id) => api.patch::<_, Food>(&format!("/api/foods/{id}"), &input).await,
                None => api.post::<_, Food>(&format!("/api/workspaces/{workspace}/foods"), &input).await,
            }
        },
        move |st, res| {
            let form = st.ui.health.foods_dialog.as_mut().and_then(|d| d.form.as_mut()).filter(|f| f.token == token);
            match (res, form) {
                (Ok(food), _) => {
                    super::put_food(st, food);
                    if let Some(d) = st.ui.health.foods_dialog.as_mut().filter(|d| d.form.as_ref().is_some_and(|f| f.token == token)) {
                        d.form = None;
                    }
                }
                (Err(e), Some(form)) if e.status != 401 => {
                    form.busy = false;
                    form.error = Some(e.message);
                }
                (Err(e), _) => st.fail(e),
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use note_core::health::default_foods;

    fn chicken() -> Food {
        let input = default_foods().into_iter().next().unwrap();
        Food { id: Id::nil(), workspace_id: Id::nil(), name: input.name, brand: input.brand, unit: input.unit, serving_amount: input.serving_amount, nutrients: input.nutrients, created_by: None }
    }

    #[test]
    fn the_form_round_trips_a_food() {
        let food = chicken();
        let form = FoodForm::edit(&food);
        assert!(form.more, "the seeded chicken has more than the main nutrients");
        let input = form.input().unwrap();
        assert_eq!((input.name.as_str(), input.serving_amount, input.nutrients.clone()), ("마일드 가슴살", 110.0, food.nutrients));
    }

    #[test]
    fn the_form_reports_problems() {
        let mut form = FoodForm::new("  Tofu ");
        assert_eq!(form.input().unwrap_err(), "Enter a serving size");
        form.serving = "100".into();
        assert_eq!(form.input().unwrap_err(), "Enter the energy (kcal) per 100 g");
        form.values[0] = "76".into();
        form.values[2] = "eight".into();
        assert_eq!(form.input().unwrap_err(), "Protein (g) must be a number");
        form.values[2] = "8".into();
        let input = form.input().unwrap();
        assert_eq!((input.name.as_str(), input.nutrients.kcal, input.nutrients.protein), ("Tofu", 76.0, Some(8.0)));
    }

    #[test]
    fn totals_skip_amounts_that_are_not_numbers() {
        let chicken = chicken();
        let mut rows = vec![ItemRow::new(item_from_food(&chicken, None)), ItemRow::new(item_from_food(&chicken, None))];
        assert_eq!(totals(&rows).kcal, 221);
        rows[1].amount = "abc".into();
        assert_eq!(totals(&rows).kcal, 110);
        assert!(rows[1].item().amount.is_nan());
        assert_eq!(per_serving(&chicken, chicken.nutrients.kcal), 110);
    }
}
