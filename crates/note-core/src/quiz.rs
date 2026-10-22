//! Quiz questions, written the way the study site writes them, and their grading.
//!
//! A quiz block's text is one question: a `[kind]` line (the site's `### Q1 [mcq]` heading
//! is read too), the question in Markdown, the answer in the kind's own form, then
//! `Explanation:` and why:
//!
//! ```text
//! [mcq]
//! Which region of the spreadsheet holds the target mastery?
//!
//! - [ ] The topic-to-activity mapping
//! - [x] The rating for assumed and target mastery
//!
//! Explanation: The red region has one column for the end of semester.
//! ```
//!
//! | kind | answer |
//! |---|---|
//! | `mcq` | `- [x]` once among `- [ ]` options |
//! | `multi` | `- [x]` two or more times |
//! | `tf` | `answer: true` or `false` |
//! | `num` | `answer: 86.9`, optional `tolerance: 0.05` (or `2%`) and `unit: %` |
//! | `fill` | `answer: one | another` |
//! | `order` | a numbered list in the right order (shown shuffled) |
//! | `match` | `- left => right` lines (the right sides shown shuffled) |
//!
//! Grading follows the site: short answers ignore case, punctuation, a leading article, a
//! plural `s` and a small typo in long words; a number without a tolerance may be off by
//! half its last decimal.

/// The kinds of question.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Mcq,
    Multi,
    Tf,
    Num,
    Fill,
    Order,
    Match,
}

impl Kind {
    pub const ALL: [Kind; 7] = [Kind::Mcq, Kind::Multi, Kind::Tf, Kind::Num, Kind::Fill, Kind::Order, Kind::Match];

    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Mcq => "mcq",
            Kind::Multi => "multi",
            Kind::Tf => "tf",
            Kind::Num => "num",
            Kind::Fill => "fill",
            Kind::Order => "order",
            Kind::Match => "match",
        }
    }

    pub fn parse(s: &str) -> Option<Kind> {
        let s = s.trim().to_ascii_lowercase();
        Kind::ALL.into_iter().find(|k| k.as_str() == s)
    }

    /// What the question asks for, as the site labels it.
    pub fn label(self) -> &'static str {
        match self {
            Kind::Mcq => "Multiple choice",
            Kind::Multi => "Select all that apply",
            Kind::Tf => "True or false",
            Kind::Num => "Numeric answer",
            Kind::Fill => "Short answer",
            Kind::Order => "Put in the correct order",
            Kind::Match => "Match the pairs",
        }
    }
}

/// An option of a choice question (Markdown).
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub text: String,
    pub correct: bool,
}

/// The answer to a numeric question.
#[derive(Clone, Debug, PartialEq)]
pub struct Number {
    pub value: f64,
    /// Allowed difference, or a percentage of the value when `relative`.
    pub tolerance: f64,
    pub relative: bool,
    pub unit: String,
    /// The answer as written.
    pub text: String,
}

/// A parsed question. Texts are Markdown.
#[derive(Clone, Debug, PartialEq)]
pub struct Question {
    pub kind: Kind,
    pub stem: String,
    pub explanation: String,
    /// `mcq`, `multi`.
    pub choices: Vec<Choice>,
    /// `tf`.
    pub truth: Option<bool>,
    /// `num`.
    pub number: Option<Number>,
    /// `fill`: accepted answers.
    pub accept: Vec<String>,
    /// `order`: the steps in the right order.
    pub steps: Vec<String>,
    /// `match`: left and right, in matching pairs.
    pub pairs: Vec<(String, String)>,
}

/// What someone answered.
#[derive(Clone, Debug, PartialEq)]
pub enum Response {
    /// Chosen options (indices into [`Question::choices`]).
    Choices(Vec<usize>),
    Truth(bool),
    /// Typed (`num`, `fill`).
    Text(String),
    /// The steps as arranged (indices into [`Question::steps`]).
    Order(Vec<usize>),
    /// For each left side, the right side picked (an index into [`Question::pairs`]).
    Match(Vec<Option<usize>>),
}

