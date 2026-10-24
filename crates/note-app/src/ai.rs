//! Asking an AI about the open page and getting writing suggestions, from Claude or Gemini,
//! with the user's own API keys: `ANTHROPIC_API_KEY` and `GEMINI_API_KEY` from the
//! environment or a `.env` file. Requests go straight from this computer to the provider,
//! never through a notes server, and only when the user asks for one.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Questions and rewriting.
pub const CLAUDE_MODEL: &str = "claude-sonnet-5-5";
/// Autocomplete and continuing to write: a very cheap model.
pub const CLAUDE_CHEAP: &str = "claude-haiku-5-5";
pub const GEMINI_MODEL: &str = "gemini-4-argon";
pub const GEMINI_CHEAP: &str = "gemini-2.5-flash-lite";

const ANTHROPIC_URL: &str = "https://api.anthropic.com";
const GEMINI_URL: &str = "https://generativelanguage.googleapis.com";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Provider {
    #[default]
    Claude,
    Gemini,
}

impl Provider {
    pub const ALL: [Provider; 2] = [Provider::Claude, Provider::Gemini];

    pub fn label(self) -> &'static str {
        match self {
            Provider::Claude => "Claude",
            Provider::Gemini => "Gemini",
        }
    }

    /// The variable holding its key.
    pub fn key_var(self) -> &'static str {
        match self {
            Provider::Claude => "ANTHROPIC_API_KEY",
            Provider::Gemini => "GEMINI_API_KEY",
        }
    }
}

/// Which model a request needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier {
    /// Questions and rewriting.
    Main,
    /// Autocomplete and continuing to write.
    Cheap,
}

// ---------------------------------------------------------------------------
// Keys
// ---------------------------------------------------------------------------

/// The API keys found, and the `.env` files they came from. Never printed: `Debug` hides them.
#[derive(Clone, Default)]
pub struct Keys {
    anthropic: Option<String>,
    gemini: Option<String>,
    anthropic_url: Option<String>,
    gemini_url: Option<String>,
    /// `.env` files read, in the order they were tried.
    pub files: Vec<PathBuf>,
}

impl std::fmt::Debug for Keys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Keys").field("anthropic", &self.anthropic.is_some()).field("gemini", &self.gemini.is_some()).field("files", &self.files).finish()
    }
}

impl Keys {
    /// From the environment first, then `.env` files: in the app's data folder, the current
    /// folder, and the folder of the app and the folders above it (a checkout's root when
    /// running `target/release/notes`).
    pub fn load() -> Keys {
        let mut dirs = vec![crate::prefs::home()];
        if let Ok(cwd) = std::env::current_dir() {
            dirs.push(cwd);
        }
        if let Some(exe) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
            dirs.extend(exe.ancestors().take(5).map(Path::to_path_buf));
        }
        let env: Vec<(String, String)> = std::env::vars().collect();
        let mut files: Vec<(PathBuf, Vec<(String, String)>)> = Vec::new();
        for dir in dirs {
            let path = dir.join(".env");
            if !files.iter().any(|(p, _)| *p == path)
                && let Ok(text) = std::fs::read_to_string(&path)
            {
                files.push((path, parse_dotenv(&text)));
            }
        }
        Keys::from_sources(&env, files)
    }

    /// Variables in `env` win over the files, and earlier files over later ones.
    fn from_sources(env: &[(String, String)], files: Vec<(PathBuf, Vec<(String, String)>)>) -> Keys {
        let mut keys = Keys::default();
        let take = |vars: &[(String, String)], keys: &mut Keys| {
            let get = |name: &str| vars.iter().find(|(k, v)| k == name && !v.trim().is_empty()).map(|(_, v)| v.trim().to_owned());
            keys.anthropic = keys.anthropic.take().or_else(|| get("ANTHROPIC_API_KEY"));
            keys.gemini = keys.gemini.take().or_else(|| get("GEMINI_API_KEY")).or_else(|| get("GOOGLE_API_KEY"));
            keys.anthropic_url = keys.anthropic_url.take().or_else(|| get("ANTHROPIC_BASE_URL"));
            keys.gemini_url = keys.gemini_url.take().or_else(|| get("GEMINI_BASE_URL"));
        };
        take(env, &mut keys);
        for (path, vars) in files {
            take(&vars, &mut keys);
            keys.files.push(path);
        }
        keys
    }

    pub fn has(&self, provider: Provider) -> bool {
        match provider {
            Provider::Claude => self.anthropic.is_some(),
            Provider::Gemini => self.gemini.is_some(),
        }
    }

    pub fn any(&self) -> bool {
        Provider::ALL.iter().any(|p| self.has(*p))
    }
}

