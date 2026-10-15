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
    fn strips_forbidden_characters() {
        assert_eq!(safe_name("a/b:c*?"), "abc");
        assert_eq!(safe_name("a\u{0}b\u{1f}c\u{7f}d<>|\"\\e"), "abcde");
    }

    #[test]
    fn trims_dots_and_spaces() {
        assert_eq!(safe_name("  ..x.. "), "x");
    }

    #[test]
    fn suffixes_reserved_windows_names() {
        assert_eq!(safe_name("CON"), "CON_");
        assert_eq!(safe_name("com1"), "com1_");
        assert_eq!(safe_name("Lpt9"), "Lpt9_");
        assert_eq!(safe_name("com0"), "com0");
        assert_eq!(safe_name("console"), "console");
    }

    #[test]
    fn reserved_suffix_goes_after_the_stem() {
        assert_eq!(safe_name("CON.txt"), "CON_.txt");
        assert_eq!(safe_name("nul .tar.gz"), "nul_ .tar.gz");
    }

    #[test]
    fn falls_back_to_untitled() {
        assert_eq!(safe_name(""), "Untitled");
        assert_eq!(safe_name("///"), "Untitled");
        assert_eq!(safe_name(" . "), "Untitled");
    }

    #[test]
    fn limits_length() {
        assert_eq!(safe_name(&"가".repeat(150)).chars().count(), 100);
        assert_eq!(
            safe_name(&format!("{}.png", "a".repeat(100))),
            "a".repeat(100)
        );
    }

    #[test]
    fn preserves_korean_and_emoji() {
        assert_eq!(safe_name("회의록 📝"), "회의록 📝");
    }

    #[test]
    fn collapses_whitespace_like_js() {
        assert_eq!(safe_name("a   b\t\nc"), "a b c");
        assert_eq!(safe_name("a\u{3000}\u{feff}b"), "a b");
        assert_eq!(safe_name("a\u{85}b"), "a\u{85}b");
        assert_eq!(safe_name("a / b"), "a  b");
    }

    #[test]
    fn dedupes_before_the_extension_ignoring_case() {
        let mut taken = HashSet::from(["notes.md".to_owned()]);
        assert_eq!(dedupe_name("Notes.md", &mut taken), "Notes (2).md");
        assert_eq!(dedupe_name("Notes.md", &mut taken), "Notes (3).md");
        let mut taken = HashSet::from([".env".to_owned()]);
        assert_eq!(dedupe_name(".env", &mut taken), ".env (2)");
    }

    #[test]
    fn keeps_unique_names_and_records_them() {
        let mut taken = HashSet::new();
        assert_eq!(dedupe_name("A", &mut taken), "A");
        assert!(taken.contains("a"));
        assert_eq!(dedupe_name("a", &mut taken), "a (2)");
    }
}
