//! Code-editor operations for the file editor (`ui/files.rs`): indentation detection,
//! multi-line Tab / ⇧Tab indent and outdent, Enter auto-indent (with bracket splitting),
//! line-comment toggling (⌘/), moving lines (⌥↑ / ⌥↓), and Find & Replace.
//!
//! Cursor positions are char offsets (matching egui's `CCursor`); search matches are byte ranges
//! (matching `LayoutJob`).

/// How a file indents its lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Indent {
    Spaces(usize),
    Tabs,
}

impl Indent {
    /// Guesses the file's indentation from its lines, falling back on the extension's custom.
    pub fn detect(text: &str, ext: &str) -> Indent {
        let (mut tabs, mut spaces, mut two, mut four) = (0usize, 0usize, 0usize, 0usize);
        for line in text.lines() {
            if line.trim().is_empty() {
                continue;
            }
            if line.starts_with('\t') {
                tabs += 1;
            } else {
                let n = line.bytes().take_while(|&b| b == b' ').count();
                if n >= 2 {
                    spaces += 1;
                    if n % 4 == 2 {
                        two += 1;
                    } else if n.is_multiple_of(4) {
                        four += 1;
                    }
                }
            }
        }
        if tabs > spaces {
            return Indent::Tabs;
        }
        if spaces > 0 {
            return if two > 0 && two >= four / 2 { Indent::Spaces(2) } else { Indent::Spaces(4) };
        }
        match ext.trim_start_matches('.').to_lowercase().as_str() {
            "go" | "makefile" | "gnumakefile" => Indent::Tabs,
            "json" | "jsonc" | "jsonl" | "ndjson" | "yaml" | "yml" | "html" | "htm" | "xhtml" | "xml" | "css" | "scss" | "sass" | "less" | "js" | "mjs" | "cjs" | "ts" | "tsx" | "jsx" | "vue" | "svelte" | "rb" | "ex" | "exs" | "nix" | "md" | "markdown" | "mdx" => Indent::Spaces(2),
            _ => Indent::Spaces(4),
        }
    }

    pub fn unit(self) -> &'static str {
        match self {
            Indent::Tabs => "\t",
            Indent::Spaces(2) => "  ",
            Indent::Spaces(_) => "    ",
        }
    }

    pub fn width(self) -> usize {
        match self {
            Indent::Tabs => 4,
            Indent::Spaces(n) => n.max(1),
        }
    }
}

/// Byte offset of char `ch` in `s` (clamped to `s.len()`).
pub fn byte_of_char(s: &str, ch: usize) -> usize {
    s.char_indices().nth(ch).map_or(s.len(), |(b, _)| b)
}

/// Char offset of byte `byte` in `s`.
pub fn char_of_byte(s: &str, byte: usize) -> usize {
    s[..byte.min(s.len())].chars().count()
}

/// 1-based `(line, column)` of char offset `ch` in `s`.
pub fn line_col(s: &str, ch: usize) -> (usize, usize) {
    let b = byte_of_char(s, ch);
    let head = &s[..b];
    let line = head.bytes().filter(|&x| x == b'\n').count() + 1;
    let col = head.rsplit('\n').next().map_or(0, |tail| tail.chars().count()) + 1;
    (line, col)
}

/// `(start_char, end_char)` of every line touched by `start..end` (excluding a trailing line when
/// the selection ends right at column 0 after a newline).
fn touched_lines(s: &str, start: usize, end: usize) -> Vec<(usize, usize)> {
    let (a, b) = (start.min(end), start.max(end));
    let mut lines = Vec::new();
    let mut line_start = 0usize;
    for part in s.split('\n') {
        let len = part.chars().count();
        let line_end = line_start + len;
        let hit = if a == b { a >= line_start && a <= line_end } else { line_end >= a && line_start < b };
        if hit {
            lines.push((line_start, line_end));
        }
        line_start = line_end + 1;
    }
    if lines.is_empty() {
        lines.push((0, 0));
    }
    lines
}

/// Tab: indents every selected line (without deleting the selection) when a selection spans lines
/// or starts at column 0; inserts spaces to the next tab stop (or a tab) at a caret.
pub fn tab_indent(text: &mut String, primary: usize, secondary: usize, indent: Indent) -> (usize, usize) {
    let (a, b) = (primary.min(secondary), primary.max(secondary));
    let (ab, bb) = (byte_of_char(text, a), byte_of_char(text, b));
    let at_line_start = ab == 0 || text.as_bytes()[ab - 1] == b'\n';
    let multiline_or_whole = a != b && (text[ab..bb].contains('\n') || at_line_start);
    if !multiline_or_whole {
        if a != b {
            text.replace_range(ab..bb, "");
        }
        let col = line_col(text, a).1 - 1;
        let ins: String = match indent {
            Indent::Tabs => "\t".into(),
            Indent::Spaces(w) => " ".repeat(w - (col % w)),
        };
        let n = ins.chars().count();
        text.insert_str(byte_of_char(text, a), &ins);
        return (a + n, a + n);
    }
    let unit = indent.unit();
    let u = unit.chars().count();
    let lines = touched_lines(text, a, b);
    let (mut p, mut s) = (primary, secondary);
    for &(ls, _) in lines.iter().rev() {
        let b_ls = byte_of_char(text, ls);
        text.insert_str(b_ls, unit);
        if ls <= p {
            p += u;
        }
        if ls <= s {
            s += u;
        }
    }
    (p, s)
}