/// Lines of a question with whether each is inside a ``` or ~~~ fence (fence lines count as
/// inside).
fn fenced(lines: &[&str]) -> Vec<bool> {
    let mut fence: Option<(char, usize)> = None;
    lines
        .iter()
        .map(|line| {
            let t = line.trim_start();
            let ch = t.chars().next().unwrap_or(' ');
            let run = t.chars().take_while(|c| *c == ch).count();
            let is_fence = (ch == '`' || ch == '~') && run >= 3;
            match fence {
                Some((c, n)) => {
                    if is_fence && ch == c && run >= n && t[run..].trim().is_empty() {
                        fence = None;
                    }
                    true
                }
                None if is_fence => {
                    fence = Some((ch, run));
                    true
                }
                None => false,
            }
        })
        .collect()
}

/// `- [ ] text` / `- [x] text`: (checked, text).
fn option_line(line: &str) -> Option<(bool, &str)> {
    let t = line.trim_start();
    let rest = t.strip_prefix(['-', '*', '+'])?;
    let rest = rest.strip_prefix(char::is_whitespace)?.trim_start();
    let rest = rest.strip_prefix('[')?;
    let mut chars = rest.chars();
    let mark = chars.next()?;
    if !matches!(mark, ' ' | 'x' | 'X') || chars.next()? != ']' {
        return None;
    }
    let text = &rest[2..];
    Some((mark != ' ', text.strip_prefix(' ').unwrap_or(text)))
}

/// `1. text` / `1) text`.
fn order_line(line: &str) -> Option<&str> {
    let t = line.trim_start();
    let digits = t.chars().take_while(char::is_ascii_digit).count();
    if digits == 0 {
        return None;
    }
    let rest = t[digits..].strip_prefix(['.', ')'])?;
    let text = rest.strip_prefix(char::is_whitespace)?;
    Some(text.trim_start())
}

/// `- left => right`.
fn match_line(line: &str) -> Option<(&str, &str)> {
    let t = line.trim_start();
    let rest = t.strip_prefix(['-', '*', '+'])?.strip_prefix(char::is_whitespace)?;
    let (l, r) = rest.split_once("=>")?;
    let (l, r) = (l.trim(), r.trim());
    (!l.is_empty() && !r.is_empty()).then_some((l, r))
}

/// `answer: …`, `tolerance: …`, `unit: …`.
fn key_value(line: &str) -> Option<(String, &str)> {
    let (k, v) = line.split_once(':')?;
    let k = k.trim().to_ascii_lowercase();
    matches!(k.as_str(), "answer" | "tolerance" | "unit").then(|| (k, v.trim()))
}

/// The `Explanation:` line: what follows it on the line, and whether it is quoted (`> `).
fn explanation_line(line: &str) -> Option<(&str, bool)> {
    let mut t = line.trim_start();
    let quoted = t.starts_with('>');
    if quoted {
        t = t[1..].strip_prefix(' ').unwrap_or(&t[1..]);
    }
    let t = t.trim_start_matches('*').trim_start();
    if !t.get(..11).is_some_and(|w| w.eq_ignore_ascii_case("explanation")) {
        return None;
    }
    let rest = t[11..].trim_start().trim_start_matches('*').trim_start();
    let rest = rest.strip_prefix(':')?;
    Some((rest.trim_start().trim_start_matches('*').trim_start(), quoted))
}

fn is_indented(line: &str) -> bool {
    line.starts_with('\t') || (line.starts_with("  ") && !line.trim().is_empty())
}

fn trim_blank<'a>(lines: &[&'a str]) -> Vec<&'a str> {
    let start = lines.iter().position(|l| !l.trim().is_empty()).unwrap_or(lines.len());
    let end = lines.iter().rposition(|l| !l.trim().is_empty()).map_or(start, |i| i + 1);
    lines[start..end].to_vec()
}

