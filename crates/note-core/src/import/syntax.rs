//! Markdown dialects, rewritten to the CommonMark the parser reads: Obsidian's front matter,
//! `[[wikilinks]]`, `![[embeds]]`, `> [!note]` callouts, `==highlights==`, `%%comments%%`
//! and `^block-ids`, and the `<aside>` callouts of Notion's export.
//!
//! Wikilinks become ordinary links to `wikilink:{target}` that the planner resolves by name.
//! Code (fenced blocks and backtick spans) is left alone.

/// Link scheme of rewritten wikilinks; the target is percent-encoded.
pub const WIKILINK: &str = "wikilink:";

/// Properties of a page (front matter, a Notion database row): name and value.
pub type Properties = Vec<(String, String)>;

/// Splits YAML front matter (`---` … `---` at the very top) off a note. Only the simple
/// forms notes use are read: `key: value`, `key: [a, b]` and `key:` followed by `- item`
/// lines; anything else is kept as text.
pub fn front_matter(text: &str) -> (Properties, &str) {
    let Some(rest) = text.strip_prefix("---\n").or_else(|| text.strip_prefix("---\r\n")) else { return (Vec::new(), text) };
    let mut end = None;
    let mut offset = 0;
    for line in rest.split_inclusive('\n') {
        if matches!(line.trim_end(), "---" | "...") {
            end = Some((offset, offset + line.len()));
            break;
        }
        offset += line.len();
    }
    let Some((yaml_end, body_start)) = end else { return (Vec::new(), text) };
    let mut props: Properties = Vec::new();
    for line in rest[..yaml_end].lines() {
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        let item = line.trim_start().strip_prefix("- ").or_else(|| (line.trim() == "-").then_some(""));
        if line.starts_with([' ', '\t', '-'])
            && let Some(item) = item
            && let Some((_, value)) = props.last_mut()
        {
            let item = unquote(item.trim());
            if !item.is_empty() {
                if !value.is_empty() {
                    value.push_str(", ");
                }
                value.push_str(&item);
            }
            continue;
        }
        if let Some((key, value)) = line.split_once(':') {
            let value = value.trim();
            let value = match value.strip_prefix('[').and_then(|v| v.strip_suffix(']')) {
                Some(list) => list.split(',').map(|v| unquote(v.trim())).filter(|v| !v.is_empty()).collect::<Vec<_>>().join(", "),
                None => unquote(value),
            };
            props.push((key.trim().to_owned(), value));
        }
    }
    (props, &rest[body_start..])
}

fn unquote(s: &str) -> String {
    let s = s.trim();
    for q in ['"', '\''] {
        if s.len() >= 2 && s.starts_with(q) && s.ends_with(q) {
            return s[1..s.len() - 1].to_owned();
        }
    }
    s.to_owned()
}

/// Percent-encodes a wikilink target so it survives as a link destination.
fn encode(target: &str) -> String {
    let mut out = String::new();
    for c in target.chars() {
        match c {
            ' ' | '%' | '(' | ')' | '<' | '>' | '[' | ']' | '\\' | '"' | '\t' => {
                let mut buf = [0; 4];
                for b in c.encode_utf8(&mut buf).bytes() {
                    out.push_str(&format!("%{b:02X}"));
                }
            }
            _ => out.push(c),
        }
    }
    out
}

fn escape_label(s: &str) -> String {
    s.replace('\\', "\\\\").replace('[', "\\[").replace(']', "\\]")
}

/// Extensions shown as images.
pub fn is_image_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    [".png", ".jpg", ".jpeg", ".gif", ".webp", ".bmp", ".svg", ".avif", ".heic"].iter().any(|e| lower.ends_with(e))
}

