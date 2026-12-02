//! LaTeX math to readable Unicode (`E = mc^2` → `E = mc²`, `\sum_{i=1}^n x_i` →
//! `∑ᵢ₌₁ⁿ xᵢ`). Not a typesetter: it covers the common commands so equations read well in
//! plain text, and leaves the rest as written.

/// `\command` → symbol.
const SYMBOLS: &[(&str, &str)] = &[
    // Greek
    ("alpha", "α"), ("beta", "β"), ("gamma", "γ"), ("delta", "δ"), ("epsilon", "ε"), ("varepsilon", "ε"), ("zeta", "ζ"), ("eta", "η"),
    ("theta", "θ"), ("vartheta", "ϑ"), ("iota", "ι"), ("kappa", "κ"), ("lambda", "λ"), ("mu", "μ"), ("nu", "ν"), ("xi", "ξ"),
    ("pi", "π"), ("varpi", "ϖ"), ("rho", "ρ"), ("varrho", "ϱ"), ("sigma", "σ"), ("varsigma", "ς"), ("tau", "τ"), ("upsilon", "υ"),
    ("phi", "ϕ"), ("varphi", "φ"), ("chi", "χ"), ("psi", "ψ"), ("omega", "ω"),
    ("Gamma", "Γ"), ("Delta", "Δ"), ("Theta", "Θ"), ("Lambda", "Λ"), ("Xi", "Ξ"), ("Pi", "Π"), ("Sigma", "Σ"), ("Upsilon", "Υ"),
    ("Phi", "Φ"), ("Psi", "Ψ"), ("Omega", "Ω"),
    // Big operators
    ("sum", "∑"), ("prod", "∏"), ("coprod", "∐"), ("int", "∫"), ("iint", "∬"), ("iiint", "∭"), ("oint", "∮"), ("bigcup", "⋃"), ("bigcap", "⋂"),
    // Relations
    ("le", "≤"), ("leq", "≤"), ("ge", "≥"), ("geq", "≥"), ("ne", "≠"), ("neq", "≠"), ("approx", "≈"), ("sim", "∼"), ("simeq", "≃"),
    ("cong", "≅"), ("equiv", "≡"), ("propto", "∝"), ("ll", "≪"), ("gg", "≫"), ("in", "∈"), ("notin", "∉"), ("ni", "∋"),
    ("subset", "⊂"), ("supset", "⊃"), ("subseteq", "⊆"), ("supseteq", "⊇"), ("perp", "⊥"), ("parallel", "∥"), ("mid", "∣"),
    // Operators
    ("pm", "±"), ("mp", "∓"), ("times", "×"), ("div", "÷"), ("cdot", "·"), ("ast", "∗"), ("star", "⋆"), ("circ", "∘"), ("bullet", "•"),
    ("cup", "∪"), ("cap", "∩"), ("setminus", "∖"), ("wedge", "∧"), ("land", "∧"), ("vee", "∨"), ("lor", "∨"), ("neg", "¬"), ("lnot", "¬"),
    ("oplus", "⊕"), ("otimes", "⊗"), ("nabla", "∇"), ("partial", "∂"),
    // Arrows
    ("to", "→"), ("rightarrow", "→"), ("leftarrow", "←"), ("gets", "←"), ("leftrightarrow", "↔"), ("Rightarrow", "⇒"), ("Leftarrow", "⇐"),
    ("Leftrightarrow", "⇔"), ("implies", "⟹"), ("iff", "⟺"), ("mapsto", "↦"), ("uparrow", "↑"), ("downarrow", "↓"),
    ("longrightarrow", "⟶"), ("longleftarrow", "⟵"),
    // Misc
    ("infty", "∞"), ("forall", "∀"), ("exists", "∃"), ("nexists", "∄"), ("emptyset", "∅"), ("varnothing", "∅"), ("hbar", "ℏ"),
    ("ell", "ℓ"), ("Re", "ℜ"), ("Im", "ℑ"), ("aleph", "ℵ"), ("angle", "∠"), ("triangle", "△"), ("degree", "°"), ("prime", "′"),
    ("N", "ℕ"), ("natnums", "ℕ"), ("Z", "ℤ"), ("Q", "ℚ"), ("R", "ℝ"), ("Reals", "ℝ"), ("reals", "ℝ"), ("C", "ℂ"), ("Complex", "ℂ"), ("cnums", "ℂ"),
    ("ldots", "…"), ("cdots", "⋯"), ("vdots", "⋮"), ("ddots", "⋱"), ("dots", "…"), ("therefore", "∴"), ("because", "∵"),
    ("langle", "⟨"), ("rangle", "⟩"), ("lfloor", "⌊"), ("rfloor", "⌋"), ("lceil", "⌈"), ("rceil", "⌉"), ("|", "‖"),
    ("{", "{"), ("}", "}"), ("%", "%"), ("$", "$"), ("&", "&"), ("_", "_"), ("#", "#"),
    // Spacing
    (",", "\u{2009}"), (":", "\u{205F}"), (";", " "), ("quad", "\u{2003}"), ("qquad", "\u{2003}\u{2003}"), (" ", " "), ("!", ""),
    // Named functions are upright words.
    ("sin", "sin"), ("cos", "cos"), ("tan", "tan"), ("log", "log"), ("ln", "ln"), ("exp", "exp"), ("lim", "lim"), ("max", "max"),
    ("min", "min"), ("sup", "sup"), ("inf", "inf"), ("det", "det"), ("arg", "arg"), ("deg", "deg"), ("gcd", "gcd"), ("mod", "mod"),
    ("left", ""), ("right", ""), ("big", ""), ("Big", ""), ("bigg", ""), ("Bigg", ""), ("displaystyle", ""), ("limits", ""),
];