/// Splits lines at the last run of list items `is_item` matches (outside fences): the lines
/// before it, and each item with its continuation lines (indented, or after a blank line
/// between items).
fn last_run<'a>(lines: &[&'a str], is_item: impl Fn(&str) -> bool) -> (Vec<&'a str>, Vec<Vec<&'a str>>) {
    let inside = fenced(lines);
    let marks: Vec<bool> = lines.iter().zip(&inside).map(|(l, f)| !f && is_item(l)).collect();
    let Some(last) = marks.iter().rposition(|m| *m) else { return (lines.to_vec(), Vec::new()) };
    let mut start = last;
    let mut i = last;
    while i > 0 {
        i -= 1;
        if marks[i] {
            start = i;
            continue;
        }
        let t = lines[i];
        // A blank or indented line belongs to the run when an item comes above it.
        if t.trim().is_empty() || is_indented(t) {
            let above = (0..i).rev().find(|&k| marks[k] || (!lines[k].trim().is_empty() && !is_indented(lines[k])));
            if above.is_some_and(|k| marks[k]) {
                continue;
            }
        }
        break;
    }
    let mut items: Vec<Vec<&str>> = Vec::new();
    for k in start..lines.len() {
        if marks[k] {
            items.push(vec![lines[k]]);
        } else if let Some(item) = items.last_mut()
            && (k <= last || is_indented(lines[k]))
        {
            item.push(lines[k]);
        }
    }
    (lines[..start].to_vec(), items)
}

/// An item's text: its first line after the marker, then its continuation lines.
fn item_text(first: &str, rest: &[&str], join: &str) -> String {
    let mut parts = vec![first.trim().to_owned()];
    parts.extend(rest.iter().map(|l| l.trim().to_owned()).filter(|l| !l.is_empty()));
    parts.join(join).trim().to_owned()
}

/// A number as written in an answer: `1,000`, `3/4`, `86.9`, `2%`.
fn parse_number(s: &str) -> Option<f64> {
    let s: String = s.chars().filter(|c| *c != ',' && !c.is_whitespace()).collect();
    if let Some((a, b)) = s.split_once('/') {
        let (a, b) = (a.parse::<f64>().ok()?, b.parse::<f64>().ok()?);
        return (b != 0.0).then(|| a / b);
    }
    s.strip_suffix('%').unwrap_or(&s).parse::<f64>().ok().filter(|v| v.is_finite())
}

