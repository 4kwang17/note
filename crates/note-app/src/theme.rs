//! Look and feel: fonts (with Korean coverage from the system), light/dark palettes in
//! Notion's spirit, and the accent colour.

use std::sync::Arc;

use egui::{Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, Visuals};
use serde::{Deserialize, Serialize};

/// Font family for bold text (egui has no bold flag).
pub const BOLD: &str = "bold";

pub fn bold_family() -> FontFamily {
    FontFamily::Name(BOLD.into())
}

pub fn font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, bold_family())
}

pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

/// A font face on disk: path and index inside a collection.
struct Face {
    path: &'static str,
    index: u32,
}

const REGULAR_FACES: &[Face] = &[
    Face { path: "/System/Library/Fonts/AppleSDGothicNeo.ttc", index: 0 },
    Face { path: "C:\\Windows\\Fonts\\malgun.ttf", index: 0 },
    Face { path: "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc", index: 1 },
    Face { path: "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc", index: 1 },
    Face { path: "/usr/share/fonts/truetype/nanum/NanumGothic.ttf", index: 0 },
];

const BOLD_FACES: &[Face] = &[
    Face { path: "/System/Library/Fonts/AppleSDGothicNeo.ttc", index: 6 },
    Face { path: "C:\\Windows\\Fonts\\malgunbd.ttf", index: 0 },
    Face { path: "/usr/share/fonts/opentype/noto/NotoSansCJK-Bold.ttc", index: 1 },
    Face { path: "/usr/share/fonts/noto-cjk/NotoSansCJK-Bold.ttc", index: 1 },
    Face { path: "/usr/share/fonts/truetype/nanum/NanumGothicBold.ttf", index: 0 },
];

const MONO_FACES: &[Face] = &[
    Face { path: "/System/Library/Fonts/Menlo.ttc", index: 0 },
    Face { path: "C:\\Windows\\Fonts\\consola.ttf", index: 0 },
    Face { path: "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf", index: 0 },
];

/// Maths symbols the text fonts lack (ℝ, ⟨ ⟩, ∅, ⊕…), for equations.
const MATH_FACES: &[Face] = &[
    Face { path: "/System/Library/Fonts/Supplemental/STIXTwoMath.otf", index: 0 },
    Face { path: "/System/Library/Fonts/Apple Symbols.ttf", index: 0 },
    Face { path: "C:\\Windows\\Fonts\\cambria.ttc", index: 1 },
    Face { path: "C:\\Windows\\Fonts\\seguisym.ttf", index: 0 },
    Face { path: "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", index: 0 },
];

fn load(faces: &[Face]) -> Option<FontData> {
    faces.iter().find_map(|f| {
        let bytes = std::fs::read(f.path).ok()?;
        let mut data = FontData::from_owned(bytes);
        data.index = f.index;
        Some(data)
    })
}

/// Emoji, in one colour (egui draws no colour fonts): Google's Noto Emoji, newer than
/// egui's own, with joined sequences (🧑‍💻) and flags. SIL Open Font License, see
/// `assets/fonts/NotoEmoji-OFL.txt`.
const EMOJI_FONT: &[u8] = include_bytes!("../assets/fonts/NotoEmoji.ttf");

/// Puts the emoji font after the text fonts (it has digits too) and before egui's older one.
fn add_emoji(list: &mut Vec<String>) {
    let at = list.iter().position(|f| f == "NotoEmoji-Regular").unwrap_or(list.len());
    list.insert(at, "ui-emoji".into());
}

