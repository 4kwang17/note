//! Reading pages aloud and dictation, with Notes' voices (`voice/server.py` in the Notes folder,
//! [`crate::open_with::voice_dir`]): its character voices read the page sentence by sentence,
//! and Whisper there turns speech into text. Notes runs it as its own child process with
//! `--pipe` and talks to it over its stdin and stdout ([`Engine`]), so no port is opened; it
//! ends when Notes quits. WAVs are saved on disk. Mixed-language readings group the missing
//! speech by engine and rodio plays it in page order, with the current language run highlighted.

mod cache;
mod english;
mod hosted;
pub mod setup;

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{BufRead, Write};
use std::ops::Range;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use note_core::api::Id;
use note_core::doc::{BlockType, TextTarget};
use base64::Engine as _;
use serde::Deserialize;
use serde_json::{Value, json};
use unicode_script::{Script, UnicodeScript};

use crate::app::State;
use crate::editor::quiz::Piece;

/// The voice read with unless another is chosen (or the chosen one isn't there).
pub const DEFAULT_VOICE: &str = "arona";

/// The voice program's own accent: a slight Japanese one.
pub const DEFAULT_ACCENT: f32 = 0.45;

/// Accents with a name, for the slider's marks: (value, name).
pub const ACCENTS: [(f32, &str); 4] = [(0.0, "American"), (DEFAULT_ACCENT, "Slight Japanese"), (0.6, "Japanese"), (1.0, "Strong Japanese")];

/// An accent in words: the named one nearest it.
pub fn accent_name(accent: f32) -> &'static str {
    ACCENTS.iter().min_by(|a, b| (a.0 - accent).abs().total_cmp(&(b.0 - accent).abs())).map_or("American", |a| a.1)
}

/// The reading speeds offered.
pub const SPEEDS: [f32; 5] = [0.75, 1.0, 1.25, 1.5, 2.0];

/// Reading and dictation settings, kept on this computer.
#[derive(Clone, Debug, PartialEq, serde::Serialize, Deserialize)]
#[serde(default)]
pub struct VoicePrefs {
    /// A voice of the server ([`VoiceInfo::id`]).
    pub voice: String,
    /// 1 is normal.
    pub speed: f32,
    /// How the character voices sound reading English: 0 American … 1 strong Japanese (the
    /// voice program's own scale; see [`accent_name`]).
    pub accent: f32,
    /// What to read in (`en`, `ko`, `ja`, `zh`); `""` detects each word's script.
    pub reading_language: String,
    /// What dictation listens for (`en`, `ko`…); `""` works it out.
    pub dictation_language: String,
}

impl Default for VoicePrefs {
    fn default() -> Self {
        VoicePrefs { voice: DEFAULT_VOICE.into(), speed: 1.0, accent: DEFAULT_ACCENT, reading_language: String::new(), dictation_language: String::new() }
    }
}

/// A voice the server offers.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct VoiceInfo {
    pub id: String,
    pub label: String,
    pub group: String,
}

/// The voice server, as last seen.
#[derive(Clone, Debug, PartialEq)]
pub enum Server {
    Unknown,
    /// Started by Notes, loading its models (its voices may be known already: they can't
    /// speak yet).
    Starting(Instant),
    Up,
    /// Not answering, and couldn't be started: why.
    Missing(String),
}

/// One language run, with its character range in the block (in the displayed question and choices for a quiz).
#[derive(Clone, Debug, PartialEq)]
pub struct Utterance {
    pub block: String,
    pub range: Option<Range<usize>>,
    pub text: String,
    pub lang: String,
}

#[derive(Clone, PartialEq)]
struct ReadingSettings {
    voice: String,
    speed: f32,
    accent: f32,
    language: String,
}

/// A page being read or prepared (or, without a page, a sample of a voice).
pub struct Reading {
    pub page: Option<Id>,
    pub items: Arc<[Utterance]>,
    /// The one playing (or next to play).
    pub at: usize,
    pub paused: bool,
    /// Whether `at` was handed to the player.
    started: bool,
    audio: HashMap<usize, Arc<[u8]>>,
    files: Vec<PathBuf>,
    saved: Vec<bool>,
    missing: VecDeque<usize>,
    skipped: HashSet<usize>,
    plan_needed: bool,
    grouped: bool,
    fetching: bool,
    loading: bool,
    starting: bool,
    reported: HashSet<String>,
    settings: ReadingSettings,
    /// Preparation fills the same disk cache without opening a sound output.
    player: Option<rodio::Player>,
}

/// A recording for dictation.
pub struct Dictation {
    pub started: Instant,
    /// Where the text goes: the caret when recording started.
    pub target: Option<(TextTarget, usize)>,
    pub page: Id,
    on: Arc<AtomicBool>,
    samples: Arc<Mutex<Vec<f32>>>,
    rate: Arc<AtomicU32>,
    /// Loudness of the last moment, 0–1000, for the meter.
    level: Arc<AtomicU32>,
    thread: Option<std::thread::JoinHandle<Result<(), String>>>,
    /// Stopped and waiting for the text.
    pub transcribing: bool,
}

impl Dictation {
    pub fn level(&self) -> f32 {
        self.level.load(Ordering::Relaxed) as f32 / 1000.0
    }
}

#[derive(Default)]
pub struct Voice {
    pub server: ServerSlot,
    pub voices: Vec<VoiceInfo>,
    pub reading: Option<Reading>,
    pub saved_size: Option<u64>,
    pub size_error: Option<String>,
    cache_revision: u64,
    checking_size: bool,
    clearing: bool,
    cache_cleared: Arc<AtomicBool>,
    /// Changes when a reading starts or its settings change, so late replies are ignored.
    reading_id: u64,
    pub dictation: Option<Dictation>,
    /// The audio output, opened on first use (dropping it ends the sound).
    sink: Option<rodio::MixerDeviceSink>,
    /// The accent slider while it's dragged (kept when let go).
    pub accent_drag: Option<f32>,
    /// What hosted pages' browsers read aloud with.
    hosted: Arc<Mutex<hosted::Shared>>,
    /// Setting the voices up (Settings → Voice), while it runs.
    pub setup: Option<setup::Setup>,
    /// Why the last setup didn't finish.
    pub setup_error: Option<String>,
}

/// The voices' state and, once started, the program giving them.
pub struct ServerSlot {
    pub state: Server,
    engine: Option<Arc<Engine>>,
    /// A question to it is on its way.
    checking: bool,
    checked: Option<Instant>,
}

impl Default for ServerSlot {
    fn default() -> Self {
        ServerSlot { state: Server::Unknown, engine: None, checking: false, checked: None }
    }
}

impl Drop for ServerSlot {
    fn drop(&mut self) {
        if let Some(e) = self.engine.take() {
            e.stop();
        }
    }
}

/// The voice program, talked to over its stdin and stdout: one JSON request per line, one
/// reply per line carrying the request's `id` (replies can come out of order).
pub struct Engine {
    input: Mutex<Box<dyn Write + Send>>,
    waiting: Arc<Mutex<HashMap<u64, tokio::sync::oneshot::Sender<Value>>>>,
    next: AtomicU64,
    alive: Arc<AtomicBool>,
    child: Mutex<Option<Child>>,
}

impl Engine {
    /// Talks to a program through `input` (its stdin) and `output` (its stdout); `child` is
    /// stopped with it.
    pub fn new(input: Box<dyn Write + Send>, output: Box<dyn BufRead + Send>, child: Option<Child>) -> Arc<Engine> {
        let waiting: Arc<Mutex<HashMap<u64, tokio::sync::oneshot::Sender<Value>>>> = Arc::default();
        let alive = Arc::new(AtomicBool::new(true));
        let (waiting2, alive2) = (waiting.clone(), alive.clone());
        std::thread::Builder::new()
            .name("notes-voice".into())
            .spawn(move || {
                for line in output.lines() {
                    let Ok(line) = line else { break };
                    // Anything that isn't a reply (a stray print) is skipped.
                    let Ok(reply) = serde_json::from_str::<Value>(&line) else { continue };
                    if let Some(tx) = reply.get("id").and_then(Value::as_u64).and_then(|id| waiting2.lock().expect("voice").remove(&id)) {
                        let _ = tx.send(reply);
                    }
                }
                // It stopped: whoever waits hears so.
                alive2.store(false, Ordering::Relaxed);
                waiting2.lock().expect("voice").clear();
            })
            .expect("voice thread");
        Arc::new(Engine { input: Mutex::new(input), waiting, next: AtomicU64::new(1), alive, child: Mutex::new(child) })
    }

    pub fn alive(&self) -> bool {
        self.alive.load(Ordering::Relaxed)
    }

