//! English as a voice should read it aloud ([`normalize`]), and which full stops don't end a
//! sentence ([`continues`]). The English voice's reader (Kokoro's misaki) already says numbers,
//! years, money, percentages, "Ph.D.", "etc." and "Dr." well; this is what it gets wrong (checked
//! on its phonemes): initials and titles that cut a sentence in two ("Richard P. Feynman"), Roman
//! numerals ("World War II" as "I I"), ranges ("1960–1966" garbled), days of the month as
//! cardinals ("February 15"), times ("3:30" with a pause at the colon), units ("5 kg" as "K G"),
//! fractions ("1/2" as "one two"), abbreviations it spells or stops at ("pp.", "St.", "approx."),
//! a slash read as "slash", "~" as "tilde", and small words in capitals ("TO" spelled). Also
//! measurements, checked on "Atoms in motion" (Feynman's first lecture): units with a prefix
//! ("kΩ" as "K omega", "MeV", "µF"), powers ("10^-8" as "ten eight", "cm²" as "C M two"), "Å"
//! as "A ring" and angles ("105°3′" without minutes); and the range rule here took section
//! numbers for ranges ("Fig. 1–2" as "figure 1 to 2"; misaki says "one two"). [`prepare`] keeps
//! the typed-maths reader from saying "2×10−8 cm" as "2 times 10 minus 8" and "120∘" as "120
//! composed with".

/// Words before a full stop that never end a sentence when a capital follows: titles and the
/// like ("Dr. Feynman", "St. Louis").
const TITLES: &[&str] = &["Dr", "Mr", "Mrs", "Ms", "Mx", "Messrs", "Prof", "St", "Mt", "Ft", "Gen", "Col", "Capt", "Lt", "Sgt", "Maj", "Adm", "Gov", "Sen", "Rep", "Pres", "Rev", "Hon"];

/// Abbreviations that come before a number ("Fig. 3", "pp. 10–12", "c. 1900", "Feb. 15"), with
/// what's said for them.
const BEFORE_NUMBERS: &[(&str, &str)] = &[
    ("No", "number"), ("no", "number"), ("Nos", "numbers"), ("nos", "numbers"),
    ("Fig", "figure"), ("fig", "figure"), ("Figs", "figures"), ("figs", "figures"),
    ("Eq", "equation"), ("eq", "equation"), ("Eqn", "equation"), ("eqn", "equation"), ("Eqs", "equations"), ("eqs", "equations"),
    ("Sec", "section"), ("sec", "section"), ("Ch", "chapter"), ("ch", "chapter"), ("Chap", "chapter"), ("chap", "chapter"),
    ("Vol", "volume"), ("vol", "volume"), ("Vols", "volumes"), ("vols", "volumes"), ("p", "page"), ("pp", "pages"),
    ("Art", "article"), ("art", "article"), ("Para", "paragraph"), ("para", "paragraph"), ("c", "circa"), ("ca", "circa"),
];

/// Abbreviations said the same wherever they are.
const ANYWHERE: &[(&str, &str)] = &[("e.g", "for example"), ("E.g", "For example"), ("i.e", "that is"), ("I.e", "That is"), ("cf", "compare"), ("Cf", "Compare"), ("viz", "namely"), ("approx", "approximately"), ("Approx", "Approximately"), ("Dept", "Department"), ("Univ", "University"), ("Corp", "Corporation"), ("Ltd", "Limited")];

/// Titles said in full before a name.
const TITLE_WORDS: &[(&str, &str)] = &[("Dr", "Doctor"), ("Prof", "Professor"), ("St", "Saint"), ("Mt", "Mount"), ("Ft", "Fort"), ("Gen", "General"), ("Col", "Colonel"), ("Capt", "Captain"), ("Lt", "Lieutenant"), ("Sgt", "Sergeant"), ("Maj", "Major"), ("Adm", "Admiral"), ("Gov", "Governor"), ("Sen", "Senator"), ("Rep", "Representative"), ("Pres", "President"), ("Rev", "Reverend"), ("Hon", "Honorable")];

/// Abbreviations said in full after a name ("Martin Luther King Jr.", "Main St.").
const AFTER_NAMES: &[(&str, &str)] = &[("Jr", "Junior"), ("Sr", "Senior"), ("St", "Street"), ("Ave", "Avenue"), ("Blvd", "Boulevard"), ("Rd", "Road")];

const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const MONTH_ABBREVIATIONS: &[(&str, usize)] = &[("Jan", 1), ("Feb", 2), ("Mar", 3), ("Apr", 4), ("Jun", 6), ("Jul", 7), ("Aug", 8), ("Sep", 9), ("Sept", 9), ("Oct", 10), ("Nov", 11), ("Dec", 12)];

/// Words before "May" that make it the month ("on May 5"), not "may".
const BEFORE_DATES: &[&str] = &["on", "in", "of", "by", "since", "until", "till", "from", "to", "before", "after", "early", "late", "mid", "between", "and", "through", "since", "during"];

/// Names of kings, queens and popes, whose Roman numerals are ordinals ("Henry VIII" is "Henry
/// the Eighth"); after any other word they're numbers ("World War II", "Type II", "Part III").
const REGNAL: &[&str] = &[
    "Alexander", "Alfonso", "Amenhotep", "Anne", "Benedict", "Boniface", "Carl", "Carlos", "Catherine", "Charles", "Christian", "Clement", "Constantine", "Edward", "Elizabeth", "Ferdinand", "Francis", "Frederick", "Friedrich",
    "George", "Gregory", "Gustav", "Gustavus", "Haakon", "Harald", "Henry", "Innocent", "Ivan", "James", "John", "Joseph", "Juan", "Leo", "Leopold", "Louis", "Ludwig", "Manuel", "Mary", "Napoleon", "Nicholas", "Olaf", "Otto",
    "Paul", "Pedro", "Peter", "Philip", "Pius", "Ptolemy", "Ramesses", "Richard", "Robert", "Rudolf", "Sancho", "Stephen", "Thutmose", "Umberto", "Urban", "Victor", "Wilhelm", "William", "Willem",
];

/// SI prefixes, as written and said.
const PREFIXES: &[(char, &str)] = &[('p', "pico"), ('n', "nano"), ('µ', "micro"), ('μ', "micro"), ('m', "milli"), ('c', "centi"), ('d', "deci"), ('h', "hecto"), ('k', "kilo"), ('K', "kilo"), ('M', "mega"), ('G', "giga"), ('T', "tera"), ('P', "peta")];

