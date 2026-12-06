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

/// KaTeX's faces, for typeset equations (`editor/math.rs`): Computer Modern's maths italic,
/// roman, AMS symbols, calligraphic, script and fraktur letters, and the big operators. Bundled,
/// so equations look as KaTeX draws them everywhere. SIL Open Font License, see
/// `assets/fonts/KaTeX-OFL.txt`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tex {
    Main,
    MainBold,
    MainItalic,
    MathItalic,
    MathBoldItalic,
    Ams,
    Caligraphic,
    Fraktur,
    Script,
    SansSerif,
    Typewriter,
    /// Big operators in text style (and the first size of delimiters), in display style, and
    /// delimiters up to 3 em.
    Size1,
    Size2,
    Size3,
    Size4,
}

impl Tex {
    const ALL: [Tex; 15] = [Tex::Main, Tex::MainBold, Tex::MainItalic, Tex::MathItalic, Tex::MathBoldItalic, Tex::Ams, Tex::Caligraphic, Tex::Fraktur, Tex::Script, Tex::SansSerif, Tex::Typewriter, Tex::Size1, Tex::Size2, Tex::Size3, Tex::Size4];

    /// The sizes delimiters grow through, smallest first.
    pub const SIZES: [Tex; 5] = [Tex::Main, Tex::Size1, Tex::Size2, Tex::Size3, Tex::Size4];

    fn name(self) -> &'static str {
        match self {
            Tex::Main => "tex-main",
            Tex::MainBold => "tex-main-bold",
            Tex::MainItalic => "tex-main-italic",
            Tex::MathItalic => "tex-math-italic",
            Tex::MathBoldItalic => "tex-math-bold-italic",
            Tex::Ams => "tex-ams",
            Tex::Caligraphic => "tex-caligraphic",
            Tex::Fraktur => "tex-fraktur",
            Tex::Script => "tex-script",
            Tex::SansSerif => "tex-sans-serif",
            Tex::Typewriter => "tex-typewriter",
            Tex::Size1 => "tex-size1",
            Tex::Size2 => "tex-size2",
            Tex::Size3 => "tex-size3",
            Tex::Size4 => "tex-size4",
        }
    }

    fn data(self) -> &'static [u8] {
        match self {
            Tex::Main => include_bytes!("../assets/fonts/KaTeX_Main-Regular.ttf"),
            Tex::MainBold => include_bytes!("../assets/fonts/KaTeX_Main-Bold.ttf"),
            Tex::MainItalic => include_bytes!("../assets/fonts/KaTeX_Main-Italic.ttf"),
            Tex::MathItalic => include_bytes!("../assets/fonts/KaTeX_Math-Italic.ttf"),
            Tex::MathBoldItalic => include_bytes!("../assets/fonts/KaTeX_Math-BoldItalic.ttf"),
            Tex::Ams => include_bytes!("../assets/fonts/KaTeX_AMS-Regular.ttf"),
            Tex::Caligraphic => include_bytes!("../assets/fonts/KaTeX_Caligraphic-Regular.ttf"),
            Tex::Fraktur => include_bytes!("../assets/fonts/KaTeX_Fraktur-Regular.ttf"),
            Tex::Script => include_bytes!("../assets/fonts/KaTeX_Script-Regular.ttf"),
            Tex::SansSerif => include_bytes!("../assets/fonts/KaTeX_SansSerif-Regular.ttf"),
            Tex::Typewriter => include_bytes!("../assets/fonts/KaTeX_Typewriter-Regular.ttf"),
            Tex::Size1 => include_bytes!("../assets/fonts/KaTeX_Size1-Regular.ttf"),
            Tex::Size2 => include_bytes!("../assets/fonts/KaTeX_Size2-Regular.ttf"),
            Tex::Size3 => include_bytes!("../assets/fonts/KaTeX_Size3-Regular.ttf"),
            Tex::Size4 => include_bytes!("../assets/fonts/KaTeX_Size4-Regular.ttf"),
        }
    }

    pub fn family(self) -> FontFamily {
        FontFamily::Name(self.name().into())
    }

    /// Whether its letters slant (their ink reaching past their advance is TeX's italic
    /// correction).
    pub fn italic(self) -> bool {
        matches!(self, Tex::MainItalic | Tex::MathItalic | Tex::MathBoldItalic)
    }

    /// The faces, each a family falling back on Main, then the AMS symbols, then the text fonts
    /// (Hangul in `\text{…}`).
    fn add(defs: &mut FontDefinitions, text: &[String]) {
        for t in Tex::ALL {
            defs.font_data.insert(t.name().into(), Arc::new(FontData::from_static(t.data())));
        }
        for t in Tex::ALL {
            let mut list = vec![t.name().to_owned()];
            list.extend([Tex::Main, Tex::Ams].into_iter().filter(|f| *f != t).map(|f| f.name().to_owned()));
            list.extend(text.iter().cloned());
            defs.families.insert(t.family(), list);
        }
    }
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