/// egui's fonts plus system fonts with Hangul (and a bold face), maths symbols and current emoji. Falls
/// back to egui's own fonts where the system has none.
pub fn fonts() -> FontDefinitions {
    let mut defs = FontDefinitions::default();
    let regular = load(REGULAR_FACES);
    let bold_face = load(BOLD_FACES);
    let mono_face = load(MONO_FACES);

    let mut prop: Vec<String> = Vec::new();
    if let Some(data) = regular {
        defs.font_data.insert("ui-regular".into(), Arc::new(data));
        prop.push("ui-regular".into());
    }
    let fallbacks = defs.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    prop.extend(fallbacks.iter().cloned());
    defs.font_data.insert("ui-emoji".into(), Arc::new(FontData::from_static(EMOJI_FONT)));
    add_emoji(&mut prop);
    // After the emoji font: egui draws missing glyphs with the first font that has `◻`, and
    // reports a character as missing when that font is the one drawing it.
    if let Some(data) = load(MATH_FACES) {
        defs.font_data.insert("ui-math".into(), Arc::new(data));
        let at = prop.iter().position(|f| f == "ui-emoji").map_or(prop.len(), |i| i + 1);
        prop.insert(at, "ui-math".into());
    }
    defs.families.insert(FontFamily::Proportional, prop.clone());

    let mut bold_list: Vec<String> = Vec::new();
    if let Some(data) = bold_face {
        defs.font_data.insert("ui-bold".into(), Arc::new(data));
        bold_list.push("ui-bold".into());
    }
    bold_list.extend(prop.iter().cloned());
    defs.families.insert(bold_family(), bold_list);

    let mut mono_list: Vec<String> = Vec::new();
    if let Some(data) = mono_face {
        defs.font_data.insert("ui-mono".into(), Arc::new(data));
        mono_list.push("ui-mono".into());
    }
    mono_list.extend(defs.families.get(&FontFamily::Monospace).cloned().unwrap_or_default());
    add_emoji(&mut mono_list);
    // Hangul inside code.
    if defs.font_data.contains_key("ui-regular") {
        mono_list.push("ui-regular".into());
    }
    defs.families.insert(FontFamily::Monospace, mono_list);
    defs
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemePref {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Accent {
    #[default]
    Neutral,
    Blue,
    Violet,
    Green,
    Rose,
    Orange,
}

impl Accent {
    pub const ALL: [Accent; 6] = [Accent::Neutral, Accent::Blue, Accent::Violet, Accent::Green, Accent::Rose, Accent::Orange];

    pub fn label(self) -> &'static str {
        match self {
            Accent::Neutral => "Neutral",
            Accent::Blue => "Blue",
            Accent::Violet => "Violet",
            Accent::Green => "Green",
            Accent::Rose => "Rose",
            Accent::Orange => "Orange",
        }
    }

    pub fn color(self, dark: bool) -> Color32 {
        match self {
            Accent::Neutral => {
                if dark {
                    Color32::from_rgb(230, 230, 230)
                } else {
                    Color32::from_rgb(38, 38, 38)
                }
            }
            Accent::Blue => Color32::from_rgb(37, 99, 235),
            Accent::Violet => Color32::from_rgb(124, 58, 237),
            Accent::Green => Color32::from_rgb(22, 163, 74),
            Accent::Rose => Color32::from_rgb(225, 29, 72),
            Accent::Orange => Color32::from_rgb(234, 88, 12),
        }
    }
}

/// The colours the app paints with, beyond egui's visuals.
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub dark: bool,
    pub bg: Color32,
    pub sidebar: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub faint: Color32,
    pub border: Color32,
    pub hover: Color32,
    pub selected: Color32,
    pub accent: Color32,
    pub link: Color32,
    pub code_bg: Color32,
    pub code_text: Color32,
    pub danger: Color32,
    pub selection: Color32,
    pub block_selection: Color32,
    pub workout: Color32,
    pub workout_chip: Color32,
}

