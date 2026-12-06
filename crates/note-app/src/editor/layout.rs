//! Formatted text to an egui galley: marks become fonts, colours, underlines and
//! backgrounds; block types set the base size and style.

use std::ops::Range;
use std::sync::Arc;

use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, FontFamily, FontId, Galley, Stroke, Ui};
use note_core::doc::BlockType;
use note_core::rich::{Marks, RichText};

use crate::theme::{BOLD, Palette};

/// How a block's text looks before marks.
#[derive(Clone, Copy, Debug)]
pub struct TextStyle {
    pub size: f32,
    pub bold: bool,
    pub mono: bool,
    pub color: Color32,
    /// Checked to-dos are struck through and dimmed.
    pub strike: bool,
    pub line_height: f32,
}

impl TextStyle {
    pub fn for_block(kind: BlockType, level: u8, checked: bool, p: &Palette) -> TextStyle {
        let body = TextStyle { size: 15.5, bold: false, mono: false, color: p.text, strike: false, line_height: 1.55 };
        match kind {
            BlockType::Heading => {
                let size = match level {
                    1 => 28.0,
                    2 => 22.0,
                    _ => 18.0,
                };
                TextStyle { size, bold: true, line_height: 1.3, ..body }
            }
            BlockType::Code | BlockType::Equation | BlockType::Quiz => TextStyle { size: 13.5, mono: true, line_height: 1.5, ..body },
            BlockType::Todo if checked => TextStyle { strike: true, color: p.muted, ..body },
            BlockType::Quote => TextStyle { size: 16.0, ..body },
            _ => body,
        }
    }

    pub fn font_id(&self) -> FontId {
        FontId::new(self.size, family(self.bold, self.mono))
    }

    /// Height of one line of this text as laid out (prose uses the font's own line
    /// height so underlines and backgrounds hug the glyphs).
    pub fn row_height(&self, ui: &Ui) -> f32 {
        if self.mono {
            self.size * self.line_height
        } else {
            ui.fonts_mut(|f| f.row_height(&self.font_id()))
        }
    }
}

fn family(bold: bool, mono: bool) -> FontFamily {
    if mono {
        FontFamily::Monospace
    } else if bold {
        FontFamily::Name(BOLD.into())
    } else {
        FontFamily::Proportional
    }
}

/// The text format of a run.
pub fn format(marks: &Marks, style: &TextStyle, p: &Palette) -> TextFormat {
    let code = marks.code || marks.math;
    let size = if code && !style.mono { style.size * 0.88 } else { style.size };
    // epaint puts glyphs at the top of a taller line box (extra height goes below), which
    // would drop underlines and backgrounds under the text: prose keeps the font's own line
    // height, code blocks (no decorations) get the airier one.
    let mut f = TextFormat {
        font_id: FontId::new(size, family(style.bold || marks.bold, style.mono || code)),
        color: style.color,
        italics: marks.italic,
        line_height: if style.mono { Some(style.size * style.line_height) } else { None },
        valign: egui::Align::Center,
        ..Default::default()
    };
    if code {
        f.expand_bg = 1.0;
    }
    if code {
        f.color = if marks.math { p.text } else { p.code_text };
        f.background = p.code_bg;
    }
    if let Some(c) = &marks.color {
        f.color = p.text_color(c);
    }
    if let Some(h) = &marks.highlight {
        f.background = p.highlight_color(h);
    }
    if marks.link.is_some() {
        f.color = p.link;
        f.underline = Stroke::new(1.0, p.link.gamma_multiply(0.6));
    }
    if marks.page.is_some() {
        f.underline = Stroke::new(1.0, p.muted.gamma_multiply(0.7));
        f.font_id.family = family(true, false);
    }
    if marks.underline {
        f.underline = Stroke::new(1.0, f.color);
    }
    if marks.strike || style.strike {
        f.strikethrough = Stroke::new(1.0, f.color);
    }
    f
}