/// Geist, the study site's typeface, for the Sharp style (Latin; Hangul falls back to the
/// system face). SIL Open Font License, see `assets/fonts/Geist-OFL.txt`.
pub(crate) const GEIST: &[u8] = include_bytes!("../assets/fonts/Geist-Regular.ttf");
const GEIST_SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/Geist-SemiBold.ttf");

fn load(faces: &[Face]) -> Option<FontData> {
    faces.iter().find_map(|f| {
        let bytes = std::fs::read(f.path).ok()?;
        let mut data = FontData::from_owned(bytes);
        data.index = f.index;
        Some(data)
    })
}

/// The system's face with Hangul (bold or not), and its index in its collection: for PDFs that
/// name a Korean, Japanese or Chinese font without including it (`reader/pdf.rs`).
pub fn cjk_face(bold: bool) -> Option<(Vec<u8>, u32)> {
    (if bold { BOLD_FACES } else { REGULAR_FACES }).iter().find_map(|f| Some((std::fs::read(f.path).ok()?, f.index)))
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
    fonts_for(Style::Notes)
}

/// [`fonts`] for a style: the Sharp style puts Geist before the system faces.
pub fn fonts_for(style: Style) -> FontDefinitions {
    let mut defs = FontDefinitions::default();
    let regular = load(REGULAR_FACES);
    let bold_face = load(BOLD_FACES);
    let mono_face = load(MONO_FACES);

    let mut prop: Vec<String> = Vec::new();
    if style == Style::Study {
        defs.font_data.insert("ui-geist".into(), Arc::new(FontData::from_static(GEIST)));
        prop.push("ui-geist".into());
    }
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
    Tex::add(&mut defs, &prop);

    let mut bold_list: Vec<String> = Vec::new();
    if style == Style::Study {
        defs.font_data.insert("ui-geist-bold".into(), Arc::new(FontData::from_static(GEIST_SEMIBOLD)));
        bold_list.push("ui-geist-bold".into());
    }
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
    /// Light, in an e-ink reader's colours: soft grey paper and ink-black text.
    Paper,
}

/// The app's look as a whole: its own, or the study site's (Geist, neutral greys, an indigo
/// accent, rounder corners).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Style {
    #[default]
    Notes,
    Study,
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
    /// The study site's.
    Indigo,
}

impl Accent {
    pub const ALL: [Accent; 7] = [Accent::Neutral, Accent::Indigo, Accent::Blue, Accent::Violet, Accent::Green, Accent::Rose, Accent::Orange];

    pub fn label(self) -> &'static str {
        match self {
            Accent::Neutral => "Neutral",
            Accent::Blue => "Blue",
            Accent::Violet => "Violet",
            Accent::Green => "Green",
            Accent::Rose => "Rose",
            Accent::Orange => "Orange",
            Accent::Indigo => "Indigo",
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
            Accent::Indigo => {
                if dark {
                    Color32::from_rgb(141, 153, 255)
                } else {
                    Color32::from_rgb(79, 57, 246)
                }
            }
        }
    }
}

impl Style {
    pub fn label(self) -> &'static str {
        match self {
            Style::Notes => "Mute",
            Style::Study => "Sharp",
        }
    }
}

