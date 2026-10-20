//! Typeset LaTeX for equation blocks. The source is parsed into a small tree of math atoms,
//! laid out in two dimensions the way TeX does it (fractions stacked on the maths axis,
//! raised and shrunk scripts, radicals, limits above and below big operators, delimiters
//! grown to their contents, matrices and aligned rows) with the app's fonts, and painted
//! with galleys and vector strokes. Broken input never panics: unknown commands show their
//! name in a muted colour, missing arguments are empty.

use std::sync::Arc;

use egui::epaint::text::{FontsView, LayoutJob, TextFormat};
use egui::{Color32, FontFamily, FontId, Galley, Pos2, Rect, Response, Sense, Shape, Stroke, Ui, Vec2, pos2, vec2};

use crate::theme;

/// Lays out and paints LaTeX `source` as typeset math (display style) at font `size`;
/// returns the response of the space it took.
pub fn show(ui: &mut Ui, source: &str, size: f32, color: Color32) -> Response {
    let formula = layout(ui.ctx(), source, size);
    let (rect, response) = ui.allocate_exact_size(vec2(formula.width.max(0.0), formula.ascent + formula.descent), Sense::hover());
    if ui.is_rect_visible(rect) {
        paint(ui.painter(), rect.left_top() + vec2(0.0, formula.ascent), &formula, color);
    }
    response
}

/// The size [`show`] takes for `source` at font `size`.
pub fn measure(ctx: &egui::Context, source: &str, size: f32) -> Vec2 {
    let formula = layout(ctx, source, size);
    vec2(formula.width.max(0.0), formula.ascent + formula.descent)
}

fn layout(ctx: &egui::Context, source: &str, size: f32) -> MBox {
    let node = parse(source);
    ctx.fonts_mut(|fonts| Lay::new(fonts, size).node(&node, St::DISPLAY))
}

// ---------------------------------------------------------------------------------------
// Parsing
// ---------------------------------------------------------------------------------------

/// TeX's atom classes, which decide the spacing between neighbours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    Ord,
    Op,
    Bin,
    Rel,
    Open,
    Close,
    Punct,
    Inner,
}

/// How the characters of an atom are drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Font {
    /// Letters italic, the rest upright.
    Math,
    Roman,
    Bold,
    BoldItalic,
    DoubleStruck,
    Script,
    Fraktur,
    Mono,
    /// `\text{…}`: upright, spaces kept.
    Text,
    TextBold,
    TextItalic,
}

/// Where an operator's scripts go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Limits {
    /// Above and below in display style, at the side otherwise (`\sum`, `\lim`).
    Display,
    Always,
    /// At the side (`\int`, `\sin`).
    Never,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Accent {
    Hat,
    WideHat,
    Check,
    Bar,
    Overline,
    Underline,
    Vec,
    OverArrow,
    OverLeftArrow,
    Tilde,
    WideTilde,
    Dot,
    Ddot,
    Breve,
    Acute,
    Grave,
    Ring,
    OverBrace,
    UnderBrace,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Style {
    Display,
    Text,
    Script,
    ScriptScript,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq)]
enum Env {
    Matrix,
    Cases,
    /// Columns alternately right and left aligned (`aligned`, `align*`).
    Aligned,
    Gathered,
    Array(Vec<Align>),
}

#[derive(Clone, Debug, PartialEq)]
enum Node {
    Atom { text: String, class: Class, font: Font },
    /// An unknown `\command`, shown muted.
    Unknown(String),
    /// Horizontal space in em.
    Space(f32),
    Group(Vec<Node>),
    /// `\mathrel{…}` and friends: a group with a chosen class.
    Classed(Class, Box<Node>),
    Scripts { base: Box<Node>, sup: Option<Box<Node>>, sub: Option<Box<Node>> },
    /// A big operator (`big`, `∑`) or a named one (`lim`).
    Op { text: String, limits: Limits, big: bool },
    Frac { num: Box<Node>, den: Box<Node>, bar: bool, style: Option<Style>, delims: Option<(String, String)> },
    Sqrt { index: Option<Box<Node>>, body: Box<Node> },
    /// `\left( … \right)`; an empty string is the null delimiter `.`.
    Delimited { left: String, right: String, body: Box<Node> },
    /// `\big(` and co: a delimiter of a fixed height in em.
    BigDelim { delim: String, height: f32, class: Class },
    Accent { kind: Accent, body: Box<Node> },
    /// `\overset`, `\underset`, `\xrightarrow`.
    Stack { base: Box<Node>, over: Option<Box<Node>>, under: Option<Box<Node>> },
    Array { env: Env, rows: Vec<Vec<Node>>, left: String, right: String, style: Style },
    /// Top-level `\\`: lines stacked and centred.
    Lines(Vec<Node>),
    SetStyle(Style),
    Boxed(Box<Node>),
    Not(Box<Node>),
    Phantom(Box<Node>),
}

impl Node {
    fn group(items: Vec<Node>) -> Node {
        Node::Group(items)
    }

    fn empty() -> Node {
        Node::Group(Vec::new())
    }

    fn atom(text: impl Into<String>, class: Class, font: Font) -> Node {
        Node::Atom { text: text.into(), class, font }
    }

    /// The class this node has as an atom of a row; `None` for spaces and style changes.
    fn class(&self) -> Option<Class> {
        match self {
            Node::Atom { class, .. } | Node::Classed(class, _) | Node::BigDelim { class, .. } => Some(*class),
            Node::Space(_) | Node::SetStyle(_) => None,
            Node::Scripts { base, .. } | Node::Stack { base, .. } => Some(base.class().unwrap_or(Class::Ord)),
            Node::Not(n) | Node::Phantom(n) => n.class(),
            Node::Op { .. } => Some(Class::Op),
            Node::Frac { .. } | Node::Delimited { .. } => Some(Class::Inner),
            Node::Array { left, right, .. } if !left.is_empty() || !right.is_empty() => Some(Class::Inner),
            _ => Some(Class::Ord),
        }
    }

    /// Applies a font command (`\mathbf{…}`) to the math-font atoms inside.
    fn set_font(&mut self, font: Font) {
        match self {
            Node::Atom { font: f, .. } if *f == Font::Math => *f = font,
            Node::Group(items) | Node::Lines(items) => items.iter_mut().for_each(|n| n.set_font(font)),
            Node::Classed(_, n) | Node::Accent { body: n, .. } | Node::Boxed(n) | Node::Not(n) | Node::Phantom(n) | Node::Delimited { body: n, .. } => n.set_font(font),
            Node::Scripts { base, sup, sub } => {
                base.set_font(font);
                sup.iter_mut().chain(sub.iter_mut()).for_each(|n| n.set_font(font));
            }
            Node::Frac { num, den, .. } => {
                num.set_font(font);
                den.set_font(font);
            }
            Node::Sqrt { index, body } => {
                body.set_font(font);
                index.iter_mut().for_each(|n| n.set_font(font));
            }
            Node::Stack { base, over, under } => {
                base.set_font(font);
                over.iter_mut().chain(under.iter_mut()).for_each(|n| n.set_font(font));
            }
            Node::Array { rows, .. } => rows.iter_mut().flatten().for_each(|n| n.set_font(font)),
            _ => {}
        }
    }
}

/// Symbols beyond `note_core::math`'s table.
const EXTRA_SYMBOLS: &[(&str, &str)] = &[
    ("leqslant", "⩽"), ("geqslant", "⩾"), ("prec", "≺"), ("succ", "≻"), ("preceq", "⪯"), ("succeq", "⪰"), ("sqsubseteq", "⊑"), ("sqsupseteq", "⊒"),
    ("vdash", "⊢"), ("dashv", "⊣"), ("models", "⊨"), ("top", "⊤"), ("bot", "⊥"), ("Box", "□"), ("square", "□"), ("blacksquare", "■"), ("diamond", "⋄"),
    ("Diamond", "◇"), ("lozenge", "◊"), ("dagger", "†"), ("ddagger", "‡"), ("dag", "†"), ("ddag", "‡"), ("S", "§"), ("P", "¶"), ("checkmark", "✓"),
    ("flat", "♭"), ("sharp", "♯"), ("natural", "♮"), ("wp", "℘"), ("imath", "ı"), ("jmath", "ȷ"), ("complement", "∁"), ("mho", "℧"),
    ("smallsetminus", "∖"), ("uplus", "⊎"), ("sqcup", "⊔"), ("sqcap", "⊓"), ("amalg", "⨿"), ("odot", "⊙"), ("ominus", "⊖"), ("oslash", "⊘"),
    ("bigcirc", "◯"), ("triangleleft", "◁"), ("triangleright", "▷"), ("lhd", "⊲"), ("rhd", "⊳"), ("unlhd", "⊴"), ("unrhd", "⊵"), ("nearrow", "↗"),
    ("searrow", "↘"), ("swarrow", "↙"), ("nwarrow", "↖"), ("Uparrow", "⇑"), ("Downarrow", "⇓"), ("updownarrow", "↕"), ("Updownarrow", "⇕"),
    ("rightleftharpoons", "⇌"), ("leftrightarrows", "⇆"), ("rightleftarrows", "⇄"), ("hookrightarrow", "↪"), ("hookleftarrow", "↩"),
    ("longmapsto", "⟼"), ("Longrightarrow", "⟹"), ("Longleftarrow", "⟸"), ("Longleftrightarrow", "⟺"), ("longleftrightarrow", "⟷"),
    ("leftharpoonup", "↼"), ("rightharpoonup", "⇀"), ("lll", "⋘"), ("ggg", "⋙"), ("nleq", "≰"), ("ngeq", "≱"), ("nless", "≮"), ("ngtr", "≯"),
    ("subsetneq", "⊊"), ("supsetneq", "⊋"), ("nsubseteq", "⊈"), ("nsupseteq", "⊉"), ("asymp", "≍"), ("doteq", "≐"), ("approxeq", "≊"),
    ("backsim", "∽"), ("triangleq", "≜"), ("coloneqq", "≔"), ("eqqcolon", "≕"), ("surd", "√"), ("colon", ":"), ("vert", "|"), ("Vert", "‖"),
    ("lvert", "|"), ("rvert", "|"), ("lVert", "‖"), ("rVert", "‖"), ("lbrace", "{"), ("rbrace", "}"), ("lbrack", "["), ("rbrack", "]"),
    ("backslash", "\\"), ("cdotp", "·"), ("dotsb", "⋯"), ("dotsc", "…"), ("dotsm", "⋯"), ("dotsi", "⋯"), ("dotso", "…"), ("iddots", "⋰"),
    ("beth", "ℶ"), ("gimel", "ℷ"), ("daleth", "ℸ"), ("varkappa", "ϰ"), ("digamma", "ϝ"), ("eth", "ð"), ("hslash", "ℏ"), ("nmid", "∤"),
    ("nparallel", "∦"), ("ncong", "≇"), ("nsim", "≁"), ("varpropto", "∝"), ("measuredangle", "∡"), ("sphericalangle", "∢"), ("bigstar", "★"),
    ("clubsuit", "♣"), ("diamondsuit", "♢"), ("heartsuit", "♡"), ("spadesuit", "♠"), ("bowtie", "⋈"), ("Join", "⋈"), ("wr", "≀"), ("intercal", "⊺"),
    ("barwedge", "⊼"), ("veebar", "⊻"), ("circledast", "⊛"), ("circledcirc", "⊚"), ("boxplus", "⊞"), ("boxminus", "⊟"), ("boxtimes", "⊠"),
    ("boxdot", "⊡"), ("ltimes", "⋉"), ("rtimes", "⋊"), ("curlywedge", "⋏"), ("curlyvee", "⋎"), ("textdegree", "°"), ("pounds", "£"), ("euro", "€"),
    ("yen", "¥"), ("copyright", "©"), ("circledR", "®"), ("backprime", "‵"), ("minus", "−"), ("varepsilon", "ε"), ("epsilon", "ϵ"), ("lightning", "↯"),
    ("Finv", "Ⅎ"), ("Game", "⅁"), ("partial", "∂"), ("vdots", "⋮"), ("ddots", "⋱"), ("ldots", "…"), ("cdots", "⋯"), ("dots", "…"),
];

/// Big operators: `(name, symbol, limits)`.
const BIG_OPS: &[(&str, &str, Limits)] = &[
    ("sum", "∑", Limits::Display), ("prod", "∏", Limits::Display), ("coprod", "∐", Limits::Display), ("bigcup", "⋃", Limits::Display),
    ("bigcap", "⋂", Limits::Display), ("bigoplus", "⨁", Limits::Display), ("bigotimes", "⨂", Limits::Display), ("bigodot", "⨀", Limits::Display),
    ("biguplus", "⨄", Limits::Display), ("bigsqcup", "⨆", Limits::Display), ("bigvee", "⋁", Limits::Display), ("bigwedge", "⋀", Limits::Display),
    ("int", "∫", Limits::Never), ("iint", "∬", Limits::Never), ("iiint", "∭", Limits::Never), ("oint", "∮", Limits::Never), ("oiint", "∯", Limits::Never),
    ("oiiint", "∰", Limits::Never), ("intop", "∫", Limits::Display),
];

