//! Small shared pieces: the top bar, avatars, icon buttons, page icons.

use egui::{Align, Align2, Color32, CornerRadius, Frame, Layout, Margin, Response, Sense, Stroke, Ui, vec2};
use egui_material_icons::MaterialIcon;
use egui_material_icons::icons::*;

use crate::app::State;
use crate::theme::{Palette, font};

pub const TOP_BAR: f32 = 44.0;

/// Inside a text field, set on each: egui's own (the button padding) is lost while a single-line
/// field has the focus, which puts its text against the border.
pub const FIELD_MARGIN: Margin = Margin::symmetric(8, 4);

/// A dialog's frame: the popup look with room to breathe (a popup's own margin is a menu's).
pub fn dialog_frame(ui: &Ui) -> Frame {
    Frame::popup(ui.style()).inner_margin(Margin::same(22)).corner_radius(CornerRadius::same(12))
}

/// A frameless icon button with a tooltip.
pub fn icon_button(ui: &mut Ui, icon: MaterialIcon, tip: &str, p: &Palette) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(6), p.hover);
    }
    let color = if resp.hovered() { p.text } else { p.muted };
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, icon.codepoint, egui::FontId::new(19.0, icon.font_family()), color);
    resp.on_hover_text(tip)
}

/// A disabled-looking icon (for unavailable actions).
pub fn icon_disabled(ui: &mut Ui, icon: MaterialIcon, p: &Palette) {
    let (rect, _) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, icon.codepoint, egui::FontId::new(19.0, icon.font_family()), p.faint.gamma_multiply(0.6));
}

/// A round avatar with the person's initial.
pub fn avatar(ui: &mut Ui, name: &str, color: Color32, size: f32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    ui.painter().circle_filled(rect.center(), size / 2.0, color);
    let initial: String = name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_else(|| "?".into());
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, initial, crate::theme::bold(size * 0.48), Color32::WHITE);
    resp
}

/// People's colours (avatars, charts), all readable under white initials.
const PEOPLE: [(u8, u8, u8); 12] = [
    (229, 72, 77),
    (0, 144, 255),
    (70, 167, 88),
    (142, 78, 198),
    (247, 107, 21),
    (18, 165, 148),
    (214, 64, 159),
    (62, 99, 221),
    (196, 140, 0),
    (171, 110, 60),
    (96, 125, 139),
    (118, 140, 0),
];

/// A stable colour from a name or id, well mixed so that similar emails differ.
pub fn color_for(seed: &str) -> Color32 {
    // FNV-1a, then MurmurHash3's finaliser.
    let mut h = seed.bytes().fold(0x811c_9dc5_u32, |h, b| (h ^ b as u32).wrapping_mul(0x0100_0193));
    h ^= h >> 16;
    h = h.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 13;
    h = h.wrapping_mul(0xc2b2_ae35);
    h ^= h >> 16;
    let (r, g, b) = PEOPLE[(h % PEOPLE.len() as u32) as usize];
    Color32::from_rgb(r, g, b)
}

/// A person's colour: by when they joined the workspace, so up to twelve members never
/// share one; anyone else's from their email.
pub fn person_color(members: &[note_core::api::Member], email: &str) -> Color32 {
    let mut order: Vec<&note_core::api::Member> = members.iter().collect();
    order.sort_by(|a, b| (a.joined_at, &a.user.email).cmp(&(b.joined_at, &b.user.email)));
    match order.iter().position(|m| m.user.email == email) {
        Some(i) => {
            let (r, g, b) = PEOPLE[i % PEOPLE.len()];
            Color32::from_rgb(r, g, b)
        }
        None => color_for(email),
    }
}

/// A page icon as a label (emoji, Material Symbol, or the default page glyph).
pub fn page_icon(ui: &mut Ui, icon: Option<&str>, size: f32, p: &Palette) -> Response {
    let text = crate::editor::icon_text(icon, size);
    let color = if icon.is_none() || icon.is_some_and(|i| i.starts_with("ms:")) { p.muted } else { p.text };
    ui.add(egui::Label::new(text.color(color)).selectable(false))
}