/// `KEY=value` lines; `#` comments, `export `, and quotes around values are allowed.
pub fn parse_dotenv(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line);
        let Some((key, value)) = line.split_once('=') else { continue };
        let value = value.trim();
        let value = match value.chars().next() {
            Some(q @ ('"' | '\'')) => value[1..].split(q).next().unwrap_or_default(),
            // An unquoted value ends at a comment.
            _ => value.split(" #").next().unwrap_or_default().trim(),
        };
        out.push((key.trim().to_owned(), value.to_owned()));
    }
    out
}

// ---------------------------------------------------------------------------
// Requests
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    User,
    Assistant,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Turn {
    pub role: Role,
    pub text: String,
}

impl Turn {
    pub fn user(text: impl Into<String>) -> Turn {
        Turn { role: Role::User, text: text.into() }
    }

    pub fn assistant(text: impl Into<String>) -> Turn {
        Turn { role: Role::Assistant, text: text.into() }
    }
}

#[derive(Clone, Debug)]
pub struct Request {
    pub provider: Provider,
    pub model: String,
    pub tier: Tier,
    pub system: String,
    pub turns: Vec<Turn>,
    pub max_tokens: u32,
    /// Claude's effort (`low`, `medium`, `high`).
    pub effort: &'static str,
    /// Cache the prompt (a chat about one page asks again with the same page).
    pub cache: bool,
}

/// An answer and what it used.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reply {
    pub text: String,
    pub model: String,
    pub input_tokens: u64,
    /// Input written to and read from the prompt cache (Claude), priced differently.
    pub cache_write_tokens: u64,
    pub cache_read_tokens: u64,
    pub output_tokens: u64,
}

/// Claude models that take `fallbacks: "default"`: a request their safeguards decline is
/// retried on the model Anthropic recommends for it, instead of failing.
fn claude_fallback(model: &str) -> bool {
    matches!(model, "claude-sonnet-5-5" | "claude-opus-5-5" | "claude-opus-5" | "claude-fable-5-1")
}

pub fn claude_body(req: &Request) -> Value {
    let messages: Vec<Value> =
        req.turns.iter().map(|t| json!({"role": if t.role == Role::User { "user" } else { "assistant" }, "content": t.text})).collect();
    let mut body = json!({
        "model": req.model,
        "max_tokens": req.max_tokens,
        "system": req.system,
        "messages": messages,
        "output_config": {"effort": req.effort},
    });
    // Haiku can skip thinking (at effort high or below), which keeps cheap requests cheap.
    if req.tier == Tier::Cheap && req.model.starts_with("claude-haiku-5") && req.effort != "xhigh" && req.effort != "max" {
        body["thinking"] = json!({"type": "disabled"});
    }
    if claude_fallback(&req.model) {
        body["fallbacks"] = json!("default");
    }
    if req.cache {
        body["cache_control"] = json!({"type": "ephemeral"});
    }
    body
}

pub fn gemini_body(req: &Request) -> Value {
    let contents: Vec<Value> =
        req.turns.iter().map(|t| json!({"role": if t.role == Role::User { "user" } else { "model" }, "parts": [{"text": t.text}]})).collect();
    json!({
        "systemInstruction": {"parts": [{"text": req.system}]},
        "contents": contents,
        "generationConfig": {"maxOutputTokens": req.max_tokens},
    })
}

/// The provider's own error message, if the body has one.
fn error_message(body: &Value) -> Option<String> {
    body.pointer("/error/message").and_then(Value::as_str).map(str::to_owned)
}

fn http_error(provider: Provider, status: u16, body: &Value) -> String {
    let name = provider.label();
    match status {
        401 | 403 => format!("{name} refused the API key ({status}). Check {} in your .env file.", provider.key_var()),
        429 => format!("{name} is rate limiting requests; try again in a moment."),
        _ => match error_message(body) {
            Some(m) => format!("{name}: {m}"),
            None => format!("{name} answered with an error ({status})."),
        },
    }
}