/// ⇧Tab: removes one indent level from the current line or every selected line, never deleting
/// the selection.
pub fn shift_tab_outdent(text: &mut String, primary: usize, secondary: usize, indent: Indent) -> (usize, usize) {
    let lines = touched_lines(text, primary, secondary);
    let width = indent.width();
    let (mut p, mut s) = (primary, secondary);
    for &(ls, le) in lines.iter().rev() {
        let b_ls = byte_of_char(text, ls);
        let b_le = byte_of_char(text, le);
        let line = &text[b_ls..b_le];
        let drop_chars = if line.starts_with('\t') { 1 } else { line.bytes().take(width).take_while(|&b| b == b' ').count() };
        if drop_chars == 0 {
            continue;
        }
        text.replace_range(b_ls..b_ls + drop_chars, "");
        let shift = |c: usize| if c > ls + drop_chars { c - drop_chars } else if c > ls { ls } else { c };
        p = shift(p);
        s = shift(s);
    }
    (p, s)
}

/// Enter: keeps the current line's leading indentation; in code files (`code == true`), indents
/// one level further after `{`, `[`, `(` or `:` and splits matching `{|}`, `[|]`, `(|)` cleanly.
pub fn enter_auto_indent(text: &mut String, primary: usize, secondary: usize, indent: Indent, code: bool) -> (usize, usize) {
    let (a, b) = (primary.min(secondary), primary.max(secondary));
    if a != b {
        text.replace_range(byte_of_char(text, a)..byte_of_char(text, b), "");
    }
    let ab = byte_of_char(text, a);
    let ls_byte = text[..ab].rfind('\n').map_or(0, |i| i + 1);
    let le_byte = text[ab..].find('\n').map_or(text.len(), |i| ab + i);
    let before = &text[ls_byte..ab];
    let after = &text[ab..le_byte];
    let lead: String = before.chars().take_while(|&c| c == ' ' || c == '\t').collect();
    let lead_chars = lead.chars().count();
    let trimmed = before.trim_end();
    let opener = trimmed.chars().last();
    let closer = after.trim_start().chars().next();
    let unit = indent.unit();
    let unit_chars = unit.chars().count();
    let is_comment = trimmed.trim_start().starts_with("//") || trimmed.trim_start().starts_with('#');
    let opens_block = code && (matches!(opener, Some('{' | '[' | '(')) || (opener == Some(':') && !is_comment));
    let splits_pair = code && matches!((opener, closer), (Some('{'), Some('}')) | (Some('['), Some(']')) | (Some('('), Some(')')));
    let (insert, caret) = if splits_pair {
        (format!("\n{lead}{unit}\n{lead}"), a + 1 + lead_chars + unit_chars)
    } else if opens_block {
        (format!("\n{lead}{unit}"), a + 1 + lead_chars + unit_chars)
    } else {
        (format!("\n{lead}"), a + 1 + lead_chars)
    };
    text.insert_str(ab, &insert);
    (caret, caret)
}

/// Line-comment prefix for a file extension (or filename), when the language has one.
pub fn comment_prefix(ext: &str) -> Option<&'static str> {
    match ext.trim_start_matches('.').to_lowercase().as_str() {
        "rs" | "js" | "mjs" | "cjs" | "ts" | "tsx" | "jsx" | "c" | "h" | "cc" | "cpp" | "hpp" | "hxx" | "hh" | "cxx" | "cs" | "java" | "kt" | "kts" | "go" | "swift" | "dart" | "php" | "scala" | "groovy" | "zig" | "sol" | "wgsl" | "glsl" | "vert" | "frag" | "proto" | "jsonc" | "scss" | "less" | "m" | "mm" => Some("//"),
        "py" | "pyi" | "rb" | "sh" | "bash" | "zsh" | "fish" | "ksh" | "csh" | "yaml" | "yml" | "toml" | "ini" | "cfg" | "conf" | "env" | "gitignore" | "gitattributes" | "gitmodules" | "dockerignore" | "dockerfile" | "containerfile" | "makefile" | "gnumakefile" | "justfile" | "pl" | "pm" | "r" | "jl" | "ex" | "exs" | "nim" | "nix" | "tf" | "hcl" | "graphql" | "gql" | "cmake" | "ps1" | "psm1" | "awk" | "sed" | "properties" | "editorconfig" | "bashrc" | "zshrc" | "profile" => Some("#"),
        "sql" | "lua" | "hs" => Some("--"),
        "asm" | "s" | "clj" | "cljs" | "el" => Some(";"),
        "tex" | "bib" | "erl" => Some("%"),
        _ => None,
    }
}