/// Lays out formatted text for a `TextEdit`.
pub fn layout(ui: &Ui, rich: &RichText, style: &TextStyle, p: &Palette, wrap_width: f32) -> Arc<Galley> {
    layout_with(ui, rich, style, p, wrap_width, false, &[])
}

/// Shades what find found (char ranges, each with whether it's the one being looked at) in a
/// job laid out a char per char of the text.
fn shade_found(job: &mut LayoutJob, found: &[(Range<usize>, bool)], p: &Palette) {
    if found.is_empty() {
        return;
    }
    let bytes: Vec<usize> = job.text.char_indices().map(|(b, _)| b).chain([job.text.len()]).collect();
    let at = |c: usize| bytes[c.min(bytes.len() - 1)];
    let ranges: Vec<(usize, usize)> = found.iter().map(|(r, _)| (at(r.start), at(r.end))).collect();
    let (all, active) = p.find_colors();
    crate::ui::highlight::highlight_matches(job, &ranges, found.iter().position(|(_, a)| *a), all, active);
}

/// [`layout`], with `math_shown` drawing inline equations as readable Unicode instead of
/// their LaTeX (for text not being edited), and what find `found` shaded. The galley keeps a
/// glyph per character, the characters that show nothing drawn at no width, so positions in it
/// are the text's.
pub fn layout_with(ui: &Ui, rich: &RichText, style: &TextStyle, p: &Palette, wrap_width: f32, math_shown: bool, found: &[(Range<usize>, bool)]) -> Arc<Galley> {
    let mut job = LayoutJob::default();
    job.wrap.max_width = wrap_width;
    job.keep_trailing_whitespace = true;
    if rich.is_empty() {
        job.append("", 0.0, format(&Marks::default(), style, p));
    }
    for seg in rich.segments() {
        if !(math_shown && seg.marks.math) {
            job.append(seg.text, 0.0, format(seg.marks, style, p));
            continue;
        }
        let shown = format(&Marks { math: false, ..seg.marks.clone() }, style, p);
        let hidden = TextFormat { font_id: FontId::new(0.01, shown.font_id.family.clone()), color: Color32::TRANSPARENT, ..shown.clone() };
        // Runs of shown and of hidden characters.
        let mut run = (String::new(), true);
        for (source, out) in seg.text.chars().zip(note_core::math::latex_by_char(seg.text)) {
            let visible = out.is_some();
            if visible != run.1 && !run.0.is_empty() {
                job.append(&std::mem::take(&mut run.0), 0.0, if run.1 { shown.clone() } else { hidden.clone() });
            }
            run.1 = visible;
            run.0.push(out.unwrap_or(source));
        }
        job.append(&run.0, 0.0, if run.1 { shown } else { hidden });
    }
    shade_found(&mut job, found, p);
    ui.fonts_mut(|f| f.layout_job(job))
}

/// Lays out code with syntax highlighting (plain text, no marks), with what find `found` shaded.
pub fn layout_code(ui: &Ui, code: &str, language: &str, style: &TextStyle, wrap_width: f32, found: &[(Range<usize>, bool)], p: &Palette) -> Arc<Galley> {
    let theme = egui_extras::syntax_highlighting::CodeTheme::from_style(ui.style());
    let lang = if language.is_empty() { "txt" } else { language };
    let mut job = egui_extras::syntax_highlighting::highlight(ui.ctx(), ui.style(), &theme, code, lang);
    job.wrap.max_width = wrap_width;
    for section in &mut job.sections {
        section.format.font_id = FontId::new(style.size, FontFamily::Monospace);
        section.format.line_height = Some(style.size * style.line_height);
    }
    if job.sections.is_empty() {
        job.append("", 0.0, TextFormat { font_id: FontId::new(style.size, FontFamily::Monospace), color: style.color, ..Default::default() });
    }
    shade_found(&mut job, found, p);
    ui.fonts_mut(|f| f.layout_job(job))
}