/// Named operators whose scripts go above and below in display style.
const LIMIT_OPS: &[(&str, &str)] = &[
    ("lim", "lim"), ("liminf", "lim inf"), ("limsup", "lim sup"), ("max", "max"), ("min", "min"), ("sup", "sup"), ("inf", "inf"), ("det", "det"),
    ("gcd", "gcd"), ("Pr", "Pr"), ("argmax", "arg max"), ("argmin", "arg min"), ("injlim", "inj lim"), ("projlim", "proj lim"),
];

/// Named operators with scripts at the side.
const FN_OPS: &[&str] = &[
    "sin", "cos", "tan", "cot", "sec", "csc", "arcsin", "arccos", "arctan", "sinh", "cosh", "tanh", "coth", "log", "ln", "lg", "exp", "ker", "dim", "deg",
    "arg", "hom", "sgn", "tg", "ctg", "cosec", "sh", "ch", "th",
];

fn symbol(name: &str) -> Option<&'static str> {
    EXTRA_SYMBOLS.iter().find(|(k, _)| *k == name).map(|(_, v)| *v).or_else(|| note_core::math::symbol(name))
}

fn class_of(c: char) -> Class {
    const BIN: &str = "+−±∓×÷·∗⋆∘•∪∩∖∧∨⊕⊗⊖⊘⊙⊎⊔⊓⨿◁▷⊲⊳⊴⊵≀⊺⊼⊻⊛⊚⊞⊟⊠⊡⋇⋉⋊⋏⋎";
    const REL: &str = "=<>≤≥≠≈∼≃≅≡∝≪≫∈∉∋⊂⊃⊆⊇⊊⊋⊈⊉⊄⊅⊥∥∣∤∦≺≻⪯⪰⊑⊒⊢⊣⊨≍≐≊∽≜≔≕≰≱≮≯≇≁≢≉⩽⩾⋘⋙⋈:";
    match c {
        _ if BIN.contains(c) => Class::Bin,
        _ if REL.contains(c) => Class::Rel,
        '\u{2190}'..='\u{21FF}' | '\u{27F0}'..='\u{27FF}' | '\u{2900}'..='\u{297F}' => Class::Rel,
        '(' | '[' | '{' | '⟨' | '⌊' | '⌈' => Class::Open,
        ')' | ']' | '}' | '⟩' | '⌋' | '⌉' | '!' | '?' => Class::Close,
        ',' | ';' => Class::Punct,
        '…' | '⋯' => Class::Inner,
        _ => Class::Ord,
    }
}

/// A node for a symbol string, classed by its first character.
fn symbol_node(text: &str) -> Option<Node> {
    let c = text.chars().next()?;
    Some(Node::atom(text, class_of(c), Font::Math))
}

/// The delimiter a `\left`, `\big` etc. names.
fn delim_name(name: &str) -> String {
    match name {
        "{" | "lbrace" => "{".into(),
        "}" | "rbrace" => "}".into(),
        "lbrack" => "[".into(),
        "rbrack" => "]".into(),
        "|" | "Vert" | "lVert" | "rVert" => "‖".into(),
        "vert" | "lvert" | "rvert" | "mid" => "|".into(),
        "langle" => "⟨".into(),
        "rangle" => "⟩".into(),
        "backslash" => "\\".into(),
        _ => symbol(name).unwrap_or("").to_owned(),
    }
}

/// A TeX dimension (`2em`, `3mu`, `5pt`) in em.
fn dimension(s: &str) -> f32 {
    let s = s.trim();
    let split = s.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(s.len());
    let value: f32 = s[..split].trim().parse().unwrap_or(0.0);
    let unit = match s[split..].trim() {
        "em" => 1.0,
        "mu" => 1.0 / 18.0,
        "ex" => 0.43,
        "pt" | "bp" => 0.1,
        "px" => 0.075,
        "mm" => 0.2845,
        "cm" => 2.845,
        "in" => 7.227,
        _ => 0.1,
    };
    (value * unit).clamp(-50.0, 50.0)
}

/// Parsing gives up past this nesting depth (rest of the input is dropped).
const MAX_DEPTH: usize = 48;

const BRACE: u8 = 1;
const BRACKET: u8 = 2;
const RIGHT: u8 = 4;
const CELL: u8 = 8;
const END: u8 = 16;

/// What ended a list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stop {
    Eof,
    Brace,
    Bracket,
    Right,
    Amp,
    Newline,
    End,
}

struct Parser {
    chars: Vec<char>,
    pos: usize,
    depth: usize,
}