    /// Sends `req` (an object; its `id` is set here) and waits up to `timeout` for the reply.
    pub async fn call(&self, mut req: Value, timeout: Duration) -> Result<Value, String> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        req["id"] = id.into();
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.waiting.lock().expect("voice").insert(id, tx);
        let line = format!("{req}\n");
        let sent = {
            let mut input = self.input.lock().expect("voice");
            input.write_all(line.as_bytes()).and_then(|_| input.flush())
        };
        if sent.is_err() || !self.alive() {
            self.waiting.lock().expect("voice").remove(&id);
            return Err("The voices stopped.".into());
        }
        let reply = match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(reply)) => reply,
            Ok(Err(_)) => return Err("The voices stopped.".into()),
            Err(_) => {
                self.waiting.lock().expect("voice").remove(&id);
                return Err("The voices took too long to answer.".into());
            }
        };
        match reply.get("error").and_then(Value::as_str) {
            Some(e) => Err(e.to_owned()),
            None => Ok(reply),
        }
    }

    /// Ends the program.
    pub fn stop(&self) {
        if let Some(mut c) = self.child.lock().expect("voice").take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

/// A reply's base64 field, decoded.
fn bytes_of(reply: &Value, field: &str) -> Result<Vec<u8>, String> {
    base64::engine::general_purpose::STANDARD.decode(reply.get(field).and_then(Value::as_str).unwrap_or_default()).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// Sentences
// ---------------------------------------------------------------------------

fn kana(c: char) -> bool {
    matches!(c.script(), Script::Hiragana | Script::Katakana) || matches!(c, 'ー' | 'ｰ')
}

/// Names any voice says have no language: single letters ("x", "A, B"), acronyms ("CPU",
/// "HDD/SSD"), model numbers and units ("HD300", "3kHz") and web addresses.
fn word_language(word: &[char], page_kana: bool) -> Option<&'static str> {
    if word.iter().any(|c| c.script() == Script::Hangul) {
        return Some("ko");
    }
    if word.iter().any(|&c| kana(c)) {
        return Some("ja");
    }
    if word.iter().any(|c| c.script() == Script::Han) {
        return Some(if page_kana { "ja" } else { "zh" });
    }
    let letters: Vec<&[char]> = word.split(|c| !(c.is_alphabetic() && c.script() == Script::Latin)).filter(|l| !l.is_empty()).collect();
    let text: String = word.iter().collect();
    let name = letters.iter().all(|l| l.len() == 1)
        || letters.iter().all(|l| l.len() <= 5 && l.iter().all(|c| c.is_uppercase()))
        || word.iter().any(char::is_ascii_digit)
        || text.contains("://")
        || text.starts_with("www.");
    (!name).then_some("en")
}

/// Ranges in the original block. Digits, punctuation and the chars marked `neutral` (inline
/// equations, a quiz choice's letter) stay with their neighbours: an equation is read by the voice
/// of the words around it, without switching voices (the server swaps engines, ~10 s each way). A
/// sentence of only those is in `default`, the page's language.
fn language_runs<'a>(chars: &[char], neutral: &[bool], sentence: Range<usize>, setting: &'a str, page_kana: bool, default: &'a str) -> Vec<(Range<usize>, &'a str)> {
    if matches!(setting, "en" | "ja" | "ko" | "zh") {
        return vec![(sentence, setting)];
    }
    // Each run with how many words in it have its language.
    let mut runs: Vec<(Range<usize>, &str, usize)> = Vec::new();
    let (mut start, mut end, mut i, mut words) = (sentence.start, sentence.start, sentence.start, 0);
    let mut lang = None;
    while i < sentence.end {
        if chars[i].is_whitespace() {
            i += 1;
            continue;
        }
        let word = i;
        while i < sentence.end && !chars[i].is_whitespace() {
            i += 1;
        }
        let letters: Vec<char> = (word..i).filter(|&k| !neutral.get(k).copied().unwrap_or(false)).map(|k| chars[k]).collect();
        if let Some(next) = word_language(&letters, page_kana) {
            if let Some(prev) = lang && prev != next {
                runs.push((start..end, prev, words));
                start = word;
                words = 0;
            }
            lang = Some(next);
            words += 1;
        }
        end = i;
    }
    runs.push((start..end, lang.unwrap_or(default), words));
    // A few English words among many more Korean (Japanese, Chinese) ones are said by that voice,
    // as its speakers say them ("소니 VIP1000 대비", "(least upper bound)"), not by switching voices
    // for them; English that starts a sentence keeps its voice ("Stringent 엄격한").
    let english: usize = runs.iter().filter(|r| r.1 == "en").map(|r| r.2).sum();
    let others: usize = runs.iter().filter(|r| r.1 != "en").map(|r| r.2).sum();
    let mut merged: Vec<(Range<usize>, &str, usize)> = Vec::new();
    for (k, run) in runs.iter().cloned().enumerate() {
        let host = merged.last().map(|r| r.1).filter(|&l| l != "en");
        let absorb = run.1 == "en" && run.2 <= 3 && others >= 2 * english && host.is_some() && runs.get(k + 1).is_none_or(|next| Some(next.1) == host);
        match merged.last_mut() {
            Some(prev) if absorb || prev.1 == run.1 => {
                prev.0.end = run.0.end;
                prev.2 += run.2;
            }
            _ => merged.push(run),
        }
    }
    merged.into_iter().map(|(range, lang, _)| (range, lang)).collect()
}

/// The language most of the words in `texts` are in, if they have words: for what has none of
/// its own (equation blocks, a sentence that's only an equation), the block's, else the page's.
fn main_language<'a>(texts: impl Iterator<Item = &'a str>, page_kana: bool) -> Option<&'static str> {
    let mut counts = HashMap::new();
    for word in texts.flat_map(str::split_whitespace) {
        if let Some(lang) = word_language(&word.chars().collect::<Vec<_>>(), page_kana) {
            *counts.entry(lang).or_insert(0) += 1;
        }
    }
    ["en", "ko", "ja", "zh"].into_iter().filter(|l| counts.contains_key(l)).fold(None, |best: Option<&'static str>, lang| if best.is_none_or(|b| counts[lang] > counts[b]) { Some(lang) } else { best })
}

/// Where sentences end in `text`: char ranges, each without its leading spaces. Long
/// sentences are cut at a comma or a space so no piece is much over `max` chars.
pub fn sentences(text: &str, max: usize) -> Vec<Range<usize>> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut start = 0;
    let mut i = 0;
    let push = |out: &mut Vec<Range<usize>>, a: usize, b: usize| {
        let a = (a..b).find(|&k| !chars[k].is_whitespace()).unwrap_or(b);
        let b = (a..b).rev().find(|&k| !chars[k].is_whitespace()).map_or(a, |k| k + 1);
        if b > a {
            out.push(a..b);
        }
    };
    let closer = |c: char| matches!(c, '"' | '\'' | ')' | '”' | '’' | '」' | '』' | '）');
    let cjk = |c: &char| matches!(c.script(), Script::Hangul | Script::Han | Script::Katakana | Script::Hiragana);
    while i < chars.len() {
        let c = chars[i];
        let end = match c {
            '。' | '！' | '？' | '\n' => true,
            '.' | '!' | '?' | '…' => {
                let after_cjk = i > 0 && cjk(&chars[i - 1]);
                let boundary = chars.get(i + 1).is_none_or(|n| n.is_whitespace() || closer(*n) || matches!(n, '「' | '『') || cjk(n) || (after_cjk && n.script() == Script::Latin));
                // Keep "3.5", "e.g. for" and an item's number ("1. 집합"), but a CJK sentence
                // needs no space before the next one.
                let numbered = c == '.' && chars[start..i].iter().all(|n| n.is_whitespace() || n.is_ascii_digit()) && chars[start..i].iter().any(char::is_ascii_digit);
                let next = chars[i + 1..].iter().find(|n| !n.is_whitespace()).copied();
                // Nor after initials, titles and the like: "Richard P. Feynman", "Dr. Feynman".
                let word = (start..i).rev().find(|&k| chars[k].is_whitespace()).map_or(start, |k| k + 1);
                let abbreviation = c == '.' && english::continues(&chars[word..i], next);
                boundary && !numbered && !abbreviation && (c != '.' || after_cjk || !next.is_some_and(char::is_lowercase))
            }
            _ => false,
        };
        if end {
            let mut j = i + 1;
            while j < chars.len() && (closer(chars[j]) || matches!(chars[j], '！' | '？')) {
                j += 1;
            }
            push(&mut out, start, j);
            start = j;
            i = j;
            continue;
        }
        if i - start >= max {
            // Cut at the last comma, else the last space.
            let cut = (start..i).rev().find(|&k| matches!(chars[k], ',' | ';' | ':')).map(|k| k + 1).or_else(|| (start..i).rev().find(|&k| chars[k] == ' '));
            if let Some(k) = cut.filter(|&k| k > start + max / 3) {
                push(&mut out, start, k);
                start = k;
            }
        }
        i += 1;
    }
    push(&mut out, start, chars.len());
    out
}

/// `range` of a block's `pieces` as it should be said in `lang`: inline equations in words
/// (`math_speech`: Korean in Korean, else English), or as symbols when they have none.
fn spoken(pieces: &[Piece], range: Range<usize>, lang: &str) -> String {
    let (mut out, mut at, mut taken) = (String::new(), 0, 0);
    for (k, piece) in pieces.iter().enumerate() {
        let start = at;
        at += piece.shown().chars().count();
        // What the equation before took in of this piece (its particle, "x는").
        let (from, to) = (range.start.max(start + std::mem::take(&mut taken)), range.end.min(at));
        if from >= to {
            continue;
        }
        match piece {
            Piece::Text(text) | Piece::Label(text) => out.extend(text.chars().skip(from - start).take(to - from)),
            // Said once, by the run it starts in.
            Piece::Math(..) if start < range.start => {}
            Piece::Math(_, latex) => {
                // Apart from the words around it, but not from punctuation or a particle written
                // onto it.
                if out.chars().last().is_some_and(char::is_alphanumeric) {
                    out.push(' ');
                }
                let next = pieces.get(k + 1).filter(|p| matches!(p, Piece::Text(_))).map_or("", Piece::shown);
                let mut words = crate::math_speech::speak_in(latex, lang).unwrap_or_else(|| note_core::math::latex_to_unicode(latex));
                if lang == "ko" {
                    (words, taken) = crate::editor::math::korean_join(&words, next);
                }
                out.push_str(&words);
                if next.chars().nth(taken).is_some_and(|c| c.is_alphanumeric() && c.script() != Script::Hangul) {
                    out.push(' ');
                }
            }
        }
    }
    sayable(&out, lang)
}