impl Palette {
    pub fn new(dark: bool, accent: Accent) -> Palette {
        let accent_color = accent.color(dark);
        let selection = if accent == Accent::Neutral { Color32::from_rgb(35, 131, 226) } else { accent_color };
        if dark {
            Palette {
                dark,
                bg: Color32::from_rgb(25, 25, 25),
                sidebar: Color32::from_rgb(32, 32, 32),
                text: Color32::from_rgb(222, 222, 220),
                muted: Color32::from_rgb(155, 155, 155),
                faint: Color32::from_rgb(98, 98, 98),
                border: Color32::from_rgb(47, 47, 47),
                hover: Color32::from_white_alpha(14),
                selected: Color32::from_white_alpha(22),
                accent: accent_color,
                link: Color32::from_rgb(82, 156, 202),
                code_bg: Color32::from_rgb(40, 40, 40),
                code_text: Color32::from_rgb(235, 118, 108),
                danger: Color32::from_rgb(235, 87, 87),
                selection: selection.gamma_multiply(0.45),
                block_selection: selection.gamma_multiply(0.22),
                workout: Color32::from_rgb(28, 58, 40),
                workout_chip: Color32::from_rgb(46, 139, 87),
            }
        } else {
            Palette {
                dark,
                bg: Color32::WHITE,
                sidebar: Color32::from_rgb(248, 248, 247),
                text: Color32::from_rgb(40, 40, 38),
                muted: Color32::from_rgb(120, 119, 116),
                faint: Color32::from_rgb(170, 169, 166),
                border: Color32::from_rgb(233, 233, 231),
                hover: Color32::from_black_alpha(10),
                selected: Color32::from_black_alpha(16),
                accent: accent_color,
                link: Color32::from_rgb(35, 112, 190),
                code_bg: Color32::from_rgb(242, 241, 238),
                code_text: Color32::from_rgb(201, 69, 69),
                danger: Color32::from_rgb(212, 76, 71),
                selection: selection.gamma_multiply(0.28),
                block_selection: selection.gamma_multiply(0.14),
                workout: Color32::from_rgb(226, 244, 230),
                workout_chip: Color32::from_rgb(46, 139, 87),
            }
        }
    }

    /// A named text colour (see `note_core::rich::TEXT_COLORS`).
    pub fn text_color(&self, name: &str) -> Color32 {
        let (light, dark) = match name {
            "gray" => ((120, 119, 116), (155, 155, 155)),
            "brown" => ((159, 107, 83), (186, 133, 111)),
            "orange" => ((217, 115, 13), (199, 125, 72)),
            "yellow" => ((203, 145, 47), (202, 152, 73)),
            "green" => ((68, 131, 97), (82, 158, 114)),
            "blue" => ((51, 126, 169), (55, 154, 211)),
            "purple" => ((144, 101, 176), (157, 104, 211)),
            "pink" => ((193, 76, 138), (209, 87, 150)),
            "red" => ((212, 76, 71), (223, 84, 82)),
            _ => return self.text,
        };
        let (r, g, b) = if self.dark { dark } else { light };
        Color32::from_rgb(r, g, b)
    }

    /// A named background (highlight) colour.
    pub fn highlight_color(&self, name: &str) -> Color32 {
        let (light, dark) = match name {
            "gray" => ((241, 241, 239), (47, 47, 47)),
            "brown" => ((244, 238, 238), (74, 50, 40)),
            "orange" => ((251, 236, 221), (92, 59, 35)),
            "yellow" => ((251, 243, 219), (86, 67, 40)),
            "green" => ((237, 243, 236), (36, 61, 48)),
            "blue" => ((231, 243, 248), (20, 58, 78)),
            "purple" => ((246, 243, 249), (60, 45, 73)),
            "pink" => ((250, 241, 245), (78, 44, 60)),
            "red" => ((253, 235, 236), (82, 46, 42)),
            _ => return Color32::TRANSPARENT,
        };
        let (r, g, b) = if self.dark { dark } else { light };
        Color32::from_rgb(r, g, b)
    }