/// Parses LaTeX math into a node tree. Top-level `\\` gives [`Node::Lines`], and `&` an
/// aligned array.
fn parse(source: &str) -> Node {
    let mut p = Parser { chars: source.chars().collect(), pos: 0, depth: 0 };
    let rows = p.rows(0);
    if rows.iter().any(|r| r.len() > 1) {
        return Node::Array { env: Env::Aligned, rows, left: String::new(), right: String::new(), style: Style::Display };
    }
    let mut lines: Vec<Node> = rows.into_iter().filter_map(|mut r| r.pop()).collect();
    match lines.pop() {
        Some(Node::Group(mut items)) if lines.is_empty() && items.len() == 1 => items.pop().unwrap_or_else(Node::empty),
        Some(line) if lines.is_empty() => line,
        Some(line) => {
            lines.push(line);
            Node::Lines(lines)
        }
        None => Node::empty(),
    }
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn skip_spaces(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.pos += 1;
        }
    }

    /// The name of the command whose `\` is at `pos`, without consuming it.
    fn peek_name(&self) -> String {
        let start = self.pos + 1;
        let mut end = start;
        while self.chars.get(end).is_some_and(|c| c.is_ascii_alphabetic()) {
            end += 1;
        }
        if end == start {
            return self.chars.get(start).map(|c| c.to_string()).unwrap_or_default();
        }
        self.chars[start..end].iter().collect()
    }

    /// Consumes a command (`\` at `pos`) and returns its name.
    fn take_name(&mut self) -> String {
        let name = self.peek_name();
        self.pos += 1 + name.chars().count();
        name
    }

    /// Cells separated by `&` and rows by `\\`, up to `\end{…}` (with `END`) or the end.
    fn rows(&mut self, end: u8) -> Vec<Vec<Node>> {
        let mut rows = Vec::new();
        let mut row = Vec::new();
        loop {
            let (items, stop) = self.list(CELL | end);
            row.push(Node::group(items));
            match stop {
                Stop::Amp => self.pos += 1,
                Stop::Newline => {
                    self.take_name();
                    // `\\[4pt]`
                    self.skip_spaces();
                    if self.peek() == Some('[') {
                        while let Some(c) = self.peek() {
                            self.pos += 1;
                            if c == ']' {
                                break;
                            }
                        }
                    }
                    rows.push(std::mem::take(&mut row));
                }
                Stop::End => {
                    self.take_name();
                    self.text_arg();
                    break;
                }
                _ => break,
            }
        }
        rows.push(row);
        // A trailing `\\` leaves an empty last row.
        if rows.len() > 1 && rows.last().is_some_and(|r| r.len() == 1 && r[0] == Node::empty()) {
            rows.pop();
        }
        rows
    }

    /// Atoms up to one of the `stops` (left unconsumed) or the end.
    fn list(&mut self, stops: u8) -> (Vec<Node>, Stop) {
        if self.depth > MAX_DEPTH {
            self.pos = self.chars.len();
            return (Vec::new(), Stop::Eof);
        }
        self.depth += 1;
        let mut items: Vec<Node> = Vec::new();
        // `\over` and co split the list into a fraction.
        let mut infix: Option<(usize, String)> = None;
        // `{\bf x}`-style font switches: from this item on.
        let mut switches: Vec<(usize, Font)> = Vec::new();
        let stop = loop {
            self.skip_spaces();
            let Some(c) = self.peek() else { break Stop::Eof };
            match c {
                '}' => {
                    if stops & BRACE != 0 {
                        break Stop::Brace;
                    }
                    self.pos += 1;
                }
                ']' if stops & BRACKET != 0 => break Stop::Bracket,
                '&' => {
                    if stops & CELL != 0 {
                        break Stop::Amp;
                    }
                    self.pos += 1;
                }
                '%' => {
                    while self.peek().is_some_and(|c| c != '\n') {
                        self.pos += 1;
                    }
                }
                '^' | '_' => {
                    self.pos += 1;
                    let arg = self.argument(stops);
                    attach(&mut items, c == '^', arg);
                }
                '\'' => {
                    let mut n = 0;
                    while self.peek() == Some('\'') {
                        self.pos += 1;
                        n += 1;
                    }
                    let primes = match n {
                        1 => "′".to_owned(),
                        2 => "″".to_owned(),
                        3 => "‴".to_owned(),
                        _ => "′".repeat(n),
                    };
                    items.push(Node::atom(primes, Class::Ord, Font::Roman));
                }
                '{' => items.push(self.group(stops)),
                '\\' => {
                    let name = self.peek_name();
                    match name.as_str() {
                        "\\" | "cr" | "newline" => {
                            if stops & CELL != 0 {
                                break Stop::Newline;
                            }
                            self.take_name();
                        }
                        "right" => {
                            if stops & RIGHT != 0 {
                                break Stop::Right;
                            }
                            self.take_name();
                            let d = self.delimiter();
                            if !d.is_empty() {
                                items.push(Node::atom(d, Class::Close, Font::Roman));
                            }
                        }
                        "end" => {
                            if stops & END != 0 {
                                break Stop::End;
                            }
                            self.take_name();
                            self.text_arg();
                        }
                        "over" | "choose" | "atop" | "brack" | "brace" => {
                            self.take_name();
                            infix = Some((items.len(), name));
                        }
                        "limits" | "nolimits" | "displaylimits" => {
                            self.take_name();
                            if let Some(Node::Op { limits, .. }) = items.last_mut() {
                                *limits = match name.as_str() {
                                    "limits" => Limits::Always,
                                    "nolimits" => Limits::Never,
                                    _ => Limits::Display,
                                };
                            }
                        }
                        "rm" | "bf" | "it" | "cal" | "tt" | "sf" | "mit" => {
                            self.take_name();
                            let font = match name.as_str() {
                                "rm" | "sf" => Font::Roman,
                                "bf" => Font::Bold,
                                "cal" => Font::Script,
                                "tt" => Font::Mono,
                                _ => Font::Math,
                            };
                            switches.push((items.len(), font));
                        }
                        _ => {
                            self.take_name();
                            if let Some(node) = self.command(&name, stops) {
                                items.push(node);
                            }
                        }
                    }
                }
                _ => {
                    self.pos += 1;
                    if let Some(node) = char_node(c) {
                        items.push(node);
                    }
                }
            }
        };
        for (at, font) in switches {
            items.iter_mut().skip(at).for_each(|n| n.set_font(font));
        }
        if let Some((at, kind)) = infix {
            let den = items.split_off(at.min(items.len()));
            let delims = match kind.as_str() {
                "choose" => Some(("(".to_owned(), ")".to_owned())),
                "brack" => Some(("[".to_owned(), "]".to_owned())),
                "brace" => Some(("{".to_owned(), "}".to_owned())),
                _ => None,
            };
            items = vec![Node::Frac { num: Box::new(Node::group(items)), den: Box::new(Node::group(den)), bar: kind == "over", style: None, delims }];
        }
        self.depth -= 1;
        (items, stop)
    }

    /// A `{…}` group (the `{` at `pos`).
    fn group(&mut self, stops: u8) -> Node {
        self.pos += 1;
        let (items, stop) = self.list(BRACE | (stops & (RIGHT | END)));
        if stop == Stop::Brace {
            self.pos += 1;
        }
        Node::group(items)
    }

    /// One argument: a group, a command or a character; empty when there is none.
    fn argument(&mut self, stops: u8) -> Node {
        self.skip_spaces();
        match self.peek() {
            Some('{') => self.group(stops),
            Some('\\') => {
                let name = self.peek_name();
                if name.is_empty() || matches!(name.as_str(), "\\" | "right" | "end" | "over" | "choose" | "atop" | "cr") || self.depth > MAX_DEPTH {
                    return Node::empty();
                }
                self.take_name();
                self.depth += 1;
                let node = self.command(&name, stops);
                self.depth -= 1;
                node.unwrap_or_else(Node::empty)
            }
            Some('}' | '&' | '^' | '_') | None => Node::empty(),
            Some(']') if stops & BRACKET != 0 => Node::empty(),
            Some(c) => {
                self.pos += 1;
                char_node(c).unwrap_or_else(Node::empty)
            }
        }
    }

    /// The raw text of an argument (`\text{…}`, environment names, colours).
    fn text_arg(&mut self) -> String {
        self.skip_spaces();
        match self.peek() {
            Some('{') => {
                self.pos += 1;
                let mut out = String::new();
                let mut depth = 0usize;
                while let Some(c) = self.peek() {
                    match c {
                        '{' => {
                            self.pos += 1;
                            depth += 1;
                        }
                        '}' => {
                            self.pos += 1;
                            if depth == 0 {
                                break;
                            }
                            depth -= 1;
                        }
                        '\\' => {
                            let name = self.take_name();
                            out.push_str(&text_escape(&name));
                        }
                        '$' => self.pos += 1,
                        '~' => {
                            self.pos += 1;
                            out.push('\u{a0}');
                        }
                        _ => {
                            self.pos += 1;
                            out.push(c);
                        }
                    }
                }
                out
            }
            Some('\\') => {
                let name = self.take_name();
                text_escape(&name)
            }
            Some('}') | None => String::new(),
            Some(c) => {
                self.pos += 1;
                c.to_string()
            }
        }
    }

    /// An optional `[…]` argument as a node.
    fn optional(&mut self, stops: u8) -> Option<Node> {
        self.skip_spaces();
        if self.peek() != Some('[') {
            return None;
        }
        self.pos += 1;
        let (items, stop) = self.list(BRACKET | (stops & (RIGHT | END)));
        if stop == Stop::Bracket {
            self.pos += 1;
        }
        Some(Node::group(items))
    }

    /// The delimiter after `\left`, `\right`, `\big` etc.; empty for `.` or none.
    fn delimiter(&mut self) -> String {
        self.skip_spaces();
        match self.peek() {
            Some('\\') => {
                let name = self.peek_name();
                if matches!(name.as_str(), "\\" | "right" | "end") {
                    return String::new();
                }
                self.take_name();
                delim_name(&name)
            }
            Some('}' | '&' | '^' | '_') | None => String::new(),
            Some(c) => {
                self.pos += 1;
                match c {
                    '.' => String::new(),
                    '<' => "⟨".into(),
                    '>' => "⟩".into(),
                    _ => c.to_string(),
                }
            }
        }
    }

    fn accent(&mut self, kind: Accent, stops: u8) -> Option<Node> {
        Some(Node::Accent { kind, body: Box::new(self.argument(stops)) })
    }

    fn font(&mut self, font: Font, stops: u8) -> Option<Node> {
        let mut arg = self.argument(stops);
        arg.set_font(font);
        Some(arg)
    }

    /// A command after its name was consumed.
    fn command(&mut self, name: &str, stops: u8) -> Option<Node> {
        let space = |em: f32| Some(Node::Space(em));
        match name {
            "" => None,
            "frac" | "dfrac" | "tfrac" | "cfrac" | "binom" | "dbinom" | "tbinom" => {
                let num = self.argument(stops);
                let den = self.argument(stops);
                let style = match name {
                    "dfrac" | "cfrac" | "dbinom" => Some(Style::Display),
                    "tfrac" | "tbinom" => Some(Style::Text),
                    _ => None,
                };
                let binom = name.ends_with("binom");
                Some(Node::Frac { num: Box::new(num), den: Box::new(den), bar: !binom, style, delims: binom.then(|| ("(".to_owned(), ")".to_owned())) })
            }
            "sqrt" => {
                let index = self.optional(stops).map(Box::new);
                let body = self.argument(stops);
                Some(Node::Sqrt { index, body: Box::new(body) })
            }
            "left" => {
                let left = self.delimiter();
                let (items, stop) = self.list((stops & !BRACKET) | RIGHT);
                let right = if stop == Stop::Right {
                    self.take_name();
                    self.delimiter()
                } else {
                    String::new()
                };
                Some(Node::Delimited { left, right, body: Box::new(Node::group(items)) })
            }
            "middle" => {
                let d = self.delimiter();
                symbol_node(&d).map(|n| Node::Classed(Class::Rel, Box::new(n)))
            }
            "big" | "Big" | "bigg" | "Bigg" | "bigl" | "Bigl" | "biggl" | "Biggl" | "bigr" | "Bigr" | "biggr" | "Biggr" | "bigm" | "Bigm" | "biggm" | "Biggm" => {
                let delim = self.delimiter();
                let height = match name.trim_end_matches(['l', 'r', 'm']) {
                    "big" => 1.2,
                    "Big" => 1.8,
                    "bigg" => 2.4,
                    _ => 3.0,
                };
                let class = match name.chars().last() {
                    Some('l') => Class::Open,
                    Some('r') => Class::Close,
                    Some('m') => Class::Rel,
                    _ => delim.chars().next().map(class_of).unwrap_or(Class::Ord),
                };
                Some(Node::BigDelim { delim, height, class })
            }
            "begin" => {
                let env = self.text_arg();
                Some(self.env(env.trim()))
            }
            "text" | "textrm" | "textnormal" | "textup" | "textsf" | "mbox" | "hbox" | "textmd" => Some(Node::atom(self.text_arg(), Class::Ord, Font::Text)),
            "textbf" => Some(Node::atom(self.text_arg(), Class::Ord, Font::TextBold)),
            "textit" | "emph" | "textsl" => Some(Node::atom(self.text_arg(), Class::Ord, Font::TextItalic)),
            "texttt" => Some(Node::atom(self.text_arg(), Class::Ord, Font::Mono)),
            "operatorname" | "operatornamewithlimits" => {
                let star = self.peek() == Some('*');
                if star {
                    self.pos += 1;
                }
                let text = self.text_arg();
                Some(Node::Op { text, limits: if star || name == "operatornamewithlimits" { Limits::Display } else { Limits::Never }, big: false })
            }
            "mathop" => {
                let text = self.text_arg();
                Some(Node::Op { text, limits: Limits::Display, big: false })
            }
            "mathrm" | "mathup" | "mathsf" | "mathsfit" => self.font(Font::Roman, stops),
            "mathbf" | "bold" => self.font(Font::Bold, stops),
            "boldsymbol" | "bm" | "pmb" => self.font(Font::BoldItalic, stops),
            "mathit" | "mathnormal" => self.font(Font::Math, stops),
            "mathbb" | "Bbb" => self.font(Font::DoubleStruck, stops),
            "mathcal" | "mathscr" => self.font(Font::Script, stops),
            "mathfrak" | "frak" => self.font(Font::Fraktur, stops),
            "mathtt" => self.font(Font::Mono, stops),
            "mathord" | "mathopen" | "mathclose" | "mathbin" | "mathrel" | "mathpunct" | "mathinner" => {
                let class = match name {
                    "mathopen" => Class::Open,
                    "mathclose" => Class::Close,
                    "mathbin" => Class::Bin,
                    "mathrel" => Class::Rel,
                    "mathpunct" => Class::Punct,
                    "mathinner" => Class::Inner,
                    _ => Class::Ord,
                };
                Some(Node::Classed(class, Box::new(self.argument(stops))))
            }
            "hat" => self.accent(Accent::Hat, stops),
            "widehat" => self.accent(Accent::WideHat, stops),
            "check" | "widecheck" => self.accent(Accent::Check, stops),
            "bar" => self.accent(Accent::Bar, stops),
            "overline" => self.accent(Accent::Overline, stops),
            "underline" => self.accent(Accent::Underline, stops),
            "vec" => self.accent(Accent::Vec, stops),
            "overrightarrow" | "overarrow" => self.accent(Accent::OverArrow, stops),
            "overleftarrow" => self.accent(Accent::OverLeftArrow, stops),
            "tilde" => self.accent(Accent::Tilde, stops),
            "widetilde" => self.accent(Accent::WideTilde, stops),
            "dot" => self.accent(Accent::Dot, stops),
            "ddot" => self.accent(Accent::Ddot, stops),
            "breve" => self.accent(Accent::Breve, stops),
            "acute" => self.accent(Accent::Acute, stops),
            "grave" => self.accent(Accent::Grave, stops),
            "mathring" => self.accent(Accent::Ring, stops),
            "overbrace" => self.accent(Accent::OverBrace, stops),
            "underbrace" => self.accent(Accent::UnderBrace, stops),
            "overset" | "stackrel" | "underset" => {
                let script = self.argument(stops);
                let base = self.argument(stops);
                let (over, under) = if name == "underset" { (None, Some(Box::new(script))) } else { (Some(Box::new(script)), None) };
                Some(Node::Stack { base: Box::new(base), over, under })
            }
            "xrightarrow" | "xleftarrow" | "xRightarrow" | "xLeftarrow" | "xleftrightarrow" | "xmapsto" => {
                let under = self.optional(stops).map(Box::new);
                let over = Some(Box::new(self.argument(stops)));
                let arrow = match name {
                    "xleftarrow" => "⟵",
                    "xRightarrow" => "⟹",
                    "xLeftarrow" => "⟸",
                    "xleftrightarrow" => "⟷",
                    "xmapsto" => "⟼",
                    _ => "⟶",
                };
                Some(Node::Stack { base: Box::new(Node::atom(arrow, Class::Rel, Font::Roman)), over, under })
            }
            "displaystyle" => Some(Node::SetStyle(Style::Display)),
            "textstyle" => Some(Node::SetStyle(Style::Text)),
            "scriptstyle" => Some(Node::SetStyle(Style::Script)),
            "scriptscriptstyle" => Some(Node::SetStyle(Style::ScriptScript)),
            "," | "thinspace" => space(3.0 / 18.0),
            ":" | ">" | "medspace" => space(4.0 / 18.0),
            ";" | "thickspace" => space(5.0 / 18.0),
            "!" | "negthinspace" => space(-3.0 / 18.0),
            "negmedspace" => space(-4.0 / 18.0),
            "negthickspace" => space(-5.0 / 18.0),
            "quad" => space(1.0),
            "qquad" => space(2.0),
            "enspace" => space(0.5),
            " " | "space" | "nobreakspace" | "\t" | "\n" => space(0.333),
            "hspace" | "mspace" => {
                if self.peek() == Some('*') {
                    self.pos += 1;
                }
                space(dimension(&self.text_arg()))
            }
            "kern" | "mkern" | "hskip" | "mskip" => {
                self.skip_spaces();
                let start = self.pos;
                while self.peek().is_some_and(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | ' ')) {
                    self.pos += 1;
                }
                let mut unit = 0;
                while unit < 2 && self.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
                    self.pos += 1;
                    unit += 1;
                }
                space(dimension(&self.chars[start..self.pos].iter().collect::<String>()))
            }
            "not" => {
                let arg = self.argument(stops);
                if let Node::Atom { text, .. } = &arg {
                    let negated = match text.as_str() {
                        "=" => Some("≠"),
                        "∈" => Some("∉"),
                        "<" => Some("≮"),
                        ">" => Some("≯"),
                        "≤" => Some("≰"),
                        "≥" => Some("≱"),
                        "⊂" => Some("⊄"),
                        "⊃" => Some("⊅"),
                        "⊆" => Some("⊈"),
                        "⊇" => Some("⊉"),
                        "≡" => Some("≢"),
                        "∼" => Some("≁"),
                        "≈" => Some("≉"),
                        "≅" => Some("≇"),
                        "∃" => Some("∄"),
                        "∣" | "|" => Some("∤"),
                        _ => None,
                    };
                    if let Some(n) = negated {
                        return symbol_node(n);
                    }
                }
                Some(Node::Not(Box::new(arg)))
            }
            "boxed" | "fbox" | "framebox" => Some(Node::Boxed(Box::new(self.argument(stops)))),
            "phantom" | "hphantom" | "vphantom" => Some(Node::Phantom(Box::new(self.argument(stops)))),
            "mathstrut" | "strut" => Some(Node::Phantom(Box::new(Node::atom("(", Class::Ord, Font::Roman)))),
            "color" => {
                self.text_arg();
                None
            }
            "textcolor" | "colorbox" => {
                self.text_arg();
                Some(self.argument(stops))
            }
            "label" | "tag" | "tag*" | "eqref" | "ref" => {
                self.text_arg();
                None
            }
            "hline" | "hdashline" | "nonumber" | "notag" | "allowbreak" | "displaybreak" | "relax" | "protect" => None,
            "bmod" => Some(Node::atom("mod", Class::Bin, Font::Text)),
            "mod" => Some(Node::group(vec![Node::Space(0.5), Node::atom("mod", Class::Ord, Font::Text), Node::Space(0.333)])),
            "pmod" => {
                let arg = self.argument(stops);
                Some(Node::group(vec![Node::Space(1.0), Node::atom("(", Class::Open, Font::Roman), Node::atom("mod", Class::Ord, Font::Text), Node::Space(0.333), arg, Node::atom(")", Class::Close, Font::Roman)]))
            }
            _ => {
                if let Some((_, sym, limits)) = BIG_OPS.iter().find(|(k, _, _)| *k == name) {
                    return Some(Node::Op { text: (*sym).to_owned(), limits: *limits, big: true });
                }
                if name == "smallint" {
                    return Some(Node::Op { text: "∫".to_owned(), limits: Limits::Never, big: false });
                }
                if let Some((_, text)) = LIMIT_OPS.iter().find(|(k, _)| *k == name) {
                    return Some(Node::Op { text: (*text).to_owned(), limits: Limits::Display, big: false });
                }
                if FN_OPS.contains(&name) {
                    return Some(Node::Op { text: name.to_owned(), limits: Limits::Never, big: false });
                }
                match symbol(name) {
                    Some("") => None,
                    Some(s) => symbol_node(s),
                    None => Some(Node::Unknown(format!("\\{name}"))),
                }
            }
        }
    }

    /// `\begin{name}` … `\end{name}` after the name.
    fn env(&mut self, name: &str) -> Node {
        let base = name.trim_end_matches('*');
        let (env, left, right, style) = match base {
            "matrix" => (Env::Matrix, "", "", Style::Text),
            "smallmatrix" => (Env::Matrix, "", "", Style::Script),
            "pmatrix" => (Env::Matrix, "(", ")", Style::Text),
            "bmatrix" => (Env::Matrix, "[", "]", Style::Text),
            "Bmatrix" => (Env::Matrix, "{", "}", Style::Text),
            "vmatrix" => (Env::Matrix, "|", "|", Style::Text),
            "Vmatrix" => (Env::Matrix, "‖", "‖", Style::Text),
            "cases" => (Env::Cases, "{", "", Style::Text),
            "dcases" => (Env::Cases, "{", "", Style::Display),
            "rcases" => (Env::Cases, "", "}", Style::Text),
            "aligned" | "align" | "alignat" | "alignedat" | "split" | "eqnarray" | "flalign" => {
                if base.contains("alignat") {
                    self.text_arg();
                }
                (Env::Aligned, "", "", Style::Display)
            }
            "array" | "subarray" | "darray" => {
                let spec = self.text_arg();
                let aligns = spec.chars().filter_map(|c| match c {
                    'l' => Some(Align::Left),
                    'c' => Some(Align::Center),
                    'r' => Some(Align::Right),
                    _ => None,
                });
                (Env::Array(aligns.collect()), "", "", if base == "darray" { Style::Display } else { Style::Text })
            }
            _ => (Env::Gathered, "", "", Style::Display),
        };
        let rows = self.rows(END);
        Node::Array { env, rows, left: left.into(), right: right.into(), style }
    }
}

