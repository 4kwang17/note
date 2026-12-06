//! Syntax highlighting for the file editor (`files.rs`) that redoes only what an edit changed:
//! each line keeps the parser's state where it starts and the colours it got, so after a
//! keystroke the lines are highlighted again from the edit on, until one starts in the state it
//! had before. The themes are code blocks' (egui_extras': Solarized light, Base16 Mocha dark).
//! The first pass can run off the UI thread (the reader's), so a large file opens without a
//! pause.

use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::sync::OnceLock;

use egui::text::{ByteIndex, LayoutJob, LayoutSection, TextFormat};
use egui::{Color32, FontId};
use syntect::highlighting::{FontStyle, HighlightState, Highlighter, RangedHighlightIterator, Theme, ThemeSet};
use syntect::parsing::{ParseState, ScopeStack, SyntaxSet};
use syntect::util::LinesWithEndings;

struct Sets {
    syntaxes: SyntaxSet,
    themes: ThemeSet,
}

fn sets() -> &'static Sets {
    static SETS: OnceLock<Sets> = OnceLock::new();
    SETS.get_or_init(|| Sets { syntaxes: SyntaxSet::load_defaults_newlines(), themes: ThemeSet::load_defaults() })
}

fn theme(dark: bool) -> &'static Theme {
    &sets().themes.themes[if dark { "base16-mocha.dark" } else { "Solarized (light)" }]
}

fn hash(text: &str) -> u64 {
    let mut h = std::hash::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

/// The parser's and the highlighter's state between two lines.
type State = (ParseState, HighlightState);

struct Line {
    hash: u64,
    len: usize,
    /// The state where the line starts.
    start: State,
    /// Its colours: bytes of the line, colour, italic.
    spans: Vec<(Range<usize>, Color32, bool)>,
}

/// One file's highlighting, kept up to date as it's edited.
pub struct Highlight {
    /// Its syntax's place in the set.
    syntax: usize,
    dark: bool,
    lines: Vec<Line>,
    /// The state after the last line.
    end: Option<State>,
    /// The text last laid out (its hash), and its job.
    last: Option<(u64, LayoutJob)>,
}

/// Extensions and names without a built-in syntax of their own, mapped to a close one.
fn fallback_syntax(name: &str) -> Option<&'static str> {
    match name.trim_start_matches('.').to_lowercase().as_str() {
        "ts" | "tsx" | "jsx" | "mjs" | "cjs" => Some("js"),
        "jsonc" | "jsonl" | "ndjson" => Some("json"),
        "scss" | "sass" | "less" => Some("css"),
        "mdx" => Some("md"),
        "zsh" | "fish" | "ksh" | "csh" | "bashrc" | "bash_profile" | "zshrc" | "zprofile" | "profile" | "dockerfile" | "containerfile" | "env" | "gitignore" | "gitattributes" | "gitmodules" | "dockerignore" => Some("sh"),
        "toml" | "cfg" | "conf" | "properties" | "editorconfig" | "npmrc" => Some("ini"),
        "vue" | "svelte" | "xhtml" => Some("html"),
        "kt" | "kts" | "gradle" => Some("java"),
        "hpp" | "hxx" | "hh" | "cc" | "cxx" | "mm" => Some("cpp"),
        "ps1" | "psm1" | "cmd" => Some("bat"),
        "gnumakefile" | "justfile" => Some("Makefile"),
        "gemfile" | "rakefile" | "vagrantfile" => Some("rb"),
        _ => None,
    }
}

impl Highlight {
    /// For a file with this extension (or name, as "Makefile" or ".bashrc"), when there's a syntax
    /// for it.
    pub fn new(extension: &str, dark: bool) -> Option<Highlight> {
        let set = &sets().syntaxes;
        let find = |key: &str| set.find_syntax_by_extension(key).or_else(|| set.find_syntax_by_name(key));
        let syntax = find(extension)
            .filter(|s| s.name != "Plain Text")
            .or_else(|| fallback_syntax(extension).and_then(find))
            .filter(|s| s.name != "Plain Text")?;
        let syntax = set.syntaxes().iter().position(|s| std::ptr::eq(s, syntax))?;
        Some(Highlight { syntax, dark, lines: Vec::new(), end: None, last: None })
    }