/// Reads one question. The error says what's missing, for showing under the source.
pub fn parse(source: &str) -> Result<Question, String> {
    let lines: Vec<&str> = source.lines().collect();
    let head = lines.iter().position(|l| !l.trim().is_empty()).ok_or("Write a question: start with a line such as [mcq].")?;
    let kind = head_kind(lines[head]).ok_or("The first line names the kind of question: [mcq], [multi], [tf], [num], [fill], [order] or [match].")?;
    let body = &lines[head + 1..];

    // The explanation: from the first "Explanation:" outside a fence.
    let inside = fenced(body);
    let ex = body.iter().zip(&inside).position(|(l, f)| !f && explanation_line(l).is_some());
    let (spec, explanation) = match ex {
        Some(i) => {
            let (first, quoted) = explanation_line(body[i]).expect("found above");
            let mut text = vec![first.to_owned()];
            text.extend(body[i + 1..].iter().map(|l| if quoted { l.trim_start().strip_prefix('>').map_or(*l, |r| r.strip_prefix(' ').unwrap_or(r)).to_owned() } else { (*l).to_owned() }));
            (&body[..i], text.join("\n").trim().to_owned())
        }
        None => (body, String::new()),
    };

    // answer / tolerance / unit lines, for the kinds that use them.
    let mut answers: Vec<&str> = Vec::new();
    let (mut tolerance, mut unit) = (None, String::new());
    let mut rest: Vec<&str> = Vec::new();
    let inside = fenced(spec);
    for (l, f) in spec.iter().zip(&inside) {
        match key_value(l).filter(|_| !f && matches!(kind, Kind::Num | Kind::Fill | Kind::Tf)) {
            Some((k, v)) if k == "answer" => answers.push(v),
            Some((k, v)) if k == "tolerance" => tolerance = Some(v.to_owned()),
            Some((_, v)) => unit = v.to_owned(),
            None => rest.push(l),
        }
    }
    let stem_of = |lines: &[&str]| trim_blank(lines).join("\n");
    let mut q = Question { kind, stem: String::new(), explanation, choices: Vec::new(), truth: None, number: None, accept: Vec::new(), steps: Vec::new(), pairs: Vec::new() };

    match kind {
        Kind::Mcq | Kind::Multi => {
            let (before, items) = last_run(spec, |l| option_line(l).is_some());
            q.stem = stem_of(&before);
            q.choices = items
                .iter()
                .map(|item| {
                    let (correct, first) = option_line(item[0]).expect("an option line");
                    Choice { text: item_text(first, &item[1..], "\n"), correct }
                })
                .collect();
            let right = q.choices.iter().filter(|c| c.correct).count();
            if q.choices.len() < 2 {
                return Err("Write the options as \"- [ ] option\", with \"- [x]\" for the right one.".into());
            }
            if right == 0 {
                return Err("Mark the right option with \"- [x]\".".into());
            }
            if kind == Kind::Mcq && right > 1 {
                return Err("[mcq] has one right option; use [multi] for several.".into());
            }
        }
        Kind::Tf => {
            let given = answers.first().map(|a| a.trim_matches(['.', '*', '_', '`']).trim().to_ascii_lowercase());
            q.truth = match given.as_deref() {
                Some("true" | "t" | "yes") => Some(true),
                Some("false" | "f" | "no") => Some(false),
                _ => None,
            };
            q.stem = stem_of(&rest);
            // Or two options, True and False, one marked.
            if q.truth.is_none() {
                let (before, items) = last_run(spec, |l| option_line(l).is_some());
                if items.len() == 2 {
                    let labels: Vec<(bool, String)> = items.iter().filter_map(|i| option_line(i[0])).map(|(c, t)| (c, t.trim_matches(['.', '*', '_', '`']).trim().to_ascii_lowercase())).collect();
                    if labels.iter().any(|(_, t)| t == "true") && labels.iter().any(|(_, t)| t == "false") {
                        q.truth = labels.iter().find(|(c, _)| *c).map(|(_, t)| t == "true");
                        q.stem = stem_of(&before);
                    }
                }
            }
            if q.truth.is_none() {
                return Err("Add a line \"answer: true\" or \"answer: false\".".into());
            }
        }
        Kind::Num => {
            q.stem = stem_of(&rest);
            let written = answers.first().copied().unwrap_or("");
            let value = parse_number(written).ok_or("Add a line \"answer: 42\" (a number).")?;
            let (tolerance, relative) = match &tolerance {
                Some(t) => (parse_number(t).filter(|v| *v >= 0.0).ok_or("The tolerance is a number, or a percentage such as 2%.")?, t.trim().ends_with('%')),
                // Half the last decimal written: "86.9" accepts 86.85 to 86.95.
                None => (written.split_once('.').map_or(0.0, |(_, d)| 0.5 * 10f64.powi(-(d.chars().take_while(char::is_ascii_digit).count() as i32))), false),
            };
            q.number = Some(Number { value, tolerance, relative, unit, text: written.to_owned() });
        }
        Kind::Fill => {
            q.stem = stem_of(&rest);
            q.accept = answers.iter().flat_map(|a| a.split('|')).map(|a| a.trim().to_owned()).filter(|a| !a.is_empty()).collect();
            if q.accept.is_empty() {
                return Err("Add a line \"answer: word\" (several accepted answers separated by |).".into());
            }
        }
        Kind::Order => {
            let (before, items) = last_run(spec, |l| order_line(l).is_some());
            q.stem = stem_of(&before);
            q.steps = items.iter().map(|item| item_text(order_line(item[0]).expect("an order line"), &item[1..], " ")).collect();
            if q.steps.len() < 2 {
                return Err("Write the steps as a numbered list, in the right order.".into());
            }
        }
        Kind::Match => {
            let (before, items) = last_run(spec, |l| match_line(l).is_some());
            q.stem = stem_of(&before);
            q.pairs = items.iter().filter_map(|item| match_line(item[0])).map(|(l, r)| (l.to_owned(), r.to_owned())).collect();
            if q.pairs.len() < 2 {
                return Err("Write the pairs as \"- left => right\".".into());
            }
        }
    }
    if q.stem.is_empty() {
        return Err("Write the question under the first line.".into());
    }
    Ok(q)
}