/// Metric units: as written, said for one and for more, whether a number may have it alone
/// ("5 A", "5 C", "5 F" and "5 B" are as often grades, Celsius, Fahrenheit and the like, so only
/// "5 mA", "5 µF"…), and the prefixes it takes (only those in use: "pm" is the afternoon).
const METRIC: &[(&str, &str, &str, bool, &str)] = &[
    ("m", "meter", "meters", true, "nµμmcdk"),
    ("g", "gram", "grams", true, "nµμmk"),
    ("s", "second", "seconds", true, "pnµμm"),
    ("L", "liter", "liters", true, "µμmcd"),
    ("l", "liter", "liters", true, "µμmcd"),
    ("W", "watt", "watts", true, "mkMGT"),
    ("Wh", "watt hour", "watt hours", true, "kMGT"),
    ("V", "volt", "volts", true, "µμmkM"),
    ("A", "amp", "amps", false, "µμmk"),
    ("Ah", "amp hour", "amp hours", true, "m"),
    ("Hz", "hertz", "hertz", true, "kMGT"),
    ("J", "joule", "joules", true, "mkMG"),
    ("N", "newton", "newtons", true, "mk"),
    ("Pa", "pascal", "pascals", true, "hkMG"),
    ("eV", "electron volt", "electron volts", true, "mkMGT"),
    ("Ω", "ohm", "ohms", true, "mkM"),
    ("Ω", "ohm", "ohms", true, "mkM"),
    ("F", "farad", "farads", false, "pnµμm"),
    ("C", "coulomb", "coulombs", false, "pnµμm"),
    ("mol", "mole", "moles", true, "mµμn"),
    ("cal", "calorie", "calories", true, "k"),
    ("B", "byte", "bytes", false, "kKMGTP"),
    ("T", "tesla", "teslas", false, "mµμ"),
    ("Gy", "gray", "grays", true, "m"),
    ("Sv", "sievert", "sieverts", true, "mµμ"),
    ("Bq", "becquerel", "becquerels", true, "kMG"),
    ("K", "kelvin", "kelvin", true, "m"),
];

/// Other units after a number: as written, then said for one and for more. ("in" only with its
/// full stop: "5 in." is inches, "5 in a row" isn't.)
const UNITS: &[(&str, &str, &str)] = &[
    ("in", "inch", "inches"), ("ft", "foot", "feet"), ("yd", "yard", "yards"), ("mi", "mile", "miles"), ("ly", "light-year", "light-years"), ("AU", "astronomical unit", "astronomical units"),
    ("Å", "angstrom", "angstroms"), ("Å", "angstrom", "angstroms"), ("ha", "hectare", "hectares"), ("cc", "cubic centimeter", "cubic centimeters"),
    ("gal", "gallon", "gallons"), ("qt", "quart", "quarts"), ("oz", "ounce", "ounces"), ("lb", "pound", "pounds"), ("lbs", "pound", "pounds"),
    ("sec", "second", "seconds"), ("secs", "second", "seconds"), ("min", "minute", "minutes"), ("mins", "minute", "minutes"), ("h", "hour", "hours"), ("hr", "hour", "hours"), ("hrs", "hour", "hours"), ("yr", "year", "years"), ("yrs", "year", "years"),
    ("mph", "mile per hour", "miles per hour"), ("kph", "kilometer per hour", "kilometers per hour"), ("km/h", "kilometer per hour", "kilometers per hour"), ("m/s", "meter per second", "meters per second"), ("km/s", "kilometer per second", "kilometers per second"), ("rpm", "revolution per minute", "revolutions per minute"),
    ("atm", "atmosphere", "atmospheres"), ("psi", "pound per square inch", "pounds per square inch"), ("mmHg", "millimeter of mercury", "millimeters of mercury"), ("torr", "torr", "torr"), ("Torr", "torr", "torr"),
    ("hp", "horsepower", "horsepower"), ("dB", "decibel", "decibels"), ("ppm", "part per million", "parts per million"), ("ppb", "part per billion", "parts per billion"),
    ("KiB", "kibibyte", "kibibytes"), ("MiB", "mebibyte", "mebibytes"), ("GiB", "gibibyte", "gibibytes"), ("TiB", "tebibyte", "tebibytes"),
    ("kbps", "kilobit per second", "kilobits per second"), ("Kbps", "kilobit per second", "kilobits per second"), ("Mbps", "megabit per second", "megabits per second"), ("Gbps", "gigabit per second", "gigabits per second"),
    ("px", "pixel", "pixels"), ("dpi", "dot per inch", "dots per inch"), ("ppi", "pixel per inch", "pixels per inch"), ("fps", "frame per second", "frames per second"), ("bpm", "beat per minute", "beats per minute"),
    ("°C", "degree Celsius", "degrees Celsius"), ("°F", "degree Fahrenheit", "degrees Fahrenheit"), ("°", "degree", "degrees"),
];

/// Lengths, whose powers are areas and volumes ("cm²" is square centimeters; "s²" is seconds
/// squared).
const LENGTHS: &[&str] = &["m", "km", "cm", "mm", "dm", "µm", "μm", "nm", "in", "ft", "yd", "mi"];

/// Words before a number whose ranges are labels, not ranges: "Fig. 1–2" is figure one-two.
const LABELS: &[&str] = &["figure", "fig", "table", "tab", "equation", "eq", "eqn", "section", "sec", "chapter", "ch", "chap", "lecture", "problem", "exercise", "example", "part"];

/// Number words a unit can follow ("ten to the minus eight cm", "a few cm").
const NUMBER_WORDS: &[&str] = &[
    "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve", "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
    "hundred", "thousand", "million", "billion", "trillion", "dozen", "hundreds", "thousands", "millions", "billions", "few", "several", "many",
];

/// Words after "a 5 cm" that aren't what it measures ("a 5 cm piece" is a five centimeter piece,
/// "a 5 cm long rod" stays centimeters).
const NOT_MEASURED: &[&str] = &["of", "in", "on", "at", "to", "from", "by", "for", "and", "or", "but", "nor", "per", "long", "wide", "high", "deep", "tall", "thick", "away", "apart", "across", "below", "above", "under", "over", "is", "was", "are", "were", "each", "apiece", "than", "then", "later", "ago", "old", "before", "after", "into", "through", "with", "without", "as", "so", "if", "that", "which", "who", "when", "where", "or", "more", "less"];

/// Names that take a version number ("python3", "html5"), which isn't a footnote's.
const VERSIONED: &[&str] = &["python", "html", "java", "perl", "ruby", "lua", "ipv", "utf", "base", "level", "stage", "phase", "round", "player", "team", "version", "model", "type", "class", "grade", "step", "part", "page", "line", "item", "test", "case", "node", "user", "file", "image", "photo", "track", "disc", "disk", "season", "episode", "chapter", "volume", "series", "gen", "mark", "tier", "lane", "gate", "room", "floor", "zone", "area", "sector", "unit"];

/// Greek letters by name ("α-irone" is alpha-irone).
const GREEK: &[(char, &str)] = &[
    ('α', "alpha"), ('β', "beta"), ('γ', "gamma"), ('δ', "delta"), ('ε', "epsilon"), ('ϵ', "epsilon"), ('ζ', "zeta"), ('η', "eta"), ('θ', "theta"), ('ι', "iota"), ('κ', "kappa"), ('λ', "lambda"), ('μ', "mu"), ('ν', "nu"), ('ξ', "xi"), ('ο', "omicron"), ('π', "pi"),
    ('ρ', "rho"), ('σ', "sigma"), ('τ', "tau"), ('υ', "upsilon"), ('φ', "phi"), ('ϕ', "phi"), ('χ', "chi"), ('ψ', "psi"), ('ω', "omega"), ('Γ', "Gamma"), ('Δ', "Delta"), ('Θ', "Theta"), ('Λ', "Lambda"), ('Σ', "Sigma"), ('Φ', "Phi"), ('Ψ', "Psi"), ('Ω', "Omega"),
];