/// `\name` inside `\text{…}`.
fn text_escape(name: &str) -> String {
    let mut chars = name.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if !c.is_ascii_alphabetic() => match c {
            '\\' => " ".into(),
            ',' | ':' | ';' | '>' => "\u{2009}".into(),
            '!' => String::new(),
            _ => c.to_string(),
        },
        _ => match symbol(name) {
            Some(s) => s.to_owned(),
            None => String::new(),
        },
    }
}

/// The node for a plain character in math.
fn char_node(c: char) -> Option<Node> {
    match c {
        c if c.is_whitespace() => None,
        '$' | '#' => None,
        '~' => Some(Node::Space(0.333)),
        '-' => Some(Node::atom("−", Class::Bin, Font::Math)),
        '*' => Some(Node::atom("∗", Class::Bin, Font::Math)),
        _ => Some(Node::atom(c, class_of(c), Font::Math)),
    }
}

/// Attaches a script to the last item, or to an empty base.
fn attach(items: &mut Vec<Node>, sup: bool, arg: Node) {
    if let Some(Node::Scripts { sup: s, sub: b, .. }) = items.last_mut() {
        let slot = if sup { s } else { b };
        if slot.is_none() {
            *slot = Some(Box::new(arg));
            return;
        }
    }
    let base = match items.last() {
        // A double script starts over on an empty base, which also keeps nesting flat.
        Some(Node::Scripts { .. }) | Some(Node::Space(_)) | Some(Node::SetStyle(_)) | None => Node::empty(),
        Some(_) => items.pop().unwrap_or_else(Node::empty),
    };
    let arg = Some(Box::new(arg));
    items.push(if sup { Node::Scripts { base: Box::new(base), sup: arg, sub: None } } else { Node::Scripts { base: Box::new(base), sup: None, sub: arg } });
}

// ---------------------------------------------------------------------------------------
// Layout
// ---------------------------------------------------------------------------------------

/// TeX's font parameters (KaTeX's values), in em.
const NUM1: f32 = 0.677;
const NUM2: f32 = 0.394;
const NUM3: f32 = 0.444;
const DENOM1: f32 = 0.686;
const DENOM2: f32 = 0.345;
const SUP1: f32 = 0.413;
const SUP2: f32 = 0.363;
const SUP3: f32 = 0.289;
const SUB1: f32 = 0.15;
const SUB2: f32 = 0.247;
const SUP_DROP: f32 = 0.386;
const SUB_DROP: f32 = 0.05;
const BIG_OP_SPACING1: f32 = 0.111;
const BIG_OP_SPACING2: f32 = 0.167;
const BIG_OP_SPACING3: f32 = 0.2;
const BIG_OP_SPACING4: f32 = 0.6;
const BIG_OP_SPACING5: f32 = 0.1;
const SCRIPT_SPACE: f32 = 0.05;
const NULL_DELIM: f32 = 0.12;

#[derive(Clone, Copy, Debug, PartialEq)]
struct St {
    style: Style,
    cramped: bool,
}

impl St {
    const DISPLAY: St = St { style: Style::Display, cramped: false };

    fn scale(self) -> f32 {
        match self.style {
            Style::Display | Style::Text => 1.0,
            Style::Script => 0.7,
            Style::ScriptScript => 0.55,
        }
    }

    fn with(self, style: Style) -> St {
        St { style, ..self }
    }

    fn sup(self) -> St {
        self.with(match self.style {
            Style::Display | Style::Text => Style::Script,
            _ => Style::ScriptScript,
        })
    }

    fn sub(self) -> St {
        St { cramped: true, ..self.sup() }
    }

    fn num(self) -> St {
        self.with(match self.style {
            Style::Display => Style::Text,
            Style::Text => Style::Script,
            _ => Style::ScriptScript,
        })
    }

    fn den(self) -> St {
        St { cramped: true, ..self.num() }
    }

    fn cramp(self) -> St {
        St { cramped: true, ..self }
    }

    /// Script styles drop most spacing.
    fn tight(self) -> bool {
        matches!(self.style, Style::Script | Style::ScriptScript)
    }
}

/// Space between neighbouring atoms in mu (1/18 em), TeX's table.
fn spacing(l: Class, r: Class, tight: bool) -> f32 {
    use Class::*;
    let t = |v: f32| if tight { 0.0 } else { v };
    match (l, r) {
        (Open, _) => 0.0,
        (Punct, _) => t(3.0),
        (Ord | Op | Close | Inner, Op) => 3.0,
        (Op, Ord) => 3.0,
        (Ord | Op | Close | Inner, Inner) | (Inner, Ord | Open | Punct) => t(3.0),
        (Bin, _) | (_, Bin) => t(4.0),
        (Rel, Rel | Close | Punct) => 0.0,
        (Rel, _) | (_, Rel) => t(5.0),
        _ => 0.0,
    }
}

/// Something to paint, relative to a box's origin (left end of the baseline, y down).
#[derive(Clone)]
enum Item {
    /// A galley with its top-left corner at `pos`.
    Text { pos: Pos2, galley: Arc<Galley>, muted: bool },
    /// A filled rule (fraction bars, vincula).
    Rule(Rect),
    Line { points: Vec<Pos2>, width: f32 },
    Dot { center: Pos2, radius: f32 },
    Ring { center: Pos2, radius: f32, width: f32 },
}

impl Item {
    fn translate(self, d: Vec2) -> Item {
        match self {
            Item::Text { pos, galley, muted } => Item::Text { pos: pos + d, galley, muted },
            Item::Rule(r) => Item::Rule(r.translate(d)),
            Item::Line { points, width } => Item::Line { points: points.into_iter().map(|p| p + d).collect(), width },
            Item::Dot { center, radius } => Item::Dot { center: center + d, radius },
            Item::Ring { center, radius, width } => Item::Ring { center: center + d, radius, width },
        }
    }
}

/// A laid out piece of math: TeX's box with width, height above and depth below the baseline.
#[derive(Clone, Default)]
struct MBox {
    width: f32,
    ascent: f32,
    descent: f32,
    items: Vec<Item>,
    /// The italic overhang included in `width` (a subscript tucks back under it).
    italic: f32,
    /// A single character, whose scripts sit at fixed heights.
    char_box: bool,
}

impl MBox {
    fn space(width: f32) -> MBox {
        MBox { width, ..Default::default() }
    }

    /// Adds `other` with its origin at `at`, growing ascent and descent to cover it.
    fn put(&mut self, other: MBox, at: Vec2) {
        self.ascent = self.ascent.max(other.ascent - at.y);
        self.descent = self.descent.max(other.descent + at.y);
        self.items.extend(other.items.into_iter().map(|i| i.translate(at)));
    }

    fn line(&mut self, points: Vec<Pos2>, width: f32) {
        self.items.push(Item::Line { points, width });
    }

    /// Boxes side by side on one baseline.
    fn hstack(parts: Vec<MBox>) -> MBox {
        let mut out = MBox::default();
        for b in parts {
            let x = out.width;
            out.width += b.width;
            out.put(b, vec2(x, 0.0));
        }
        out
    }
}

/// Font measurements at one size.
#[derive(Clone, Copy, Debug)]
struct Metrics {
    em: f32,
    x_height: f32,
    /// Height of the maths axis (the middle of `+`) above the baseline.
    axis: f32,
    /// Fraction bar thickness.
    rule: f32,
    /// The font's stem width, for drawn delimiters and radicals.
    stroke: f32,
}

struct Lay<'f, 'a> {
    fonts: &'f mut FontsView<'a>,
    size: f32,
    has_bold: bool,
    metrics: Vec<(f32, Metrics)>,
}

fn is_math_letter(c: char) -> bool {
    c.is_ascii_alphabetic() || ('α'..='ω').contains(&c) || matches!(c, 'ϑ' | 'ϖ' | 'ϱ' | 'ϕ' | 'ϵ' | 'ϰ' | 'ı' | 'ȷ' | 'ℓ')
}

fn offset_char(base: u32, c: char, first: char) -> Option<char> {
    char::from_u32(base + (c as u32 - first as u32))
}

fn double_struck(c: char) -> Option<char> {
    match c {
        'C' => Some('ℂ'),
        'H' => Some('ℍ'),
        'N' => Some('ℕ'),
        'P' => Some('ℙ'),
        'Q' => Some('ℚ'),
        'R' => Some('ℝ'),
        'Z' => Some('ℤ'),
        'A'..='Z' => offset_char(0x1D538, c, 'A'),
        'a'..='z' => offset_char(0x1D552, c, 'a'),
        '0'..='9' => offset_char(0x1D7D8, c, '0'),
        _ => None,
    }
}

fn script_letter(c: char) -> Option<char> {
    match c {
        'B' => Some('ℬ'),
        'E' => Some('ℰ'),
        'F' => Some('ℱ'),
        'H' => Some('ℋ'),
        'I' => Some('ℐ'),
        'L' => Some('ℒ'),
        'M' => Some('ℳ'),
        'R' => Some('ℛ'),
        'e' => Some('ℯ'),
        'g' => Some('ℊ'),
        'o' => Some('ℴ'),
        'A'..='Z' => offset_char(0x1D49C, c, 'A'),
        'a'..='z' => offset_char(0x1D4B6, c, 'a'),
        _ => None,
    }
}

fn fraktur(c: char) -> Option<char> {
    match c {
        'C' => Some('ℭ'),
        'H' => Some('ℌ'),
        'I' => Some('ℑ'),
        'R' => Some('ℜ'),
        'Z' => Some('ℨ'),
        'A'..='Z' => offset_char(0x1D504, c, 'A'),
        'a'..='z' => offset_char(0x1D51E, c, 'a'),
        _ => None,
    }
}

/// A similar character for one the fonts may lack.
fn substitute(c: char) -> Option<&'static str> {
    Some(match c {
        'ϑ' => "θ",
        'ϖ' => "π",
        'ϱ' => "ρ",
        'ϕ' => "φ",
        'ϵ' => "ε",
        'ϰ' => "κ",
        'ℏ' => "ħ",
        'ℜ' => "R",
        'ℑ' => "I",
        '∗' | '⋆' => "*",
        '∣' => "|",
        '⩽' => "≤",
        '⩾' => "≥",
        '∅' => "Ø",
        '≔' => ":=",
        '≕' => "=:",
        '⋃' => "∪",
        '⋂' => "∩",
        '⋁' => "∨",
        '⋀' => "∧",
        '∭' => "∫∫∫",
        '∯' | '∰' => "∮",
        '≐' => "=",
        _ => return None,
    })
}

/// The relation a negated one strikes through.
fn negated(c: char) -> Option<char> {
    Some(match c {
        '∉' => '∈',
        '∄' => '∃',
        '≢' => '≡',
        '≉' => '≈',
        '⊄' => '⊂',
        '⊅' => '⊃',
        '⊈' => '⊆',
        '⊉' => '⊇',
        '≰' => '≤',
        '≱' => '≥',
        '≮' => '<',
        '≯' => '>',
        '≇' => '≅',
        '≁' => '∼',
        '∤' => '|',
        '∦' => '‖',
        _ => return None,
    })
}

/// Strikes a box through with a slash (`\not`).
fn strike(b: &mut MBox, m: Metrics) {
    let cx = (b.width - b.italic) / 2.0;
    let em = m.em;
    b.line(vec![pos2(cx - 0.15 * em, b.descent.max(0.1 * em)), pos2(cx + 0.15 * em, -b.ascent.max(0.6 * em))], m.stroke * 0.8);
}

fn cubic(p0: Pos2, p1: Pos2, p2: Pos2, p3: Pos2, n: usize) -> Vec<Pos2> {
    (0..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            (p0.to_vec2() * (u * u * u) + p1.to_vec2() * (3.0 * u * u * t) + p2.to_vec2() * (3.0 * u * t * t) + p3.to_vec2() * (t * t * t)).to_pos2()
        })
        .collect()
}