/// ⌘/: comments or uncomments every touched line using `prefix`.
pub fn toggle_line_comment(text: &mut String, primary: usize, secondary: usize, prefix: &str) -> (usize, usize) {
    let lines = touched_lines(text, primary, secondary);
    let non_blank: Vec<(usize, usize)> = lines
        .iter()
        .copied()
        .filter(|&(ls, le)| !text[byte_of_char(text, ls)..byte_of_char(text, le)].trim().is_empty())
        .collect();
    let targets = if non_blank.is_empty() { lines } else { non_blank };
    let all_commented = targets.iter().all(|&(ls, le)| text[byte_of_char(text, ls)..byte_of_char(text, le)].trim_start().starts_with(prefix));
    let p_chars = prefix.chars().count();
    let (mut p, mut s) = (primary, secondary);
    if all_commented {
        for &(ls, le) in targets.iter().rev() {
            let b_ls = byte_of_char(text, ls);
            let b_le = byte_of_char(text, le);
            let line = &text[b_ls..b_le];
            let lead_bytes = line.len() - line.trim_start().len();
            let lead_chars = line[..lead_bytes].chars().count();
            let after = &line[lead_bytes + prefix.len()..];
            let space = usize::from(after.starts_with(' '));
            let rm_bytes = prefix.len() + space;
            let rm_chars = p_chars + space;
            let at_char = ls + lead_chars;
            text.replace_range(b_ls + lead_bytes..b_ls + lead_bytes + rm_bytes, "");
            let shift = |c: usize| if c > at_char + rm_chars { c - rm_chars } else if c > at_char { at_char } else { c };
            p = shift(p);
            s = shift(s);
        }
    } else {
        let min_indent = targets
            .iter()
            .map(|&(ls, le)| {
                let line = &text[byte_of_char(text, ls)..byte_of_char(text, le)];
                line.chars().take_while(|&c| c == ' ' || c == '\t').count()
            })
            .min()
            .unwrap_or(0);
        let ins = format!("{prefix} ");
        let add = p_chars + 1;
        for &(ls, _) in targets.iter().rev() {
            let at_char = ls + min_indent;
            let at_byte = byte_of_char(text, at_char);
            text.insert_str(at_byte, &ins);
            if at_char <= p {
                p += add;
            }
            if at_char <= s {
                s += add;
            }
        }
    }
    (p, s)
}

/// ⌥↑ / ⌥↓: moves the current line (or all selected lines) up or down by one line.
pub fn move_lines(text: &mut String, primary: usize, secondary: usize, down: bool) -> (usize, usize) {
    let touched = touched_lines(text, primary, secondary);
    let (first_ls, last_le) = (touched[0].0, touched[touched.len() - 1].1);
    let total_chars = text.chars().count();
    if !down {
        if first_ls == 0 {
            return (primary, secondary);
        }
        // The line directly above ends at `first_ls - 1` (before its `\n`).
        let above_end_b = byte_of_char(text, first_ls - 1);
        let above_start_b = text[..above_end_b].rfind('\n').map_or(0, |i| i + 1);
        let above_start_c = char_of_byte(text, above_start_b);
        let above_len_c = (first_ls - 1) - above_start_c;
        let block_start_b = byte_of_char(text, first_ls);
        let block_end_b = byte_of_char(text, last_le);
        let swapped = format!("{}\n{}", &text[block_start_b..block_end_b], &text[above_start_b..above_end_b]);
        text.replace_range(above_start_b..block_end_b, &swapped);
        let delta = above_len_c + 1;
        (primary - delta, secondary - delta)
    } else {
        if last_le >= total_chars {
            return (primary, secondary);
        }
        // The line directly below starts at `last_le + 1` (after the `\n`).
        let below_start_b = byte_of_char(text, last_le + 1);
        let below_end_b = text[below_start_b..].find('\n').map_or(text.len(), |i| below_start_b + i);
        let below_len_c = text[below_start_b..below_end_b].chars().count();
        let block_start_b = byte_of_char(text, first_ls);
        let block_end_b = byte_of_char(text, last_le);
        let swapped = format!("{}\n{}", &text[below_start_b..below_end_b], &text[block_start_b..block_end_b]);
        text.replace_range(block_start_b..below_end_b, &swapped);
        let delta = below_len_c + 1;
        (primary + delta, secondary + delta)
    }
}