/// The Unicode for a `\command` that stands for a symbol (`symbol("alpha")` → `α`), without
/// the backslash. Some layout commands map to an empty string.
pub fn symbol(name: &str) -> Option<&'static str> {
    SYMBOLS.iter().find(|(k, _)| *k == name).map(|(_, v)| *v)
}

fn superscript(c: char) -> Option<char> {
    Some(match c {
        '0' => '⁰', '1' => '¹', '2' => '²', '3' => '³', '4' => '⁴', '5' => '⁵', '6' => '⁶', '7' => '⁷', '8' => '⁸', '9' => '⁹',
        '+' => '⁺', '-' => '⁻', '−' => '⁻', '=' => '⁼', '(' => '⁽', ')' => '⁾', 'n' => 'ⁿ', 'i' => 'ⁱ', 'a' => 'ᵃ', 'b' => 'ᵇ',
        'c' => 'ᶜ', 'd' => 'ᵈ', 'e' => 'ᵉ', 'f' => 'ᶠ', 'g' => 'ᵍ', 'h' => 'ʰ', 'j' => 'ʲ', 'k' => 'ᵏ', 'l' => 'ˡ', 'm' => 'ᵐ',
        'o' => 'ᵒ', 'p' => 'ᵖ', 'r' => 'ʳ', 's' => 'ˢ', 't' => 'ᵗ', 'u' => 'ᵘ', 'v' => 'ᵛ', 'w' => 'ʷ', 'x' => 'ˣ', 'y' => 'ʸ',
        'z' => 'ᶻ', 'T' => 'ᵀ', '′' => '′', ' ' => ' ', '*' => '*',
        _ => return None,
    })
}

fn subscript(c: char) -> Option<char> {
    Some(match c {
        '0' => '₀', '1' => '₁', '2' => '₂', '3' => '₃', '4' => '₄', '5' => '₅', '6' => '₆', '7' => '₇', '8' => '₈', '9' => '₉',
        '+' => '₊', '-' => '₋', '−' => '₋', '=' => '₌', '(' => '₍', ')' => '₎', 'a' => 'ₐ', 'e' => 'ₑ', 'h' => 'ₕ', 'i' => 'ᵢ',
        'j' => 'ⱼ', 'k' => 'ₖ', 'l' => 'ₗ', 'm' => 'ₘ', 'n' => 'ₙ', 'o' => 'ₒ', 'p' => 'ₚ', 'r' => 'ᵣ', 's' => 'ₛ', 't' => 'ₜ',
        'u' => 'ᵤ', 'v' => 'ᵥ', 'x' => 'ₓ', ' ' => ' ',
        _ => return None,
    })
}

fn double_struck(c: char) -> char {
    match c {
        'R' => 'ℝ', 'N' => 'ℕ', 'Z' => 'ℤ', 'Q' => 'ℚ', 'C' => 'ℂ', 'P' => 'ℙ', 'H' => 'ℍ',
        _ => c,
    }
}