/// A wikilink's inside (`target#heading|alias`) as a Markdown link.
fn wikilink(inner: &str, embed: bool) -> String {
    let (target, alias) = match inner.split_once('|') {
        Some((t, a)) => (t.trim(), Some(a.trim())),
        None => (inner.trim(), None),
    };
    let page = target.split('#').next().unwrap_or(target).trim();
    let name = page.rsplit('/').next().unwrap_or(page);
    let has_ext = name.rsplit_once('.').is_some_and(|(_, ext)| !ext.is_empty() && ext.len() <= 5 && !ext.eq_ignore_ascii_case("md"));
    if embed && is_image_name(name) {
        // `![[pic.png|300]]`: the alias is a width, not a caption.
        let caption = alias.filter(|a| !a.chars().all(|c| c.is_ascii_digit() || c == 'x')).unwrap_or("");
        return format!("![{}]({WIKILINK}{})", escape_label(caption), encode(page));
    }
    let label = match alias {
        Some(a) if !a.is_empty() => a.to_owned(),
        _ if page.is_empty() => target.trim_start_matches('#').to_owned(),
        _ if has_ext => name.to_owned(),
        _ => name.strip_suffix(".md").unwrap_or(name).to_owned(),
    };
    if page.is_empty() {
        // `[[#Heading]]`: a link within the note; keep the words.
        return escape_label(&label);
    }
    format!("[{}]({WIKILINK}{})", escape_label(&label), encode(page))
}

/// Rewrites one line's inline syntax outside backtick code spans.
fn inline(line: &str, obsidian: bool) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    loop {
        // Code spans pass through untouched.
        let Some(tick) = rest.find('`') else {
            out.push_str(&inline_text(rest, obsidian));
            break;
        };
        out.push_str(&inline_text(&rest[..tick], obsidian));
        let run = rest[tick..].chars().take_while(|c| *c == '`').count();
        let fence = &rest[tick..tick + run];
        match rest[tick + run..].find(fence) {
            Some(close) => {
                let end = tick + run + close + run;
                out.push_str(&rest[tick..end]);
                rest = &rest[end..];
            }
            None => {
                out.push_str(&rest[tick..]);
                break;
            }
        }
    }
    out
}

fn inline_text(text: &str, obsidian: bool) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        if rest.starts_with('$')
            && !out.ends_with('\\')
            && let Some((math, len)) = inline_math(rest)
        {
            out.push_str(&math);
            rest = &rest[len..];
            continue;
        }
        if let Some(after) = rest.strip_prefix("](")
            && let Some((dest, len)) = unpaired_destination(after)
        {
            out.push_str("](");
            out.push_str(&dest);
            rest = &after[len..];
            continue;
        }
        if let Some(after) = rest.strip_prefix("![[").or_else(|| rest.strip_prefix("[["))
            && let Some(close) = after.find("]]")
            && !after[..close].contains('\n')
            && !after[..close].trim().is_empty()
        {
            out.push_str(&wikilink(&after[..close], rest.starts_with('!')));
            rest = &after[close + 2..];
            continue;
        }
        if obsidian
            && let Some(after) = rest.strip_prefix("==")
            && let Some(close) = after.find("==")
            && close > 0
            && !after.starts_with(' ')
            && !after[..close].ends_with(' ')
        {
            out.push_str(&format!("<mark>{}</mark>", &after[..close]));
            rest = &after[close + 2..];
            continue;
        }
        let c = rest.chars().next().expect("not empty");
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// An inline equation at the start of `rest` whose end has to change, and the length it
/// replaces. Notion writes one that ends in TeX spaces (`a\ `) as `$a\ \$`, but a `$` after a
/// space or a `\` doesn't close an equation: that tail is dropped (it shows as nothing).
fn inline_math(rest: &str) -> Option<(String, usize)> {
    let after = rest.strip_prefix('$')?;
    if after.is_empty() || after.starts_with(['$', ' ', '\t']) {
        return None;
    }
    let close = after.find('$')?;
    let body = &after[..close];
    let kept = body.trim_end_matches([' ', '\\']);
    // Only TeX: `$5 and \$6` is prices.
    (kept.len() < body.len() && kept.contains(['\\', '_', '^', '{', '='])).then(|| (format!("${kept}$"), close + 2))
}

/// The destination of a link (after `](`) when its parentheses don't pair up, with them
/// encoded, and the length it replaces. Notion shortens long folder names, which can cut off
/// a `)`: `](Boosting%20(AdaBoost/image.png)` would not be a link.
fn unpaired_destination(after: &str) -> Option<(String, usize)> {
    let run = &after[..after.find(char::is_whitespace).unwrap_or(after.len())];
    let close = run.rfind(')')?;
    let dest = &run[..close];
    if dest.starts_with('<') || dest.matches('(').count() == dest.matches(')').count() {
        return None;
    }
    Some((format!("{})", dest.replace('(', "%28").replace(')', "%29")), close + 1))
}