/// `[mcq]`, or the site's `### Q1 [mcq]`.
fn head_kind(line: &str) -> Option<Kind> {
    let t = line.trim();
    let t = t.strip_prefix("###").map(str::trim_start).unwrap_or(t);
    let t = if t.starts_with(['Q', 'q']) { t[1..].trim_start_matches(|c: char| c.is_ascii_digit()).trim_start() } else { t };
    let inner = t.strip_prefix('[')?.split_once(']')?.0;
    Kind::parse(inner)
}

/// The site's quiz section split into questions: each `### Qn [kind]` heading and the lines
/// up to the next, as quiz block text (`[kind]` first).
pub fn split_section(section: &str) -> Vec<String> {
    let lines: Vec<&str> = section.lines().collect();
    let inside = fenced(&lines);
    let mut out: Vec<Vec<String>> = Vec::new();
    for (l, f) in lines.iter().zip(&inside) {
        if !f && l.trim_start().starts_with("###") {
            match head_kind(l) {
                Some(kind) => out.push(vec![format!("[{}]", kind.as_str())]),
                None => out.push(Vec::new()),
            }
            continue;
        }
        if let Some(q) = out.last_mut()
            && !q.is_empty()
        {
            q.push((*l).to_owned());
        }
    }
    out.into_iter().filter(|q| !q.is_empty()).map(|q| q.join("\n").trim_end().to_owned()).collect()
}

/// Lower case without accents, punctuation, a leading article or extra spaces.
fn norm_text(s: &str) -> String {
    let lower: String = s.to_lowercase().chars().map(strip_accent).collect();
    let spaced: String = lower.chars().map(|c| if matches!(c, '-' | '_' | '/') { ' ' } else { c }).filter(|c| c.is_ascii_alphanumeric() || c.is_whitespace()).collect();
    let t = spaced.split_whitespace().collect::<Vec<_>>().join(" ");
    for article in ["the ", "a ", "an "] {
        if let Some(rest) = t.strip_prefix(article) {
            return rest.to_owned();
        }
    }
    t
}

/// Latin letters with an accent → the plain letter (what NFKD and dropping marks gives).
fn strip_accent(c: char) -> char {
    const FROM: &str = "àáâãäåèéêëìíîïòóôõöùúûüýÿñç";
    const TO: &str = "aaaaaaeeeeiiiiooooouuuuyync";
    FROM.chars().position(|f| f == c).and_then(|i| TO.chars().nth(i)).unwrap_or(c)
}

fn levenshtein(a: &[char], b: &[char]) -> usize {
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i];
        for j in 1..=b.len() {
            cur.push((prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + usize::from(a[i - 1] != b[j - 1])));
        }
        prev = cur;
    }
    prev[b.len()]
}

/// Whether a typed short answer matches an accepted one.
pub fn same_text(typed: &str, accepted: &str) -> bool {
    let norm = |s: &str| {
        let n = norm_text(s);
        if n.is_empty() { s.trim().to_lowercase() } else { n }
    };
    let (a, b) = (norm(typed), norm(accepted));
    if a.is_empty() || b.is_empty() {
        return false;
    }
    let squash = |s: &str| s.replace(' ', "");
    if a == b || squash(&a) == squash(&b) {
        return true;
    }
    let (sa, sb) = (a.strip_suffix('s').unwrap_or(&a), b.strip_suffix('s').unwrap_or(&b));
    if sa == sb || squash(sa) == squash(sb) {
        return true;
    }
    let (x, y): (Vec<char>, Vec<char>) = (squash(&a).chars().collect(), squash(&b).chars().collect());
    let shorter = x.len().min(y.len());
    let allowed = if shorter >= 12 {
        2
    } else if shorter >= 6 {
        1
    } else {
        0
    };
    allowed > 0 && x.len().abs_diff(y.len()) <= allowed && levenshtein(&x, &y) <= allowed
}