struct Parser<'a> {
    chars: Vec<char>,
    pos: usize,
    _src: &'a str,
}

impl Parser<'_> {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    /// One argument: `{…}` or a single token.
    fn argument(&mut self) -> String {
        self.skip_spaces();
        match self.peek() {
            Some('{') => {
                self.pos += 1;
                self.until_close()
            }
            Some('\\') => self.command(),
            Some(c) => {
                self.pos += 1;
                c.to_string()
            }
            None => String::new(),
        }
    }

    fn skip_spaces(&mut self) {
        while self.peek() == Some(' ') {
            self.pos += 1;
        }
    }

    /// Converts until the `}` matching an already consumed `{`.
    fn until_close(&mut self) -> String {
        let mut out = String::new();
        while let Some(c) = self.peek() {
            if c == '}' {
                self.pos += 1;
                return out;
            }
            out.push_str(&self.token());
        }
        out
    }

    fn command(&mut self) -> String {
        self.pos += 1; // `\`
        let start = self.pos;
        while self.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
            self.pos += 1;
        }
        if self.pos == start {
            // A one-character command such as `\,` or `\{`.
            let c = self.peek().map(|c| c.to_string()).unwrap_or_default();
            self.pos += 1;
            return SYMBOLS.iter().find(|(k, _)| *k == c).map(|(_, v)| (*v).to_owned()).unwrap_or(c);
        }
        let name: String = self.chars[start..self.pos].iter().collect();
        match name.as_str() {
            "frac" | "dfrac" | "tfrac" => {
                let a = self.argument();
                let b = self.argument();
                format!("{}⁄{}", wrap(&a), wrap(&b))
            }
            "sqrt" => {
                self.skip_spaces();
                let index = if self.peek() == Some('[') {
                    self.pos += 1;
                    let mut idx = String::new();
                    while let Some(c) = self.peek() {
                        self.pos += 1;
                        if c == ']' {
                            break;
                        }
                        idx.push(c);
                    }
                    idx
                } else {
                    String::new()
                };
                let body = self.argument();
                let root = match index.as_str() {
                    "" => "√",
                    "3" => "∛",
                    "4" => "∜",
                    _ => "√",
                };
                format!("{root}{}", wrap(&body))
            }
            "text" | "textrm" | "mathrm" | "operatorname" | "mathbf" | "mathit" | "mathsf" | "boldsymbol" | "textbf" | "mbox" => self.argument(),
            "mathbb" => self.argument().chars().map(double_struck).collect(),
            "hat" => format!("{}\u{0302}", self.argument()),
            "bar" | "overline" => format!("{}\u{0305}", self.argument()),
            "vec" => format!("{}\u{20D7}", self.argument()),
            "dot" => format!("{}\u{0307}", self.argument()),
            "ddot" => format!("{}\u{0308}", self.argument()),
            "tilde" => format!("{}\u{0303}", self.argument()),
            "begin" | "end" => {
                self.argument();
                String::new()
            }
            _ => match SYMBOLS.iter().find(|(k, _)| *k == name) {
                Some((_, v)) => (*v).to_owned(),
                None => format!("\\{name}"),
            },
        }
    }

    fn script(&mut self, sup: bool) -> String {
        self.pos += 1; // `^` or `_`
        let arg = self.argument();
        let map = if sup { superscript } else { subscript };
        if arg.chars().all(|c| map(c).is_some()) {
            arg.chars().filter_map(map).collect()
        } else if sup {
            format!("^({arg})")
        } else {
            format!("_({arg})")
        }
    }

    fn token(&mut self) -> String {
        let Some(c) = self.peek() else { return String::new() };
        match c {
            '\\' => self.command(),
            '^' => self.script(true),
            '_' => self.script(false),
            '{' => {
                self.pos += 1;
                self.until_close()
            }
            '}' => {
                self.pos += 1;
                String::new()
            }
            '&' => {
                self.pos += 1;
                " ".into()
            }
            '-' => {
                self.pos += 1;
                "−".into()
            }
            '*' => {
                self.pos += 1;
                "∗".into()
            }
            '\'' => {
                self.pos += 1;
                "′".into()
            }
            _ => {
                self.pos += 1;
                c.to_string()
            }
        }
    }
}

/// Parenthesises multi-character fraction and root operands.
fn wrap(s: &str) -> String {
    if s.chars().count() <= 1 || (s.starts_with('(') && s.ends_with(')')) { s.to_owned() } else { format!("({s})") }
}