/// Obsidian's callout types and the emoji they get.
fn callout_emoji(kind: &str) -> &'static str {
    match kind.to_lowercase().as_str() {
        "tip" | "hint" | "important" => "💡",
        "info" => "ℹ️",
        "todo" => "☑️",
        "success" | "check" | "done" => "✅",
        "question" | "help" | "faq" => "❓",
        "warning" | "caution" | "attention" => "⚠️",
        "failure" | "fail" | "missing" => "❌",
        "danger" | "error" => "⚡",
        "bug" => "🐛",
        "example" => "📋",
        "quote" | "cite" => "💬",
        "abstract" | "summary" | "tldr" => "📝",
        _ => "📌",
    }
}

/// `> [!tip]- Title` → `> 💡 Title` (a quote starting with an emoji is a callout).
fn callout(line: &str) -> Option<String> {
    let quote_end = line.find(|c: char| c != '>' && c != ' ')?;
    let (marks, rest) = line.split_at(quote_end);
    if !marks.contains('>') {
        return None;
    }
    let rest = rest.strip_prefix("[!")?;
    let close = rest.find(']')?;
    let kind = &rest[..close];
    if kind.is_empty() || !kind.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_') {
        return None;
    }
    let title = rest[close + 1..].trim_start_matches(['+', '-']).trim();
    let title = if title.is_empty() {
        let mut t = kind.to_lowercase();
        if let Some(first) = t.get(..1) {
            t = first.to_uppercase() + &t[1..];
        }
        t
    } else {
        title.to_owned()
    };
    Some(format!("{}{} {title}", marks.trim_end().to_owned() + " ", callout_emoji(kind)))
}

/// Emoji-only line, like Notion writes at the top of a callout.
fn lone_emoji(line: &str) -> bool {
    let t = line.trim();
    !t.is_empty() && t.chars().count() <= 4 && t.chars().next().is_some_and(|c| (c as u32) >= 0x2190) && !t.chars().any(char::is_alphanumeric)
}

/// Rewrites a note's dialect to CommonMark (see the module docs). `obsidian` enables the
/// syntax that could mean something else in plain Markdown (`==`, `%%`, `^id`).
pub fn rewrite(text: &str, obsidian: bool) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut fence: Option<String> = None;
    let mut aside: Option<Vec<String>> = None;
    let mut in_comment = false;
    // A display equation being read: the `$$` line's indent and the lines since.
    let mut math: Option<(String, Vec<String>)> = None;
    for raw in text.lines() {
        let trimmed = raw.trim_start();
        // Fenced code.
        if let Some(f) = &fence {
            if trimmed.starts_with(f.as_str()) && trimmed.trim_start_matches(f.chars().next().unwrap_or('`')).trim().is_empty() {
                fence = None;
            }
            push(&mut out, &mut aside, raw.to_owned());
            continue;
        }
        // Display equations between `$$` lines (Notion's export) pass through, without the
        // blank lines that would end them.
        if math.is_some() {
            if trimmed.trim_end() == "$$" {
                let (indent, lines) = math.take().expect("in an equation");
                for line in equation_lines(&indent, &lines) {
                    push(&mut out, &mut aside, line);
                }
            } else if let Some((_, lines)) = &mut math {
                lines.push(raw.to_owned());
            }
            continue;
        }
        if !in_comment && trimmed.trim_end() == "$$" {
            math = Some((raw[..raw.len() - trimmed.len()].to_owned(), Vec::new()));
            continue;
        }
        if !in_comment && (trimmed.starts_with("```") || trimmed.starts_with("~~~")) {
            let ch = trimmed.chars().next().unwrap_or('`');
            fence = Some(trimmed.chars().take_while(|c| *c == ch).collect());
            push(&mut out, &mut aside, raw.to_owned());
            continue;
        }
        // Notion's `<aside>` callouts.
        if trimmed.trim_end() == "<aside>" && aside.is_none() {
            aside = Some(Vec::new());
            continue;
        }
        if trimmed.trim_end() == "</aside>"
            && let Some(lines) = aside.take()
        {
            out.extend(aside_to_quote(lines));
            continue;
        }
        let mut line = raw.to_owned();
        if obsidian {
            // `%% comments %%`, possibly over several lines.
            let mut kept = String::new();
            let mut rest = line.as_str();
            loop {
                if in_comment {
                    match rest.find("%%") {
                        Some(i) => {
                            in_comment = false;
                            rest = &rest[i + 2..];
                        }
                        None => break,
                    }
                } else {
                    match rest.find("%%") {
                        Some(i) => {
                            kept.push_str(&rest[..i]);
                            in_comment = true;
                            rest = &rest[i + 2..];
                        }
                        None => {
                            kept.push_str(rest);
                            break;
                        }
                    }
                }
            }
            if kept.trim().is_empty() && kept.len() != line.len() {
                continue;
            }
            line = kept;
            // Trailing `^block-id`.
            if let Some(i) = line.rfind(" ^")
                && line[i + 2..].chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                && line.len() > i + 2
            {
                line.truncate(i);
            }
        }
        if let Some(c) = callout(&line) {
            line = c;
        }
        // An embed on a line of its own is a block of its own.
        let t = line.trim();
        let lone_embed = t.starts_with("![[") && t.ends_with("]]") && t.matches("[[").count() == 1;
        if lone_embed {
            push(&mut out, &mut aside, String::new());
        }
        push(&mut out, &mut aside, inline(&line, obsidian));
        if lone_embed {
            push(&mut out, &mut aside, String::new());
        }
    }
    // An equation never closed: its lines as they were.
    if let Some((indent, lines)) = math {
        push(&mut out, &mut aside, format!("{indent}$$"));
        for line in lines {
            push(&mut out, &mut aside, inline(&line, obsidian));
        }
    }
    if let Some(lines) = aside {
        out.extend(aside_to_quote(lines));
    }
    let mut s = out.join("\n");
    s.push('\n');
    s
}