/// Text as a voice can say it: a web address as its site, arrows as a pause, emoji and bullets
/// left out (the voices garble symbols), and maths typed as symbols ("X×Y", "ε", "(4, −2)") in
/// words.
fn sayable(text: &str, lang: &str) -> String {
    let pictograph = |c: char| matches!(c as u32, 0x1F000..=0x1FAFF | 0x2600..=0x27BF | 0x2B00..=0x2BFF | 0x25A0..=0x25FF | 0xFE0F | 0x200D | 0x203B) || "•‣◦".contains(c);
    let arrow = |c: char| matches!(c as u32, 0x2190..=0x21FF | 0x27F0..=0x27FF | 0x2900..=0x297F);
    let cleaned: String = text.chars().filter(|&c| !pictograph(c)).map(|c| if arrow(c) { ',' } else { c }).collect();
    // Measurements and names that look like maths ("2×10−8 cm", "120∘", "α-irone").
    let cleaned = if lang == "en" { english::prepare(&cleaned) } else { cleaned };
    let tokens: Vec<&str> = cleaned.split_whitespace().map(|w| site(w).unwrap_or(w)).collect();
    // Maths typed in the text: a run of words with a maths symbol, single letters and numbers
    // between them, up to a word with Korean on it ("x ∈ A이면").
    let mut out: Vec<String> = Vec::new();
    let mut k = 0;
    while k < tokens.len() {
        let (mut end, mut maths) = (k, false);
        while let Some(token) = tokens.get(end) {
            let (core, tail) = split_tail(token);
            if !(symbols(core) || plain_term(core)) {
                break;
            }
            maths |= symbols(core);
            end += 1;
            if !tail.is_empty() {
                break;
            }
        }
        if !maths {
            out.push(tokens[k].to_owned());
            k += 1;
            continue;
        }
        let source = tokens[k..end].iter().map(|t| split_tail(t).0).collect::<Vec<_>>().join(" ");
        // MathCAT reads "x²" as "x two": superscripts as TeX's power (Korean and Japanese read them).
        let source = if matches!(lang, "ko" | "ja") { source } else { carets(&source) };
        let tail = split_tail(tokens[end - 1]).1;
        let mut words = crate::math_speech::speak_in(&source, lang).unwrap_or_else(|| source.clone());
        let mut taken = 0;
        if lang == "ko" {
            (words, taken) = crate::editor::math::korean_join(&words, tail);
        }
        out.push(format!("{words}{}", tail.chars().skip(taken).collect::<String>()));
        k = end;
    }
    let said = out.join(" ").replace(" ,", ",").trim_matches([',', ' ']).to_owned();
    if lang == "en" { english::normalize(&said) } else { said }
}

/// Superscript digits as TeX's power: "x²" → "x^{2}", "10⁻⁸" → "10^{-8}".
fn carets(text: &str) -> String {
    let superscript = |c: char| "⁰¹²³⁴⁵⁶⁷⁸⁹⁻⁺".chars().position(|s| s == c).and_then(|k| "0123456789-+".chars().nth(k));
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match superscript(c) {
            Some(first) => {
                out.push_str("^{");
                out.push(first);
                while let Some(d) = chars.peek().copied().and_then(superscript) {
                    out.push(d);
                    chars.next();
                }
                out.push('}');
            }
            None => out.push(c),
        }
    }
    out
}

/// A web address's site: "https://www.example.com/a/b" → "example.com".
fn site(word: &str) -> Option<&str> {
    let address = word.trim_start_matches(['(', '<', '[']);
    let rest = address.split_once("://").map(|(_, rest)| rest).or_else(|| address.starts_with("www.").then_some(address))?;
    let host = rest.split(['/', '?', '#', ')', '>', ']']).next()?.trim_start_matches("www.").trim_end_matches(['.', ',']);
    (!host.is_empty()).then_some(host)
}

/// A word split where Korean (Japanese, Chinese) written onto it begins: "X×Y는" → ("X×Y", "는").
fn split_tail(word: &str) -> (&str, &str) {
    let at = word.char_indices().find(|(_, c)| matches!(c.script(), Script::Hangul | Script::Han | Script::Hiragana | Script::Katakana)).map_or(word.len(), |(k, _)| k);
    word.split_at(at)
}

/// Whether `word` has a maths symbol, which the voices can't say.
fn symbols(word: &str) -> bool {
    word.chars().any(|c| matches!(c, 'Α'..='Ω' | 'α'..='ω' | 'ϵ' | 'ϑ' | 'ϕ' | 'ϱ' | 'ϖ') || "×÷±∓−≤≥≠≈≡∈∉∋⊂⊃⊆⊇⊄⊅⊈⊉⊴⊵⊲⊳∪∩∖∞√∑∏∫∂∇∀∃∄∅∘ℝℕℤℚℂ²³".contains(c))
}

/// A word that can sit inside typed maths: a single letter, a number, or `=`, `<`, `>`, `+`.
fn plain_term(word: &str) -> bool {
    let core = word.trim_matches(['(', ')', '[', ']', '{', '}', ',', '.', ';', ':']);
    let mut chars = core.chars();
    matches!(core, "=" | "<" | ">" | "+" | "-") || (chars.next().is_some_and(|c| c.is_ascii_alphabetic()) && chars.next().is_none()) || (!core.is_empty() && core.chars().all(|c| c.is_ascii_digit() || c == '.' || c == ','))
}

/// Automatic reading of the page body, from a block or the top.
pub fn utterances(rows: &[crate::editor::Row], from: Option<&str>) -> Vec<Utterance> {
    page_utterances(rows, from, "", "", &HashMap::new())
}

/// What reading a page says, from the block `from` (or the top, starting with the title): each
/// sentence of its text blocks; an equation in words; a quiz block's question and options. Code,
/// pictures and files are skipped.
fn page_utterances(rows: &[crate::editor::Row], from: Option<&str>, setting: &str, title: &str, quizzes: &HashMap<String, crate::editor::quiz::QuizState>) -> Vec<Utterance> {
    let start = from.and_then(|id| rows.iter().position(|r| r.block.id == id)).unwrap_or(0);
    let mut out = Vec::new();
    let page_kana = setting.is_empty() && (title.chars().any(kana) || rows.iter().any(|r| r.block.text.as_str().chars().any(kana) || r.block.rows.iter().flatten().any(|cell| cell.as_str().chars().any(kana))));
    let page_lang = if matches!(setting, "en" | "ja" | "ko" | "zh") { setting } else {
        let texts = rows.iter().filter(|r| !matches!(r.block.kind, BlockType::Code | BlockType::Equation | BlockType::Quiz)).flat_map(|r| r.block.text.segments().filter(|s| !s.marks.math).map(|s| s.text));
        main_language(texts, page_kana).unwrap_or("en")
    };
    // Read from the top, the title comes first: a piece of no block, so no block is shaded.
    if from.is_none() {
        say(&mut out, "", &[Piece::Text(title.to_owned())], setting, page_kana, page_lang);
    }
    for r in &rows[start..] {
        let b = &r.block;
        let pieces = match b.kind {
            BlockType::Equation => {
                // In the page's language: Korean words on a Korean page, else MathCAT's English.
                if let Some(mut text) = crate::math_speech::speak_in(b.text.as_str(), page_lang) {
                    if page_lang == "en" && text.chars().last().is_some_and(char::is_alphanumeric) {
                        text.push('.');
                    }
                    out.push(Utterance { block: b.id.clone(), range: None, text, lang: page_lang.into() });
                }
                continue;
            }
            BlockType::Code | BlockType::Divider | BlockType::Image | BlockType::File | BlockType::Subpage | BlockType::Table => continue,
            BlockType::Quiz => {
                let Ok(q) = note_core::quiz::parse(b.text.as_str()) else { continue };
                crate::editor::quiz::narration_pieces(&q, &b.id, b.text.as_str(), quizzes.get(&b.id)).0
            }
            _ => b.text.segments().map(|s| if s.marks.math { Piece::Math(s.text.to_owned(), s.text.to_owned()) } else { Piece::Text(s.text.to_owned()) }).collect(),
        };
        say(&mut out, &b.id, &pieces, setting, page_kana, page_lang);
    }
    out
}