/// Non-overlapping byte ranges of `query` in `text`, safe for arbitrary Unicode case folding.
pub fn find_matches(text: &str, query: &str, case_sensitive: bool) -> Vec<(usize, usize)> {
    if query.is_empty() {
        return Vec::new();
    }
    if case_sensitive {
        return text.match_indices(query).map(|(s, m)| (s, s + m.len())).collect();
    }
    let needle: Vec<char> = query.chars().flat_map(char::to_lowercase).collect();
    if needle.is_empty() {
        return Vec::new();
    }
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let mut j = i;
        let mut matched = 0;
        let mut ok = true;
        while matched < needle.len() {
            if j >= chars.len() {
                ok = false;
                break;
            }
            for lc in chars[j].1.to_lowercase() {
                if matched >= needle.len() || lc != needle[matched] {
                    ok = false;
                    break;
                }
                matched += 1;
            }
            if !ok {
                break;
            }
            j += 1;
        }
        if ok && matched == needle.len() {
            let start = chars[i].0;
            let end = if j < chars.len() { chars[j].0 } else { text.len() };
            out.push((start, end));
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

/// Replaces every match of `query` in `text` with `replacement`; returns how many were replaced.
pub fn replace_all(text: &mut String, query: &str, replacement: &str, case_sensitive: bool) -> usize {
    let matches = find_matches(text, query, case_sensitive);
    let count = matches.len();
    for &(start, end) in matches.iter().rev() {
        text.replace_range(start..end, replacement);
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_and_shift_tab_preserve_multiline_selections() {
        let mut s = String::from("one\ntwo\nthree\n");
        // Select across "one\ntwo".
        let (p, sec) = tab_indent(&mut s, 7, 0, Indent::Spaces(2));
        assert_eq!(s, "  one\n  two\nthree\n");
        assert_eq!((sec, p), (2, 11));
        let (p, sec) = shift_tab_outdent(&mut s, p, sec, Indent::Spaces(2));
        assert_eq!(s, "one\ntwo\nthree\n");
        assert_eq!((sec, p), (0, 7));

        // Collapsed caret aligns to the next tab stop.
        let mut s = String::from("ab");
        let (p, sec) = tab_indent(&mut s, 2, 2, Indent::Spaces(4));
        assert_eq!(s, "ab  ");
        assert_eq!((p, sec), (4, 4));
    }

    #[test]
    fn enter_auto_indents_and_splits_brackets() {
        let mut s = String::from("    let x = 1;");
        let end = s.len();
        let (p, _) = enter_auto_indent(&mut s, end, end, Indent::Spaces(4), true);
        assert_eq!(s, "    let x = 1;\n    ");
        assert_eq!(p, s.len());

        let mut s = String::from("fn f() {}");
        let at = s.find('}').unwrap();
        let (p, _) = enter_auto_indent(&mut s, at, at, Indent::Spaces(4), true);
        assert_eq!(s, "fn f() {\n    \n}");
        assert_eq!(p, "fn f() {\n    ".len());

        let mut py = String::from("def f():");
        let end = py.len();
        let (p, _) = enter_auto_indent(&mut py, end, end, Indent::Spaces(4), true);
        assert_eq!(py, "def f():\n    ");
        assert_eq!(p, py.len());
    }

    #[test]
    fn toggle_comments_on_single_and_multiple_lines() {
        let mut s = String::from("    let a = 1;\n    let b = 2;\n");
        let end = s.find("2;").unwrap() + 2;
        let (p, sec) = toggle_line_comment(&mut s, end, 4, "//");
        assert_eq!(s, "    // let a = 1;\n    // let b = 2;\n");
        let (p, sec) = toggle_line_comment(&mut s, p, sec, "//");
        assert_eq!(s, "    let a = 1;\n    let b = 2;\n");
        assert_eq!((sec, p), (4, end));
    }

    #[test]
    fn move_lines_up_and_down() {
        let mut s = String::from("alpha\nbeta\ngamma");
        let (p, sec) = move_lines(&mut s, 8, 8, false);
        assert_eq!(s, "beta\nalpha\ngamma");
        assert_eq!((p, sec), (2, 2));
        let (p, sec) = move_lines(&mut s, p, sec, true);
        assert_eq!(s, "alpha\nbeta\ngamma");
        assert_eq!((p, sec), (8, 8));
    }

    #[test]
    fn find_and_replace_handles_unicode_and_case() {
        let mut s = String::from("Hello 한글 hello HELLO");
        let m = find_matches(&s, "hello", false);
        assert_eq!(m.len(), 3);
        assert_eq!(find_matches(&s, "hello", true).len(), 1);
        assert_eq!(replace_all(&mut s, "hello", "hi", false), 3);
        assert_eq!(s, "hi 한글 hi hi");
    }
}