pub fn parse_claude(status: u16, body: &Value) -> Result<Reply, String> {
    if !(200..300).contains(&status) {
        return Err(http_error(Provider::Claude, status, body));
    }
    if body["stop_reason"] == "refusal" {
        return Err("Claude declined this request. Try rephrasing it.".into());
    }
    let text: String = body["content"].as_array().into_iter().flatten().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect();
    let n = |k: &str| body["usage"][k].as_u64().unwrap_or(0);
    Ok(Reply {
        text,
        model: body["model"].as_str().unwrap_or_default().to_owned(),
        input_tokens: n("input_tokens"),
        cache_write_tokens: n("cache_creation_input_tokens"),
        cache_read_tokens: n("cache_read_input_tokens"),
        output_tokens: n("output_tokens"),
    })
}

pub fn parse_gemini(model: &str, status: u16, body: &Value) -> Result<Reply, String> {
    if !(200..300).contains(&status) {
        return Err(http_error(Provider::Gemini, status, body));
    }
    if let Some(reason) = body.pointer("/promptFeedback/blockReason").and_then(Value::as_str) {
        return Err(format!("Gemini declined this request ({reason}). Try rephrasing it."));
    }
    let candidate = &body["candidates"][0];
    // Thought summaries aren't part of the answer.
    let text: String = candidate["content"]["parts"].as_array().into_iter().flatten().filter(|p| p["thought"] != true).filter_map(|p| p["text"].as_str()).collect();
    if text.trim().is_empty()
        && let Some(reason) = candidate["finishReason"].as_str().filter(|r| *r != "STOP")
    {
        return Err(format!("Gemini gave no answer ({reason})."));
    }
    let n = |k: &str| body["usageMetadata"][k].as_u64().unwrap_or(0);
    Ok(Reply {
        text,
        model: body["modelVersion"].as_str().unwrap_or(model).to_owned(),
        input_tokens: n("promptTokenCount"),
        cache_write_tokens: 0,
        cache_read_tokens: n("cachedContentTokenCount"),
        // Thinking is billed as output.
        output_tokens: n("candidatesTokenCount") + n("thoughtsTokenCount"),
    })
}

/// Sends a request; `Err` holds a message for the user.
pub async fn send(client: &reqwest::Client, keys: &Keys, req: &Request) -> Result<Reply, String> {
    let missing = || format!("Add {} to a .env file to use {}.", req.provider.key_var(), req.provider.label());
    let response = match req.provider {
        Provider::Claude => {
            let key = keys.anthropic.as_deref().ok_or_else(missing)?;
            let base = keys.anthropic_url.as_deref().unwrap_or(ANTHROPIC_URL).trim_end_matches('/');
            let mut r = client.post(format!("{base}/v1/messages")).header("x-api-key", key).header("anthropic-version", "2023-06-01");
            if claude_fallback(&req.model) {
                r = r.header("anthropic-beta", "server-side-fallback-2026-07-01");
            }
            r.json(&claude_body(req)).send().await
        }
        Provider::Gemini => {
            let key = keys.gemini.as_deref().ok_or_else(missing)?;
            let base = keys.gemini_url.as_deref().unwrap_or(GEMINI_URL).trim_end_matches('/');
            client.post(format!("{base}/v1beta/models/{}:generateContent", req.model)).header("x-goog-api-key", key).json(&gemini_body(req)).send().await
        }
    };
    let response = response.map_err(|e| format!("Couldn't reach {}: {}", req.provider.label(), e.without_url()))?;
    let status = response.status().as_u16();
    let body: Value = response.json().await.unwrap_or(Value::Null);
    match req.provider {
        Provider::Claude => parse_claude(status, &body),
        Provider::Gemini => parse_gemini(&req.model, status, &body),
    }
}

// ---------------------------------------------------------------------------
// Settings and the usage meter
// ---------------------------------------------------------------------------

