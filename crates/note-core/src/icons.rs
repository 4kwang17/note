//! Page icons: an emoji, or a Material Symbol stored as `ms:<name>` (drawn with the
//! Material Symbols font).

const PREFIX: &str = "ms:";

/// Longest emoji icon, in UTF-16 code units (the web app's limit).
pub const MAX_EMOJI_LENGTH: usize = 16;

/// Longest Material Symbol name.
const MAX_SYMBOL_NAME: usize = 60;

/// The stored icon for a Material Symbol.
pub fn symbol_icon(name: &str) -> String {
    format!("{PREFIX}{name}")
}

/// The Material Symbol's name, or `None` for an emoji (or no icon).
pub fn symbol_of(icon: Option<&str>) -> Option<&str> {
    icon?.strip_prefix(PREFIX)
}

/// The icon when it is an emoji: text-only places (exports, graph labels, plain lists)
/// skip symbols.
pub fn emoji_of(icon: Option<&str>) -> Option<&str> {
    icon.filter(|i| !i.is_empty() && !i.starts_with(PREFIX))
}

/// Prefix for a text label: `"🍕 "`, or nothing.
pub fn emoji_prefix(icon: Option<&str>) -> String {
    emoji_of(icon).map(|e| format!("{e} ")).unwrap_or_default()
}

/// A symbol is `ms:` and 1–60 of `a-z`, `0-9`, `_`; anything else counts as an emoji of at
/// most [`MAX_EMOJI_LENGTH`].
pub fn is_valid_page_icon(icon: &str) -> bool {
    match icon.strip_prefix(PREFIX) {
        Some(name) => {
            (1..=MAX_SYMBOL_NAME).contains(&name.len())
                && name
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        }
        None => icon.encode_utf16().count() <= MAX_EMOJI_LENGTH,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stores_a_symbol_and_reads_it_back() {
        assert_eq!(symbol_icon("home"), "ms:home");
        assert_eq!(symbol_of(Some("ms:home")), Some("home"));
        assert_eq!(symbol_of(Some("🍕")), None);
        assert_eq!(symbol_of(None), None);
    }

    #[test]
    fn text_only_places_get_the_emoji_and_nothing_for_a_symbol() {
        assert_eq!(emoji_of(Some("🍕")), Some("🍕"));
        assert_eq!(emoji_of(Some("ms:home")), None);
        assert_eq!(emoji_of(Some("")), None);
        assert_eq!(emoji_prefix(Some("🍕")), "🍕 ");
        assert_eq!(emoji_prefix(Some("ms:home")), "");
        assert_eq!(emoji_prefix(None), "");
    }

    #[test]
    fn accepts_emoji_and_well_formed_symbols_only() {
        assert!(is_valid_page_icon("🍕"));
        assert!(is_valid_page_icon("ms:arrow_forward_ios"));
        assert!(!is_valid_page_icon("ms:"));
        assert!(!is_valid_page_icon("ms:Home!"));
        assert!(!is_valid_page_icon("ms:<script>"));
        assert!(!is_valid_page_icon(&format!("ms:{}", "a".repeat(61))));
        assert!(!is_valid_page_icon(&"x".repeat(17)));
        assert!(is_valid_page_icon("👨‍👩‍👧‍👦"));
        assert!(!is_valid_page_icon(&"🍕".repeat(9)));
    }

    #[test]
    fn picker_symbol_names_are_storable() {
        for name in [
            "10k",
            "123",
            "18_up_rating",
            "arrow_forward_ios",
            "signal_cellular_connected_no_internet_0_bar",
            "zoom_out_map",
        ] {
            assert!(is_valid_page_icon(&symbol_icon(name)), "{name}");
        }
    }
}