/// Small words that capitals spell out ("INTRODUCTION TO PHYSICS" has "T O").
const SMALL_WORDS: &[&str] = &["A", "AN", "THE", "TO", "OF", "IN", "ON", "AT", "BY", "FOR", "AND", "OR", "BUT", "NOR", "WITH", "FROM", "INTO", "AS", "IS", "ARE", "WAS", "WERE", "BE", "BEEN", "ITS", "THIS", "THAT", "NOT", "SO", "IF", "THEN", "THAN", "WE", "YOU", "HE", "SHE", "THEY", "MY", "YOUR", "OUR", "HIS", "HER", "ALL", "HOW", "WHAT", "WHY", "WHO", "WHEN"];

/// Whether a full stop after `word` (the text since the last space) is part of it rather than the
/// end of the sentence, given the next character after the spaces: initials and titles before a
/// name ("Richard P. Feynman", "Dr. Feynman", "U.S. Army"), "e.g." and the like, and
/// abbreviations before a number ("Fig. 3", "Feb. 15").
pub(super) fn continues(word: &[char], next: Option<char>) -> bool {
    let Some(next) = next else { return false };
    let word: String = word.iter().collect::<String>().trim_start_matches(['(', '[', '"', '“', '‘', '\'']).to_owned();
    if ANYWHERE.iter().any(|(a, _)| *a == word) || word == "vs" {
        return true;
    }
    let capital = next.is_uppercase() && next.is_alphabetic();
    let digit = next.is_ascii_digit();
    if !capital && !digit {
        return false;
    }
    // Initials: "P", "J.R.R", "U.S".
    let initials = !word.is_empty() && word.split('.').all(|part| {
        let mut chars = part.chars();
        chars.next().is_some_and(|c| c.is_uppercase() && c.is_alphabetic()) && chars.next().is_none()
    });
    (capital && (initials || TITLES.contains(&word.as_str()))) || (digit && (BEFORE_NUMBERS.iter().any(|(a, _)| *a == word) || MONTH_ABBREVIATIONS.iter().any(|(a, _)| *a == word)))
}

/// A word with the punctuation around it apart: `lead` opens it ("(", "“"), `trail` closes it
/// (",", ")", "”"; a full stop stays on the word, where it may belong to an abbreviation).
#[derive(Clone, Debug)]
struct Word<'a> {
    lead: &'a str,
    core: &'a str,
    trail: &'a str,
}

fn word(token: &str) -> Word<'_> {
    let lead_end = token.find(|c: char| !matches!(c, '(' | '[' | '{' | '"' | '“' | '‘' | '\'')).unwrap_or(token.len());
    let (lead, rest) = token.split_at(lead_end);
    let core_end = rest.trim_end_matches([')', ']', '}', '"', '”', '’', '\'', ',', ';', ':', '!', '?']).len();
    let (core, trail) = rest.split_at(core_end);
    Word { lead, core, trail }
}

impl Word<'_> {
    /// The word without a full stop after it.
    fn bare(&self) -> &str {
        self.core.strip_suffix('.').unwrap_or(self.core)
    }

    fn capitalized(&self) -> bool {
        let mut chars = self.core.chars();
        chars.next().is_some_and(|c| c.is_uppercase() && c.is_alphabetic()) && chars.as_str().chars().all(|c| c.is_lowercase() && c.is_alphabetic()) && !chars.as_str().is_empty()
    }

    fn capitals(&self) -> bool {
        self.core.chars().all(|c| c.is_uppercase() && c.is_alphabetic()) && !self.core.is_empty()
    }
}

/// A plain number: "5", "-3", "2.2", "10,000".
fn number(s: &str) -> bool {
    let s = s.strip_prefix(['-', '−']).unwrap_or(s);
    let (whole, fraction) = s.split_once('.').unwrap_or((s, "0"));
    !whole.is_empty() && whole.chars().all(|c| c.is_ascii_digit() || c == ',') && whole.starts_with(|c: char| c.is_ascii_digit()) && !fraction.is_empty() && fraction.chars().all(|c| c.is_ascii_digit())
}

fn ordinal_suffix(n: u32) -> &'static str {
    match (n % 10, n % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    }
}

const ONES: [&str; 20] = ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve", "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen"];

/// Up to 39 in words, capitalized: "Two", "Fourteen", "Twenty-One".
fn cardinal_word(n: u32) -> String {
    let word = match n {
        0..20 => ONES[n as usize].to_owned(),
        _ => {
            let tens = if n < 30 { "twenty" } else { "thirty" };
            if n.is_multiple_of(10) { tens.to_owned() } else { format!("{tens}-{}", ONES[(n % 10) as usize]) }
        }
    };
    capitalize(&word)
}

/// Up to 39 as an ordinal in words, capitalized: "First", "Eighth", "Twenty-Second".
fn ordinal_word(n: u32) -> String {
    let ordinal = |w: &str| match w {
        "one" => "first".to_owned(),
        "two" => "second".to_owned(),
        "three" => "third".to_owned(),
        "five" => "fifth".to_owned(),
        "eight" => "eighth".to_owned(),
        "nine" => "ninth".to_owned(),
        "twelve" => "twelfth".to_owned(),
        "twenty" => "twentieth".to_owned(),
        "thirty" => "thirtieth".to_owned(),
        w => format!("{w}th"),
    };
    let word = cardinal_word(n).to_lowercase();
    let word = match word.rsplit_once('-') {
        Some((tens, ones)) => format!("{tens}-{}", ordinal(ones)),
        None => ordinal(&word),
    };
    capitalize(&word)
}

fn capitalize(word: &str) -> String {
    word.split('-').map(|part| {
        let mut chars = part.chars();
        chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
    }).collect::<Vec<String>>().join("-")
}

/// A Roman numeral's value, written the usual way with I, V and X (up to 39).
fn roman(s: &str) -> Option<u32> {
    if s.is_empty() || !s.chars().all(|c| matches!(c, 'I' | 'V' | 'X')) {
        return None;
    }
    let value = |c| match c {
        'I' => 1,
        'V' => 5,
        _ => 10,
    };
    let chars: Vec<char> = s.chars().collect();
    let mut n = 0i32;
    for (k, &c) in chars.iter().enumerate() {
        let v = value(c);
        if chars.get(k + 1).is_some_and(|&next| value(next) > v) { n -= v } else { n += v }
    }
    let n = u32::try_from(n).ok().filter(|n| (1..40).contains(n))?;
    // Only the usual spelling ("IIII" and "IIV" aren't numerals).
    let usual = ["", "I", "II", "III", "IV", "V", "VI", "VII", "VIII", "IX"];
    (format!("{}{}", "X".repeat((n / 10) as usize), usual[(n % 10) as usize]) == s).then_some(n)
}

/// A month's number from its name or abbreviation ("Feb."); `loose` also takes an abbreviation
/// without its stop ("Jan 16").
fn month(word: &str, loose: bool) -> Option<usize> {
    let bare = word.strip_suffix('.').unwrap_or(word);
    MONTHS.iter().position(|m| *m == word).map(|k| k + 1).or_else(|| (loose || word.ends_with('.')).then(|| MONTH_ABBREVIATIONS.iter().find(|(a, _)| *a == bare).map(|&(_, m)| m)).flatten())
}

/// A day of the month: "15", "15th".
fn day(word: &str) -> Option<u32> {
    let digits = word.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let suffix = &word[digits.len()..];
    let n: u32 = digits.parse().ok().filter(|n| (1..=31).contains(n))?;
    (digits.len() <= 2 && (suffix.is_empty() || suffix == ordinal_suffix(n))).then_some(n)
}