/// A display equation's TeX lines between `$$` lines, at `indent`: blank lines dropped, and a
/// line that Markdown would read as a list item, heading or quote (`- b`, `= c`) joined to
/// the one before.
fn equation_lines(indent: &str, tex: &[String]) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for t in tex.iter().map(|l| l.trim()).filter(|l| !l.is_empty()) {
        let block_like = t.starts_with(['-', '+', '*', '#', '>', '=', '|']) || t.split_once(['.', ')']).is_some_and(|(n, _)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        match lines.last_mut() {
            Some(last) if block_like => {
                last.push(' ');
                last.push_str(t);
            }
            _ => lines.push(t.to_owned()),
        }
    }
    let mut out = vec![format!("{indent}$$")];
    out.extend(lines.into_iter().map(|l| format!("{indent}{l}")));
    out.push(format!("{indent}$$"));
    out
}

fn push(out: &mut Vec<String>, aside: &mut Option<Vec<String>>, line: String) {
    match aside {
        Some(lines) => lines.push(line),
        None => out.push(line),
    }
}

/// The inside of an `<aside>` as a quote, its emoji line joined to the text after it.
fn aside_to_quote(mut lines: Vec<String>) -> Vec<String> {
    while lines.last().is_some_and(|l| l.trim().is_empty()) {
        lines.pop();
    }
    while lines.first().is_some_and(|l| l.trim().is_empty()) {
        lines.remove(0);
    }
    if lines.first().is_some_and(|l| lone_emoji(l))
        && let Some(next) = lines.iter().skip(1).position(|l| !l.trim().is_empty()).map(|i| i + 1)
    {
        let emoji = lines[0].trim().to_owned();
        let text = lines[next].trim().to_owned();
        lines.drain(..=next);
        lines.insert(0, format!("{emoji} {text}"));
    }
    let mut out = vec![String::new()];
    out.extend(lines.into_iter().map(|l| if l.trim().is_empty() { ">".to_owned() } else { format!("> {l}") }));
    out.push(String::new());
    out
}

