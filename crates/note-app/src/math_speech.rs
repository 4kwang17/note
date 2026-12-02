//! Equations as words, for reading aloud, so the voices say what an equation means rather than
//! its symbols. English and Chinese: LaTeX → MathML (`editor::math::mathml`, the typesetter's own
//! parse) → MathCAT (ClearSpeak English, "x equals the fraction with numerator…"; SimpleSpeak
//! Taiwanese Mandarin). MathCAT keeps its rules per thread, so a thread of its own does all its
//! speaking; answers are kept by language and source. Korean and Japanese, which MathCAT hasn't,
//! the typesetter reads itself (`math::korean`, `math::japanese`).

use std::collections::HashMap;
use std::sync::mpsc::{self, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use libmathcat::interface as mathcat;

type Job = (String, &'static str, Sender<Option<String>>);
/// Words already said, by language and source.
type Kept = HashMap<(&'static str, String), Option<String>>;

/// Most equations whose words are kept.
const KEPT: usize = 2000;
/// Longest wait for an answer (the first loads the rules: tens of milliseconds).
const WAIT: Duration = Duration::from_secs(5);

fn worker() -> &'static Mutex<Sender<Job>> {
    static WORKER: OnceLock<Mutex<Sender<Job>>> = OnceLock::new();
    WORKER.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Job>();
        std::thread::Builder::new()
            .name("math-speech".into())
            .spawn(move || {
                let ready = setup();
                if let Err(e) = &ready {
                    tracing::warn!("equations can't be read aloud: {e}");
                }
                let mut current = "en";
                for (mathml, lang, reply) in rx {
                    if ready.is_ok() && lang != current && language(lang).is_ok() {
                        current = lang;
                    }
                    let words = ready.as_ref().ok().filter(|_| current == lang).and_then(|_| mathcat::set_mathml(&mathml).and_then(|_| mathcat::get_spoken_text()).ok());
                    let _ = reply.send(words.map(|w| w.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|w| !w.is_empty()));
                }
            })
            .expect("a thread for reading equations");
        Mutex::new(tx)
    })
}

/// MathCAT with its built-in English rules, ClearSpeak, plain text out.
fn setup() -> Result<(), String> {
    // Its first call swaps in a panic hook that keeps panics quiet (for screen readers); put the
    // app's back, so panics elsewhere are still reported. MathCAT still catches its own.
    let ours = std::panic::take_hook();
    let rules = mathcat::set_rules_dir("Rules");
    let _ = std::panic::take_hook();
    std::panic::set_hook(ours);
    rules.map_err(|e| mathcat::errors_to_string(&e))?;
    for (name, value) in [("Verbosity", "Medium"), ("TTS", "None")] {
        mathcat::set_preference(name, value).map_err(|e| mathcat::errors_to_string(&e))?;
    }
    language("en")
}

/// MathCAT speaking English (ClearSpeak) or, for "zh", Taiwanese Mandarin (its only Chinese,
/// which has SimpleSpeak rules alone).
fn language(lang: &str) -> Result<(), String> {
    let (language, style) = if lang == "zh" { ("zh-tw", "SimpleSpeak") } else { ("en", "ClearSpeak") };
    for (name, value) in [("Language", language), ("SpeechStyle", style)] {
        mathcat::set_preference(name, value).map_err(|e| mathcat::errors_to_string(&e))?;
    }
    Ok(())
}

/// The English words for LaTeX `source`, or `None` when it has none (empty, or MathCAT couldn't
/// read it).
pub fn speak(source: &str) -> Option<String> {
    mathcat_words(source, "en")
}

/// The words for LaTeX `source` said in `lang` ("ko", "ja", "zh", else English).
pub fn speak_in(source: &str, lang: &str) -> Option<String> {
    let words = match lang {
        "ko" => crate::editor::math::korean(source),
        "ja" => crate::editor::math::japanese(source),
        "zh" => return mathcat_words(source, "zh"),
        _ => return speak(source),
    };
    Some(words).filter(|w| !w.is_empty())
}