/// A unit's words for one and for more: "cm" is centimeter(s), "kΩ" kilo ohm(s), "MeV" mega
/// electron volt(s).
fn unit(word: &str) -> Option<(String, String)> {
    if let Some(&(_, one, many)) = UNITS.iter().find(|(u, ..)| *u == word) {
        return Some((one.into(), many.into()));
    }
    if let Some(&(_, one, many, alone, _)) = METRIC.iter().find(|(u, ..)| *u == word) {
        return alone.then(|| (one.into(), many.into()));
    }
    let mut chars = word.chars();
    let prefix = chars.next()?;
    let base = chars.as_str();
    let &(_, one, many, _, takes) = METRIC.iter().find(|(u, ..)| *u == base)?;
    let (_, said) = PREFIXES.iter().find(|(p, _)| *p == prefix).filter(|_| takes.contains(prefix))?;
    // "mega electron volts", "kilo ohms" (run together, "kilo-ohms" was heard as "kilo-lomes"),
    // "kilometers".
    let join = |unit: &str| match unit {
        u if u.starts_with("electron") || u.starts_with('o') => format!("{said} {u}"),
        u => format!("{said}{u}"),
    };
    Some((join(one), join(many)))
}

/// A unit or a power of one, in words: "cm²" (or "cm^2", and "cm2" after a number) is square
/// centimeters, "m^3" cubic meters, "s^2" seconds squared.
fn unit_power(word: &str, one: bool) -> Option<String> {
    if let Some((single, many)) = unit(word) {
        return Some(if one { single } else { many });
    }
    let (base, power) = [("^2", 2), ("²", 2), ("^3", 3), ("³", 3), ("2", 2), ("3", 3)].iter().find_map(|(end, n)| word.strip_suffix(end).map(|b| (b, *n)))?;
    let length = LENGTHS.contains(&base);
    if word.ends_with(['2', '3']) && !word.contains('^') && !length {
        return None;
    }
    let (single, many) = unit(base)?;
    let name = if one { single } else { many };
    Some(match (length, power) {
        (true, 2) => format!("square {name}"),
        (true, _) => format!("cubic {name}"),
        (false, 2) => format!("{name} squared"),
        (false, _) => format!("{name} cubed"),
    })
}

/// A unit in words, for one or more of it: also one unit per another ("cm/sec", "g/cm³", "m/s²"),
/// whose parts are both at least two letters unless a number comes first (`counted`; "W/L" is
/// wins and losses).
fn unit_said(word: &str, one: bool, counted: bool) -> Option<String> {
    if let Some(said) = unit_power(word, one) {
        return Some(said);
    }
    let (a, b) = word.split_once('/')?;
    let (a_said, b_said) = (unit_power(a, one)?, unit_power(b, true)?);
    (counted || (a.chars().count() >= 2 && b.chars().count() >= 2)).then(|| format!("{a_said} per {b_said}"))
}

/// A power of a number: "10^-8", "10^{-8}", "2^10", "6.02e23", as (what's said for it). A minus
/// exponent is "to the minus 8", others are ordinals ("to the 23rd"), but for squares and cubes.
fn power(word: &str) -> Option<String> {
    let exponent_said = |e: &str| -> Option<String> {
        let e = e.trim_start_matches(['{', '(']).trim_end_matches(['}', ')']);
        let (minus, digits) = match e.strip_prefix(['-', '−']) {
            Some(d) => (true, d),
            None => (false, e.strip_prefix('+').unwrap_or(e)),
        };
        let n: u32 = digits.parse().ok().filter(|_| (1..=3).contains(&digits.len()) && digits.chars().all(|c| c.is_ascii_digit()))?;
        Some(match (minus, n) {
            (true, n) => format!("to the minus {n}"),
            (false, 2) => "squared".into(),
            (false, 3) => "cubed".into(),
            (false, n) => format!("to the {n}{}", ordinal_suffix(n)),
        })
    };
    if let Some((base, e)) = word.split_once('^') {
        return number(base).then(|| exponent_said(e).map(|e| format!("{base} {e}"))).flatten();
    }
    // "6.02e23", "1.6e-19": a decimal or a signed exponent, so "3e8" in a name isn't one.
    let (mantissa, e) = word.split_once(['e', 'E'])?;
    (number(mantissa) && (mantissa.contains('.') || e.starts_with(['-', '−', '+']))).then(|| exponent_said(e).map(|e| format!("{mantissa} times 10 {e}"))).flatten()
}

/// A number, a power of one or a range of them ("5–10"), before a unit.
fn amount(word: &str) -> bool {
    number(word) || power(word).is_some() || word.split_once(['–', '-']).is_some_and(|(a, b)| number(a) && number(b))
}

fn fraction(numerator: u32, denominator: u32) -> Option<String> {
    let names = ["", "", "half", "third", "quarter", "fifth", "sixth", "seventh", "eighth", "ninth", "tenth"];
    let name = names.get(denominator as usize).filter(|_| (1..denominator).contains(&numerator))?;
    Some(match (numerator, *name) {
        (1, name) => format!("one {name}"),
        (n, "half") => format!("{n} halves"),
        (n, name) => format!("{n} {name}s"),
    })
}