    /// The syntax's display name ("Rust", "Markdown"…).
    pub fn name(&self) -> &'static str {
        &sets().syntaxes.syntaxes()[self.syntax].name
    }

    /// Dark or light: all of it is highlighted again when that changes.
    pub fn set_dark(&mut self, dark: bool) {
        if dark != self.dark {
            *self = Highlight { syntax: self.syntax, dark, lines: Vec::new(), end: None, last: None };
        }
    }

    /// `text` laid out in `font`, coloured, unwrapped.
    pub fn job(&mut self, text: &str, font: &FontId) -> LayoutJob {
        self.job_wrapped(text, font, f32::INFINITY)
    }

    /// `text` laid out in `font`, coloured, wrapping at `wrap_width`.
    pub fn job_wrapped(&mut self, text: &str, font: &FontId, wrap_width: f32) -> LayoutJob {
        let h = hash(text);
        if let Some((last, job)) = &self.last
            && *last == h
            && job.sections.first().is_none_or(|s| s.format.font_id == *font)
        {
            let mut job = job.clone();
            job.wrap.max_width = wrap_width;
            return job;
        }
        self.update(text);
        let mut job = LayoutJob { text: text.to_owned(), ..Default::default() };
        job.wrap.max_width = f32::INFINITY;
        let mut offset = 0;
        for line in &self.lines {
            for (range, color, italics) in &line.spans {
                let bytes = ByteIndex(offset + range.start)..ByteIndex(offset + range.end);
                // Runs of one colour make one section.
                if let Some(last) = job.sections.last_mut()
                    && last.format.color == *color
                    && last.format.italics == *italics
                    && last.byte_range.end == bytes.start
                {
                    last.byte_range.end = bytes.end;
                    continue;
                }
                job.sections.push(LayoutSection { leading_space: 0.0, byte_range: bytes, format: TextFormat { font_id: font.clone(), color: *color, italics: *italics, ..Default::default() } });
            }
            offset += line.len;
        }
        if job.sections.is_empty() {
            job.sections.push(LayoutSection { leading_space: 0.0, byte_range: ByteIndex(0)..ByteIndex(text.len()), format: TextFormat { font_id: font.clone(), color: foreground(self.dark), ..Default::default() } });
        }
        self.last = Some((h, job.clone()));
        job.wrap.max_width = wrap_width;
        job
    }

    /// Brings the lines up to date with `text`: those before the first changed line and after
    /// the last stay; the changed ones are highlighted again, and so are those after them until
    /// one starts in the state it had.
    fn update(&mut self, text: &str) {
        let sets = sets();
        let syntax = &sets.syntaxes.syntaxes()[self.syntax];
        let highlighter = Highlighter::new(theme(self.dark));
        let new: Vec<(&str, u64)> = LinesWithEndings::from(text).map(|l| (l, hash(l))).collect();
        let mut old: Vec<Option<Line>> = std::mem::take(&mut self.lines).into_iter().map(Some).collect();
        let mut old_end = self.end.take();
        let prefix = old.iter().zip(&new).take_while(|(o, n)| o.as_ref().is_some_and(|o| o.hash == n.1)).count();
        let room = old.len().min(new.len()) - prefix;
        let suffix = old.iter().rev().zip(new.iter().rev()).take(room).take_while(|(o, n)| o.as_ref().is_some_and(|o| o.hash == n.1)).count();
        let mut lines: Vec<Line> = Vec::with_capacity(new.len());
        lines.extend(old[..prefix].iter_mut().map(|o| o.take().expect("kept line")));
        let mut state: State = match old.get(prefix) {
            Some(Some(line)) => line.start.clone(),
            _ => old_end.take().unwrap_or_else(|| (ParseState::new(syntax), HighlightState::new(&highlighter, ScopeStack::new()))),
        };
        let fallback = foreground(self.dark);
        let mut synced = false;
        for (i, (line, h)) in new.iter().enumerate().skip(prefix) {
            if i >= new.len() - suffix {
                let at = i + old.len() - new.len();
                // From here on, every line starts as it did.
                if synced || old[at].as_ref().is_some_and(|o| o.start == state) {
                    synced = true;
                    lines.push(old[at].take().expect("kept line"));
                    continue;
                }
            }
            let start = state.clone();
            let ops = state.0.parse_line(line, &sets.syntaxes).unwrap_or_default();
            let mut spans: Vec<(Range<usize>, Color32, bool)> = RangedHighlightIterator::new(&mut state.1, &ops, line, &highlighter).map(|(style, _, range)| (range, Color32::from_rgb(style.foreground.r, style.foreground.g, style.foreground.b), style.font_style.contains(FontStyle::ITALIC))).collect();
            // Whatever wasn't coloured (a line it couldn't read) is shown plain.
            let covered = spans.last().map_or(0, |s| s.0.end);
            if covered < line.len() {
                spans.push((covered..line.len(), fallback, false));
            }
            lines.push(Line { hash: *h, len: line.len(), start, spans });
        }
        self.end = Some(if synced { old_end.expect("the old end, when lines were kept after the edit") } else { state });
        self.lines = lines;
    }

    /// How many lines it holds (for tests).
    #[cfg(test)]
    fn lines(&self) -> usize {
        self.lines.len()
    }
}