    /// Chip colours of a calendar event colour: (fill, bar, text).
    pub fn event_colors(&self, color: note_core::api::EventColor) -> (Color32, Color32, Color32) {
        use note_core::api::EventColor;
        let base = match color {
            EventColor::Default => self.muted,
            EventColor::Blue => Color32::from_rgb(59, 130, 246),
            EventColor::Violet => Color32::from_rgb(139, 92, 246),
            EventColor::Green => Color32::from_rgb(34, 197, 94),
            EventColor::Rose => Color32::from_rgb(244, 63, 94),
            EventColor::Orange => Color32::from_rgb(249, 115, 22),
        };
        let fill = if color == EventColor::Default { self.code_bg } else { base.gamma_multiply(if self.dark { 0.3 } else { 0.16 }) };
        (fill, base, self.text)
    }

    /// A stable colour for a person (avatars), matching the server's cursor colours.
    pub fn person(&self, rgb: [u8; 3]) -> Color32 {
        Color32::from_rgb(rgb[0], rgb[1], rgb[2])
    }
}

/// egui visuals for a palette.
pub fn visuals(p: &Palette) -> Visuals {
    let mut v = if p.dark { Visuals::dark() } else { Visuals::light() };
    v.panel_fill = p.bg;
    v.window_fill = if p.dark { Color32::from_rgb(37, 37, 37) } else { Color32::WHITE };
    v.extreme_bg_color = if p.dark { Color32::from_rgb(30, 30, 30) } else { Color32::from_rgb(251, 251, 250) };
    v.faint_bg_color = p.sidebar;
    v.override_text_color = Some(p.text);
    v.hyperlink_color = p.link;
    v.selection.bg_fill = p.selection;
    v.selection.stroke = Stroke::new(1.0, p.accent);
    v.window_stroke = Stroke::new(1.0, p.border);
    v.window_corner_radius = CornerRadius::same(10);
    v.menu_corner_radius = CornerRadius::same(8);
    v.window_shadow.color = Color32::from_black_alpha(if p.dark { 90 } else { 28 });
    v.popup_shadow.color = Color32::from_black_alpha(if p.dark { 90 } else { 28 });
    v.text_cursor.stroke = Stroke::new(1.5, p.text);
    for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = CornerRadius::same(6);
        w.fg_stroke.color = p.text;
    }
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
    v.widgets.noninteractive.bg_fill = p.bg;
    v.widgets.inactive.bg_fill = if p.dark { Color32::from_rgb(44, 44, 44) } else { Color32::from_rgb(242, 242, 240) };
    v.widgets.inactive.weak_bg_fill = if p.dark { Color32::from_rgb(44, 44, 44) } else { Color32::from_rgb(242, 242, 240) };
    v.widgets.inactive.bg_stroke = Stroke::NONE;
    v.widgets.hovered.bg_fill = if p.dark { Color32::from_rgb(52, 52, 52) } else { Color32::from_rgb(232, 232, 230) };
    v.widgets.hovered.weak_bg_fill = v.widgets.hovered.bg_fill;
    v.widgets.hovered.bg_stroke = Stroke::NONE;
    v.widgets.active.bg_fill = if p.dark { Color32::from_rgb(60, 60, 60) } else { Color32::from_rgb(222, 222, 220) };
    v.widgets.active.weak_bg_fill = v.widgets.active.bg_fill;
    v.widgets.active.bg_stroke = Stroke::NONE;
    v.widgets.open.weak_bg_fill = v.widgets.hovered.bg_fill;
    v
}

/// Applies fonts, text sizes and spacing once at startup.
pub fn install(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    egui_material_icons::initialize(ctx);
    egui_extras::install_image_loaders(ctx);
    ctx.all_styles_mut(|style| {
        use egui::TextStyle;
        style.text_styles.insert(TextStyle::Body, font(14.0));
        style.text_styles.insert(TextStyle::Button, font(14.0));
        style.text_styles.insert(TextStyle::Small, font(12.0));
        style.text_styles.insert(TextStyle::Heading, bold(20.0));
        style.text_styles.insert(TextStyle::Monospace, mono(13.0));
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = egui::vec2(8.0, 4.0);
        style.spacing.interact_size.y = 26.0;
        style.spacing.menu_margin = egui::Margin::same(6);
        style.interaction.selectable_labels = false;
        style.url_in_tooltip = true;
    });
}