fn quad(p0: Pos2, c: Pos2, p1: Pos2, n: usize) -> Vec<Pos2> {
    (0..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            (p0.to_vec2() * (u * u) + c.to_vec2() * (2.0 * u * t) + p1.to_vec2() * (t * t)).to_pos2()
        })
        .collect()
}

/// A curly brace of length `len` along u and depth `depth` across v: ends at v = 0, tip at
/// v = depth, in the middle.
fn brace_path(len: f32, depth: f32) -> Vec<(f32, f32)> {
    let r = (depth * 1.2).min(len / 4.0);
    let mid = len / 2.0;
    let stem = depth * 0.5;
    let p = |u: f32, v: f32| pos2(u, v);
    let mut pts = quad(p(0.0, 0.0), p(0.0, stem), p(r, stem), 8);
    pts.extend(quad(p(mid - r, stem), p(mid, stem), p(mid, depth), 8));
    pts.extend(quad(p(mid, depth), p(mid, stem), p(mid + r, stem), 8).into_iter().skip(1));
    pts.extend(quad(p(len - r, stem), p(len, stem), p(len, 0.0), 8));
    pts.into_iter().map(|q| (q.x, q.y)).collect()
}

impl<'f, 'a> Lay<'f, 'a> {
    fn new(fonts: &'f mut FontsView<'a>, size: f32) -> Self {
        let has_bold = fonts.definitions().families.contains_key(&theme::bold_family());
        Lay { fonts, size: size.max(1.0), has_bold, metrics: Vec::new() }
    }

    fn em(&self, st: St) -> f32 {
        self.size * st.scale()
    }

    fn metrics(&mut self, st: St) -> Metrics {
        let em = self.em(st);
        if let Some((_, m)) = self.metrics.iter().find(|(s, _)| *s == em) {
            return *m;
        }
        let x = self.glyphs("x", theme::font(em), false, false);
        let plus = self.glyphs("+", theme::font(em), false, false);
        let x_height = if x.ascent > 0.0 { x.ascent } else { 0.43 * em };
        let axis = if plus.ascent > 0.0 { (plus.ascent - plus.descent) / 2.0 } else { 0.25 * em };
        let bar = self.ink_width("|", em);
        let stroke = if bar > 0.0 { bar.clamp(0.04 * em, 0.12 * em) } else { 0.08 * em };
        let m = Metrics { em, x_height, axis, rule: (0.05 * em).max(1.0), stroke: stroke.max(0.8) };
        self.metrics.push((em, m));
        m
    }

    fn ink_width(&mut self, text: &str, size: f32) -> f32 {
        let galley = self.fonts.layout_no_wrap(text.to_owned(), theme::font(size), Color32::PLACEHOLDER);
        galley.rows.iter().flat_map(|r| r.row.glyphs.iter()).filter(|g| !g.uv_rect.is_nothing()).map(|g| g.uv_rect.size.x).fold(0.0, f32::max)
    }

    /// A galley as a box, measured by its ink.
    fn glyphs(&mut self, text: &str, font: FontId, italic: bool, muted: bool) -> MBox {
        let job = LayoutJob::single_section(text.to_owned(), TextFormat { font_id: font.clone(), color: Color32::PLACEHOLDER, italics: italic, ..Default::default() });
        let galley = self.fonts.layout_job(job);
        let (mut baseline, mut top, mut bottom, mut right) = (None, f32::MAX, f32::MIN, 0.0f32);
        let reference = 0.45 * font.size;
        for row in &galley.rows {
            for g in &row.row.glyphs {
                let base = *baseline.get_or_insert(row.pos.y + g.pos.y);
                if !g.uv_rect.is_nothing() {
                    let t = row.pos.y + g.pos.y + g.uv_rect.offset.y;
                    let b = t + g.uv_rect.size.y;
                    top = top.min(t);
                    bottom = bottom.max(b);
                    // The fake slant shifts each glyph right by a quarter of the height above its
                    // bottom; a superscript starts at about x-height.
                    let slant = if italic { 0.25 * (reference + b - base).clamp(0.0, g.uv_rect.size.y) } else { 0.0 };
                    right = right.max(row.pos.x + g.pos.x + g.uv_rect.offset.x + g.uv_rect.size.x + slant);
                }
            }
        }
        let baseline = baseline.unwrap_or(galley.size().y * 0.8);
        let width = galley.size().x;
        let (ascent, descent) = if top <= bottom { ((baseline - top).max(0.0), (bottom - baseline).max(0.0)) } else { (0.0, 0.0) };
        let italic = if italic { (right - width).max(0.0) } else { 0.0 };
        MBox { width: width + italic, ascent, descent, italic, char_box: text.chars().count() == 1, items: vec![Item::Text { pos: pos2(0.0, -baseline), galley, muted }] }
    }

    fn family(&self, bold: bool) -> FontFamily {
        if bold && self.has_bold { theme::bold_family() } else { FontFamily::Proportional }
    }