/// A block's (or the title's) sentences, each run of a language its own utterance.
fn say(out: &mut Vec<Utterance>, block: &str, pieces: &[Piece], setting: &str, page_kana: bool, page_lang: &str) {
    let text: String = pieces.iter().map(Piece::shown).collect();
    let chars: Vec<_> = text.chars().collect();
    let neutral: Vec<bool> = pieces.iter().flat_map(|p| std::iter::repeat_n(!matches!(p, Piece::Text(_)), p.shown().chars().count())).collect();
    let block_lang = main_language(pieces.iter().filter(|p| matches!(p, Piece::Text(_))).map(Piece::shown), page_kana).unwrap_or(page_lang);
    for sentence in sentences(&text, 280) {
        for (range, lang) in language_runs(&chars, &neutral, sentence.clone(), setting, page_kana, block_lang) {
            let mut text = spoken(pieces, range.clone(), lang);
            // English that ends a sentence without a stop (a heading, a list item) gets one, so
            // the voice's pitch falls at its end rather than trailing off; not a long sentence
            // cut at a comma, or a line that goes on.
            let ends = range.end == sentence.end && !matches!(chars[sentence.end - 1], ',' | ';' | ':') && !chars[sentence.end..].iter().find(|c| !c.is_whitespace()).is_some_and(|c| c.is_lowercase());
            if lang == "en" && ends && text.chars().last().is_some_and(char::is_alphanumeric) {
                text.push('.');
            }
            if text.chars().any(char::is_alphanumeric) {
                out.push(Utterance { block: block.to_owned(), range: Some(range), text, lang: lang.into() });
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Audio
// ---------------------------------------------------------------------------

/// Mono samples as a 16-bit PCM WAV.
pub fn wav(samples: &[f32], rate: u32) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    out
}

/// The voices' Python and script, in Notes' `voice/` folder, once set up.
fn server_command() -> Option<(PathBuf, PathBuf)> {
    let dir = crate::open_with::voice_dir();
    let python = setup::venv_python(&dir);
    (python.is_file() && dir.join("server.py").is_file() && !setup::unfinished(&dir)).then(|| (python, dir.join("server.py")))
}

/// The voices are set up on this computer (their Python, fully installed).
pub fn set_up() -> bool {
    server_command().is_some()
}

/// What a setup writes, step by step.
pub fn setup_log() -> PathBuf {
    crate::prefs::home().join("voice-setup.log")
}

/// Starts setting the voices up (see [`setup`]).
pub fn start_setup(st: &mut State) {
    if st.voice.setup.is_some() {
        return;
    }
    st.voice.stop_server();
    st.voice.setup_error = None;
    let ctx = st.ctx();
    st.voice.setup = Some(setup::Setup::start(crate::open_with::voice_dir(), setup_log(), move || ctx.request_repaint()));
}

/// Opens Settings → Voice, where the voices are set up.
pub fn open_setup(st: &mut State) {
    st.navigate(crate::app::Route::Settings);
    st.ui.settings.section = crate::ui::settings::Section::Voice;
}

/// A setup that has ended: the voices start, or the settings say why not.
fn setup_ended(st: &mut State) {
    let Some(Some(done)) = st.voice.setup.as_ref().map(|s| s.progress().done) else { return };
    st.voice.setup = None;
    match done {
        Ok(()) => {
            st.voice.server.state = Server::Unknown;
            Voice::warm_up(st);
            st.toast("The voices are set up. They're loading now, which takes about a minute.");
        }
        Err(why) => st.voice.setup_error = Some(why),
    }
}

/// The computer's sound output. rodio asks the default device for 50 ms of buffer (2048 frames
/// at 44.1 kHz) whatever it takes, and Bluetooth headphones on a Mac take at most 1024 ("Buffer
/// size 2048 is not in the supported range 14..=1024"); its fallback to other devices passes
/// over every device there, as CoreAudio names no driver. So a refused buffer is asked again
/// at the most the device takes.
fn open_sink() -> Result<rodio::MixerDeviceSink, rodio::DeviceSinkError> {
    use rodio::cpal::traits::{DeviceTrait, HostTrait};
    use rodio::cpal::{BufferSize, SupportedBufferSize};
    rodio::DeviceSinkBuilder::open_default_sink().or_else(|first| {
        let device = rodio::cpal::default_host().default_output_device().ok_or(first)?;
        let config = device.default_output_config().map_err(rodio::DeviceSinkError::DefaultSinkConfigError)?;
        let SupportedBufferSize::Range { max, .. } = *config.buffer_size() else { return rodio::DeviceSinkBuilder::from_device(device)?.with_buffer_size(BufferSize::Default).open_stream() };
        let wanted = (config.sample_rate() / 20).next_power_of_two().min(max);
        rodio::DeviceSinkBuilder::from_device(device)?.with_buffer_size(BufferSize::Fixed(wanted)).open_stream()
    })
}

/// An error and the errors under it, as "what <- why <- …".
fn error_chain(e: &dyn std::error::Error) -> String {
    let mut text = e.to_string();
    let mut cause = e.source();
    while let Some(c) = cause {
        text.push_str(&format!(" <- {c}"));
        cause = c.source();
    }
    text
}

/// What's said when something needs the voices before they're set up.
pub const NOT_SET_UP: &str = "The voices aren't set up on this computer yet: Settings → Voice → Set up.";

/// Where the voice program's messages go.
fn log_path() -> PathBuf {
    crate::prefs::home().join("voice.log")
}

impl Voice {
    /// Asks the voice program for its voices; with `start`, starts it when it isn't running.
    pub fn check(st: &mut State, start: bool) {
        if st.voice.server.checking {
            return;
        }
        let engine = match st.voice.server.engine.clone() {
            Some(e) if e.alive() => e,
            Some(_) if !start => {
                st.voice.server.state = Server::Missing(format!("The voices stopped; see {}.", log_path().display()));
                return;
            }
            _ if start => match Voice::start_engine() {
                Ok(e) => {
                    st.voice.server.engine = Some(e.clone());
                    st.voice.server.state = Server::Starting(Instant::now());
                    e
                }
                Err(why) => {
                    st.voice.server.state = Server::Missing(why);
                    return;
                }
            },
            _ => {
                st.voice.server.state = Server::Missing("The voices aren't running.".into());
                return;
            }
        };
        st.voice.server.checking = true;
        st.voice.server.checked = Some(Instant::now());
        st.net.spawn(
            async move {
                let reply = engine.call(json!({"op": "voices"}), Duration::from_secs(10)).await?;
                let voices = serde_json::from_value::<Vec<VoiceInfo>>(reply["voices"].clone()).map_err(|e| e.to_string())?;
                // It answers before its voices have loaded (~45 s); one that doesn't say is ready.
                Ok::<_, String>((voices, reply["ready"].as_bool().unwrap_or(true)))
            },
            move |st, res| match res {
                _ if !std::mem::replace(&mut st.voice.server.checking, false) => {}
                Ok((voices, ready)) => {
                    st.voice.voices = voices;
                    if ready {
                        st.voice.server.state = Server::Up;
                    } else if !matches!(st.voice.server.state, Server::Starting(_)) {
                        // Running, but not by this check's start (e.g. asked again): still loading.
                        st.voice.server.state = Server::Starting(Instant::now());
                    }
                }
                // Still importing its Python: asked again in a moment (see `advance`).
                Err(_) if matches!(st.voice.server.state, Server::Starting(_)) && st.voice.server.engine.as_ref().is_some_and(|e| e.alive()) => {}
                Err(e) => st.voice.server.state = Server::Missing(format!("The voices stopped ({e}); see {}.", log_path().display())),
            },
        );
    }

    /// Starts the voice program in the background when it's set up (Notes calls this as it
    /// opens), so its voices have loaded by the time something is read.
    pub fn warm_up(st: &mut State) {
        if server_command().is_some() && st.voice.server.engine.is_none() {
            Voice::check(st, true);
            crate::math_speech::warm_up();
        }
    }

    /// Starts the voice program as Notes' child, talked to over its stdin and stdout; it then
    /// loads its models (about 30 s).
    fn start_engine() -> Result<Arc<Engine>, String> {
        let Some((python, script)) = server_command() else {
            return Err(NOT_SET_UP.into());
        };
        let errors = std::fs::File::create(log_path()).map(Stdio::from).unwrap_or_else(|_| Stdio::null());
        let mut cmd = Command::new(python);
        // It exits when its stdin closes: when Notes quits, however it quits.
        cmd.arg(&script).arg("--pipe").current_dir(script.parent().unwrap_or(&script)).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(errors);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let mut child = cmd.spawn().map_err(|e| format!("Couldn't start the voices: {e}"))?;
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            return Err("Couldn't start the voices.".into());
        };
        Ok(Engine::new(Box::new(input), Box::new(std::io::BufReader::new(output)), Some(child)))
    }

    /// Uses `engine` for the voices from now on (tests hand in a stand-in this way).
    pub fn attach(&mut self, engine: Arc<Engine>) {
        self.stop_server();
        self.server.engine = Some(engine);
    }

    /// Stops the voice program.
    pub fn stop_server(&mut self) {
        if let Some(e) = self.server.engine.take() {
            e.stop();
        }
        self.server.state = Server::Unknown;
    }

    fn sink(&mut self) -> Result<&rodio::MixerDeviceSink, String> {
        if self.sink.is_none() {
            let mut sink = open_sink().map_err(|e| format!("No sound output: {}", error_chain(&e)))?;
            sink.log_on_drop(false);
            self.sink = Some(sink);
        }
        Ok(self.sink.as_ref().expect("opened"))
    }

    /// Reading, but the sentence's speech isn't there yet (a voice loads for a while the
    /// first time).
    pub fn waiting(&self) -> bool {
        self.reading.as_ref().is_some_and(|r| r.player.is_some() && !r.started && !r.paused)
    }

    pub fn preparing(&self) -> Option<(usize, usize)> {
        self.reading.as_ref().filter(|r| r.player.is_none()).map(|r| (r.completed(), r.items.len()))
    }

    pub fn grouped_progress(&self) -> Option<(usize, usize)> {
        self.reading.as_ref().filter(|r| r.grouped && self.waiting()).map(|r| (r.completed(), r.items.len()))
    }

    pub fn is_reading(&self, page: Id) -> bool {
        self.reading.as_ref().is_some_and(|r| r.player.is_some() && r.page == Some(page))
    }

    /// The sentence being read on `page`: its block and range (`None`: the whole block).
    pub fn current(&self, page: Id) -> Option<(String, Option<Range<usize>>)> {
        let r = self.reading.as_ref().filter(|r| r.player.is_some() && r.page == Some(page))?;
        r.items.get(r.at).map(|u| (u.block.clone(), u.range.clone()))
    }

    pub fn stop_reading(&mut self) {
        if let Some(player) = self.reading.take().and_then(|r| r.player) {
            player.stop();
        }
    }

    pub fn toggle_pause(&mut self) {
        if let Some(r) = &mut self.reading && let Some(player) = &r.player {
            r.paused = !r.paused;
            if r.paused { player.pause() } else { player.play() }
        }
    }

    /// Skips to the next (or previous) sentence.
    pub fn skip(&mut self, forward: bool) {
        if let Some(r) = &mut self.reading && let Some(player) = &r.player {
            self.reading_id += 1;
            r.plan_needed = true;
            player.clear();
            player.play();
            r.paused = false;
            r.started = false;
            r.at = if forward { (r.at + 1).min(r.items.len()) } else { r.at.saturating_sub(1) };
        }
    }
}

/// The voice to read with: the chosen one, else Arona (or the first) when the voice program
/// doesn't have it.
fn reading_voice<'a>(voices: &'a [VoiceInfo], chosen: &'a str) -> &'a str {
    if voices.is_empty() || voices.iter().any(|v| v.id == chosen) {
        return chosen;
    }
    &voices.iter().find(|v| v.id == DEFAULT_VOICE).unwrap_or(&voices[0]).id
}

impl ReadingSettings {
    fn current(st: &State) -> Self {
        let prefs = &st.prefs.voice;
        Self { voice: reading_voice(&st.voice.voices, &prefs.voice).to_owned(), speed: prefs.speed.clamp(0.5, 2.0), accent: prefs.accent.clamp(0.0, 1.0), language: prefs.reading_language.clone() }
    }
}

/// Stable within each engine. Prepare starts with English; playback starts with the current run's engine.
fn order_for_preparation(missing: &mut VecDeque<usize>, items: &[Utterance], english_first: bool) {
    missing.make_contiguous().sort_by_key(|&k| (items[k].lang == "en") != english_first);
}

/// Reads the open page aloud, from the block with the caret (or the title).
pub fn read_page(st: &mut State) {
    let Some(ed) = st.editor.as_ref() else { return };
    let from = ed.caret.as_ref().map(|(t, _, _)| t.block.as_str());
    read(st, Some(ed.page_id), page_utterances(&ed.rows, from, &st.prefs.voice.reading_language, st.pages.get(&ed.page_id).map_or("", |p| p.title.as_str()), &ed.quizzes), false);
}

/// Fills the disk cache for the whole page, keeping each engine's runs together.
pub fn prepare_page(st: &mut State) {
    let Some(ed) = st.editor.as_ref() else { return };
    read(st, Some(ed.page_id), page_utterances(&ed.rows, None, &st.prefs.voice.reading_language, st.pages.get(&ed.page_id).map_or("", |p| p.title.as_str()), &ed.quizzes), true);
}

/// Says a line in the chosen voice, to try it.
pub fn sample(st: &mut State) {
    let lang = st.prefs.voice.reading_language.as_str();
    let text = match lang {
        "ko" => "안녕하세요! 이 목소리로 페이지를 읽어 드릴게요.",
        "ja" => "こんにちは！この声でページを読み上げます。",
        "zh" => "你好！我会用这个声音为你朗读笔记。",
        _ => "Hello! This is how your pages will sound when they're read aloud.",
    };
    let line = Utterance { block: String::new(), range: None, text: text.into(), lang: if lang.is_empty() { "en" } else { lang }.into() };
    read(st, None, vec![line], false);
}

fn read(st: &mut State, page: Option<Id>, items: Vec<Utterance>, prepare: bool) {
    if items.is_empty() {
        return st.toast("There's nothing to read on this page.");
    }
    st.voice.stop_reading();
    let settings = ReadingSettings::current(st);
    let player = if prepare { None } else {
        match st.voice.sink() {
            Ok(sink) => Some(rodio::Player::connect_new(sink.mixer())),
            Err(e) => return st.error(e),
        }
    };
    st.voice.reading_id += 1;
    st.voice.reading = Some(Reading { page, items: items.into(), at: 0, paused: false, started: false, audio: HashMap::new(), files: Vec::new(), saved: Vec::new(), missing: VecDeque::new(), skipped: HashSet::new(), plan_needed: true, grouped: false, fetching: false, loading: false, starting: false, reported: HashSet::new(), settings, player });
}

impl Reading {
    fn completed(&self) -> usize {
        self.saved.len().saturating_sub(self.missing.len())
    }

    fn window(&self) -> Range<usize> {
        self.at + usize::from(self.started)..(self.at + 3).min(self.items.len())
    }
}

/// Moves reading along and tells the editor where it is. Runs every frame (see
/// [`State::tick`]).
pub fn tick(st: &mut State) {
    advance(st);
    hosted::share(st);
    let voice = &st.voice;
    for ed in st.editor.iter_mut() {
        ed.reading = voice.current(ed.page_id);
    }
}

/// Fetches speech ahead, and plays the next sentence when one ends.
fn advance(st: &mut State) {
    setup_ended(st);
    // The voices Notes started: asked every 2 s until they answer (one that ends is caught by
    // the asking). Their first start, recording the reference clips, took 133 s on a Mac's CPU.
    if let Server::Starting(since) = st.voice.server.state {
        if since.elapsed() > Duration::from_secs(300) {
            st.voice.server.state = Server::Missing(format!("The voices didn't start; see {}.", log_path().display()));
        } else if st.voice.server.checked.is_none_or(|t| t.elapsed() > Duration::from_secs(2)) {
            Voice::check(st, false);
        }
        st.ctx().request_repaint_after(Duration::from_millis(250));
    }
    let Some(r) = &st.voice.reading else { return };
    // Preparation can finish while another page is open. Playback follows the open page.
    if let Some(page) = r.page && st.editor.as_ref().is_none_or(|e| e.page_id != page) && (r.player.is_some() || !st.pages.contains_key(&page)) {
        return st.voice.stop_reading();
    }
    let settings = ReadingSettings::current(st);
    st.ctx().request_repaint_after(Duration::from_millis(80));
    let r = st.voice.reading.as_mut().expect("reading");
    if r.settings != settings {
        if r.player.is_none() {
            st.voice.stop_reading();
            return st.toast("Audio preparation cancelled because the reading settings changed.");
        }
        if r.settings.language != settings.language {
            let Some(ed) = st.editor.as_ref().filter(|e| Some(e.page_id) == r.page) else { return sample(st) };
            let items = page_utterances(&ed.rows, r.items.first().map(|u| u.block.as_str()).filter(|b| !b.is_empty()), &settings.language, st.pages.get(&ed.page_id).map_or("", |p| p.title.as_str()), &ed.quizzes);
            // A forced language can join the current word to its neighbours, or split it again.
            let at = r.items.get(r.at).and_then(|old| items.iter().position(|u| u.block == old.block && u.range.as_ref().zip(old.range.as_ref()).is_none_or(|(new, old)| new.end > old.start)));
            r.player.as_ref().expect("playing").clear();
            if !r.paused { r.player.as_ref().expect("playing").play(); }
            r.started = false;
            r.items = items.into();
            r.at = at.unwrap_or(0);
        }
        st.voice.reading_id += 1;
        r.settings = settings;
        r.plan_needed = true;
    }
    if let Some(player) = &r.player {
        if r.started && !r.paused && player.empty() {
            r.at += 1;
            r.started = false;
        }
        if r.at >= r.items.len() {
            return st.voice.stop_reading();
        }
    }
    if st.voice.clearing {
        return;
    }
    if r.plan_needed {
        return plan_reading(st);
    }
    if r.saved.is_empty() {
        return;
    }
    if let Some(player) = &r.player {
        if !r.started && !r.paused {
            if r.skipped.contains(&r.at) {
                r.at += 1;
                return;
            }
            if let Some(data) = r.audio.remove(&r.at) {
                match rodio::Decoder::new_wav(std::io::Cursor::new(data)) {
                    Ok(source) => { player.append(source); r.started = true; }
                    Err(e) => {
                        st.voice.stop_reading();
                        return st.error(format!("Couldn't play saved audio: {e}"));
                    }
                }
            }
        }
        if !r.loading && let Some(k) = r.window().find(|k| r.saved[*k] && !r.audio.contains_key(k)) {
            load_audio(st, k);
        }
    } else if r.missing.is_empty() {
        let total = r.items.len();
        let ready = total - r.skipped.len();
        st.voice.stop_reading();
        if ready == total { st.toast("Page audio is ready.") }
        else if ready > 0 { st.toast(format!("Prepared audio for {ready} of {total} passages.")) }
        return;
    }
    let r = st.voice.reading.as_mut().expect("reading");
    if !r.fetching && let Some(&k) = r.missing.front() && (r.player.is_none() || r.grouped || r.window().contains(&k)) {
        fetch_audio(st, k);
    }
}

/// Only filenames and availability for the whole page. A seek or settings change gets a new plan.
fn plan_reading(st: &mut State) {
    let r = st.voice.reading.as_mut().expect("reading");
    r.plan_needed = false;
    r.fetching = false;
    r.loading = false;
    r.starting = false;
    r.grouped = false;
    r.skipped.clear();
    r.audio.clear();
    r.saved.clear();
    r.missing.clear();
    let dir = cache::dir();
    let items = r.items.clone();
    let settings = r.settings.clone();
    let prepare = r.player.is_none();
    let id = st.voice.reading_id;
    st.net.spawn(cache::worker(move || {
        let files: Vec<_> = items.iter().map(|u| dir.join(cache::filename(&settings, u))).collect();
        let saved = files.iter().map(|p| if prepare { cache::touch(p) } else { p.is_file() }).collect();
        (files, saved)
    }), move |st, (files, saved)| {
        let Some(r) = st.voice.reading.as_mut().filter(|_| st.voice.reading_id == id) else { return };
        r.files = files;
        r.saved = saved;
        r.missing = (r.window().start..r.items.len()).filter(|&k| !r.saved[k]).collect();
        let english = |k: &usize| r.items[*k].lang == "en";
        r.grouped = r.missing.iter().any(english) && r.missing.iter().any(|k| !english(k));
        if prepare || r.grouped {
            order_for_preparation(&mut r.missing, &r.items, prepare || r.items[r.at].lang == "en");
        }
    });
}

fn load_audio(st: &mut State, k: usize) {
    let r = st.voice.reading.as_mut().expect("reading");
    r.loading = true;
    let path = r.files[k].clone();
    let id = st.voice.reading_id;
    st.net.spawn(cache::worker(move || cache::load(&path)), move |st, result| {
        let Some(r) = st.voice.reading.as_mut().filter(|_| st.voice.reading_id == id) else { return };
        r.loading = false;
        match result {
            Ok(data) => { if r.window().contains(&k) { r.audio.insert(k, data.into()); } }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                // The size cap may have evicted it since the page was scanned.
                r.saved[k] = false;
                r.missing.push_front(k);
            }
            Err(e) => { st.voice.stop_reading(); st.error(format!("Couldn't read saved audio: {e}")); }
        }
    });
}

/// The voice program's request for a piece's speech.
fn tts_request(settings: &ReadingSettings, u: &Utterance) -> Value {
    let mut req = json!({"op": "tts", "voice": settings.voice, "text": u.text, "speed": settings.speed, "lang": u.lang});
    if u.lang == "en" {
        req["accent"] = settings.accent.into();
    }
    req
}

/// What browsers reading a hosted page get **Read aloud** with, when the voices are set up here.
pub fn for_hosting(st: &State) -> Option<Arc<dyn note_server::hosted::Speech>> {
    server_command()?;
    Some(Arc::new(hosted::HostedVoice { shared: st.voice.hosted.clone(), cleared: st.voice.cache_cleared.clone(), ctx: st.ctx().clone() }))
}

/// One engine request at a time. Playback can read saved WAVs while the next engine loads.
fn fetch_audio(st: &mut State, k: usize) {
    let r = st.voice.reading.as_mut().expect("reading");
    if st.voice.server.state != Server::Up {
        if !r.starting && !matches!(st.voice.server.state, Server::Starting(_)) {
            r.starting = true;
            Voice::check(st, true);
        }
        if let Server::Missing(why) = &st.voice.server.state {
            let error = format!("Couldn't read aloud: {why}");
            st.voice.stop_reading();
            if set_up() {
                st.error(error);
            } else {
                st.toast_with_action(NOT_SET_UP, "Set up", open_setup);
            }
        }
        return;
    }
    let u = &r.items[k];
    let qwen = u.lang != "en";
    let req = tts_request(&r.settings, u);
    r.fetching = true;
    let id = st.voice.reading_id;
    let path = r.files[k].clone();
    let engine = st.voice.server.engine.clone();
    let cleared = st.voice.cache_cleared.clone();
    st.net.spawn(async move {
        // Repeated text or a reply to a cancelled read can already have filled this file.
        let check = path.clone();
        if cache::worker(move || cache::touch(&check)).await {
            return Ok(Ok(()));
        }
        let engine = engine.ok_or("The voices aren't running.")?;
        let reply = engine.call(req, Duration::from_secs(1800)).await?;
        let data = bytes_of(&reply, "audio")?;
        Ok::<_, String>(cache::worker(move || cache::save(&path, &data, &cleared)).await)
    }, move |st, result| {
        st.voice.cache_revision += 1;
        st.voice.saved_size = None;
        st.voice.size_error = None;
        let Some(r) = st.voice.reading.as_mut().filter(|_| st.voice.reading_id == id) else { return };
        r.fetching = false;
        // A saved file could have been evicted and put at the front during this request.
        if let Some(i) = r.missing.iter().position(|&at| at == k) { r.missing.remove(i); }
        match result {
            Ok(Ok(())) => r.saved[k] = true,
            Ok(Err(e)) => { st.voice.stop_reading(); st.error(format!("Couldn't save audio: {e}")); }
            Err(e) if qwen => {
                r.skipped.insert(k);
                if r.reported.insert(e.clone()) { st.error(format!("Couldn't read aloud: {e}")); }
            }
            Err(e) => { st.voice.stop_reading(); st.error(format!("Couldn't read aloud: {e}")); }
        }
    });
}

/// Measures or clears saved speech from Settings, off the UI thread.
pub fn saved_audio(st: &mut State, clear: bool) {
    if st.voice.clearing || (!clear && (st.voice.saved_size.is_some() || st.voice.size_error.is_some() || st.voice.checking_size)) {
        return;
    }
    if clear {
        st.voice.stop_reading();
        st.voice.cache_cleared.store(true, Ordering::Release);
        st.voice.cache_cleared = Arc::default();
        st.voice.clearing = true;
    }
    let cleared = st.voice.cache_cleared.clone();
    st.voice.checking_size = true;
    let revision = st.voice.cache_revision;
    st.net.spawn(cache::worker(move || cache::size(clear)), move |st, result| {
        if cleared.load(Ordering::Acquire) { return; }
        st.voice.checking_size = false;
        st.voice.clearing = false;
        if !clear && revision != st.voice.cache_revision { return; }
        st.voice.size_error = None;
        match result {
            Ok(bytes) => st.voice.saved_size = Some(bytes),
            Err(e) => {
                st.voice.size_error = Some(e.to_string());
                st.voice.saved_size = None;
                if clear { st.error(format!("Couldn't clear saved audio: {e}")); }
            }
        }
    });
}

// ---------------------------------------------------------------------------
// Dictation
// ---------------------------------------------------------------------------

/// Starts recording: what's said goes in at the caret (or at the end of the page).
pub fn start_dictation(st: &mut State) {
    let Some(ed) = &st.editor else { return };
    if st.voice.dictation.is_some() {
        return;
    }
    let page = ed.page_id;
    let target = ed.caret.as_ref().map(|(t, at, _)| (t.clone(), *at));
    // Whisper loads while you speak.
    if st.voice.server.state != Server::Up {
        Voice::check(st, true);
    }
    if let Some(engine) = st.voice.server.engine.clone() {
        st.net.spawn(async move { engine.call(json!({"op": "stt"}), Duration::from_secs(120)).await.map(|_| ()) }, |_, _| {});
    }

    let on = Arc::new(AtomicBool::new(true));
    let samples = Arc::new(Mutex::new(Vec::new()));
    let rate = Arc::new(AtomicU32::new(0));
    let level = Arc::new(AtomicU32::new(0));
    let (on2, samples2, rate2, level2) = (on.clone(), samples.clone(), rate.clone(), level.clone());
    let ctx = st.ctx();
    let thread = std::thread::spawn(move || -> Result<(), String> {
        use rodio::Source;
        let mic = rodio::microphone::MicrophoneBuilder::new()
            .default_device()
            .map_err(|e| format!("No microphone: {e}"))?
            .default_config()
            .map_err(|e| format!("The microphone can't be used: {e}"))?
            .open_stream()
            .map_err(|e| format!("The microphone can't be used: {e}"))?;
        let channels = mic.channels().get() as usize;
        rate2.store(mic.sample_rate().get(), Ordering::Relaxed);
        let mut frame = Vec::with_capacity(channels);
        let mut chunk: Vec<f32> = Vec::with_capacity(4096);
        for s in mic {
            if !on2.load(Ordering::Relaxed) {
                break;
            }
            frame.push(s);
            if frame.len() == channels {
                chunk.push(frame.iter().sum::<f32>() / channels as f32);
                frame.clear();
            }
            if chunk.len() >= 2048 {
                let rms = (chunk.iter().map(|x| x * x).sum::<f32>() / chunk.len() as f32).sqrt();
                level2.store(((rms * 8.0).min(1.0) * 1000.0) as u32, Ordering::Relaxed);
                samples2.lock().expect("samples").extend_from_slice(&chunk);
                chunk.clear();
                ctx.request_repaint();
            }
        }
        samples2.lock().expect("samples").extend_from_slice(&chunk);
        Ok(())
    });
    st.voice.dictation = Some(Dictation { started: Instant::now(), target, page, on, samples, rate, level, thread: Some(thread), transcribing: false });
}

/// Stops recording and types what was said.
pub fn stop_dictation(st: &mut State) {
    let Some(d) = &mut st.voice.dictation else { return };
    if d.transcribing {
        return;
    }
    d.on.store(false, Ordering::Relaxed);
    let result = d.thread.take().map(|t| t.join().unwrap_or_else(|_| Err("The recording stopped unexpectedly.".into()))).unwrap_or(Ok(()));
    if let Err(e) = result {
        st.voice.dictation = None;
        return st.error(e);
    }
    let samples = std::mem::take(&mut *d.samples.lock().expect("samples"));
    let rate = d.rate.load(Ordering::Relaxed);
    if samples.len() < (rate as usize / 4).max(1) {
        st.voice.dictation = None;
        return st.toast("Nothing was recorded.");
    }
    transcribe(st, samples, rate);
}

/// Types what's said in a recording made elsewhere, where the caret is, as dictation does.
pub fn dictate_recording(st: &mut State, samples: Vec<f32>, rate: u32) {
    let Some(ed) = &st.editor else { return };
    let (page, target) = (ed.page_id, ed.caret.as_ref().map(|(t, at, _)| (t.clone(), *at)));
    let none = || Arc::new(AtomicU32::new(0));
    st.voice.dictation = Some(Dictation { started: Instant::now(), target, page, on: Arc::new(AtomicBool::new(false)), samples: Arc::new(Mutex::new(Vec::new())), rate: none(), level: none(), thread: None, transcribing: false });
    transcribe(st, samples, rate);
}

/// Sends a recording to Whisper and types what it heard where the dictation was going.
fn transcribe(st: &mut State, samples: Vec<f32>, rate: u32) {
    let Some(d) = &mut st.voice.dictation else { return };
    d.transcribing = true;
    let audio = base64::engine::general_purpose::STANDARD.encode(wav(&samples, rate));
    let engine = st.voice.server.engine.clone();
    let lang = st.prefs.voice.dictation_language.clone();
    st.net.spawn(
        async move {
            let engine = engine.ok_or("The voices aren't running.")?;
            let mut req = json!({"op": "stt", "audio": audio});
            if !lang.is_empty() {
                req["lang"] = lang.into();
            }
            let reply = engine.call(req, Duration::from_secs(180)).await?;
            Ok::<_, String>(reply["text"].as_str().unwrap_or_default().to_owned())
        },
        |st, res| {
            let Some(d) = st.voice.dictation.take() else { return };
            match res {
                Ok(text) if text.trim().is_empty() => st.toast("No words were heard."),
                Ok(text) => match st.editor.as_mut().filter(|e| e.page_id == d.page) {
                    Some(ed) => ed.insert_dictation(d.target, text.trim()),
                    None => {
                        st.ctx().copy_text(text.trim().to_owned());
                        st.toast("The page was closed: what you said is on the clipboard.");
                    }
                },
                Err(_) if !matches!(st.voice.server.state, Server::Up) => {
                    st.error("Dictation needs Notes' voices (Whisper). They're starting; try again in a moment.");
                }
                Err(e) => st.error(format!("Couldn't turn speech into text: {e}")),
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use note_core::rich::RichText;

    fn cut(text: &str, max: usize) -> Vec<String> {
        let chars: Vec<char> = text.chars().collect();
        sentences(text, max).into_iter().map(|r| chars[r].iter().collect()).collect()
    }

    #[test]
    fn splits_sentences_but_not_numbers_or_abbreviations() {
        assert_eq!(cut("A process runs. It waits, e.g. for I/O! Then 3.5 seconds pass?  Done", 280), ["A process runs.", "It waits, e.g. for I/O!", "Then 3.5 seconds pass?", "Done"]);
        assert_eq!(cut("He said \"stop.\" Then left.", 280), ["He said \"stop.\"", "Then left."]);
        assert_eq!(cut("첫 문장입니다. 두 번째。三つ目！", 280), ["첫 문장입니다.", "두 번째。", "三つ目！"]);
        assert_eq!(cut("Hello.안녕하세요.「今日は晴れ。」天气好吗？いい天気！See you.", 280), ["Hello.", "안녕하세요.", "「今日は晴れ。」", "天气好吗？", "いい天気！", "See you."]);
        assert_eq!(cut("첫 문장입니다.Next sentence.", 280), ["첫 문장입니다.", "Next sentence."]);
        assert_eq!(cut("line one\nline two", 280), ["line one", "line two"]);
        assert!(cut("   ", 280).is_empty());
    }

    fn runs(text: &str, setting: &str, page_kana: bool) -> Vec<(String, String)> {
        let chars: Vec<_> = text.chars().collect();
        sentences(text, 280).into_iter().flat_map(|r| language_runs(&chars, &[], r, setting, page_kana, "en")).map(|(r, lang)| (chars[r].iter().collect(), lang.to_owned())).collect()
    }

    #[test]
    fn vocabulary_and_mixed_words_have_their_own_ranges() {
        for (line, parts) in [
            ("Stringent 엄격한", vec![("Stringent", "en"), ("엄격한", "ko")]),
            ("Spurious 허위의", vec![("Spurious", "en"), ("허위의", "ko")]),
            ("Interdisciplinary 다학문적인, 융합학문", vec![("Interdisciplinary", "en"), ("다학문적인, 융합학문", "ko")]),
            ("prune 불필요한 가지를 치다", vec![("prune", "en"), ("불필요한 가지를 치다", "ko")]),
            ("The word   안녕 means hello.", vec![("The word", "en"), ("안녕", "ko"), ("means hello.", "en")]),
            ("API를 호출한다", vec![("API를 호출한다", "ko")]),
            ("42 · 한 123 🙂   easy 4", vec![("42 · 한 123 🙂", "ko"), ("easy 4", "en")]),
            ("123 !", vec![("123 !", "en")]),
            // Names are said by the voice around them: model numbers, units, acronyms, single
            // letters, and a few English words among many Korean ones.
            ("심지어 소니 VIP1000 대비 한참 부족한 설계", vec![("심지어 소니 VIP1000 대비 한참 부족한 설계", "ko")]),
            ("차라리 7.3kHz 피크를 눌러주는 것을 추천", vec![("차라리 7.3kHz 피크를 눌러주는 것을 추천", "ko")]),
            ("하늘은 어찌하여 Victor D50을 낳고, 또 Yamaha HP1을 낳았단 말인가!", vec![("하늘은 어찌하여 Victor D50을 낳고, 또 Yamaha HP1을 낳았단 말인가!", "ko")]),
            ("이 공리를 최소상계 성질(the least upper bound property)이라고도 부릅니다.", vec![("이 공리를 최소상계 성질(the least upper bound property)이라고도 부릅니다.", "ko")]),
            ("CPU, ALU", vec![("CPU, ALU", "en")]),
            // Long English, or as much English as Korean, keeps its voice.
            ("원제는 The Art of Computer Programming 이다.", vec![("원제는", "ko"), ("The Art of Computer Programming", "en"), ("이다.", "ko")]),
            ("1. Stringent 엄격한", vec![("1. Stringent", "en"), ("엄격한", "ko")]),
            ("1. 집합과 원소", vec![("1. 집합과 원소", "ko")]),
            ("", vec![]),
        ] {
            assert_eq!(runs(line, "", false), parts.iter().map(|(s, l)| (s.to_string(), l.to_string())).collect::<Vec<_>>());
        }
    }

    #[test]
    fn han_uses_kana_anywhere_on_the_page_even_before_the_cursor() {
        use crate::editor::Row;
        use note_core::doc::Block;
        let rows = ["スーパー", "図書館"].map(|s| Row { block: Block { id: s.into(), text: RichText::plain(s), ..Block::new(BlockType::Paragraph) }, parent: String::new(), depth: 0, number: 1, has_children: false });
        assert_eq!(utterances(&rows, Some("図書館"))[0].lang, "ja");
        assert_eq!(utterances(&rows[1..], None)[0].lang, "zh");
        assert_eq!(runs("AIー", "", false)[0].1, "ja");
    }

    #[test]
    fn reading_from_the_top_starts_with_the_title_in_its_language() {
        use crate::editor::Row;
        use note_core::doc::Block;
        let rows = [Row { block: Block { id: "b".into(), text: RichText::plain("Good evening."), ..Block::new(BlockType::Paragraph) }, parent: String::new(), depth: 0, number: 1, has_children: false }];
        let said = |from, title| page_utterances(&rows, from, "", title, &HashMap::new()).into_iter().map(|u| (u.block, u.text, u.lang)).collect::<Vec<_>>();
        let evening = ("b".to_owned(), "Good evening.".to_owned(), "en".to_owned());
        assert_eq!(said(None, "도서관 시간"), [(String::new(), "도서관 시간".into(), "ko".into()), evening.clone()]);
        assert_eq!(said(None, "Library hours"), [(String::new(), "Library hours.".into(), "en".into()), evening.clone()]);
        assert_eq!(said(Some("b"), "Library hours"), std::slice::from_ref(&evening), "from the caret's block, no title");
        assert_eq!(said(None, ""), [evening], "an untitled page");
    }

    #[test]
    fn equations_are_read_in_words() {
        use crate::editor::Row;
        use note_core::doc::Block;
        use note_core::rich::Marks;
        let math = Marks { math: true, ..Default::default() };
        let row = |id: &str, kind, text| Row { block: Block { id: id.into(), text, ..Block::new(kind) }, parent: String::new(), depth: 0, number: 1, has_children: false };
        let rows = [
            row("eq", BlockType::Equation, RichText::plain("E = mc^2")),
            row("p", BlockType::Paragraph, RichText::from_segments([("So ", Marks::default()), ("x^2", math.clone()), (" grows.", Marks::default())])),
            row("empty", BlockType::Equation, RichText::plain("")),
        ];
        let items = utterances(&rows, None);
        assert_eq!(items.len(), 2, "an empty equation says nothing");
        assert_eq!((items[0].block.as_str(), items[0].text.as_str(), items[0].lang.as_str(), &items[0].range), ("eq", "cap e is equal to m c squared.", "en", &None));
        assert_eq!(items[1].text, "So x squared grows.");
        assert_eq!(items[1].range, Some(0..13), "the sentence keeps its place in the block, LaTeX and all");

        // On a Korean page equations are read in Korean by the Korean voice, so reading never
        // switches voices (each switch reloads the engines, ~10 s): particles stay on, a sentence
        // of only maths and the equation blocks are in the page's language.
        let rows = [
            row("ko", BlockType::Paragraph, RichText::from_segments([("큰 ", Marks::default()), ("2^n", math.clone()), ("에서 ", Marks::default()), ("x", math.clone()), (", 집합 ", Marks::default()), ("S", math.clone()), ("를 뺀다.", Marks::default())])),
            row("eq", BlockType::Equation, RichText::plain("x \\notin S")),
            row("only", BlockType::Paragraph, RichText::from_segments([("x \\in S", math.clone())])),
        ];
        let items = utterances(&rows, None);
        let said: Vec<_> = items.iter().map(|u| (u.text.as_str(), u.lang.as_str())).collect();
        assert_eq!(said, [("큰 이의 n제곱에서 x, 집합 S를 뺀다.", "ko"), ("x는 S의 원소가 아니다", "ko"), ("x는 S의 원소", "ko")]);
        assert_eq!(items[0].range, Some(0..20));

        // Japanese in Japanese, by the Japanese voice.
        let rows = [row("ja", BlockType::Paragraph, RichText::from_segments([("ここで ", Marks::default()), ("x \\in S", math.clone()), (" ならば、", Marks::default()), ("x^2", math.clone()), (" を考えます。", Marks::default())]))];
        let items = utterances(&rows, None);
        assert_eq!(items.iter().map(|u| (u.text.as_str(), u.lang.as_str())).collect::<Vec<_>>(), [("ここで x は S に属する ならば、xの二乗 を考えます。", "ja")]);
    }

    #[test]
    fn english_pages_read_names_numerals_and_dates_as_people_say_them() {
        use crate::editor::Row;
        use note_core::doc::Block;
        let row = |id: &str, kind, text: &str| Row { block: Block { id: id.into(), text: RichText::plain(text), ..Block::new(kind) }, parent: String::new(), depth: 0, number: 1, has_children: false };
        let rows = [
            row("h", BlockType::Heading, "Richard Feynman"),
            row("born", BlockType::Paragraph, "Born in 1918 in New York City, Richard P. Feynman received his Ph.D. from Princeton in 1942. Despite his youth, he played an important part in the Manhattan Project at Los Alamos during World War II."),
            row("dr", BlockType::Paragraph, "Dr. Feynman won his Nobel Prize in 1965 (see Fig. 3)."),
            row("long", BlockType::Paragraph, "Beyond these achievements, Dr. Feynman introduced basic new computational techniques and notations into physics—above all, the ubiquitous Feynman diagrams that, perhaps more than any other formalism in recent scientific history, have changed the way in which basic physical processes are conceptualized and calculated."),
            row("died", BlockType::Paragraph, "Richard Feynman died on February 15, 1988, in Los Angeles."),
        ];
        let said: Vec<_> = utterances(&rows, None).into_iter().map(|u| (u.block, u.text)).collect();
        let said: Vec<_> = said.iter().map(|(b, t)| (b.as_str(), t.as_str())).collect();
        assert_eq!(said, [
            // A heading ends with a stop, so the voice's pitch falls.
            ("h", "Richard Feynman."),
            // Initials, titles and "Fig." don't end sentences.
            ("born", "Born in 1918 in New York City, Richard P. Feynman received his Ph.D. from Princeton in 1942."),
            ("born", "Despite his youth, he played an important part in the Manhattan Project at Los Alamos during World War Two."),
            ("dr", "Doctor Feynman won his Nobel Prize in 1965 (see figure 3)."),
            // A sentence too long for one piece is cut at a comma, without a stop.
            ("long", "Beyond these achievements, Doctor Feynman introduced basic new computational techniques and notations into physics—above all, the ubiquitous Feynman diagrams that, perhaps more than any other formalism in recent scientific history"),
            ("long", "have changed the way in which basic physical processes are conceptualized and calculated."),
            ("died", "Richard Feynman died on February 15th, 1988, in Los Angeles."),
        ]);
    }

    #[test]
    fn measurements_in_a_physics_lecture_are_read_as_units_not_maths() {
        // From "Atoms in motion" (The Feynman Lectures on Physics, chapter 1), as copied from the
        // web: superscripts flattened ("10−8"), LaTeX's degree sign as "∘", heading numbers run
        // into their titles, a footnote's number on its word.
        use crate::editor::Row;
        use note_core::doc::Block;
        let row = |id: &str, kind, text: &str| Row { block: Block { id: id.into(), text: RichText::plain(text), ..Block::new(kind) }, parent: String::new(), depth: 0, number: 1, has_children: false };
        let rows = [
            row("h", BlockType::Heading, "1–2Matter is made of atoms"),
            row("size", BlockType::Paragraph, "The atoms are 1 or 2×10−8 cm in radius. Now 10−8 cm is called an angstrom."),
            row("water", BlockType::Paragraph, "There is a 120∘ angle between the hydrogen atoms. In actual fact the angle is 105∘3′, and the distance is 0.957 Å, as Fig. 1–2 shows."),
            row("irone", BlockType::Paragraph, "The carbon atoms are in a solid crystal (which could be graphite or diamond2). The substance pictured is α-irone."),
        ];
        let said: Vec<_> = utterances(&rows, None).into_iter().map(|u| (u.block, u.text)).collect();
        let said: Vec<_> = said.iter().map(|(b, t)| (b.as_str(), t.as_str())).collect();
        assert_eq!(said, [
            ("h", "1–2 Matter is made of atoms."),
            ("size", "The atoms are 1 or 2 times 10 to the minus 8 centimeters in radius."),
            ("size", "Now 10 to the minus 8 centimeters is called an angstrom."),
            ("water", "There is a 120 degree angle between the hydrogen atoms."),
            ("water", "In actual fact the angle is 105 degrees 3 minutes, and the distance is 0.957 angstroms, as figure 1–2 shows."),
            ("irone", "The carbon atoms are in a solid crystal (which could be graphite or diamond)."),
            ("irone", "The substance pictured is alpha-irone."),
        ]);
        // Maths stays maths ("10−8 = 2" is a sum, "x²" a square); "kΩ" and "μm" are units.
        let said = |text: &str| spoken(&[Piece::Text(text.into())], 0..text.chars().count(), "en");
        assert_eq!(said("so 10−8 = 2"), "so 10 minus 8, is equal to 2");
        assert_eq!(said("then x² and 3 kΩ"), "then x squared and 3 kilo ohms");
    }

    #[test]
    fn text_is_said_without_symbols_the_voices_garble() {
        let said = |text: &str, lang: &str| spoken(&[Piece::Text(text.into())], 0..text.chars().count(), lang);
        assert_eq!(said("자세한 건 https://www.unicode-table.com/en/blocks/ 참고", "ko"), "자세한 건 unicode-table.com 참고");
        assert_eq!(said("좋아요 👍 ✅ • 끝", "ko"), "좋아요 끝");
        assert_eq!(said("입력 → 출력", "ko"), "입력, 출력");
        // Maths typed as symbols is read as maths, in the voice's language.
        assert_eq!(said("ε 판정법", "ko"), "엡실론 판정법");
        assert_eq!(said("곱집합 X×Y는 순서쌍의 집합", "ko"), "곱집합 X 곱하기 Y는 순서쌍의 집합");
        assert_eq!(said("x ∈ A이면 참", "ko"), "x는 A의 원소이면 참");
        assert_eq!(said("(4, 2)와 (4, −2)를 잇는다", "ko"), "(4, 2)와 사, 마이너스 이를 잇는다");
        assert_eq!(said("for every ε > 0", "en"), "for every epsilon is greater than 0");
        assert_eq!(said("a = b, x + y", "ko"), "a = b, x + y", "plain ASCII stays as written");
    }

    #[test]
    fn quiz_maths_is_read_in_words() {
        use crate::editor::Row;
        use note_core::doc::Block;
        let source = "[mcq]\n$10$은 $A$의 원소가 아니다.\n\n- [x] $10 \\notin A$\n- [ ] $10 \\in A$";
        let row = Row { block: Block { id: "quiz".into(), text: RichText::plain(source), ..Block::new(BlockType::Quiz) }, parent: String::new(), depth: 0, number: 1, has_children: false };
        let items = utterances(&[row], None);
        let question = note_core::quiz::parse(source).unwrap();
        let chars: Vec<_> = crate::editor::quiz::narration(&question, "quiz", source, None).0.chars().collect();
        assert!(items.iter().all(|u| u.lang == "ko"), "a choice's letter doesn't make it English: {items:?}");
        assert_eq!(items[0].text, "십은 A의 원소가 아니다.");
        let mut choices: Vec<_> = items[1..].iter().map(|u| u.text.split_once(": ").unwrap().1).collect();
        choices.sort();
        assert_eq!(choices, ["십은 A의 원소.", "십은 A의 원소가 아니다."]);
        // Ranges are in the card as shown, symbols and all.
        assert!(items.iter().any(|u| chars[u.range.clone().unwrap()].iter().collect::<String>().contains('∉')));
    }

    #[test]
    fn reading_language_can_be_forced_without_splitting() {
        let old: VoicePrefs = serde_json::from_value(json!({"voice": "megumin", "dictation_language": "ja"})).unwrap();
        assert!(old.reading_language.is_empty());
        for lang in ["en", "ko", "ja", "zh"] {
            assert_eq!(runs("Stringent 엄격한", lang, false), [("Stringent 엄격한".into(), lang.into())]);
        }
    }

    #[test]
    fn keys_match_the_spoken_text_and_engine_settings() {
        let key = |voice: &str, lang: &str, speed, accent, text: &str| cache::filename(&ReadingSettings { voice: voice.into(), speed, accent, language: String::new() }, &Utterance { text: text.into(), lang: lang.into(), block: String::new(), range: None });
        let base = key("megumin", "en", 1.0, 0.45, "Hello.");
        assert_eq!(base.len(), 68);
        assert!(base.ends_with(".wav"));
        assert_eq!(base, key("megumin", "en", 1.001, 0.451, "Hello."));
        for changed in [key("arona", "en", 1.0, 0.45, "Hello."), key("megumin", "ja", 1.0, 0.45, "Hello."), key("megumin", "en", 1.25, 0.45, "Hello."), key("megumin", "en", 1.0, 0.0, "Hello."), key("megumin", "en", 1.0, 0.45, "Bye.")] {
            assert_ne!(base, changed);
        }
        for lang in ["ja", "ko", "zh"] {
            assert_eq!(key("megumin", lang, 1.0, 0.0, "A"), key("megumin", lang, 1.0, 1.0, "A"));
        }
    }

    #[test]
    fn cache_evicts_least_recently_used_wavs_first() {
        let dir = tempfile::tempdir().unwrap();
        let paths = ["a.wav", "b.wav", "c.wav"].map(|name| dir.path().join(name));
        for (i, path) in paths.iter().enumerate() {
            std::fs::write(path, [42; 4]).unwrap();
            std::fs::File::options().write(true).open(path).unwrap().set_modified(std::time::UNIX_EPOCH + Duration::from_secs(1000 + i as u64)).unwrap();
        }
        assert_eq!(cache::load(&paths[0]).unwrap(), [42; 4]);
        assert_eq!(cache::prune(dir.path(), 8).unwrap(), 8);
        assert_eq!(paths.each_ref().map(|p| p.exists()), [true, false, true]);
    }

    #[test]
    fn wav_header_and_samples() {
        let w = wav(&[0.0, 1.0, -1.0], 16000);
        assert_eq!(&w[..4], b"RIFF");
        assert_eq!(&w[8..16], b"WAVEfmt ");
        assert_eq!(u32::from_le_bytes(w[24..28].try_into().unwrap()), 16000);
        assert_eq!(u32::from_le_bytes(w[40..44].try_into().unwrap()), 6);
        assert_eq!(i16::from_le_bytes([w[46], w[47]]), 32767);
        assert_eq!(w.len(), 50);
        // rodio reads it back.
        assert!(rodio::Decoder::new_wav(std::io::Cursor::new(w)).is_ok());
    }
}