/// What a model costs, in US dollars per million input and output tokens, on `date`
/// (`YYYY-MM-DD`); `None` for models without a known price.
pub fn price(model: &str, date: &str) -> Option<(f64, f64)> {
    Some(match model {
        "claude-sonnet-5-5" => (2.0, 10.0),
        "claude-haiku-5-5" => (0.10, 0.50),
        "claude-opus-5-5" => (4.0, 20.0),
        "claude-fable-5-1" => (10.0, 50.0),
        // An introductory price until the end of November 2026.
        "gemini-4-argon" if date < "2026-12-01" => (2.0, 10.0),
        "gemini-4-argon" => (4.0, 20.0),
        "gemini-2.5-flash-lite" => (0.10, 0.40),
        "gemini-3.1-flash-lite" => (0.25, 1.50),
        "gemini-3.5-flash-lite" => (0.30, 2.50),
        _ => return None,
    })
}

/// What a month of requests to one model used.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Usage {
    pub requests: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    /// Estimated, from list prices.
    pub cost_usd: f64,
    /// Requests to a model whose price isn't known (not in `cost_usd`).
    pub unpriced: u64,
}

impl Usage {
    pub fn add(&mut self, other: &Usage) {
        self.requests += other.requests;
        self.input_tokens += other.input_tokens;
        self.output_tokens += other.output_tokens;
        self.cost_usd += other.cost_usd;
        self.unpriced += other.unpriced;
    }

    pub fn tokens(&self) -> u64 {
        self.input_tokens + self.output_tokens
    }
}

/// A reply's use, priced as of `date`: cache writes cost 1.25× input, cache reads 0.1×.
pub fn usage_of(reply: &Reply, requested: &str, date: &str) -> Usage {
    let model = if price(&reply.model, date).is_some() { &reply.model } else { requested };
    let input = reply.input_tokens + reply.cache_write_tokens + reply.cache_read_tokens;
    let mut usage = Usage { requests: 1, input_tokens: input, output_tokens: reply.output_tokens, ..Default::default() };
    match price(model, date) {
        Some((i, o)) => {
            let input_cost = reply.input_tokens as f64 + 1.25 * reply.cache_write_tokens as f64 + 0.1 * reply.cache_read_tokens as f64;
            usage.cost_usd = (input_cost * i + reply.output_tokens as f64 * o) / 1_000_000.0;
        }
        None => usage.unpriced = 1,
    }
    usage
}

/// AI settings, kept with the app's preferences on this computer (never the keys).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiPrefs {
    pub provider: Provider,
    pub claude_model: String,
    pub claude_cheap_model: String,
    pub gemini_model: String,
    pub gemini_cheap_model: String,
    /// ⌃Space (or ✨ beside the caret) suggests how the sentence goes on.
    pub autocomplete: bool,
    /// "Continue writing" in the `/` and block menus.
    pub continue_writing: bool,
    /// Month (`2026-10`) → model → use.
    pub usage: BTreeMap<String, BTreeMap<String, Usage>>,
}

impl Default for AiPrefs {
    fn default() -> Self {
        AiPrefs {
            provider: Provider::Claude,
            claude_model: CLAUDE_MODEL.into(),
            claude_cheap_model: CLAUDE_CHEAP.into(),
            gemini_model: GEMINI_MODEL.into(),
            gemini_cheap_model: GEMINI_CHEAP.into(),
            autocomplete: false,
            continue_writing: false,
            usage: BTreeMap::new(),
        }
    }
}

impl AiPrefs {
    /// The model for `tier` with the chosen provider (its default if the field is empty).
    pub fn model(&self, tier: Tier) -> String {
        let (set, default) = match (self.provider, tier) {
            (Provider::Claude, Tier::Main) => (&self.claude_model, CLAUDE_MODEL),
            (Provider::Claude, Tier::Cheap) => (&self.claude_cheap_model, CLAUDE_CHEAP),
            (Provider::Gemini, Tier::Main) => (&self.gemini_model, GEMINI_MODEL),
            (Provider::Gemini, Tier::Cheap) => (&self.gemini_cheap_model, GEMINI_CHEAP),
        };
        let set = set.trim();
        if set.is_empty() { default.to_owned() } else { set.to_owned() }
    }

    pub fn record(&mut self, month: &str, model: &str, usage: &Usage) {
        self.usage.entry(month.to_owned()).or_default().entry(model.to_owned()).or_default().add(usage);
    }

    /// A month's use over all models.
    pub fn month_total(&self, month: &str) -> Usage {
        let mut total = Usage::default();
        for u in self.usage.get(month).into_iter().flat_map(|m| m.values()) {
            total.add(u);
        }
        total
    }
}