    fn atom(&mut self, text: &str, font: Font, st: St) -> MBox {
        if !matches!(font, Font::Text | Font::TextBold | Font::TextItalic | Font::Mono) && text.chars().count() == 1 && let Some(b) = self.missing(text, st) {
            return b;
        }
        let size = self.em(st);
        let regular = FontId::new(size, FontFamily::Proportional);
        let letters = !text.is_empty() && text.chars().all(is_math_letter);
        let mapped = |map: fn(char) -> Option<char>, fonts: &mut FontsView<'_>| -> Option<String> {
            let s: Option<String> = text.chars().map(map).collect();
            s.filter(|s| fonts.has_glyphs(&regular, s))
        };
        match font {
            Font::Math => self.glyphs(text, regular.clone(), letters, false),
            Font::Roman | Font::Text => self.glyphs(text, regular.clone(), false, false),
            Font::TextItalic => self.glyphs(text, regular.clone(), true, false),
            Font::Bold | Font::TextBold => self.glyphs(text, FontId::new(size, self.family(true)), false, false),
            Font::BoldItalic => self.glyphs(text, FontId::new(size, self.family(true)), letters, false),
            Font::Mono => self.glyphs(text, FontId::new(size, FontFamily::Monospace), false, false),
            Font::DoubleStruck => match mapped(double_struck, self.fonts) {
                Some(s) => self.glyphs(&s, regular.clone(), false, false),
                None => self.glyphs(text, FontId::new(size, self.family(true)), false, false),
            },
            Font::Script => match mapped(script_letter, self.fonts) {
                Some(s) => self.glyphs(&s, regular.clone(), false, false),
                None => self.glyphs(text, regular.clone(), letters, false),
            },
            Font::Fraktur => match mapped(fraktur, self.fonts) {
                Some(s) => self.glyphs(&s, regular.clone(), false, false),
                None => self.glyphs(text, regular.clone(), false, false),
            },
        }
    }

    /// A stand-in for a symbol the fonts lack: a drawing, a similar character, or the
    /// relation a negated one strikes through. `None` when the fonts have it.
    fn missing(&mut self, text: &str, st: St) -> Option<MBox> {
        let font = theme::font(self.em(st));
        let c = text.chars().next()?;
        if c != '\\' && self.fonts.has_glyph(&font, c) {
            return None;
        }
        if let Some(b) = self.drawn(c, st) {
            return Some(b);
        }
        if let Some(sub) = substitute(c)
            && self.fonts.has_glyphs(&font, sub)
        {
            return Some(self.glyphs(sub, font, false, false));
        }
        let base = negated(c)?;
        let mut b = self.atom(&base.to_string(), Font::Roman, st);
        let m = self.metrics(st);
        strike(&mut b, m);
        Some(b)
    }

    /// Symbols drawn with strokes when the fonts lack them.
    fn drawn(&mut self, c: char, st: St) -> Option<MBox> {
        let m = self.metrics(st);
        let em = m.em;
        let s = m.stroke * 0.85;
        let ay = -m.axis / em;
        let p = |x: f32, y: f32| pos2(x * em, y * em);
        let mut b = MBox::default();
        // (width, ascent, descent) in em.
        let (w, asc, desc) = match c {
            '⋯' | '⋮' | '⋱' | '⋰' => {
                let r = (m.stroke * 0.7).max(0.045 * em);
                let dots: [(f32, f32); 3] = match c {
                    '⋯' => [(0.17, ay), (0.5, ay), (0.83, ay)],
                    '⋮' => [(0.2, -0.1), (0.2, -0.4), (0.2, -0.7)],
                    '⋱' => [(0.15, -0.7), (0.5, -0.4), (0.85, -0.1)],
                    _ => [(0.15, -0.1), (0.5, -0.4), (0.85, -0.7)],
                };
                for (x, y) in dots {
                    b.items.push(Item::Dot { center: p(x, y), radius: r });
                }
                let top = dots.iter().map(|d| -d.1).fold(0.0, f32::max);
                (if c == '⋮' { 0.4 } else { 1.0 }, top + r / em, r / em)
            }
            '→' | '←' | '↔' | '⟶' | '⟵' | '⟷' | '⇒' | '⇐' | '⇔' | '⟹' | '⟸' | '⟺' | '↦' | '⟼' => {
                let double = matches!(c, '⇒' | '⇐' | '⇔' | '⟹' | '⟸' | '⟺');
                let left = matches!(c, '←' | '↔' | '⟵' | '⟷' | '⇐' | '⇔' | '⟸' | '⟺');
                let right = !matches!(c, '←' | '⟵' | '⇐' | '⟸');
                let len = if matches!(c, '⟶' | '⟵' | '⟷' | '⟹' | '⟸' | '⟺' | '⟼') { 1.6 } else { 1.0 };
                let (x0, x1, y) = (0.1, 0.1 + len, ay);
                let (hx, hy) = if double { (0.3, 0.26) } else { (0.22, 0.17) };
                if double {
                    let (a, z) = (if left { x0 + 0.14 } else { x0 }, if right { x1 - 0.14 } else { x1 });
                    b.line(vec![p(a, y - 0.1), p(z, y - 0.1)], s * 0.8);
                    b.line(vec![p(a, y + 0.1), p(z, y + 0.1)], s * 0.8);
                } else {
                    b.line(vec![p(x0, y), p(x1, y)], s * 0.8);
                }
                if right {
                    b.line(vec![p(x1 - hx, y - hy), p(x1, y), p(x1 - hx, y + hy)], s * 0.8);
                }
                if left {
                    b.line(vec![p(x0 + hx, y - hy), p(x0, y), p(x0 + hx, y + hy)], s * 0.8);
                }
                if matches!(c, '↦' | '⟼') {
                    b.line(vec![p(x0, y - 0.2), p(x0, y + 0.2)], s * 0.8);
                }
                (len + 0.2, -(y - hy), (y + hy).max(0.0))
            }
            '∘' | '⊕' | '⊖' | '⊘' | '⊗' | '⊙' | '◯' => {
                let (cx, r) = match c {
                    '∘' => (0.25, 0.11),
                    '◯' => (0.5, 0.42),
                    _ => (0.39, 0.3),
                };
                b.items.push(Item::Ring { center: p(cx, ay), radius: r * em, width: s * 0.8 });
                let d = r * std::f32::consts::FRAC_1_SQRT_2;
                match c {
                    '⊕' => {
                        b.line(vec![p(cx - r, ay), p(cx + r, ay)], s * 0.8);
                        b.line(vec![p(cx, ay - r), p(cx, ay + r)], s * 0.8);
                    }
                    '⊖' => b.line(vec![p(cx - r, ay), p(cx + r, ay)], s * 0.8),
                    '⊘' => b.line(vec![p(cx - d, ay + d), p(cx + d, ay - d)], s * 0.8),
                    '⊗' => {
                        b.line(vec![p(cx - d, ay + d), p(cx + d, ay - d)], s * 0.8);
                        b.line(vec![p(cx - d, ay - d), p(cx + d, ay + d)], s * 0.8);
                    }
                    '⊙' => b.items.push(Item::Dot { center: p(cx, ay), radius: (m.stroke * 0.8).max(0.05 * em) }),
                    _ => {}
                }
                (2.0 * cx, -ay + r + 0.02, (ay + r).max(0.0))
            }
            '∖' | '\\' => {
                b.line(vec![p(0.12, -0.75), p(0.48, 0.25)], s);
                (0.6, 0.75, 0.25)
            }
            '∓' => {
                b.line(vec![p(0.15, ay - 0.26), p(0.63, ay - 0.26)], s * 0.75);
                b.line(vec![p(0.15, ay + 0.04), p(0.63, ay + 0.04)], s * 0.75);
                b.line(vec![p(0.39, ay - 0.2), p(0.39, ay + 0.28)], s * 0.75);
                (0.78, -ay + 0.28, (ay + 0.28).max(0.0))
            }
            '≃' | '≅' => {
                let wave = |y: f32| -> Vec<Pos2> {
                    (0..=16)
                        .map(|i| {
                            let t = i as f32 / 16.0;
                            p(0.11 + 0.56 * t, y - 0.05 * (t * std::f32::consts::TAU).sin())
                        })
                        .collect()
                };
                let (tilde, lines): (f32, &[f32]) = if c == '≅' { (ay - 0.27, &[ay - 0.05, ay + 0.13]) } else { (ay - 0.12, &[ay + 0.1]) };
                b.line(wave(tilde), s * 0.9);
                for y in lines {
                    b.line(vec![p(0.11, *y), p(0.67, *y)], s * 0.9);
                }
                (0.78, -tilde + 0.08, 0.0)
            }
            '⊢' | '⊣' | '⊤' => {
                match c {
                    '⊢' => {
                        b.line(vec![p(0.15, -0.7), p(0.15, 0.0)], s);
                        b.line(vec![p(0.15, ay), p(0.68, ay)], s);
                    }
                    '⊣' => {
                        b.line(vec![p(0.63, -0.7), p(0.63, 0.0)], s);
                        b.line(vec![p(0.1, ay), p(0.63, ay)], s);
                    }
                    _ => {
                        b.line(vec![p(0.1, -0.7), p(0.68, -0.7)], s);
                        b.line(vec![p(0.39, -0.7), p(0.39, 0.0)], s);
                    }
                }
                (0.78, 0.7, 0.0)
            }
            '⟨' | '⟩' | '⌊' | '⌋' | '⌈' | '⌉' | '‖' | '∥' => return Some(self.delim(&c.to_string(), 0.0, st)),
            _ => return None,
        };
        b.width = w * em;
        b.ascent = asc * em;
        b.descent = desc * em;
        Some(b)
    }

    fn node(&mut self, n: &Node, st: St) -> MBox {
        match n {
            Node::Atom { text, font, .. } => self.atom(text, *font, st),
            // In code type: the Korean UI fonts draw `\` as `₩`.
            Node::Unknown(name) => self.glyphs(name, FontId::new(self.em(st) * 0.9, FontFamily::Monospace), false, true),
            Node::Space(em) => MBox::space(em * self.em(st)),
            Node::Group(items) => self.row(items, st),
            Node::Classed(_, n) => self.node(n, st),
            Node::Scripts { base, sup, sub } => self.scripts(base, sup.as_deref(), sub.as_deref(), st),
            Node::Op { text, big, .. } => self.op(text, *big, st),
            Node::Frac { num, den, bar, style, delims } => {
                let st = style.map_or(st, |s| st.with(s));
                let frac = self.frac(num, den, *bar, st);
                match delims {
                    Some((l, r)) => self.wrap(frac, l, r, st),
                    None => frac,
                }
            }
            Node::Sqrt { index, body } => self.sqrt(index.as_deref(), body, st),
            Node::Delimited { left, right, body } => {
                let body = self.node(body, st);
                self.wrap(body, left, right, st)
            }
            Node::BigDelim { delim, height, .. } => {
                let h = height * self.em(st);
                self.delim(delim, h, st)
            }
            Node::Accent { kind, body } => self.accent(*kind, body, st),
            Node::Stack { base, over, under } => {
                let b = self.node(base, st);
                let o = over.as_ref().map(|n| self.node(n, st.sup()));
                let u = under.as_ref().map(|n| self.node(n, st.sub()));
                self.limits(b, o, u, st)
            }
            Node::Array { env, rows, left, right, style } => {
                let cell = if st.tight() || (*style == Style::Script) { st.with(if *style == Style::Script { Style::Script } else { st.style }) } else { st.with(*style) };
                let array = self.array(env, rows, cell, st);
                if left.is_empty() && right.is_empty() { array } else { self.wrap(array, left, right, st) }
            }
            Node::Lines(lines) => self.lines(lines, st),
            Node::SetStyle(_) => MBox::default(),
            Node::Boxed(body) => self.boxed(body, st),
            Node::Not(body) => {
                let mut b = self.node(body, st);
                let m = self.metrics(st);
                strike(&mut b, m);
                b
            }
            Node::Phantom(body) => {
                let b = self.node(body, st);
                MBox { width: b.width, ascent: b.ascent, descent: b.descent, ..Default::default() }
            }
        }
    }

    /// A horizontal list with TeX's spacing between atoms.
    fn row(&mut self, nodes: &[Node], st: St) -> MBox {
        let mut st = st;
        let mut parts: Vec<(MBox, Option<Class>, St)> = Vec::with_capacity(nodes.len());
        for n in nodes {
            if let Node::SetStyle(s) = n {
                st = st.with(*s);
                continue;
            }
            parts.push((self.node(n, st), n.class(), st));
        }
        // Binary operators with nothing to combine become ordinary (a leading minus).
        let atoms: Vec<usize> = (0..parts.len()).filter(|&i| parts[i].1.is_some()).collect();
        for k in 0..atoms.len() {
            if parts[atoms[k]].1 == Some(Class::Bin) {
                let prev = k.checked_sub(1).and_then(|j| parts[atoms[j]].1);
                if matches!(prev, None | Some(Class::Bin | Class::Op | Class::Rel | Class::Open | Class::Punct)) {
                    parts[atoms[k]].1 = Some(Class::Ord);
                }
            }
        }
        for k in 0..atoms.len() {
            if parts[atoms[k]].1 == Some(Class::Bin) {
                let next = atoms.get(k + 1).and_then(|&j| parts[j].1);
                if matches!(next, None | Some(Class::Rel | Class::Close | Class::Punct)) {
                    parts[atoms[k]].1 = Some(Class::Ord);
                }
            }
        }
        let mut out = MBox::default();
        let mut prev: Option<Class> = None;
        let last_italic = parts.last().map_or(0.0, |(b, _, _)| b.italic);
        for (b, class, st) in parts {
            if let Some(c) = class {
                if let Some(p) = prev {
                    out.width += spacing(p, c, st.tight()) * self.em(st) / 18.0;
                }
                prev = Some(c);
            }
            let x = out.width;
            out.width += b.width;
            out.put(b, vec2(x, 0.0));
        }
        out.italic = last_italic;
        out
    }

    fn op(&mut self, text: &str, big: bool, st: St) -> MBox {
        let m = self.metrics(st);
        if !big {
            return self.glyphs(text, theme::font(m.em), false, false);
        }
        let integral = text.chars().any(|c| matches!(c, '∫' | '∬' | '∭' | '∮' | '∯' | '∰'));
        let display = st.style == Style::Display;
        let target = m.em * match (display, integral) {
            (true, true) => 2.2,
            (true, false) => 1.45,
            (false, true) => 1.2,
            (false, false) => 1.0,
        };
        let mut text = text;
        if !self.fonts.has_glyphs(&theme::font(m.em), text)
            && let Some(sub) = text.chars().next().and_then(substitute)
        {
            text = sub;
        }
        let natural = self.glyphs(text, theme::font(m.em), false, false);
        let h = natural.ascent + natural.descent;
        let mut b = if h > 0.0 && (target / h - 1.0).abs() > 0.03 { self.glyphs(text, theme::font(m.em * target / h), integral, false) } else { natural };
        // Centred on the axis.
        let shift = (b.ascent - b.descent) / 2.0 - m.axis;
        b.items = b.items.into_iter().map(|i| i.translate(vec2(0.0, shift))).collect();
        b.ascent -= shift;
        b.descent += shift;
        b.char_box = false;
        b
    }

    fn scripts(&mut self, base: &Node, sup: Option<&Node>, sub: Option<&Node>, st: St) -> MBox {
        let limits = match base {
            Node::Op { limits, .. } => *limits == Limits::Always || (*limits == Limits::Display && st.style == Style::Display),
            Node::Accent { kind: Accent::OverBrace | Accent::UnderBrace, .. } => true,
            _ => false,
        };
        let b = self.node(base, st);
        let sup = sup.map(|n| self.node(n, st.sup()));
        let sub = sub.map(|n| self.node(n, st.sub()));
        if limits {
            return self.limits(b, sup, sub, st);
        }
        let m = self.metrics(st);
        let sm = self.metrics(st.sup());
        let integral = matches!(base, Node::Op { big: true, text, .. } if text.contains(['∫', '∬', '∭', '∮']));
        let (mut u, mut v) = if b.char_box { (0.0, 0.0) } else { (b.ascent - SUP_DROP * sm.em, b.descent + SUB_DROP * sm.em) };
        if let Some(p) = &sup {
            let min = if st.style == Style::Display && !st.cramped { SUP1 } else if st.cramped { SUP3 } else { SUP2 };
            u = u.max(min * m.em).max(p.descent + m.x_height / 4.0);
        }
        match (&sup, &sub) {
            (None, Some(s)) => v = v.max(SUB1 * m.em).max(s.ascent - 0.8 * m.x_height),
            (Some(p), Some(s)) => {
                v = v.max(SUB2 * m.em);
                let gap = (u - p.descent) - (s.ascent - v);
                if gap < 4.0 * m.rule {
                    v += 4.0 * m.rule - gap;
                    let psi = 0.8 * m.x_height - (u - p.descent);
                    if psi > 0.0 {
                        u += psi;
                        v -= psi;
                    }
                }
            }
            _ => {}
        }
        // An integral's scripts follow its slant.
        let (sup_x, sub_x) = if integral { (b.width + 0.05 * m.em, b.width - 0.35 * b.width) } else { (b.width, b.width - b.italic) };
        let mut out = MBox { width: b.width, ascent: b.ascent, descent: b.descent, ..Default::default() };
        out.items = b.items;
        let mut right = out.width;
        if let Some(p) = sup {
            right = right.max(sup_x + p.width);
            out.put(p, vec2(sup_x, -u));
        }
        if let Some(s) = sub {
            right = right.max(sub_x + s.width);
            out.put(s, vec2(sub_x, v));
        }
        out.width = right + SCRIPT_SPACE * m.em;
        out
    }

    /// Scripts centred above and below the base (`\sum` in display style, `\overset`).
    fn limits(&mut self, b: MBox, sup: Option<MBox>, sub: Option<MBox>, st: St) -> MBox {
        let em = self.em(st);
        let width = [Some(b.width), sup.as_ref().map(|s| s.width), sub.as_ref().map(|s| s.width)].into_iter().flatten().fold(0.0, f32::max);
        let mut out = MBox { width, ..Default::default() };
        let (asc, desc, bw) = (b.ascent, b.descent, b.width);
        out.put(b, vec2((width - bw) / 2.0, 0.0));
        if let Some(p) = sup {
            let gap = (BIG_OP_SPACING1 * em).max(BIG_OP_SPACING3 * em - p.descent);
            let y = -(asc + gap + p.descent);
            let w = p.width;
            out.put(p, vec2((width - w) / 2.0, y));
            out.ascent += BIG_OP_SPACING5 * em;
        }
        if let Some(s) = sub {
            let gap = (BIG_OP_SPACING2 * em).max(BIG_OP_SPACING4 * em - s.ascent);
            let y = desc + gap + s.ascent;
            let w = s.width;
            out.put(s, vec2((width - w) / 2.0, y));
            out.descent += BIG_OP_SPACING5 * em;
        }
        out
    }

    fn frac(&mut self, num: &Node, den: &Node, bar: bool, st: St) -> MBox {
        let m = self.metrics(st);
        let n = self.node(num, st.num());
        let d = self.node(den, st.den());
        let display = st.style == Style::Display;
        let (mut u, mut v) = if display { (NUM1 * m.em, DENOM1 * m.em) } else if bar { (NUM2 * m.em, DENOM2 * m.em) } else { (NUM3 * m.em, DENOM2 * m.em) };
        if bar {
            let phi = if display { 3.0 * m.rule } else { m.rule };
            let gap = (u - n.descent) - (m.axis + m.rule / 2.0);
            if gap < phi {
                u += phi - gap;
            }
            let gap = (m.axis - m.rule / 2.0) - (d.ascent - v);
            if gap < phi {
                v += phi - gap;
            }
        } else {
            let phi = if display { 7.0 * m.rule } else { 3.0 * m.rule };
            let gap = (u - n.descent) - (d.ascent - v);
            if gap < phi {
                u += (phi - gap) / 2.0;
                v += (phi - gap) / 2.0;
            }
        }
        let pad = NULL_DELIM * m.em;
        let inner = n.width.max(d.width);
        let mut out = MBox { width: inner + 2.0 * pad, ..Default::default() };
        let (nw, dw) = (n.width, d.width);
        out.put(n, vec2(pad + (inner - nw) / 2.0, -u));
        out.put(d, vec2(pad + (inner - dw) / 2.0, v));
        if bar {
            let y = -m.axis - m.rule / 2.0;
            out.items.push(Item::Rule(Rect::from_min_max(pos2(pad, y), pos2(pad + inner, y + m.rule))));
        }
        out
    }

    fn sqrt(&mut self, index: Option<&Node>, body: &Node, st: St) -> MBox {
        let m = self.metrics(st);
        let em = m.em;
        let b = self.node(body, st.cramp());
        let phi = m.rule + if st.style == Style::Display { m.x_height / 4.0 } else { 0.08 * em };
        let body_h = b.ascent.max(m.x_height);
        let top = -(body_h + phi + m.rule);
        let bottom = b.descent.max(0.0) + 0.12 * em;
        let h = bottom - top;
        let sw = (em * (0.6 + 0.08 * (h / em - 1.0).max(0.0))).min(0.95 * em);
        // The sign: a short tick, a heavier stroke down to the bottom, a light one up to the bar.
        let tick_y = bottom - (0.45 * em).min(h * 0.45);
        let t0 = pos2(0.04 * sw, tick_y + 0.03 * em);
        let t1 = pos2(0.2 * sw, tick_y - 0.05 * em);
        let t2 = pos2(0.5 * sw, bottom);
        let t3 = pos2(sw, top + m.rule / 2.0);
        let mut out = MBox::default();
        let (index_box, sign_x) = match index {
            Some(i) => {
                let ib = self.node(i, st.with(Style::ScriptScript));
                let x = (5.0 / 18.0 * em + ib.width - 10.0 / 18.0 * em).max(0.0);
                (Some(ib), x)
            }
            None => (None, 0.0),
        };
        let at = |p: Pos2| pos2(p.x + sign_x, p.y);
        out.line(vec![at(t0), at(t1)], m.stroke * 0.6);
        out.line(vec![at(t1), at(t2)], m.stroke * 1.05);
        out.line(vec![at(t2), at(t3)], m.stroke * 0.6);
        let body_x = sign_x + sw + 0.04 * em;
        let bar_end = body_x + b.width + 0.06 * em;
        out.items.push(Item::Rule(Rect::from_min_max(pos2(sign_x + sw - m.stroke * 0.3, top), pos2(bar_end, top + m.rule))));
        out.ascent = -top + m.rule;
        out.descent = bottom;
        out.put(b, vec2(body_x, 0.0));
        if let Some(ib) = index_box {
            let raise = 0.6 * (-top - bottom).max(h * 0.5);
            let x = (sign_x + 0.5 * sw - ib.width).max(0.0);
            out.put(ib, vec2(x, -raise - 0.1 * em));
        }
        out.width = bar_end;
        out
    }

    /// `body` between delimiters grown to cover it, centred on the axis.
    fn wrap(&mut self, body: MBox, left: &str, right: &str, st: St) -> MBox {
        let m = self.metrics(st);
        let reach = (body.ascent - m.axis).max(body.descent + m.axis);
        let total = (reach * 2.0 * 0.901).max(reach * 2.0 - 0.5 * m.em);
        let l = self.delim(left, total, st);
        let r = self.delim(right, total, st);
        MBox::hstack(vec![l, body, r])
    }

    /// A delimiter at least `height` tall: the font's glyph when that is enough, drawn otherwise.
    fn delim(&mut self, d: &str, height: f32, st: St) -> MBox {
        let m = self.metrics(st);
        if d.is_empty() {
            return MBox::space(NULL_DELIM * m.em);
        }
        let glyph = self.glyphs(d, theme::font(m.em), false, false);
        let gh = glyph.ascent + glyph.descent;
        // Fonts without the glyph (and the Korean ones, whose `\` is `₩`) get it drawn.
        let drawn = d == "\\" || !self.fonts.has_glyphs(&theme::font(m.em), d);
        if height <= gh * 1.02 && !drawn {
            return glyph;
        }
        let em = m.em;
        let h = if drawn { height.max(em) } else { height };
        let s = m.stroke;
        let mut b = MBox::default();
        let c = d.chars().next().unwrap_or(' ');
        let (w, points): (f32, Vec<(Vec<Pos2>, f32)>) = match c {
            '(' | ')' => {
                let w = (em * (0.34 + 0.05 * h / em)).min(0.7 * em);
                let (xr, xl) = (w * 0.8, w * 0.22);
                let ctrl = (8.0 * xl - 2.0 * xr) / 6.0;
                let pts = cubic(pos2(xr, 0.0), pos2(ctrl, h * 0.22), pos2(ctrl, h * 0.78), pos2(xr, h), 40);
                let n = pts.len();
                (w, vec![(pts.clone(), s * 0.55), (pts[n * 3 / 20..n * 17 / 20].to_vec(), s * 0.9), (pts[n * 3 / 10..n * 7 / 10].to_vec(), s * 1.15)])
            }
            '[' | ']' | '⌊' | '⌋' | '⌈' | '⌉' => {
                let w = 0.42 * em;
                let (x0, x1) = (w * 0.38, w * 0.82);
                let pts = match c {
                    '⌊' | '⌋' => vec![pos2(x0, 0.0), pos2(x0, h), pos2(x1, h)],
                    '⌈' | '⌉' => vec![pos2(x1, 0.0), pos2(x0, 0.0), pos2(x0, h)],
                    _ => vec![pos2(x1, 0.0), pos2(x0, 0.0), pos2(x0, h), pos2(x1, h)],
                };
                (w, vec![(pts, s * 0.95)])
            }
            '{' | '}' => {
                let w = (em * (0.45 + 0.03 * h / em)).min(0.75 * em);
                let (xo, xt) = (w * 0.85, w * 0.15);
                let pts: Vec<Pos2> = brace_path(h, xo - xt).into_iter().map(|(u, v)| pos2(xo - v, u)).collect();
                (w, vec![(pts, s * 0.9)])
            }
            '|' | '∣' => (0.36 * em, vec![(vec![pos2(0.18 * em, 0.0), pos2(0.18 * em, h)], s * 0.85)]),
            '‖' | '∥' => (0.52 * em, vec![(vec![pos2(0.18 * em, 0.0), pos2(0.18 * em, h)], s * 0.85), (vec![pos2(0.34 * em, 0.0), pos2(0.34 * em, h)], s * 0.85)]),
            '⟨' | '⟩' | '<' | '>' => {
                let w = (em * (0.38 + 0.04 * h / em)).min(0.7 * em);
                (w, vec![(vec![pos2(w * 0.8, 0.0), pos2(w * 0.2, h / 2.0), pos2(w * 0.8, h)], s * 0.85)])
            }
            '/' => {
                let w = (0.2 * h).max(0.5 * em);
                (w, vec![(vec![pos2(w * 0.9, 0.0), pos2(w * 0.1, h)], s * 0.85)])
            }
            '\\' => {
                let w = (0.2 * h).max(0.5 * em);
                (w, vec![(vec![pos2(w * 0.1, 0.0), pos2(w * 0.9, h)], s * 0.85)])
            }
            _ => return glyph,
        };
        // Closing shapes mirror the opening ones.
        let mirror = matches!(c, ')' | ']' | '⌋' | '⌉' | '}' | '⟩' | '>');
        let top = -(m.axis + h / 2.0);
        for (pts, width) in points {
            let pts = pts.into_iter().map(|p| pos2(if mirror { w - p.x } else { p.x }, p.y + top)).collect();
            b.line(pts, width);
        }
        b.width = w;
        b.ascent = -top;
        b.descent = h + top;
        b
    }

    fn accent(&mut self, kind: Accent, body: &Node, st: St) -> MBox {
        let m = self.metrics(st);
        let em = m.em;
        let mut b = self.node(body, st.cramp());
        let s = m.stroke * 0.75;
        let full = b.width - b.italic;
        // Narrow accents sit over the slanted top of an italic letter.
        let cx = full / 2.0 + b.italic * 0.6;
        let top = -(b.ascent.max(m.x_height) + 0.1 * em);
        let narrow = full.clamp(0.3 * em, 0.5 * em);
        let rise = match kind {
            Accent::Hat | Accent::WideHat | Accent::Check => {
                let (w, h) = if kind == Accent::WideHat { (full.max(0.4 * em), (0.12 * em + 0.04 * full).min(0.3 * em)) } else { (narrow, 0.16 * em) };
                let (cx, edge, tip) = (if kind == Accent::WideHat { full / 2.0 + b.italic * 0.5 } else { cx }, if kind == Accent::Check { top - h } else { top }, if kind == Accent::Check { top } else { top - h });
                b.line(vec![pos2(cx - w / 2.0, edge), pos2(cx, tip), pos2(cx + w / 2.0, edge)], s);
                h
            }
            Accent::Bar => {
                b.items.push(Item::Rule(Rect::from_min_max(pos2(cx - narrow * 0.55, top - m.rule), pos2(cx + narrow * 0.55, top))));
                m.rule
            }
            Accent::Overline => {
                let y = -(b.ascent + 3.0 * m.rule);
                b.items.push(Item::Rule(Rect::from_min_max(pos2(0.0, y - m.rule), pos2(full, y))));
                b.ascent = -y + 2.0 * m.rule;
                return b;
            }
            Accent::Underline => {
                let y = b.descent + 3.0 * m.rule;
                b.items.push(Item::Rule(Rect::from_min_max(pos2(0.0, y), pos2(full, y + m.rule))));
                b.descent = y + 2.0 * m.rule;
                return b;
            }
            Accent::Vec | Accent::OverArrow | Accent::OverLeftArrow => {
                let (x0, x1) = if kind == Accent::Vec { (cx - narrow / 2.0, cx + narrow / 2.0) } else { (0.0, full.max(0.5 * em)) };
                let y = top - 0.08 * em;
                let head = 0.1 * em;
                b.line(vec![pos2(x0, y), pos2(x1, y)], s);
                if kind == Accent::OverLeftArrow {
                    b.line(vec![pos2(x0 + head, y - head), pos2(x0, y), pos2(x0 + head, y + head)], s);
                } else {
                    b.line(vec![pos2(x1 - head, y - head), pos2(x1, y), pos2(x1 - head, y + head)], s);
                }
                0.08 * em + head
            }
            Accent::Tilde | Accent::WideTilde => {
                let (x0, w) = if kind == Accent::WideTilde { (0.0, full.max(0.4 * em)) } else { (cx - narrow / 2.0, narrow) };
                let amp = 0.045 * em;
                let pts = (0..=16).map(|i| {
                    let t = i as f32 / 16.0;
                    pos2(x0 + t * w, top - amp - amp * (t * std::f32::consts::TAU).sin())
                });
                b.line(pts.collect(), s);
                2.0 * amp
            }
            Accent::Dot | Accent::Ddot => {
                let r = (m.stroke * 0.8).max(0.05 * em);
                let xs: &[f32] = if kind == Accent::Dot { &[0.0] } else { &[-0.12, 0.12] };
                for dx in xs {
                    b.items.push(Item::Dot { center: pos2(cx + dx * em, top - r), radius: r });
                }
                2.0 * r
            }
            Accent::Breve => {
                let w = narrow * 0.8;
                let pts = (0..=12).map(|i| {
                    let a = std::f32::consts::PI * i as f32 / 12.0;
                    pos2(cx - w / 2.0 * a.cos(), top - 0.12 * em + 0.12 * em * a.sin())
                });
                b.line(pts.collect(), s);
                0.14 * em
            }
            Accent::Acute | Accent::Grave => {
                let d = if kind == Accent::Acute { 1.0 } else { -1.0 };
                b.line(vec![pos2(cx - d * 0.06 * em, top), pos2(cx + d * 0.08 * em, top - 0.16 * em)], s * 1.2);
                0.16 * em
            }
            Accent::Ring => {
                let r = 0.07 * em;
                b.items.push(Item::Ring { center: pos2(cx, top - r), radius: r, width: s });
                2.0 * r
            }
            Accent::OverBrace | Accent::UnderBrace => {
                let depth = 0.22 * em;
                let len = full.max(0.5 * em);
                let over = kind == Accent::OverBrace;
                let y0 = if over { -(b.ascent + 0.1 * em) } else { b.descent + 0.1 * em };
                let pts = brace_path(len, depth).into_iter().map(|(u, v)| pos2(u, if over { y0 - v } else { y0 + v })).collect();
                b.line(pts, m.stroke * 0.8);
                if over {
                    b.ascent = -y0 + depth;
                } else {
                    b.descent = y0 + depth;
                }
                return b;
            }
        };
        b.ascent = b.ascent.max(-top + rise);
        b
    }

    fn array(&mut self, env: &Env, rows: &[Vec<Node>], cell_st: St, st: St) -> MBox {
        let m = self.metrics(st);
        let em = m.em;
        let aligned = *env == Env::Aligned;
        let boxes: Vec<Vec<MBox>> = rows
            .iter()
            .map(|row| {
                row.iter()
                    .enumerate()
                    .map(|(j, cell)| {
                        if aligned && j % 2 == 1 {
                            // `&=`: the relation keeps its space on the left, as if after `{}`.
                            let mut items = vec![Node::empty()];
                            match cell {
                                Node::Group(inner) => items.extend(inner.iter().cloned()),
                                other => items.push(other.clone()),
                            }
                            self.row(&items, cell_st)
                        } else {
                            self.node(cell, cell_st)
                        }
                    })
                    .collect()
            })
            .collect();
        let cols = boxes.iter().map(Vec::len).max().unwrap_or(0);
        let mut widths = vec![0.0f32; cols];
        for row in &boxes {
            for (j, b) in row.iter().enumerate() {
                widths[j] = widths[j].max(b.width);
            }
        }
        let align = |j: usize| match env {
            Env::Aligned => if j.is_multiple_of(2) { Align::Right } else { Align::Left },
            Env::Cases => Align::Left,
            Env::Array(spec) => spec.get(j).copied().unwrap_or(Align::Center),
            _ => Align::Center,
        };
        let gap = |j: usize| match env {
            Env::Aligned if j % 2 == 1 => 0.0,
            Env::Aligned => 1.5 * em,
            Env::Gathered => 0.0,
            _ => 1.0 * em,
        };
        let stretch = if *env == Env::Cases { 1.2 } else { 1.0 };
        let skip = 1.2 * em * stretch;
        let jot = if matches!(env, Env::Aligned | Env::Gathered) { 0.25 * em } else { 0.0 };
        let mut xs = Vec::with_capacity(cols);
        let mut x = 0.0;
        for (j, w) in widths.iter().enumerate() {
            if j > 0 {
                x += gap(j);
            }
            xs.push(x);
            x += w;
        }
        let total_w = x;
        let mut out = MBox { width: total_w, ..Default::default() };
        let mut y = 0.0f32;
        let mut first = true;
        let mut heights = Vec::new();
        for row in &boxes {
            let asc = row.iter().map(|b| b.ascent).fold(0.7 * skip, f32::max);
            let desc = row.iter().map(|b| b.descent).fold(0.3 * skip, f32::max);
            if !first {
                y += jot;
            }
            first = false;
            y += asc;
            heights.push(y);
            y += desc;
        }
        let total_h = y;
        let top = -m.axis - total_h / 2.0;
        for (row, base) in boxes.into_iter().zip(heights) {
            for (j, b) in row.into_iter().enumerate() {
                let slack = widths[j] - b.width;
                let dx = match align(j) {
                    Align::Left => 0.0,
                    Align::Center => slack / 2.0,
                    Align::Right => slack,
                };
                out.put(b, vec2(xs[j] + dx, top + base));
            }
        }
        out.ascent = out.ascent.max(-top);
        out.descent = out.descent.max(top + total_h);
        if matches!(env, Env::Cases) {
            // A little room between the brace and the cases.
            let mut padded = MBox::space(0.15 * em);
            let w = out.width;
            padded.put(out, vec2(0.15 * em, 0.0));
            padded.width += w;
            return padded;
        }
        out
    }

    fn lines(&mut self, lines: &[Node], st: St) -> MBox {
        let em = self.em(st);
        let boxes: Vec<MBox> = lines.iter().map(|l| self.node(l, st)).collect();
        let width = boxes.iter().map(|b| b.width).fold(0.0, f32::max);
        let mut out = MBox { width, ..Default::default() };
        let mut y = 0.0f32;
        for (i, b) in boxes.into_iter().enumerate() {
            if i > 0 {
                y += b.ascent.max(0.7 * em) + 0.3 * em;
            }
            let (w, d) = (b.width, b.descent);
            out.put(b, vec2((width - w) / 2.0, y));
            y += d.max(0.3 * em);
        }
        out
    }

    fn boxed(&mut self, body: &Node, st: St) -> MBox {
        let m = self.metrics(st);
        let b = self.node(body, st);
        let pad = 0.3 * m.em;
        let (w, a, d) = (b.width + 2.0 * pad, b.ascent + pad, b.descent + pad);
        let mut out = MBox { width: w, ascent: a, descent: d, ..Default::default() };
        out.put(b, vec2(pad, 0.0));
        let half = m.rule / 2.0;
        out.line(vec![pos2(half, -a), pos2(w - half, -a), pos2(w - half, d), pos2(half, d), pos2(half, -a)], m.rule);
        out
    }
}