/// Highlights sorted, non-overlapping byte ranges `matches` in `job` without losing syntax
/// colours (`active` gets `active_bg`, the rest `match_bg`).
pub fn highlight_matches(job: &mut LayoutJob, matches: &[(usize, usize)], active: Option<usize>, match_bg: Color32, active_bg: Color32) {
    if matches.is_empty() || job.sections.is_empty() {
        return;
    }
    let old = std::mem::take(&mut job.sections);
    let mut out = Vec::with_capacity(old.len() + matches.len() * 2);
    let mut mi = 0;
    for sec in old {
        let mut cur = sec.byte_range.start.0;
        let end = sec.byte_range.end.0;
        let mut lead = sec.leading_space;
        while mi < matches.len() && matches[mi].1 <= cur {
            mi += 1;
        }
        if cur == end {
            out.push(sec);
            continue;
        }
        while mi < matches.len() && matches[mi].0 < end {
            let (ms, me) = matches[mi];
            if ms > cur {
                out.push(LayoutSection { leading_space: std::mem::take(&mut lead), byte_range: ByteIndex(cur)..ByteIndex(ms), format: sec.format.clone() });
            }
            let hs = cur.max(ms);
            let he = end.min(me);
            let mut fmt = sec.format.clone();
            fmt.background = if active == Some(mi) { active_bg } else { match_bg };
            out.push(LayoutSection { leading_space: std::mem::take(&mut lead), byte_range: ByteIndex(hs)..ByteIndex(he), format: fmt });
            cur = he;
            if me <= end {
                mi += 1;
            } else {
                break;
            }
        }
        if cur < end {
            out.push(LayoutSection { leading_space: lead, byte_range: ByteIndex(cur)..ByteIndex(end), format: sec.format });
        }
    }
    job.sections = out;
}

/// The theme's text colour.
fn foreground(dark: bool) -> Color32 {
    theme(dark).settings.foreground.map_or(if dark { Color32::WHITE } else { Color32::BLACK }, |c| Color32::from_rgb(c.r, c.g, c.b))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The colour of the section holding byte `at`.
    fn color_at(job: &LayoutJob, at: usize) -> Color32 {
        job.sections.iter().find(|s| s.byte_range.contains(&ByteIndex(at))).map(|s| s.format.color).expect("a section")
    }

    #[test]
    fn edits_highlight_as_a_fresh_pass_would() {
        let font = FontId::monospace(13.0);
        let mut text = String::from("fn main() {\n    let a = 1; // one\n    let b = \"two\";\n}\n");
        let mut kept = Highlight::new("rs", false).expect("Rust");
        let edits: &[(&str, &str)] = &[
            // Inside a line; a new line; a line removed.
            ("let a = 1", "let a = 10"),
            ("    let b", "    let c = 3;\n    let b"),
            ("    let c = 3;\n", ""),
            // A block comment opened: everything after it changes, and back when it's closed.
            ("fn main() {\n", "/* fn main() {\n"),
            ("/* fn main() {\n", "/* */ fn main() {\n"),
            ("", "// appended\n"),
        ];
        for (from, to) in edits {
            text = if from.is_empty() { format!("{text}{to}") } else { text.replacen(from, to, 1) };
            let job = kept.job(&text, &font);
            let fresh = Highlight::new("rs", false).unwrap().job(&text, &font);
            assert_eq!(job.sections.iter().map(|s| (s.byte_range.clone(), s.format.color)).collect::<Vec<_>>(), fresh.sections.iter().map(|s| (s.byte_range.clone(), s.format.color)).collect::<Vec<_>>(), "after {from:?} → {to:?}");
            assert_eq!(job.sections.last().unwrap().byte_range.end, ByteIndex(text.len()), "all of it shown");
            assert_eq!(kept.lines(), text.lines().count());
        }
        // A comment's colour differs from code's.
        let job = kept.job(&text, &font);
        let comment = text.find("// one").unwrap();
        assert_ne!(color_at(&job, comment), color_at(&job, text.find("let").unwrap()));
    }

    #[test]
    fn fallback_extensions_and_match_highlights() {
        // Plain text has no highlighting.
        assert!(Highlight::new("txt", false).is_none());
        assert!(Highlight::new("no-such-kind", false).is_none());
        for ext in ["ts", "tsx", "jsx", "scss", "mdx", "zsh", "Dockerfile", ".bashrc", "vue", "kt", "hpp", "jsonl"] {
            assert!(Highlight::new(ext, false).is_some(), "{ext} should highlight");
        }
        let mut h = Highlight::new("rs", false).unwrap();
        assert_eq!(h.name(), "Rust");
        let text = "let alpha = 1;\nlet alpha = 2;\n";
        let mut job = h.job(text, &FontId::monospace(13.0));
        let m1 = text.find("alpha").unwrap();
        let m2 = text.rfind("alpha").unwrap();
        let (bg, active) = (Color32::from_rgb(255, 240, 150), Color32::from_rgb(255, 180, 70));
        highlight_matches(&mut job, &[(m1, m1 + 5), (m2, m2 + 5)], Some(1), bg, active);
        assert_eq!(job.sections.last().unwrap().byte_range.end, ByteIndex(text.len()));
        assert_eq!(job.sections.iter().find(|s| s.byte_range.contains(&ByteIndex(m1))).unwrap().format.background, bg);
        assert_eq!(job.sections.iter().find(|s| s.byte_range.contains(&ByteIndex(m2))).unwrap().format.background, active);
        assert_eq!(job.sections.iter().find(|s| s.byte_range.contains(&ByteIndex(0))).unwrap().format.background, Color32::TRANSPARENT);
    }
}
