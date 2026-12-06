//! File-system-safe names.

use std::collections::HashSet;

use super::is_js_space;

/// Longest name, in characters.
const MAX_CHARS: usize = 100;

fn is_forbidden(c: char) -> bool {
    matches!(
        c,
        '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\u{0}'..='\u{1f}' | '\u{7f}'
    )
}

/// Windows device names, reserved with or without an extension.
fn is_reserved(stem: &str) -> bool {
    let stem = stem.to_ascii_lowercase();
    match stem.as_bytes() {
        b"con" | b"prn" | b"aux" | b"nul" => true,
        [b'c', b'o', b'm', d] | [b'l', b'p', b't', d] => (b'1'..=b'9').contains(d),
        _ => false,
    }
}

/// A file-system-safe name: whitespace runs become one space; `\ / : * ? " < > |` and
/// control characters are dropped; at most 100 characters; no leading or trailing dots or
/// spaces. A Windows device name (`CON`, `com1.txt`) gets `_` after its stem, before the
/// extension (`CON_.txt`). Never empty: `Untitled` when nothing is left.
pub fn safe_name(raw: &str) -> String {
    let mut collapsed = String::with_capacity(raw.len());
    let mut in_space = false;
    for c in raw.chars() {
        if is_js_space(c) {
            if !in_space {
                collapsed.push(' ');
            }
            in_space = true;
        } else {
            in_space = false;
            collapsed.push(c);
        }
    }
    let kept: String = collapsed
        .chars()
        .filter(|c| !is_forbidden(*c))
        .take(MAX_CHARS)
        .collect();
    let name = kept.trim_matches(['.', ' ']);
    if name.is_empty() {
        return "Untitled".into();
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end_matches(' ');
    if is_reserved(stem) {
        format!("{stem}_{}", &name[stem.len()..])
    } else {
        name.to_owned()
    }
}

/// `name`, or `name (2)`, `name (3)`, … (before the extension: `a (2).md`) when it is taken,
/// ignoring case. Records the result in `taken` (lowercased).
pub fn dedupe_name(name: &str, taken: &mut HashSet<String>) -> String {
    let mut candidate = name.to_owned();
    if taken.contains(&candidate.to_lowercase()) {
        let (stem, ext) = match name.rfind('.') {
            Some(dot) if dot > 0 => name.split_at(dot),
            _ => (name, ""),
        };
        let mut n = 2;
        loop {
            candidate = format!("{stem} ({n}){ext}");
            n += 1;
            if !taken.contains(&candidate.to_lowercase()) {
                break;
            }
        }
    }
    taken.insert(candidate.to_lowercase());
    candidate
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_names() {
        for (title, expected) in [
            // Forbidden and control characters go; dots and spaces are trimmed.
            ("a/b:c*?", "abc"),
            ("a\u{0}b\u{1f}c\u{7f}d<>|\"\\e", "abcde"),
            ("  ..x.. ", "x"),
            // Reserved Windows names get a suffix, after the stem.
            ("CON", "CON_"),
            ("com1", "com1_"),
            ("Lpt9", "Lpt9_"),
            ("com0", "com0"),
            ("console", "console"),
            ("CON.txt", "CON_.txt"),
            ("nul .tar.gz", "nul_ .tar.gz"),
            ("", "Untitled"),
            ("///", "Untitled"),
            (" . ", "Untitled"),
            ("회의록 📝", "회의록 📝"),
            // Whitespace collapses like JavaScript's.
            ("a   b\t\nc", "a b c"),
            ("a\u{3000}\u{feff}b", "a b"),
            ("a\u{85}b", "a\u{85}b"),
            ("a / b", "a  b"),
        ] {
            assert_eq!(safe_name(title), expected, "{title:?}");
        }
        assert_eq!(safe_name(&"가".repeat(150)).chars().count(), 100);
        assert_eq!(
            safe_name(&format!("{}.png", "a".repeat(100))),
            "a".repeat(100)
        );
    }

    #[test]
    fn dedupes_before_the_extension_ignoring_case() {
        let mut taken = HashSet::new();
        assert_eq!(dedupe_name("A", &mut taken), "A");
        assert!(taken.contains("a"));
        assert_eq!(dedupe_name("a", &mut taken), "a (2)");
        let mut taken = HashSet::from(["notes.md".to_owned()]);
        assert_eq!(dedupe_name("Notes.md", &mut taken), "Notes (2).md");
        assert_eq!(dedupe_name("Notes.md", &mut taken), "Notes (3).md");
        let mut taken = HashSet::from([".env".to_owned()]);
        assert_eq!(dedupe_name(".env", &mut taken), ".env (2)");
    }
}