/// The bar above every main view: sidebar and history buttons, then `content`.
pub fn top_bar(ui: &mut Ui, st: &mut State, content: impl FnOnce(&mut Ui, &mut State)) {
    let p = st.palette;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), TOP_BAR), Sense::hover());
    // The study site's header sits on a hairline.
    if p.style == crate::theme::Style::Study {
        ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, p.border));
    }
    let mut bar = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(10.0, 0.0))).layout(Layout::left_to_right(Align::Center)));
    bar.spacing_mut().item_spacing.x = 2.0;
    if !st.prefs.sidebar_open && icon_button(&mut bar, ICON_MENU, "Show sidebar  ⌘\\", &p).clicked() {
        st.prefs.sidebar_open = true;
        st.prefs.save();
    }
    if st.can_go_back() {
        if icon_button(&mut bar, ICON_ARROW_BACK, "Back  ⌘[", &p).clicked() {
            st.go_back();
        }
    } else {
        icon_disabled(&mut bar, ICON_ARROW_BACK, &p);
    }
    if st.can_go_forward() {
        if icon_button(&mut bar, ICON_ARROW_FORWARD, "Forward  ⌘]", &p).clicked() {
            st.go_forward();
        }
    } else {
        icon_disabled(&mut bar, ICON_ARROW_FORWARD, &p);
    }
    bar.add_space(6.0);
    content(&mut bar, st);
}

/// The connection state as a dot with a tooltip.
pub fn connection_dot(ui: &mut Ui, st: &State) {
    use crate::net::LiveStatus;
    let p = st.palette;
    let (color, tip) = match st.live {
        LiveStatus::Connected => (Color32::from_rgb(46, 160, 67), "Connected"),
        LiveStatus::Connecting => (Color32::from_rgb(214, 160, 0), "Reconnecting…"),
        LiveStatus::Offline => (p.danger, "Offline — changes sync when the connection is back"),
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 4.0, color);
    resp.on_hover_text(tip);
}

/// A section label in the sidebar or a list.
pub fn section_label(ui: &mut Ui, text: &str, p: &Palette) {
    ui.label(egui::RichText::new(text).size(11.5).color(p.muted).strong());
}

/// A bordered card.
pub fn card<R>(ui: &mut Ui, p: &Palette, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::same(12))
        .show(ui, add)
        .inner
}

/// A full-width primary button.
pub fn primary_button(ui: &mut Ui, text: &str, p: &Palette, enabled: bool) -> Response {
    let fill = if enabled { p.accent } else { p.faint };
    let fg = if p.accent.intensity() > 0.6 { Color32::BLACK } else { Color32::WHITE };
    ui.add_enabled(enabled, egui::Button::new(egui::RichText::new(text).color(fg).font(font(14.0))).fill(fill).min_size(vec2(ui.available_width(), 34.0)))
}

/// Focuses a dialog's main field until something in the dialog has focus. Returns whether
/// Enter was pressed in it (check before anything else requests focus: `lost_focus` is live).
pub fn dialog_field_focus(ui: &Ui, field: &Response) -> bool {
    let submitted = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    if !submitted && !field.has_focus() && ui.memory(|m| m.focused().is_none()) {
        field.request_focus();
    }
    submitted
}

#[cfg(test)]
mod tests {
    use super::*;
    use note_core::api::{Member, Role, User};

    fn member(email: &str, minute: i64) -> Member {
        let user = User { id: note_core::api::Id::new_v4(), email: email.into(), name: String::new(), avatar: None };
        Member { user, role: Role::Editor, joined_at: chrono::DateTime::from_timestamp(1_700_000_000 + minute * 60, 0).unwrap() }
    }

    #[test]
    fn members_get_distinct_colours_in_joining_order() {
        // Listed newest first, as a role or name sort might.
        let members: Vec<Member> = (0..12).map(|k| member(&format!("p{k}@example.com"), 11 - k)).collect();
        let colours: std::collections::HashSet<[u8; 4]> = members.iter().map(|m| person_color(&members, &m.user.email).to_array()).collect();
        assert_eq!(colours.len(), 12, "twelve members, twelve colours");
        assert_eq!(person_color(&members, "p11@example.com"), Color32::from_rgb(229, 72, 77), "the first to join gets the first colour");
        // Others: from the email, the same every time.
        assert_eq!(person_color(&members, "guest@example.com"), color_for("guest@example.com"));
        assert_ne!(color_for("choi@example.com"), color_for("mina@example.com"));
    }
}