/// Notion database rows start with `Property: value` lines; `names` are the database's
/// columns. Returns the properties and the rest of the body.
pub fn notion_properties<'a>(body: &'a str, names: &[String]) -> (Properties, &'a str) {
    let mut props = Vec::new();
    let mut consumed = 0;
    let mut started = false;
    for line in body.split_inclusive('\n') {
        let t = line.trim();
        if t.is_empty() {
            consumed += line.len();
            if started {
                break;
            }
            continue;
        }
        let Some((key, value)) = t.split_once(": ").or_else(|| t.strip_suffix(':').map(|k| (k, ""))) else { break };
        if !names.iter().any(|n| n == key) {
            break;
        }
        props.push((key.to_owned(), value.trim().to_owned()));
        started = true;
        consumed += line.len();
    }
    if props.is_empty() { (Vec::new(), body) } else { (props, &body[consumed..]) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_front_matter_and_notion_properties() {
        let (props, body) = front_matter("---\ntitle: \"My note\"\ntags: [a, b]\naliases:\n  - one\n  - two\nicon: 🌱\n---\n# Body\n");
        assert_eq!(props, vec![("title".into(), "My note".into()), ("tags".into(), "a, b".into()), ("aliases".into(), "one, two".into()), ("icon".into(), "🌱".into())]);
        assert_eq!(body, "# Body\n");
        let (props, body) = front_matter("--- not yaml\ntext");
        assert!(props.is_empty());
        assert_eq!(body, "--- not yaml\ntext");
        assert!(front_matter("---\nunclosed: yes\n").0.is_empty());
        // Notion's row properties, by the database's column names.
        let names = vec!["Status".to_owned(), "Due".to_owned(), "Tags".to_owned()];
        let (props, body) = notion_properties("\nStatus: Done\nDue: October 15, 2024\nTags:\n\nBody: text\n", &names);
        assert_eq!(props, vec![("Status".into(), "Done".into()), ("Due".into(), "October 15, 2024".into()), ("Tags".into(), String::new())]);
        assert_eq!(body, "Body: text\n");
        let (props, body) = notion_properties("Just text: here\n", &names);
        assert!(props.is_empty());
        assert_eq!(body, "Just text: here\n");
    }

    #[test]
    fn rewrites_wikilinks_embeds_and_obsidian_syntax_outside_code() {
        let md = rewrite("See [[Other note]], [[Folder/Deep note#Part|the deep one]] and ![[pic one.png|300]]\n![[report.pdf]]\n`[[not a link]]`\n", true);
        assert_eq!(
            md,
            "See [Other note](wikilink:Other%20note), [the deep one](wikilink:Folder/Deep%20note) and ![](wikilink:pic%20one.png)\n\n[report.pdf](wikilink:report.pdf)\n\n`[[not a link]]`\n"
        );
        assert_eq!(rewrite("[[#Heading]]\n", true), "Heading\n");
        // Obsidian's other syntax, outside code.
        let md = rewrite("> [!warning]- Careful now\n> body\n\na ==hot== b %%hidden%% c ^abc-1\n%%\nmulti\nline\n%%\n```\n==kept== [[kept]]\n```\nx == y\n", true);
        assert_eq!(md, "> ⚠️ Careful now\n> body\n\na <mark>hot</mark> b  c\n```\n==kept== [[kept]]\n```\nx == y\n");
        assert_eq!(rewrite("> [!NOTE]\n> text\n", true), "> 📌 Note\n> text\n");
        // Plain Markdown keeps `==` and `%%`.
        assert_eq!(rewrite("a ==b== 50%% off\n", false), "a ==b== 50%% off\n");
    }

    #[test]
    fn turns_notion_asides_into_callout_quotes() {
        let md = rewrite("Intro\n\n<aside>\n💡\n\nRemember this\n\n</aside>\n\n<aside>\n🔥 Hot take\n</aside>\n", false);
        assert_eq!(md, "Intro\n\n\n> 💡 Remember this\n\n\n\n> 🔥 Hot take\n\n");
        let blocks = crate::doc::parse::markdown_to_blocks(&md);
        assert_eq!(blocks[1].kind, crate::doc::BlockType::Callout);
        assert_eq!(blocks[1].props.emoji, "💡");
        assert_eq!(blocks[1].text.as_str(), "Remember this");
        assert_eq!(blocks[2].props.emoji, "🔥");
    }

    #[test]
    fn leaves_prices_and_paired_links_alone() {
        for md in ["$5 and \\$6 \n", "![a](x(1).png) and [b](y.md)(c)\n", "$$\nunclosed\n", "a $x\\ $ b\n"] {
            assert_eq!(rewrite(md, false), md);
        }
        assert_eq!(rewrite("$a_1\\ \\$ b ![c](d%20(e/f.png).\n", false), "$a_1$ b ![c](d%20%28e/f.png).\n");
    }
}