fn mathcat_words(source: &str, lang: &'static str) -> Option<String> {
    let source = source.trim();
    if source.is_empty() {
        return None;
    }
    static KEPT_WORDS: OnceLock<Mutex<Kept>> = OnceLock::new();
    let kept = KEPT_WORDS.get_or_init(Default::default);
    let key = (lang, source.to_owned());
    if let Some(words) = kept.lock().ok().and_then(|k| k.get(&key).cloned()) {
        return words;
    }
    let (reply, answer) = mpsc::channel();
    worker().lock().ok()?.send((crate::editor::math::mathml(source), lang, reply)).ok()?;
    let words = answer.recv_timeout(WAIT).ok()?;
    if let Ok(mut k) = kept.lock() {
        if k.len() >= KEPT {
            k.clear();
        }
        k.insert(key, words.clone());
    }
    words
}

/// Loads the rules in the background, so the first equation read doesn't wait for them.
pub fn warm_up() {
    let (reply, _) = mpsc::channel();
    if let Ok(w) = worker().lock() {
        let _ = w.send(("<math><mn>1</mn></math>".into(), "en", reply));
    }
}

#[cfg(test)]
mod tests {
    use super::speak;

    #[test]
    fn equations_read_as_words() {
        let said = |s: &str| speak(s).unwrap_or_default();
        assert_eq!(said("E = mc^2"), "cap e is equal to m c squared");
        assert_eq!(said("\\frac{1}{2}"), "1 half");
        assert!(said("x = \\frac{-b \\pm \\sqrt{b^2 - 4ac}}{2a}").contains("the square root of b squared minus 4 a c"));
        assert!(said("\\sum_{i=1}^{n} i").starts_with("the sum from i is equal to 1, to n of i"), "{}", said("\\sum_{i=1}^{n} i"));
        assert!(said("\\lim_{x \\to 0} \\frac{\\sin x}{x} = 1").contains("the limit as x approaches 0"), "{}", said("\\lim_{x \\to 0} \\frac{\\sin x}{x} = 1"));
        assert!(said("\\int_0^\\infty e^{-x^2}\\, dx").starts_with("the integral from 0, to infinity"), "{}", said("\\int_0^\\infty e^{-x^2}\\, dx"));
        assert_eq!(said("\\binom{n}{k}"), "n choose k");
        assert!(said("3.14 r^2").contains("3.14"), "numbers stay whole: {}", said("3.14 r^2"));
        assert_eq!(said("|x - 3| < 5"), "the absolute value of x minus 3; is less than 5");
        assert!(said("\\left\\{ x \\mid x > 0 \\right\\}").contains("the set of all x such that x is greater than 0"));
        assert!(said("P(A \\mid B)").contains("cap a given cap b"), "{}", said("P(A \\mid B)"));
        assert_eq!(said("x \\in \\R"), "x is a member of the real numbers");
        assert_eq!(said("h(x)."), said("h(x)"), "the sentence's full stop isn't read as \"dot\"");
        assert_eq!(speak("  "), None);
    }

    #[test]
    fn each_language_has_its_own_words() {
        use super::speak_in;
        let said = |s: &str, lang: &str| speak_in(s, lang).unwrap_or_default();
        assert_eq!(said("x \\notin S", "ko"), "x는 S의 원소가 아니다");
        assert_eq!(said("x \\notin S", "ja"), "x は S に属さない");
        let chinese = said("x^2 + 1", "zh");
        assert!(chinese.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)), "MathCAT's Mandarin: {chinese}");
        // English after Chinese: the thread switches back.
        assert_eq!(said("x^2", "en"), "x squared");
        assert_ne!(said("x^2", "zh"), "x squared");
    }

    #[test]
    fn broken_input_still_reads() {
        for s in ["\\frac{", "x^", "\\begin{matrix} a & b", "\\left( x", "}}{{", "\\unknowncmd{x}"] {
            let _ = speak(s);
        }
    }
}