// ---------------------------------------------------------------------------------------
// Painting
// ---------------------------------------------------------------------------------------

fn paint(painter: &egui::Painter, origin: Pos2, formula: &MBox, color: Color32) {
    let muted = color.gamma_multiply(0.5);
    let ppp = painter.pixels_per_point();
    let snap = |v: f32| (v * ppp).round() / ppp;
    let origin = pos2(snap(origin.x), snap(origin.y));
    for item in &formula.items {
        match item {
            Item::Text { pos, galley, muted: m } => {
                let at = origin + pos.to_vec2();
                painter.galley(pos2(snap(at.x), snap(at.y)), galley.clone(), if *m { muted } else { color });
            }
            Item::Rule(r) => {
                let r = r.translate(origin.to_vec2());
                let h = (r.height() * ppp).round().max(1.0) / ppp;
                let y = snap(r.min.y);
                painter.rect_filled(Rect::from_min_max(pos2(r.min.x, y), pos2(r.max.x, y + h)), 0.0, color);
            }
            Item::Line { points, width } => {
                painter.add(Shape::line(points.iter().map(|p| origin + p.to_vec2()).collect(), Stroke::new(*width, color)));
            }
            Item::Dot { center, radius } => {
                painter.circle_filled(origin + center.to_vec2(), *radius, color);
            }
            Item::Ring { center, radius, width } => {
                painter.circle_stroke(origin + center.to_vec2(), *radius, Stroke::new(*width, color));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_lay<R>(f: impl FnOnce(&mut Lay<'_, '_>) -> R) -> R {
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        ctx.run_ui(Default::default(), |_| {}).textures_delta.clear();
        ctx.fonts_mut(|fonts| f(&mut Lay::new(fonts, 20.0)))
    }

    fn lay(source: &str) -> MBox {
        with_lay(|l| l.node(&parse(source), St::DISPLAY))
    }

    /// The text galleys of a layout: (text, font size, top y).
    fn texts(b: &MBox) -> Vec<(String, f32, f32)> {
        b.items
            .iter()
            .filter_map(|i| match i {
                Item::Text { pos, galley, .. } => Some((galley.job.text.clone(), galley.job.sections[0].format.font_id.size, pos.y)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn parses_structure() {
        assert!(matches!(parse("\\frac{a}{b}"), Node::Frac { bar: true, .. }));
        assert!(matches!(parse("\\binom{n}{k}"), Node::Frac { bar: false, delims: Some(_), .. }));
        let Node::Group(items) = parse("x^2 + y_i") else { panic!() };
        assert!(matches!(&items[0], Node::Scripts { sup: Some(_), sub: None, .. }));
        assert!(matches!(&items[2], Node::Scripts { sup: None, sub: Some(_), .. }));
        let Node::Group(items) = parse("\\sum_{i=1}^{n} i") else { panic!() };
        assert!(matches!(&items[0], Node::Scripts { base, sup: Some(_), sub: Some(_) } if matches!(**base, Node::Op { big: true, .. })));
        assert!(matches!(parse("\\left( x \\right)"), Node::Delimited { ref left, ref right, .. } if left == "(" && right == ")"));
        assert!(matches!(parse("\\left. x \\right|"), Node::Delimited { ref left, ref right, .. } if left.is_empty() && right == "|"));
        assert!(matches!(parse("\\sqrt[3]{x}"), Node::Sqrt { index: Some(_), .. }));
        assert!(matches!(parse("\\mathbb{R}"), Node::Group(ref g) if g[0] == Node::atom("R", Class::Ord, Font::DoubleStruck)));
        assert!(matches!(parse("\\text{if } x"), Node::Group(ref g) if g[0] == Node::atom("if ", Class::Ord, Font::Text)));
        assert_eq!(parse("\\foo"), Node::Unknown("\\foo".into()));
        assert!(matches!(parse("a \\over b"), Node::Frac { .. }));
        assert!(matches!(parse("a \\\\ b"), Node::Lines(ref l) if l.len() == 2));
        assert!(matches!(parse("a &= b \\\\ c &= d"), Node::Array { env: Env::Aligned, ref rows, .. } if rows.len() == 2 && rows[0].len() == 2));
    }

    #[test]
    fn matrices_have_rows_and_columns() {
        let Node::Array { env, rows, left, right, .. } = parse("\\begin{pmatrix} 1 & 2 & 3 \\\\ 4 & 5 & 6 \\end{pmatrix}") else { panic!() };
        assert_eq!((env, left.as_str(), right.as_str()), (Env::Matrix, "(", ")"));
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().all(|r| r.len() == 3));
        // A trailing `\\` adds no empty row.
        let Node::Array { rows, .. } = parse("\\begin{bmatrix} a \\\\ b \\\\ \\end{bmatrix}") else { panic!() };
        assert_eq!(rows.len(), 2);
        let Node::Array { env, rows, left, .. } = parse("\\begin{cases} 1 & x > 0 \\\\ 0 & \\text{otherwise} \\end{cases}") else { panic!() };
        assert_eq!((env, left.as_str(), rows.len()), (Env::Cases, "{", 2));
        // Laid out, a 2×2 matrix is taller than one row and centred on the axis.
        let one = lay("a");
        let m = lay("\\begin{matrix} a & b \\\\ c & d \\end{matrix}");
        assert!(m.ascent + m.descent > 2.0 * (one.ascent + one.descent));
        assert_eq!(texts(&m).len(), 4);
    }

    #[test]
    fn fractions_stack() {
        let f = lay("\\frac{a}{b}");
        let a = lay("a");
        let b = lay("b");
        assert!(f.ascent > a.ascent && f.descent > b.descent, "a fraction is taller than its parts");
        assert!(f.items.iter().any(|i| matches!(i, Item::Rule(_))), "with a bar");
        let t = texts(&f);
        assert!(t[0].2 < t[1].2, "numerator above the denominator");
        // Display fractions keep full size; nested ones shrink.
        assert_eq!(t[0].1, 20.0);
        let nested = texts(&lay("\\frac{\\frac{a}{b}}{c}"));
        assert!(nested.iter().any(|(s, size, _)| s == "a" && *size < 20.0));
        // `\tfrac` is smaller than `\dfrac`.
        assert!(lay("\\tfrac{1}{2}").ascent < lay("\\dfrac{1}{2}").ascent);
    }

    #[test]
    fn scripts_are_raised_and_smaller() {
        let x = lay("x");
        let sq = lay("x^2");
        let t = texts(&sq);
        assert_eq!(t[0].0, "x");
        assert_eq!(t[1].0, "2");
        assert!(t[1].1 < t[0].1, "the exponent is smaller");
        assert!(sq.ascent > x.ascent, "and raised above the x");
        let sub = texts(&lay("x_i"));
        assert!(sub[1].2 > sub[0].2, "a subscript goes down");
        assert!(lay("x_i").descent > x.descent);
        // Second-level scripts shrink again.
        let t = texts(&lay("e^{x^2}"));
        assert!(t[2].1 < t[1].1);
    }

    #[test]
    fn limits_go_above_and_below_in_display() {
        let s = lay("\\sum_{i=1}^{n}");
        let t = texts(&s);
        let sum = t.iter().find(|(s, _, _)| s == "∑").unwrap();
        let n = t.iter().find(|(s, _, _)| s == "n").unwrap();
        let i = t.iter().find(|(s, _, _)| s == "i").unwrap();
        assert!(n.2 < sum.2 && i.2 > sum.2);
        // The sum sign is drawn larger than the text.
        assert!(sum.1 > 20.0);
        // Integrals keep their limits at the side: wider, not taller than the sign with limits.
        let int = lay("\\int_0^1");
        let int_limits = lay("\\int\\limits_0^1");
        assert!(int.width > int_limits.width);
    }

    #[test]
    fn radicals_and_delimiters_grow() {
        let r = lay("\\sqrt{x}");
        assert!(r.items.iter().any(|i| matches!(i, Item::Line { .. })), "the sign is drawn");
        assert!(r.items.iter().any(|i| matches!(i, Item::Rule(_))), "with a bar over the body");
        assert!(lay("\\sqrt{\\frac{a}{b}}").ascent > r.ascent);
        let small = lay("\\left( x \\right)");
        let tall = lay("\\left( \\frac{a}{b} \\right)");
        assert!(tall.ascent + tall.descent > small.ascent + small.descent);
        assert!(tall.items.iter().any(|i| matches!(i, Item::Line { .. })), "tall parentheses are drawn");
    }

    #[test]
    fn spacing_follows_classes() {
        // `a+b` gets medium spaces, `-b` (unary) none.
        let ab = lay("a+b").width;
        let parts = lay("a").width + lay("+").width + lay("b").width;
        assert!(ab > parts + 0.3);
        let neg = lay("-b").width;
        assert!((neg - (lay("-").width + lay("b").width)).abs() < 0.01);
    }

    #[test]
    fn broken_input_never_panics() {
        let inputs = [
            "", "\\", "{", "}", "^", "_", "x^", "x_", "^^^", "\\frac", "\\frac{", "\\frac{}{}", "\\frac{a}", "\\sqrt", "\\sqrt[", "\\sqrt[3", "\\sqrt[]{}",
            "\\left(", "\\right)", "\\left( x", "x \\right]", "\\left", "\\begin{pmatrix}", "\\begin{pmatrix} a &", "\\end{matrix}", "\\begin{",
            "\\begin{array}{", "& & \\\\ \\\\", "\\text{", "\\text", "\\mathbb{", "\\hat", "\\overbrace{x}^", "\\not", "\\big", "\\over", "a \\over",
            "\\operatorname", "\\kern", "\\hspace{", "x''''^2_3''", "\\left\\{ \\begin{array}{c} a \\right\\}", "%comment", "}}}{{{",
            "\\sqrt\\sqrt\\sqrt\\sqrt x", "\\color{red}", "\\textcolor{red}", "\\boxed{}", "\\xrightarrow[", "\\middle|", "\\unknown{x}",
        ];
        for s in inputs {
            let _ = lay(s);
        }
        // Deep nesting is cut off instead of overflowing the stack.
        for s in ["{".repeat(5000), "\\frac{".repeat(2000), "\\sqrt".repeat(3000), "x^".repeat(3000), "\\left(".repeat(2000), "\\begin{matrix}".repeat(1000)] {
            let _ = lay(&s);
        }
    }

    #[test]
    fn unknown_commands_are_muted() {
        let b = lay("\\foo + x");
        assert!(b.items.iter().any(|i| matches!(i, Item::Text { muted: true, galley, .. } if galley.job.text == "\\foo")));
    }
}