/// Readable Unicode for a LaTeX math expression.
pub fn latex_to_unicode(latex: &str) -> String {
    let mut p = Parser { chars: latex.trim().replace("\\\\", "; ").chars().collect(), pos: 0, _src: latex };
    let mut out = String::new();
    while p.pos < p.chars.len() {
        out.push_str(&p.token());
    }
    // Collapse runs of spaces left by removed commands.
    let mut tidy = String::with_capacity(out.len());
    for c in out.chars() {
        if c == ' ' && tidy.ends_with(' ') {
            continue;
        }
        tidy.push(c);
    }
    tidy.trim().to_owned()
}

/// What each character of a LaTeX expression shows as when the expression is drawn as
/// readable Unicode over its own source (so a caret in the source still lines up): one entry
/// per character, `None` for one that shows nothing. Each command, script or group shows its
/// Unicode (as [`latex_to_unicode`] writes it) on its first characters.
pub fn latex_by_char(latex: &str) -> Vec<Option<char>> {
    let mut p = Parser { chars: latex.chars().collect(), pos: 0, _src: latex };
    let len = p.chars.len();
    let mut out = Vec::with_capacity(len);
    while p.pos < len {
        let start = p.pos;
        let shown = if p.chars[start..].starts_with(&['\\', '\\']) {
            p.pos += 2;
            "; ".to_owned()
        } else {
            p.token()
        };
        p.pos = p.pos.clamp(start + 1, len);
        let mut shown = shown.chars();
        out.extend((start..p.pos).map(|_| shown.next()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::latex_to_unicode as u;

    /// What [`super::latex_by_char`] shows, and that it has an entry per character.
    fn shown(latex: &str) -> String {
        let by_char = super::latex_by_char(latex);
        assert_eq!(by_char.len(), latex.chars().count(), "{latex}");
        by_char.into_iter().flatten().collect()
    }

    #[test]
    fn by_char_shows_the_unicode_over_the_source() {
        assert_eq!(shown("\\{A,E\\}"), "{A,E}");
        assert_eq!(shown("d(\\{A,E\\},\\{B,C\\})=\\min(6,9)=6"), "d({A,E},{B,C})=min(6,9)=6");
        assert_eq!(shown("\\max(6,9)=9"), "max(6,9)=9");
        assert_eq!(shown("E = mc^2"), "E = mc²");
        assert_eq!(shown("\\sum_{i=1}^n a_i"), "∑ᵢ₌₁ⁿ aᵢ");
        assert_eq!(shown("\\frac{a+b}{2}"), "(a+b)⁄2");
        assert_eq!(shown("\\alpha \\le \\beta"), "α ≤ β");
        assert_eq!(shown("a \\\\ b"), "a ;  b");
        for s in ["\\", "{", "}", "^", "_", "\\frac{", "\\sqrt[", "x^{", "\\begin{", "a_", "é\\to"] {
            let _ = shown(s);
        }
    }

    #[test]
    fn common_expressions() {
        assert_eq!(u("E = mc^2"), "E = mc²");
        assert_eq!(u("x_i + x_{i+1}"), "xᵢ + xᵢ₊₁");
        assert_eq!(u("\\sum_{i=1}^n a_i"), "∑ᵢ₌₁ⁿ aᵢ");
        assert_eq!(u("\\frac{a+b}{2}"), "(a+b)⁄2");
        assert_eq!(u("\\sqrt{x^2 + y^2}"), "√(x² + y²)");
        assert_eq!(u("\\alpha \\le \\beta \\to \\infty"), "α ≤ β → ∞");
        assert_eq!(u("\\mathbb{R}^n"), "ℝⁿ");
        assert_eq!(u("x \\in \\R, n \\in \\N"), "x ∈ ℝ, n ∈ ℕ");
        assert_eq!(u("\\text{if } x > 0"), "if x > 0");
        assert_eq!(u("e^{i\\pi} + 1 = 0"), "e^(iπ) + 1 = 0");
        assert_eq!(u("\\unknown{x}"), "\\unknownx");
    }

    #[test]
    fn never_panics_on_broken_input() {
        for s in ["\\", "{", "}", "^", "_", "\\frac{", "\\sqrt[", "x^{", "\\begin{", "a_"] {
            let _ = u(s);
        }
    }
}