/// English text before typed maths is read out of it (`voice::sayable`): what looks like maths
/// there but is a measurement or a name, rewritten so the maths reader leaves it to
/// [`normalize`]. A power of ten flattened from a superscript ("2×10−8 cm", "10⁻⁸") is
/// "2 times 10^-8"; degrees written as composition ("120∘", from LaTeX's `^\circ`) are "°";
/// "5 cm²" is "5 cm^2"; "μm" and "5 kΩ" are units (micro and ohm signs), not Greek letters;
/// "α-irone" is alpha-irone.
pub(super) fn prepare(text: &str) -> String {
    let superscript = |c: char| "⁰¹²³⁴⁵⁶⁷⁸⁹⁻⁺".chars().position(|s| s == c).and_then(|k| "0123456789-+".chars().nth(k));
    let punctuation: &[char] = &[')', ']', ',', '.', ';', ':', '!', '?'];
    let tokens: Vec<&str> = text.split_whitespace().collect();
    let mut out: Vec<String> = Vec::new();
    for (i, token) in tokens.iter().enumerate() {
        let mut t = (*token).to_owned();
        let unit_next = tokens.get(i + 1).is_some_and(|n| unit_said(n.trim_end_matches(punctuation), false, true).is_some());
        let number_before = out.last().is_some_and(|w| number(w));
        // Superscripts after a number, or on a unit after one: "10⁻⁸", "5 cm²", "9.8 m/s²".
        if let Some(at) = t.find(|c: char| superscript(c).is_some()) {
            let (head, sup) = t.split_at(at);
            let digits: String = sup.chars().map_while(superscript).collect();
            let after = &sup[sup.char_indices().nth(digits.chars().count()).map_or(sup.len(), |(i, _)| i)..];
            let base = head.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.');
            let counted = base.len() < head.len() || number_before;
            if head.ends_with(|c: char| c.is_ascii_digit()) || (counted && !base.is_empty() && unit(base.rsplit('/').next().unwrap_or(base)).is_some()) {
                t = format!("{head}^{digits}{after}");
            }
        }
        // "2×10−8", "3x10^8": a number times a power of ten. "10−8" alone is one only before a
        // unit ("10−8 cm"; "10−8 = 2" is a sum).
        let times = t.char_indices().find(|&(i, c)| (c == '×' || c == 'x') && t[..i].ends_with(|d: char| d.is_ascii_digit()) && t[i + c.len_utf8()..].starts_with("10"));
        let (before, mut power) = match times {
            Some((i, c)) => (Some(t[..i].to_owned()), t[i + c.len_utf8()..].to_owned()),
            None => (None, t.clone()),
        };
        if let Some(e) = power.strip_prefix("10−").or_else(|| power.strip_prefix("10-").filter(|_| before.is_some())) {
            let n = e.chars().take_while(char::is_ascii_digit).count();
            let glued = e[n..].trim_end_matches(punctuation);
            if (1..=2).contains(&n) && (before.is_some() || unit_next || unit_said(glued, false, true).is_some()) {
                power = match glued.is_empty() {
                    true => format!("10^-{e}"),
                    false => format!("10^-{} {}", &e[..n], &e[n..]),
                };
            }
        }
        match before {
            Some(b) if power.starts_with("10^") => out.extend([b, "times".into()]),
            Some(_) => power = t.clone(),
            None => {}
        }
        let mut t = power;
        // "120∘", "20∘C": degrees.
        if let Some(at) = t.find('∘')
            && t[..at].ends_with(|c: char| c.is_ascii_digit())
        {
            t.replace_range(at..at + '∘'.len_utf8(), "°");
        }
        // "μm", "5μs": micro, not mu; "5 kΩ": ohms, not omega.
        let lead = t.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.' || c == '(').len();
        let core = t[t.len() - lead..].trim_end_matches(punctuation);
        let counted = t.len() != lead || number_before;
        if core.contains('μ') && unit(&core.replace('μ', "µ")).is_some() {
            t = t.replace('μ', "µ");
        } else if core.contains('Ω') && counted && unit(core).is_some() {
            t = t.replace('Ω', "\u{2126}");
        }
        // "α-irone", "(γ-ray)": a Greek letter in a name.
        let opening = t.len() - t.trim_start_matches(['(', '[', '"', '“']).len();
        let mut chars = t[opening..].chars();
        if let (Some(g), Some('-')) = (chars.next(), chars.next())
            && chars.clone().take(2).filter(|c| c.is_alphabetic()).count() == 2
            && let Some((_, name)) = GREEK.iter().find(|(c, _)| *c == g)
        {
            t = format!("{}{name}-{}", &t[..opening], chars.as_str());
        }
        out.push(t);
    }
    out.join(" ")
}

/// Text in English as the voice should say it: see the module's notes.
pub(super) fn normalize(text: &str) -> String {
    // "2½" and "~20" apart, so their parts are words of their own; "9~11" is a range. A heading
    // number run into its title ("1–2Matter"), or a caption into its text ("Fig. 1–10.The"),
    // apart too; a footnote's number on a word ("diamond2).") left out.
    // A power in TeX's braces is one word: "10^{-8}".
    let text = text.split("^{").enumerate().map(|(k, part)| match part.split_once('}') {
        Some((e, rest)) if k > 0 && e.chars().all(|c| c.is_ascii_digit() || matches!(c, '-' | '−' | '+')) => format!("^{e}{rest}"),
        _ if k > 0 => format!("^{{{part}"),
        _ => part.to_owned(),
    }).collect::<String>();
    let chars: Vec<char> = text.chars().collect();
    let mut text = String::with_capacity(text.len());
    let at = |i: usize| chars.get(i).copied().unwrap_or(' ');
    for (i, &c) in chars.iter().enumerate() {
        let digit_after = at(i + 1).is_ascii_digit();
        let letters: String = chars[(i + 1).min(chars.len())..].iter().take_while(|c| c.is_alphabetic()).collect();
        let word_after = at(i + 1).is_uppercase() && at(i + 2).is_lowercase() && unit(&letters).is_none();
        let run: String = chars[..i].iter().rev().take_while(|c| c.is_alphabetic()).collect::<Vec<_>>().into_iter().rev().collect();
        let lowercase_run = run.len() >= 4 && run.chars().all(|c| c.is_ascii_lowercase()) && !VERSIONED.contains(&run.as_str()) && !chars[..i - run.len()].last().is_some_and(|c| c.is_ascii_digit() || matches!(c, '_' | '/' | '.' | '-'));
        match c {
            '½' | '¼' | '¾' => text.extend([' ', c, ' ']),
            '~' | '≈' if digit_after && i > 0 && chars[i - 1].is_ascii_digit() => text.extend([' ', c, ' ']),
            '~' | '≈' if digit_after => text.extend([c, ' ']),
            '1'..='9' if lowercase_run && (matches!(at(i + 1), ')' | ',' | ';' | ':') || (at(i + 1) == '.' && !at(i + 2).is_ascii_digit()) || i + 1 == chars.len()) => {}
            '0'..='9' if word_after => text.extend([c, ' ']),
            '.' if i > 0 && chars[i - 1].is_ascii_digit() && word_after => text.extend([c, ' ']),
            _ => text.push(c),
        }
    }
    let words: Vec<Word> = text.split_whitespace().map(word).collect();
    let mut said: Vec<String> = Vec::with_capacity(words.len());
    for k in 0..words.len() {
        let w = &words[k];
        let say_it = say(&words, k).unwrap_or_else(|| w.core.to_owned());
        // Left out (a unit's symbol after its name, "angstroms (Å)"): what closes it goes too.
        if say_it.is_empty() {
            let rest = w.trail.trim_start_matches([')', ']']);
            if let Some(last) = said.last_mut() {
                last.push_str(rest);
            }
            continue;
        }
        // The text's last full stop ends it, also when what's said took it in ("Main St.").
        let stop = if k + 1 == words.len() && w.core.ends_with('.') && !say_it.ends_with('.') { "." } else { "" };
        said.push(format!("{}{say_it}{stop}{}", w.lead, w.trail));
    }
    said.join(" ")
}

/// What to say for `words[k]`, or `None` to keep it as written.
fn say(words: &[Word], k: usize) -> Option<String> {
    let w = &words[k];
    // The words next to it, when no punctuation is between them.
    let prev = k.checked_sub(1).map(|p| &words[p]).filter(|p| p.trail.is_empty() && w.lead.is_empty());
    let next = words.get(k + 1).filter(|n| w.trail.is_empty() && n.lead.is_empty());
    let core = w.core;
    let bare = w.bare();
    let next_number = next.is_some_and(|n| n.core.starts_with(|c: char| c.is_ascii_digit()));
    let next_capital = next.is_some_and(|n| n.core.starts_with(|c: char| c.is_uppercase() && c.is_alphabetic()));
    let digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());

    // Times: "3:30 p.m." as "3 30 p.m.", "10:05" as "10 oh 5", "7:00" as "7 o'clock".
    let meridiem = |s: &str| matches!(s.to_lowercase().as_str(), "am" | "pm" | "a.m" | "p.m");
    let (clock, written_meridiem) = match bare.find(['a', 'p', 'A', 'P']) {
        Some(at) if meridiem(&bare[at..]) => (&bare[..at], Some(&bare[at..])),
        _ => (bare, None),
    };
    if let Some((h, m)) = clock.split_once(':')
        && digits(h)
        && digits(m)
        && h.len() <= 2
        && let (Ok(hour), Ok(minute)) = (h.parse::<u32>(), m.parse::<u32>())
    {
        if m.len() == 2 && hour <= 23 && minute <= 59 {
            let followed = written_meridiem.is_some() || next.is_some_and(|n| meridiem(n.bare()));
            let time = match minute {
                0 if followed => format!("{hour}"),
                0 if (1..=12).contains(&hour) => format!("{hour} o'clock"),
                0 => format!("{hour} hundred"),
                1..10 => format!("{hour} oh {minute}"),
                _ => format!("{hour} {minute}"),
            };
            return Some(match written_meridiem {
                Some(m) => format!("{time} {}", if m.to_lowercase().starts_with('a') { "a.m." } else { "p.m." }),
                None => time,
            });
        }
        // A ratio: "16:9", "1:1".
        if m.len() == 1 && written_meridiem.is_none() {
            return Some(format!("{hour} to {minute}"));
        }
    }

    // Dates written as numbers: "2024-03-09".
    if let [y, m, d] = bare.split('-').collect::<Vec<_>>()[..]
        && y.len() == 4
        && m.len() == 2
        && digits(y)
        && let (Ok(mo), Some(dd)) = (m.parse::<usize>(), day(d))
        && (1..=12).contains(&mo)
    {
        return Some(format!("{} {dd}{}, {y}", MONTHS[mo - 1], ordinal_suffix(dd)));
    }

    // Powers: "10^-8", "6.02e23" (and "10^-8 cm", below).
    if let Some(said) = power(bare) {
        return Some(said);
    }

    // Labels: "Fig. 1–2", and a heading's number ("1–1 Introduction"), aren't ranges.
    if let Some((a, b)) = bare.split_once(['–', '-'])
        && digits(a)
        && digits(b)
        && (k.checked_sub(1).is_some_and(|p| LABELS.contains(&words[p].bare().to_lowercase().as_str())) || (k == 0 && next_capital && a.len() <= 2 && b.len() <= 2 && !next.is_some_and(|n| n.core.ends_with('s'))))
    {
        return Some(core.to_owned());
    }

    // Ranges: "1918–1988", "10-12", "1950s–1960s", "90-100%", "150-300MB" said with "to".
    if let Some((a, b)) = bare.split_once(['–', '-'])
        && !b.contains(['–', '-'])
    {
        let decade = |s: &'_ str| -> String { s.strip_suffix('s').filter(|d| d.len() == 4 && d.ends_with('0')).unwrap_or(s).to_owned() };
        let x = decade(a);
        let (y, said_b) = match b.find(|c: char| !c.is_ascii_digit()) {
            Some(_) if decade(b) != b => (decade(b), b.to_owned()),
            Some(at) if &b[at..] == "%" => (b[..at].to_owned(), b.to_owned()),
            Some(at) => (b[..at].to_owned(), unit_said(&b[at..], false, true).map_or_else(String::new, |u| format!("{} {u}", &b[..at]))),
            None => (b.to_owned(), b.to_owned()),
        };
        if digits(&x) && digits(&y) && x.len() <= 4 && y.len() <= 4 && !said_b.is_empty() {
            let (vx, vy): (u32, u32) = (x.parse().unwrap_or(0), y.parse().unwrap_or(0));
            // A hyphen is a range only when it reads as one, not in a phone number ("555-1234").
            if bare.contains('–') || (vx < vy && !(x.len() == 3 && y.len() == 4)) || (x.len() == 4 && y.len() == 2) {
                return Some(format!("{a} to {said_b}"));
            }
        }
    }
    // A dash or tilde on its own between numbers or dates ("1918 – 1988", "5Hz – 23kHz", "9 ~ 11",
    // "May 11, 1918 – February 15, 1988") is "to", but a hyphen before "=" is "minus" ("5 - 3 = 2");
    // elsewhere an en dash is a pause.
    let after_number = prev.is_some_and(|p| p.core.starts_with(|c: char| c.is_ascii_digit()) || p.core.trim_end_matches(['.', 's']).ends_with(|c: char| c.is_ascii_digit()));
    if matches!(core, "–" | "-" | "~") {
        let before_number = words.get(k + 1).is_some_and(|n| n.core.starts_with(|c: char| c.is_ascii_digit()) || (core != "~" && month(n.core, false).is_some()));
        if core == "-" && after_number && before_number && words[k + 1..].iter().any(|w| w.core == "=") {
            return Some("minus".into());
        }
        if after_number && before_number {
            return Some("to".into());
        }
        if core == "–" {
            return Some("—".into());
        }
    }

    // Fractions: "1/2", "3/4", "2½".
    if let Some((a, b)) = bare.split_once('/')
        && let (Ok(n), Ok(d)) = (a.parse::<u32>(), b.parse::<u32>())
        && let Some(said) = fraction(n, d)
    {
        return Some(said);
    }
    let after_number = prev.is_some_and(|p| number(p.core));
    match core {
        "½" => return Some(if after_number { "and a half" } else { "one half" }.into()),
        "¼" => return Some(if after_number { "and a quarter" } else { "one quarter" }.into()),
        "¾" => return Some(if after_number { "and three quarters" } else { "three quarters" }.into()),
        "WWI" => return Some("World War One".into()),
        "WWII" => return Some("World War Two".into()),
        _ => {}
    }

    // Angles: "105°3′", "45°30′15″"; feet and inches: "5′ 10″" (minutes and seconds after
    // degrees: "105° 3′").
    let (whole, rest) = bare.split_at(bare.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(bare.len()));
    let count = |n: &str, one: &str, many: &str| format!("{n} {}", if n == "1" { one } else { many });
    if number(whole)
        && let Some(rest) = rest.strip_prefix('°')
        && let Some((minutes, seconds)) = rest.split_once('′')
        && number(minutes)
    {
        let seconds = seconds.strip_suffix('″').filter(|s| number(s)).map(|s| format!(" {}", count(s, "second", "seconds")));
        if seconds.is_some() || rest.ends_with('′') {
            return Some(format!("{} {}{}", count(whole, "degree", "degrees"), count(minutes, "minute", "minutes"), seconds.unwrap_or_default()));
        }
    }
    let back = |b: usize| k.checked_sub(b).map(|p| words[p].core.trim_end_matches(','));
    let degrees_before = back(1).is_some_and(|p| p.ends_with('°')) || (back(1).is_some_and(|p| p.ends_with('′')) && (back(1).is_some_and(|p| p.contains('°')) || back(2).is_some_and(|p| p.ends_with('°'))));
    match rest {
        "′" if number(whole) => return Some(if degrees_before { count(whole, "minute", "minutes") } else { count(whole, "foot", "feet") }),
        "″" if number(whole) => return Some(if degrees_before { count(whole, "second", "seconds") } else { count(whole, "inch", "inches") }),
        _ => {}
    }

    // Units: "5 kg", "3kHz", "100 °C", "45°", "10^-8 cm", "ten cm", "5 cm²", "9.8 m/s²". Before
    // what it measures it's one: "a 5 cm piece", "a 120° angle".
    let measures = |article: Option<usize>| {
        article.is_some_and(|a| matches!(words[a].core.to_lowercase().as_str(), "a" | "an" | "the" | "this" | "that" | "each" | "every"))
            && next.is_some_and(|n| n.core.chars().count() >= 2 && n.core.chars().all(|c| c.is_ascii_lowercase() || c == '-') && !NOT_MEASURED.contains(&n.core))
    };
    let inches = bare != "in" || core == "in.";
    if let Some(p) = prev
        && inches
        && amount(p.core)
        && let Some(said) = unit_said(bare, p.core == "1" || measures(k.checked_sub(2)), true)
    {
        return Some(said);
    }
    if let Some(p) = prev
        && inches
        && NUMBER_WORDS.contains(&p.core.to_lowercase().as_str())
        && (bare.chars().count() >= 2 || matches!(bare, "°" | "Å" | "\u{212b}"))
        && let Some(said) = unit_said(bare, p.core.eq_ignore_ascii_case("one"), true)
    {
        return Some(said);
    }
    let digits_end = bare.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == ',')).unwrap_or(bare.len());
    let (amount, rest) = bare.split_at(digits_end);
    if number(amount)
        && (rest.chars().count() >= 2 || matches!(rest, "°" | "Å" | "\u{212b}" | "Ω" | "\u{2126}"))
        && let Some(said) = unit_said(rest, amount == "1" || measures(k.checked_sub(1)), true)
    {
        return Some(format!("{amount} {said}"));
    }
    // "5-cm": five centimeter.
    if let Some((n, u)) = bare.split_once('-')
        && number(n)
        && let Some(said) = unit_said(u, true, true)
    {
        return Some(format!("{n} {said}"));
    }
    // A unit's symbol in brackets after its name says nothing more: "1 or 2 angstroms (Å)".
    if w.lead == "(" && w.trail.starts_with(')')
        && let Some((one, many)) = unit(bare)
        && k.checked_sub(1).is_some_and(|p| [one.as_str(), many.as_str()].contains(&words[p].core.to_lowercase().as_str()))
    {
        return Some(String::new());
    }

    // Roman numerals: "World War II", "Henry VIII", "Louis XIV's".
    let (numeral, possessive) = bare.strip_suffix("'s").or_else(|| bare.strip_suffix("’s")).map_or((bare, ""), |n| (n, "'s"));
    if let Some(p) = prev
        && (p.capitalized() || (p.capitals() && p.core.len() >= 3))
        && let Some(n) = roman(numeral)
    {
        if REGNAL.contains(&p.core) {
            return Some(format!("the {}{possessive}", ordinal_word(n)));
        }
        if numeral.len() >= 2 || (numeral == "I" && p.core.eq_ignore_ascii_case("War")) {
            return Some(format!("{}{possessive}", cardinal_word(n)));
        }
    }

    // Days of the month as ordinals: "May 11, 1918", "15 February 1988".
    if let Some(d) = day(core)
        && let Some(p) = prev
        && let Some(m) = month(p.core, true)
    {
        // "May" only where it's the month: "on May 5", "May 5, 1990", not "you May 5 times".
        let after_preposition = k.checked_sub(2).is_some_and(|b| BEFORE_DATES.contains(&words[b].core.to_lowercase().as_str()));
        let year_after = w.trail == "," && words.get(k + 1).is_some_and(|y| y.core.len() == 4 && digits(y.bare()));
        if m != 5 || after_preposition || year_after || k + 1 == words.len() {
            return Some(format!("{d}{}", ordinal_suffix(d)));
        }
    }
    if let Some(d) = day(core)
        && let Some(n) = next
        && month(n.core, true).is_some_and(|m| m != 5 || MONTHS.contains(&n.core))
        && !prev.is_some_and(|p| number(p.core))
    {
        return Some(format!("the {d}{} of", ordinal_suffix(d)));
    }
    if let Some(m) = month(core, true)
        && !MONTHS.contains(&core)
        && (next.is_some_and(|n| day(n.core).is_some()) || prev.is_some_and(|p| day(p.core).is_some()) || (core.ends_with('.') && next_number))
    {
        return Some(MONTHS[m - 1].into());
    }

    // Abbreviations.
    if core.ends_with('.') {
        if let Some((_, said)) = ANYWHERE.iter().find(|(a, _)| *a == bare) {
            return Some((*said).into());
        }
        if next_number && let Some((_, said)) = BEFORE_NUMBERS.iter().find(|(a, _)| *a == bare) {
            // "c." only before a year.
            let year = next.is_some_and(|n| {
                let n = n.bare().trim_end_matches('s');
                (3..=4).contains(&n.len()) && digits(n)
            });
            if !matches!(bare, "c" | "ca") || year {
                // "p. 921-923" is pages.
                let range = next.is_some_and(|n| n.core.contains(['–', '-']));
                return Some(if bare == "p" && range { "pages" } else { said }.into());
            }
        }
        // After a name, "St." is a street ("Main St."), except in "Mount St. Helens".
        let after_name = prev.is_some_and(|p| p.capitalized() && !matches!(p.core, "Mount" | "Mt."));
        if next_capital && !(bare == "St" && after_name) && let Some((_, said)) = TITLE_WORDS.iter().find(|(a, _)| *a == bare) {
            return Some((*said).into());
        }
        if after_name && let Some((_, said)) = AFTER_NAMES.iter().find(|(a, _)| *a == bare) {
            // The full stop may also end the sentence: "on Main St. He".
            return Some(format!("{said}{}", if next_capital { "." } else { "" }));
        }
    }

    // Symbols: "~20", "#1", "w/", word/word.
    if matches!(core, "~" | "≈") && next_number {
        // "the ~5%" is "the approximately 5%", not "the about".
        let article = k.checked_sub(1).is_some_and(|p| matches!(words[p].core.to_lowercase().as_str(), "the" | "a" | "an" | "these" | "those" | "its" | "their" | "his" | "her" | "our" | "your" | "my"));
        return Some(if article { "approximately" } else { "about" }.into());
    }
    if let Some(rest) = core.strip_prefix('#')
        && rest.starts_with(|c: char| c.is_ascii_digit())
    {
        return Some(format!("number {rest}"));
    }
    match core {
        "w/" => return Some("with".into()),
        "w/o" => return Some("without".into()),
        _ => {}
    }
    if let Some(said) = unit_said(core, false, false).filter(|_| core.contains('/')) {
        return Some(said);
    }
    if let Some((a, b)) = core.split_once('/')
        && let [x, y] = [a, b].map(|s| s.chars().next().filter(|c| c.is_ascii_lowercase() && s.len() == 1))
        && let (Some(x), Some(y)) = (x, y)
        && !matches!((x, y), ('n', 'a') | ('y', 'n'))
    {
        // Letters over letters are a fraction: "n/d".
        return Some(format!("{x} over {y}"));
    }
    if core.contains('/') && core.split('/').all(|part| !part.is_empty() && part.chars().all(|c| c.is_alphabetic() || c == '-')) {
        return Some(match core {
            "n/a" | "N/A" => "N A".into(),
            "y/n" | "Y/N" => "Y N".into(),
            _ => core.replace('/', " "),
        });
    }

    // Small words among capitals: "INTRODUCTION TO PHYSICS".
    let shouted = |o: Option<&Word>| o.is_some_and(|o| o.capitals() && o.core.chars().count() >= 3);
    if w.capitals() && SMALL_WORDS.contains(&core) && (shouted(prev) || shouted(next)) {
        return Some(core.to_lowercase());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_initials_and_abbreviations_before_numbers_continue_the_sentence() {
        let goes_on = |word: &str, next: char| continues(&word.chars().collect::<Vec<_>>(), Some(next));
        assert!(goes_on("P", 'F'), "Richard P. Feynman");
        assert!(goes_on("Dr", 'F'));
        assert!(goes_on("(Dr", 'F'));
        assert!(goes_on("J.R.R", 'T'));
        assert!(goes_on("U.S", 'A'));
        assert!(goes_on("e.g", 'A'));
        assert!(goes_on("(e.g", '`'), "e.g. never ends a sentence");
        assert!(goes_on("Fig", '3'));
        assert!(goes_on("pp", '1'));
        assert!(goes_on("Feb", '1'));
        assert!(!goes_on("Fig", 'T'), "\"see Fig. The next\" ends");
        assert!(!goes_on("physics", 'H'));
        assert!(!goes_on("1942", 'D'));
        assert!(!goes_on("Ph.D", 'H'), "a degree can end a sentence");
        assert!(!goes_on("P", '다'), "only before a name");
        assert!(!continues(&['D', 'r'], None));
    }

    #[test]
    fn numerals_dates_times_and_ranges_are_said_as_people_say_them() {
        for (written, said) in [
            ("during World War II.", "during World War Two."),
            ("after World War I and before World War II", "after World War One and before World War Two"),
            ("Henry VIII and Louis XIV's court", "Henry the Eighth and Louis the Fourteenth's court"),
            ("Type II diabetes, Part III", "Type Two diabetes, Part Three"),
            ("I think so, and I agree", "I think so, and I agree"),
            ("Richard Feynman died on February 15, 1988, in Los Angeles.", "Richard Feynman died on February 15th, 1988, in Los Angeles."),
            ("on 15 February 1988", "on the 15th of February 1988"),
            ("on May 11, 1918", "on May 11th, 1918"),
            ("You May 5 times", "You May 5 times"),
            ("on 2024-03-09.", "on March 9th, 2024."),
            ("(May 11, 1918 – February 15, 1988)", "(May 11th, 1918 to February 15th, 1988)"),
            ("from 1960–1966 and 1918-1988", "from 1960 to 1966 and 1918 to 1988"),
            ("in the 1950s–1960s", "in the 1950s to 1960s"),
            ("call 555-1234", "call 555-1234"),
            ("at 3:30 p.m. or 10:05 am", "at 3 30 p.m. or 10 oh 5 am"),
            ("at 7:00, at 15:00 and at 3:00pm", "at 7 o'clock, at 15 hundred and at 3 p.m."),
            ("a 16:9 screen", "a 16 to 9 screen"),
            ("it was big – very big", "it was big — very big"),
            ("5 - 3 = 2 and 9 ~ 11 AM, ~5 kg, 9~11", "5 minus 3 = 2 and 9 to 11 AM, about 5 kilograms, 9 to 11"),
            ("the ~5% that, (~90-100%), ~150-300MB, p. 921-923", "the approximately 5% that, (about 90 to 100%), about 150 to 300 megabytes, pages 921 to 923"),
            ("archive 2025-08-12 August", "archive August 12th, 2025 August"),
            ("from 5Hz – 23kHz at 90-100% and 150-300MB, 5–10 km", "from 5 hertz to 23 kilohertz at 90 to 100% and 150 to 300 megabytes, 5 to 10 kilometers"),
            ("Jan 16 Thu, 16 Jan", "January 16th Thu, the 16th of January"),
        ] {
            assert_eq!(normalize(written), said, "{written}");
        }
    }

    #[test]
    fn units_fractions_abbreviations_and_symbols_are_said_in_words() {
        for (written, said) in [
            ("It weighs 5 kg and 1 km.", "It weighs 5 kilograms and 1 kilometer."),
            ("at 3kHz and 10 Hz, 100 °C, 45°, 64GB", "at 3 kilohertz and 10 hertz, 100 degrees Celsius, 45 degrees, 64 gigabytes"),
            ("at 2.2 microns", "at 2.2 microns"),
            ("about 1/2 or 3/4 of them, 24/7", "about one half or 3 quarters of them, 24/7"),
            ("2½ cups", "2 and a half cups"),
            ("read pp. 10–12 and see Fig. 3, Eq. 2 and No. 5 in vol. 2", "read pages 10 to 12 and see figure 3, equation 2 and number 5 in volume 2"),
            ("see Fig. The next", "see Fig. The next"),
            ("built c. 1900 and ca. 1850s", "built circa 1900 and circa 1850s"),
            ("fruit, e.g. apples, i.e. food, cf. approx. 10", "fruit, for example apples, that is food, compare approximately 10"),
            ("St. Louis and Mt. Everest, Prof. Sands", "Saint Louis and Mount Everest, Professor Sands"),
            ("He lives on Main St.", "He lives on Main Street."),
            ("Martin Luther King Jr. spoke", "Martin Luther King Junior spoke"),
            ("on Feb. 15, 1988", "on February 15th, 1988"),
            ("~20 people, #1 hit, w/ friends", "about 20 people, number 1 hit, with friends"),
            ("the Millimeter/submillimeter Array, and/or TCP/IP, at 60 km/h", "the Millimeter submillimeter Array, and or TCP IP, at 60 kilometers per hour"),
            ("speed (cm/sec) is 3 m/s, W/L, n/d, n/a, Y/N", "speed (centimeters per second) is 3 meters per second, W L, n over d, N A, Y N"),
            ("INTRODUCTION TO PHYSICS", "INTRODUCTION to PHYSICS"),
            ("the CPU TO", "the CPU to"),
            ("IT IS", "IT IS"),
            ("“tough, but nourishing.”", "“tough, but nourishing.”"),
        ] {
            assert_eq!(normalize(written), said, "{written}");
        }
    }

    #[test]
    fn measurements_are_said_in_words() {
        for (written, said) in [
            ("5 mm, 7 MeV, 5 kΩ, 3 µF, 300 K, 760 mmHg, 0.957 Å", "5 millimeters, 7 mega electron volts, 5 kilo ohms, 3 microfarads, 300 kelvin, 760 millimeters of mercury, 0.957 angstroms"),
            ("5 cm², 9.8 m/s², 1 g/cm³", "5 square centimeters, 9.8 meters per second squared, 1 gram per cubic centimeter"),
            ("a 5 cm piece, the 5 cm of rain, ten cm", "a 5 centimeter piece, the 5 centimeters of rain, ten centimeters"),
            ("5 in a row at 3 pm, got 5 A", "5 in a row at 3 pm, got 5 A"),
            ("2 angstroms (Å) in radius", "2 angstroms in radius"),
            ("about 10^-8 cm, 10^{-8} m, 6.02e23 atoms", "about 10 to the minus 8 centimeters, 10 to the minus 8 meters, 6.02 times 10 to the 23rd atoms"),
            ("105°3′, but 5′ 10″ tall", "105 degrees 3 minutes, but 5 feet 10 inches tall"),
            ("see Fig. 1–2, from 1–3 days", "see figure 1–2, from 1 to 3 days"),
            ("1–3Atomic processes", "1–3 Atomic processes"),
            ("or diamond2). In python3,", "or diamond). In python3,"),
        ] {
            assert_eq!(normalize(written), said, "{written}");
        }
    }

    #[test]
    fn roman_numerals_and_ordinals() {
        assert_eq!([roman("II"), roman("IV"), roman("XIV"), roman("XXXIX"), roman("IIII"), roman("IIV"), roman("MIX"), roman("")], [Some(2), Some(4), Some(14), Some(39), None, None, None, None]);
        assert_eq!([ordinal_word(1), ordinal_word(8), ordinal_word(12), ordinal_word(21), ordinal_word(30)], ["First", "Eighth", "Twelfth", "Twenty-First", "Thirtieth"]);
        assert_eq!(cardinal_word(24), "Twenty-Four");
    }
}