/// The first number in typed text (`1,000`, `3/4`, `-2.5e3`, `86.9 %`).
pub fn typed_number(s: &str) -> Option<f64> {
    let s: String = s.trim().to_lowercase().replace(',', "").chars().map(|c| if matches!(c, '\u{2212}' | '\u{2013}' | '\u{2014}') { '-' } else { c }).collect();
    let number_at = |t: &str| -> Option<(f64, usize)> {
        let b = t.as_bytes();
        let mut i = 0;
        if i < b.len() && (b[i] == b'-' || b[i] == b'+') {
            i += 1;
        }
        let digits_from = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i < b.len() && b[i] == b'.' {
            i += 1;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
        }
        if !t[digits_from..i].chars().any(|c| c.is_ascii_digit()) {
            return None;
        }
        // An exponent only when digits follow it.
        if i < b.len() && b[i] == b'e' {
            let mut j = i + 1;
            if j < b.len() && (b[j] == b'-' || b[j] == b'+') {
                j += 1;
            }
            if j < b.len() && b[j].is_ascii_digit() {
                while j < b.len() && b[j].is_ascii_digit() {
                    j += 1;
                }
                i = j;
            }
        }
        t[..i].parse::<f64>().ok().map(|v| (v, i))
    };
    // A fraction at the start: "3/4".
    if let Some((a, end)) = number_at(&s) {
        let rest = s[end..].trim_start();
        if let Some(after) = rest.strip_prefix('/')
            && let Some((b, _)) = number_at(after.trim_start())
        {
            return Some(a / b);
        }
    }
    (0..s.len()).filter(|&i| s.is_char_boundary(i)).find_map(|i| number_at(&s[i..]).map(|(v, _)| v)).filter(|v| v.is_finite())
}

/// Whether the response is complete enough to check.
pub fn answered(q: &Question, r: &Response) -> bool {
    match (q.kind, r) {
        (Kind::Mcq, Response::Choices(c)) => c.len() == 1,
        (Kind::Multi, Response::Choices(c)) => !c.is_empty(),
        (Kind::Tf, Response::Truth(_)) => true,
        (Kind::Num | Kind::Fill, Response::Text(t)) => !t.trim().is_empty(),
        (Kind::Order, Response::Order(_)) => true,
        (Kind::Match, Response::Match(picks)) => picks.len() == q.pairs.len() && picks.iter().all(Option::is_some),
        _ => false,
    }
}

/// Whether the response is right.
pub fn grade(q: &Question, r: &Response) -> bool {
    match r {
        Response::Choices(chosen) => {
            let want: Vec<usize> = q.choices.iter().enumerate().filter(|(_, c)| c.correct).map(|(i, _)| i).collect();
            let mut got = chosen.clone();
            got.sort_unstable();
            got.dedup();
            matches!(q.kind, Kind::Mcq | Kind::Multi) && got == want
        }
        Response::Truth(t) => q.truth == Some(*t),
        Response::Text(typed) => match q.kind {
            Kind::Num => {
                let (Some(n), Some(x)) = (&q.number, typed_number(typed)) else { return false };
                let tol = if n.relative { n.value.abs() * n.tolerance / 100.0 } else { n.tolerance };
                (x - n.value).abs() <= tol + 1e-12 * n.value.abs().max(1.0)
            }
            Kind::Fill => q.accept.iter().any(|a| same_text(typed, a)),
            _ => false,
        },
        Response::Order(seq) => q.kind == Kind::Order && seq.len() == q.steps.len() && seq.iter().enumerate().all(|(i, v)| i == *v),
        Response::Match(picks) => q.kind == Kind::Match && picks.len() == q.pairs.len() && picks.iter().enumerate().all(|(i, p)| *p == Some(i)),
    }
}