/// This month, as the usage meter keys it.
pub fn this_month() -> String {
    chrono::Local::now().format("%Y-%m").to_string()
}

pub fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

/// "12.3k tokens · $0.04" for the meter.
pub fn usage_line(u: &Usage) -> String {
    let tokens = match u.tokens() {
        t if t >= 1_000_000 => format!("{:.1}M", t as f64 / 1_000_000.0),
        t if t >= 1_000 => format!("{:.1}k", t as f64 / 1_000.0),
        t => t.to_string(),
    };
    let cost = if u.cost_usd > 0.0 && u.cost_usd < 0.01 { "<$0.01".to_owned() } else { format!("${:.2}", u.cost_usd) };
    let unpriced = if u.unpriced > 0 { " + unpriced" } else { "" };
    format!("{tokens} tokens · {cost}{unpriced}")
}

// ---------------------------------------------------------------------------
// Prompts
// ---------------------------------------------------------------------------

/// What a suggestion asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// Rewrite the selected text in one of [`REWRITES`]' ways, or as the user asked.
    Rewrite { how: String, text: String },
    /// How the sentence at the caret goes on: the text before and after it.
    Complete { before: String, after: String },
    /// The next paragraphs after the page so far (Markdown).
    Continue { page: String },
}

/// The rewrites offered on selected text: (label, instruction).
pub const REWRITES: [(&str, &str); 8] = [
    ("Improve writing", "Improve the writing: clearer and more natural, same meaning, similar length."),
    ("Fix spelling & grammar", "Fix spelling and grammar only. Change nothing else."),
    ("Make shorter", "Make it shorter, keeping what matters."),
    ("Make longer", "Make it longer, adding useful detail without padding."),
    ("Simplify", "Simplify it so anyone can understand."),
    ("Translate to English", "Translate it into English."),
    ("Translate to Korean", "Translate it into Korean."),
    ("Translate to Japanese", "Translate it into Japanese."),
];

/// How much text around the caret autocomplete sends (cost stays tiny).
const COMPLETE_BEFORE: usize = 2_000;
const COMPLETE_AFTER: usize = 300;
/// How much of the page "Continue writing" sends: its end, where the writing goes on.
const CONTINUE_CONTEXT: usize = 12_000;

/// The last `n` characters of `s`.
fn tail(s: &str, n: usize) -> &str {
    let count = s.chars().count();
    if count <= n { s } else { &s[s.char_indices().nth(count - n).map_or(0, |(i, _)| i)..] }
}

fn head(s: &str, n: usize) -> &str {
    &s[..s.char_indices().nth(n).map_or(s.len(), |(i, _)| i)]
}

/// The request for a suggestion: (tier, system prompt, prompt, max tokens).
pub fn suggestion_prompt(ask: &Ask) -> (Tier, String, String, u32) {
    match ask {
        Ask::Rewrite { how, text } => (
            Tier::Main,
            "You rewrite text from the user's notes. Reply with only the rewritten text: no preamble, no quotes, no explanation. Keep the language of the text unless asked to translate. Keep Markdown formatting (bold, links, inline code, $math$) where it still fits.".into(),
            format!("{how}\n\n<text>\n{text}\n</text>"),
            8_000,
        ),
        Ask::Complete { before, after } => (
            Tier::Cheap,
            "You suggest how the user's sentence goes on, like autocomplete. Reply with only the words that come next at <caret/>: a few words up to one sentence, in the same language and style. No quotes, no explanation. Start with a space if one is needed. If nothing fits, reply with nothing.".into(),
            format!("{}<caret/>{}", tail(before, COMPLETE_BEFORE), head(after, COMPLETE_AFTER)),
            120,
        ),
        Ask::Continue { page } => (
            Tier::Cheap,
            "You continue writing the user's page. Write the next one or two paragraphs that naturally follow, in the same language, tone and format. Reply with only the new text, in Markdown, without repeating what's there.".into(),
            format!("<page>\n{}\n</page>", tail(page, CONTINUE_CONTEXT)),
            1_500,
        ),
    }
}