/// The colours the app paints with, beyond egui's visuals.
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub dark: bool,
    /// The e-ink paper colours ([`ThemePref::Paper`]).
    pub paper: bool,
    pub style: Style,
    pub bg: Color32,
    pub sidebar: Color32,
    /// A surface a step above the page: popups, cards, the reading bar.
    pub card: Color32,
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
    pub fn new(dark: bool, paper: bool, accent: Accent, style: Style) -> Palette {
        let accent_color = accent.color(dark);
        let selection = if accent == Accent::Neutral { Color32::from_rgb(35, 131, 226) } else { accent_color };
        let p = Palette::notes(dark, accent_color, selection);
        let p = match style {
            Style::Notes => p,
            Style::Study => p.study(),
        };
        if paper && !dark { p.paper(accent == Accent::Neutral) } else { p }
    }

    fn notes(dark: bool, accent_color: Color32, selection: Color32) -> Palette {
        if dark {
            Palette {
                dark,
                paper: false,
                style: Style::Notes,
                bg: Color32::from_rgb(25, 25, 25),
                sidebar: Color32::from_rgb(32, 32, 32),
                card: Color32::from_rgb(32, 32, 32),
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
                paper: false,
                style: Style::Notes,
                bg: Color32::WHITE,
                sidebar: Color32::from_rgb(248, 248, 247),
                card: Color32::WHITE,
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

    /// The study site's colours: neutral greys (no warm tint), near-black and near-white text,
    /// inline code in the text colour.
    fn study(self) -> Palette {
        let grey = |v: u8| Color32::from_rgb(v, v, v);
        if self.dark {
            Palette {
                style: Style::Study,
                bg: grey(10),
                sidebar: grey(16),
                card: grey(16),
                text: grey(250),
                muted: grey(171),
                faint: grey(115),
                border: grey(36),
                hover: Color32::from_white_alpha(16),
                selected: Color32::from_white_alpha(26),
                link: Accent::Indigo.color(true),
                code_bg: Color32::from_rgb(20, 20, 22),
                code_text: grey(250),
                danger: Color32::from_rgb(255, 100, 103),
                ..self
            }
        } else {
            Palette {
                style: Style::Study,
                bg: Color32::WHITE,
                sidebar: grey(250),
                card: Color32::WHITE,
                text: grey(10),
                muted: grey(99),
                faint: grey(161),
                border: grey(229),
                hover: Color32::from_black_alpha(10),
                selected: Color32::from_black_alpha(18),
                link: Accent::Indigo.color(false),
                code_bg: Color32::from_rgb(245, 245, 243),
                code_text: grey(10),
                danger: Color32::from_rgb(220, 38, 38),
                ..self
            }
        }
    }

    /// An e-ink reader's colours: soft grey paper with a touch of warmth, ink-black text, greys
    /// for the rest; selections in grey too unless an accent was picked.
    fn paper(self, neutral: bool) -> Palette {
        let tone = paper_tone;
        let ink = Color32::from_rgb(30, 30, 29);
        Palette {
            paper: true,
            bg: tone(233),
            sidebar: tone(225),
            card: tone(242),
            text: ink,
            muted: tone(98),
            faint: tone(148),
            border: tone(211),
            hover: Color32::from_black_alpha(12),
            selected: Color32::from_black_alpha(20),
            link: Color32::from_rgb(55, 65, 78),
            code_bg: tone(222),
            code_text: ink,
            danger: Color32::from_rgb(168, 52, 46),
            selection: if neutral { Color32::from_black_alpha(46) } else { self.selection },
            block_selection: if neutral { Color32::from_black_alpha(18) } else { self.block_selection },
            ..self
        }
    }

    /// A callout's colour (see `note_core::doc::CALLOUT_COLORS`): the bar and the tint of its
    /// box, as the study site draws them. A callout without one (or with an unknown one) is
    /// [`note_core::doc::CALLOUT_DEFAULT`].
    pub fn callout_color(&self, name: &str) -> Color32 {
        let (light, dark) = match name {
            "indigo" => (0x6366f1, 0xa5b4fc),
            "rose" => (0xe11d48, 0xfb7185),
            "teal" => (0x0d9488, 0x2dd4bf),
            "amber" => (0xd97706, 0xfbbf24),
            "red" => (0xdc2626, 0xf87171),
            "slate" => (0x64748b, 0x94a3b8),
            "green" => (0x16a34a, 0x4ade80),
            "violet" => (0x7c3aed, 0xc4b5fd),
            "blue" => (0x2563eb, 0x93c5fd),
            _ => return self.callout_color(note_core::doc::CALLOUT_DEFAULT),
        };
        let [_, r, g, b] = u32::to_be_bytes(if self.dark { dark } else { light });
        Color32::from_rgb(r, g, b)
    }

    /// A named text colour (see `note_core::rich::TEXT_COLORS`; the callout colours name the
    /// study site's box labels).
    pub fn text_color(&self, name: &str) -> Color32 {
        let (light, dark) = match name {
            "indigo" => ((67, 56, 202), (165, 180, 252)),
            "rose" => ((190, 18, 60), (251, 113, 133)),
            "teal" => ((15, 118, 110), (45, 212, 191)),
            "amber" => ((146, 64, 14), (251, 191, 36)),
            "slate" => ((71, 85, 105), (148, 163, 184)),
            "violet" => ((109, 40, 217), (196, 181, 253)),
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

    /// Find's shading: every match, and the one being looked at.
    pub fn find_colors(&self) -> (Color32, Color32) {
        if self.dark {
            (Color32::from_rgba_unmultiplied(234, 179, 8, 65), Color32::from_rgba_unmultiplied(249, 115, 22, 130))
        } else {
            (Color32::from_rgba_unmultiplied(253, 224, 71, 130), Color32::from_rgba_unmultiplied(251, 146, 60, 165))
        }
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
    // A character being composed is underlined rather than drawn as a selection (egui's default
    // on Windows; egui-winit already works around winit's misplaced Korean caret there).
    v.ime_composition.legacy_visuals = false;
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
    if p.style == Style::Study {
        study_visuals(&mut v, p);
    }
    if p.paper {
        paper_visuals(&mut v, p);
    }
    v
}

/// A grey of e-ink paper: a touch warm (red over green over blue), never greenish.
fn paper_tone(v: u8) -> Color32 {
    Color32::from_rgb(v, v - 1, v - 3)
}

/// Paper's surfaces: popups and fields a lighter sheet, buttons a step darker than the page.
fn paper_visuals(v: &mut Visuals, p: &Palette) {
    let tone = paper_tone;
    v.window_fill = p.card;
    v.extreme_bg_color = p.card;
    v.window_shadow.color = Color32::from_black_alpha(22);
    v.popup_shadow.color = Color32::from_black_alpha(22);
    for (w, fill) in [(&mut v.widgets.inactive, tone(222)), (&mut v.widgets.hovered, tone(213)), (&mut v.widgets.active, tone(204))] {
        w.bg_fill = fill;
        w.weak_bg_fill = fill;
    }
    v.widgets.open.weak_bg_fill = tone(213);
}

/// The study site's surfaces: neutral button greys, popovers a step above the page, and rounder
/// corners (its 10 px radius).
fn study_visuals(v: &mut Visuals, p: &Palette) {
    let grey = |v: u8| Color32::from_rgb(v, v, v);
    let (button, hovered, pressed) = if p.dark { (grey(38), grey(46), grey(56)) } else { (grey(245), grey(238), grey(229)) };
    v.window_fill = if p.dark { grey(23) } else { Color32::WHITE };
    v.extreme_bg_color = if p.dark { grey(16) } else { grey(250) };
    v.window_corner_radius = CornerRadius::same(14);
    v.menu_corner_radius = CornerRadius::same(10);
    for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = CornerRadius::same(8);
    }
    v.widgets.inactive.bg_fill = button;
    v.widgets.inactive.weak_bg_fill = button;
    v.widgets.hovered.bg_fill = hovered;
    v.widgets.hovered.weak_bg_fill = hovered;
    v.widgets.active.bg_fill = pressed;
    v.widgets.active.weak_bg_fill = pressed;
    v.widgets.open.weak_bg_fill = hovered;
}

/// Sets the fonts of a style, with the icon font: `egui_material_icons::initialize` adds it only
/// once, so fonts set again later must carry it themselves.
pub fn set_fonts(ctx: &egui::Context, style: Style) {
    let mut defs = fonts_for(style);
    let icons = egui_material_icons::font_insert();
    defs.font_data.insert(icons.name.clone(), Arc::new(icons.data));
    for f in icons.families {
        let list = defs.families.entry(f.family).or_default();
        match f.priority {
            egui::epaint::text::FontPriority::Highest => list.insert(0, icons.name.clone()),
            egui::epaint::text::FontPriority::Lowest => list.push(icons.name.clone()),
        }
    }
    ctx.set_fonts(defs);
}

/// Applies fonts, text sizes and spacing once at startup.
pub fn install(ctx: &egui::Context) {
    set_fonts(ctx, Style::Notes);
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