/// The right answer in words, for showing after a wrong one.
pub fn answer_text(q: &Question) -> String {
    match q.kind {
        Kind::Mcq | Kind::Multi => q.choices.iter().filter(|c| c.correct).map(|c| c.text.clone()).collect::<Vec<_>>().join("; "),
        Kind::Tf => if q.truth == Some(true) { "True" } else { "False" }.into(),
        Kind::Num => q.number.as_ref().map(|n| if n.unit.is_empty() { n.text.clone() } else { format!("{} {}", n.text, n.unit) }).unwrap_or_default(),
        Kind::Fill => q.accept.first().cloned().unwrap_or_default(),
        Kind::Order => q.steps.iter().enumerate().map(|(i, s)| format!("{}. {s}", i + 1)).collect::<Vec<_>>().join("  "),
        Kind::Match => q.pairs.iter().map(|(l, r)| format!("{l} → {r}")).collect::<Vec<_>>().join("; "),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MCQ: &str = "[mcq]\nWhich region answers this?\n\n- [ ] The topic-to-activity mapping\n- [x] The rating for assumed and target mastery\n- [ ] The classification of component types\n\nExplanation: The red region, \"Knowledge level {1..3} or n.a.\", has one column for the end.";

    #[test]
    fn reads_a_multiple_choice_question() {
        let q = parse(MCQ).unwrap();
        assert_eq!(q.kind, Kind::Mcq);
        assert_eq!(q.stem, "Which region answers this?");
        assert_eq!(q.choices.len(), 3);
        assert!(q.choices[1].correct && !q.choices[0].correct);
        assert!(q.explanation.starts_with("The red region"));
        assert!(grade(&q, &Response::Choices(vec![1])));
        assert!(!grade(&q, &Response::Choices(vec![0])));
        assert!(!answered(&q, &Response::Choices(vec![])));
    }

    #[test]
    fn reads_the_sites_heading_and_a_multi_line_stem_with_a_list_inside() {
        let src = "### Q6 [multi]\nWhich are entries? Select all that apply.\n\n```\n- [x] not an option, inside a fence\n```\n\n- [x] Question setters\n- [x] People affected\n- [ ] Inferred data\n\nExplanation: The people column lists data owners and others.";
        let q = parse(src).unwrap();
        assert_eq!(q.kind, Kind::Multi);
        assert!(q.stem.contains("```"), "the fenced block stays in the stem: {}", q.stem);
        assert_eq!(q.choices.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(), ["Question setters", "People affected", "Inferred data"]);
        assert!(grade(&q, &Response::Choices(vec![1, 0])));
        assert!(!grade(&q, &Response::Choices(vec![0])), "all the right ones");
        assert!(!grade(&q, &Response::Choices(vec![0, 1, 2])), "and none of the wrong ones");
    }

    #[test]
    fn true_or_false_by_answer_line_or_by_options() {
        let q = parse("[tf]\nThe OLM lets staff grade students.\n\nanswer: false\n\nExplanation: It lets you track your own learning.").unwrap();
        assert_eq!(q.truth, Some(false));
        assert_eq!(q.stem, "The OLM lets staff grade students.");
        assert!(grade(&q, &Response::Truth(false)) && !grade(&q, &Response::Truth(true)));
        let q = parse("[tf]\nWater is wet.\n\n- [x] True\n- [ ] False\n\nExplanation: Yes.").unwrap();
        assert_eq!(q.truth, Some(true));
        assert_eq!(q.stem, "Water is wet.");
    }

    #[test]
    fn numbers_with_tolerances_units_and_implied_precision() {
        let q = parse("[num]\nWhat percentage? (one decimal place)\n\nanswer: 86.9\ntolerance: 0.05\nunit: %\n\nExplanation: 73 / 84 = 0.869.").unwrap();
        let n = q.number.as_ref().unwrap();
        assert_eq!((n.value, n.tolerance, n.relative, n.unit.as_str()), (86.9, 0.05, false, "%"));
        assert!(grade(&q, &Response::Text("86.9".into())));
        assert!(grade(&q, &Response::Text("86.9 %".into())));
        assert!(!grade(&q, &Response::Text("87".into())));
        assert_eq!(answer_text(&q), "86.9 %");

        let q = parse("[num]\nHow many remained?\n\nanswer: 27\n\nExplanation: 68 - 38 - 3 = 27.").unwrap();
        assert!(grade(&q, &Response::Text("27".into())) && !grade(&q, &Response::Text("27.4".into())));
        let q = parse("[num]\nPi?\n\nanswer: 3.14\n\nExplanation: About.").unwrap();
        assert!(grade(&q, &Response::Text("3.144".into())) && !grade(&q, &Response::Text("3.146".into())), "half the last decimal");
        let q = parse("[num]\nAbout?\n\nanswer: 200\ntolerance: 5%\n\nExplanation: Roughly.").unwrap();
        assert!(grade(&q, &Response::Text("209".into())) && !grade(&q, &Response::Text("211".into())));
        let q = parse("[num]\nA fraction?\n\nanswer: 0.75\n\nExplanation: Three quarters.").unwrap();
        assert!(grade(&q, &Response::Text("3/4".into())));
        let q = parse("[num]\nHow many?\n\nanswer: 1,000\n\nExplanation: A thousand.").unwrap();
        assert!(grade(&q, &Response::Text("1,000".into())) && grade(&q, &Response::Text("1000 records".into())));
    }

    #[test]
    fn short_answers_forgive_case_articles_plurals_and_small_typos() {
        let q = parse("[fill]\nWhat role does it play? (one word)\n\nanswer: confounder | confounding variable\n\nExplanation: The caption calls it the confounder.").unwrap();
        assert_eq!(q.accept, ["confounder", "confounding variable"]);
        for typed in ["confounder", "Confounder.", "the confounder", "confounders", "Confounding-variable", "confounding varaible"] {
            assert!(grade(&q, &Response::Text(typed.into())), "{typed}");
        }
        for typed in ["collider", "", "con"] {
            assert!(!grade(&q, &Response::Text(typed.into())), "{typed}");
        }
        assert!(same_text("Café", "cafe"));
    }

    #[test]
    fn order_and_match() {
        let q = parse("[order]\nStrongest to weakest.\n\n1. Meta-analyses\n2. Randomized controlled trials\n3. Cohort studies\n\nExplanation: The pyramid puts syntheses on top.").unwrap();
        assert_eq!(q.steps, ["Meta-analyses", "Randomized controlled trials", "Cohort studies"]);
        assert!(grade(&q, &Response::Order(vec![0, 1, 2])) && !grade(&q, &Response::Order(vec![1, 0, 2])));
        let q = parse("[match]\nMatch each component with its type.\n\n- Not in scope => Misconception\n- Self-assess => Attitude\n- Skills => Knowledge (assumed)\n\nExplanation: The green column classifies.").unwrap();
        assert_eq!(q.pairs[1], ("Self-assess".to_owned(), "Attitude".to_owned()));
        assert!(!answered(&q, &Response::Match(vec![Some(0), None, Some(2)])));
        assert!(grade(&q, &Response::Match(vec![Some(0), Some(1), Some(2)])));
        assert!(!grade(&q, &Response::Match(vec![Some(1), Some(0), Some(2)])));
    }

    #[test]
    fn says_what_is_missing() {
        assert!(parse("").is_err());
        assert!(parse("Just text").unwrap_err().contains("[mcq]"));
        assert!(parse("[mcq]\nQ?\n\n- [ ] a\n- [ ] b").unwrap_err().contains("- [x]"));
        assert!(parse("[mcq]\nQ?\n\n- [x] a\n- [x] b").unwrap_err().contains("[multi]"));
        assert!(parse("[num]\nQ?\n\nanswer: lots").unwrap_err().contains("number"));
        assert!(parse("[essay]\nQ?").is_err());
        assert!(parse("[tf]\nExplanatio– a dash at byte 10.\n\nanswer: true\n\nExplanation: Fine.").is_ok(), "no slicing inside a character");
    }

    #[test]
    fn splits_the_sites_quiz_section() {
        let section = "### Q1 [mcq]\nFirst?\n\n- [x] a\n- [ ] b\n\nExplanation: Because.\n\n### Q2 [tf]\nSecond.\n\nanswer: true\n\nExplanation: So.\n";
        let qs = split_section(section);
        assert_eq!(qs.len(), 2);
        assert!(qs[0].starts_with("[mcq]\nFirst?") && qs[0].ends_with("Because."));
        assert_eq!(parse(&qs[1]).unwrap().truth, Some(true));
    }
}