/// The system prompt for questions about a page.
pub fn ask_system(title: &str, page: &str) -> String {
    format!(
        "You are the assistant in Notes, a notes app. The user is looking at the page below and asks about it or for help with it. Answer concisely in Markdown; the user may insert your answer into the page. Answer in the language of the question.\n\n<page title=\"{}\">\n{}\n</page>",
        title.replace('"', "'"),
        page
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(provider: Provider, model: &str, tier: Tier) -> Request {
        Request {
            provider,
            model: model.into(),
            tier,
            system: "sys".into(),
            turns: vec![Turn::user("hi"), Turn::assistant("hello"), Turn::user("more")],
            max_tokens: 100,
            effort: "low",
            cache: false,
        }
    }

    #[test]
    fn dotenv_lines() {
        let vars = parse_dotenv("# keys\nANTHROPIC_API_KEY=sk-a\nexport GEMINI_API_KEY = \"g k\" \nB='x # y'\nC=plain # note\n\nbroken\n");
        assert_eq!(
            vars,
            [("ANTHROPIC_API_KEY", "sk-a"), ("GEMINI_API_KEY", "g k"), ("B", "x # y"), ("C", "plain")].map(|(k, v)| (k.to_owned(), v.to_owned()))
        );
    }

    #[test]
    fn the_environment_wins_over_files_and_keys_stay_hidden() {
        let env = vec![("GEMINI_API_KEY".into(), "from-env".into())];
        let files = vec![
            (PathBuf::from("a/.env"), parse_dotenv("ANTHROPIC_API_KEY=first\nGEMINI_API_KEY=file")),
            (PathBuf::from("b/.env"), parse_dotenv("ANTHROPIC_API_KEY=second")),
        ];
        let keys = Keys::from_sources(&env, files);
        assert_eq!(keys.anthropic.as_deref(), Some("first"));
        assert_eq!(keys.gemini.as_deref(), Some("from-env"));
        assert!(keys.has(Provider::Claude) && keys.has(Provider::Gemini));
        let shown = format!("{keys:?}");
        assert!(!shown.contains("first") && !shown.contains("from-env"), "{shown}");
        // GOOGLE_API_KEY works for Gemini too; empty values don't count.
        let keys = Keys::from_sources(&[("GOOGLE_API_KEY".into(), "g".into()), ("ANTHROPIC_API_KEY".into(), " ".into())], vec![]);
        assert!(keys.has(Provider::Gemini) && !keys.has(Provider::Claude));
    }

    #[test]
    fn claude_requests() {
        let body = claude_body(&request(Provider::Claude, "claude-sonnet-5-5", Tier::Main));
        assert_eq!(body["model"], "claude-sonnet-5-5");
        assert_eq!(body["system"], "sys");
        assert_eq!(body["messages"][1], json!({"role": "assistant", "content": "hello"}));
        assert_eq!(body["output_config"]["effort"], "low");
        assert_eq!(body["fallbacks"], "default");
        assert!(body.get("thinking").is_none(), "Sonnet 5.5 can't turn thinking off");
        // The cheap model skips thinking and has no server-side fallback.
        let body = claude_body(&Request { cache: true, ..request(Provider::Claude, "claude-haiku-5-5", Tier::Cheap) });
        assert_eq!(body["thinking"], json!({"type": "disabled"}));
        assert!(body.get("fallbacks").is_none());
        assert_eq!(body["cache_control"], json!({"type": "ephemeral"}));
    }

    #[test]
    fn claude_replies() {
        let ok = json!({"model": "claude-sonnet-5-5", "stop_reason": "end_turn", "content": [{"type": "thinking", "thinking": ""}, {"type": "text", "text": "Hi "}, {"type": "text", "text": "there"}],
            "usage": {"input_tokens": 10, "output_tokens": 5, "cache_read_input_tokens": 100}});
        let reply = parse_claude(200, &ok).unwrap();
        assert_eq!((reply.text.as_str(), reply.input_tokens, reply.cache_read_tokens, reply.output_tokens), ("Hi there", 10, 100, 5));
        assert!(parse_claude(200, &json!({"stop_reason": "refusal", "content": []})).unwrap_err().contains("declined"));
        assert!(parse_claude(401, &json!({"error": {"message": "invalid x-api-key"}})).unwrap_err().contains("ANTHROPIC_API_KEY"));
        assert_eq!(parse_claude(400, &json!({"error": {"message": "bad model"}})).unwrap_err(), "Claude: bad model");
    }

    #[test]
    fn gemini_requests_and_replies() {
        let body = gemini_body(&request(Provider::Gemini, "gemini-4-argon", Tier::Main));
        assert_eq!(body["systemInstruction"]["parts"][0]["text"], "sys");
        assert_eq!(body["contents"][1], json!({"role": "model", "parts": [{"text": "hello"}]}));
        assert_eq!(body["generationConfig"]["maxOutputTokens"], 100);
        let ok = json!({"candidates": [{"content": {"parts": [{"text": "thinking…", "thought": true}, {"text": "Answer"}]}, "finishReason": "STOP"}],
            "usageMetadata": {"promptTokenCount": 7, "candidatesTokenCount": 3, "thoughtsTokenCount": 4}, "modelVersion": "gemini-4-argon"});
        let reply = parse_gemini("gemini-4-argon", 200, &ok).unwrap();
        assert_eq!((reply.text.as_str(), reply.input_tokens, reply.output_tokens), ("Answer", 7, 7));
        assert!(parse_gemini("m", 200, &json!({"promptFeedback": {"blockReason": "SAFETY"}})).unwrap_err().contains("SAFETY"));
        assert!(parse_gemini("m", 200, &json!({"candidates": [{"finishReason": "SAFETY"}]})).is_err());
        assert!(parse_gemini("m", 403, &json!({})).unwrap_err().contains("GEMINI_API_KEY"));
    }

    #[test]
    fn usage_is_priced_and_summed() {
        let reply = Reply { model: "claude-haiku-5-5".into(), input_tokens: 1_000_000, cache_write_tokens: 0, cache_read_tokens: 1_000_000, output_tokens: 2_000_000, ..Default::default() };
        let u = usage_of(&reply, "claude-haiku-5-5", "2026-10-21");
        assert!((u.cost_usd - (0.10 + 0.01 + 1.0)).abs() < 1e-9, "{}", u.cost_usd);
        assert_eq!(u.tokens(), 4_000_000);
        // Gemini 4 Argon's price doubles in December 2026.
        let argon = Reply { model: "gemini-4-argon".into(), input_tokens: 1_000_000, ..Default::default() };
        assert_eq!(usage_of(&argon, "gemini-4-argon", "2026-11-30").cost_usd, 2.0);
        assert_eq!(usage_of(&argon, "gemini-4-argon", "2026-12-01").cost_usd, 4.0);
        let unknown = usage_of(&Reply { model: "mystery".into(), output_tokens: 5, ..Default::default() }, "mystery", "2026-10-21");
        assert_eq!((unknown.unpriced, unknown.cost_usd), (1, 0.0));

        let mut prefs = AiPrefs::default();
        prefs.record("2026-10", "claude-haiku-5-5", &u);
        prefs.record("2026-10", "mystery", &unknown);
        let total = prefs.month_total("2026-10");
        assert_eq!((total.requests, total.unpriced), (2, 1));
        assert_eq!(usage_line(&total), "4.0M tokens · $1.11 + unpriced");
        assert_eq!(usage_line(&Usage { input_tokens: 900, cost_usd: 0.0004, ..Default::default() }), "900 tokens · <$0.01");
    }

    #[test]
    fn models_follow_the_provider() {
        let mut prefs = AiPrefs::default();
        assert_eq!((prefs.model(Tier::Main), prefs.model(Tier::Cheap)), (CLAUDE_MODEL.to_owned(), CLAUDE_CHEAP.to_owned()));
        prefs.provider = Provider::Gemini;
        prefs.gemini_cheap_model = " ".into();
        assert_eq!((prefs.model(Tier::Main), prefs.model(Tier::Cheap)), (GEMINI_MODEL.to_owned(), GEMINI_CHEAP.to_owned()));
    }

    #[test]
    fn autocomplete_sends_only_the_text_near_the_caret() {
        let before = "a".repeat(5_000) + "Héllo";
        let (tier, _, prompt, _) = suggestion_prompt(&Ask::Complete { before, after: "é".repeat(1_000) });
        assert_eq!(tier, Tier::Cheap);
        assert_eq!(prompt.chars().count(), COMPLETE_BEFORE + "<caret/>".len() + COMPLETE_AFTER);
        assert!(prompt.contains("Héllo<caret/>é"));
        assert_eq!(suggestion_prompt(&Ask::Rewrite { how: REWRITES[0].1.into(), text: "x".into() }).0, Tier::Main);
    }
}
