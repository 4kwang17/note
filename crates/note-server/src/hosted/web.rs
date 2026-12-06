//! A hosted page in a browser: `/p/<key>/` is the page, `/p/<key>/<id>` a page under it,
//! `/p/<key>/files/<id>` a picture or file of theirs. Read-only HTML (`note_core::doc::html`),
//! which asks for itself again every 2 s (`?part=1`, answered with 304 while nothing changed)
//! and swaps in what changed, so edits in Notes show up live. Pages answer with no referrer
//! (the link's key stays out of other sites' logs) and a script allowed only by its nonce.
//! With the host's voices, `/p/<key>/speech/<id>` lists what the page says and
//! `/p/<key>/speech/<id>/<n>?v=<wording>` is one piece's audio, for **Read aloud**.

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;

use axum::body::Body;
use axum::extract::{ConnectInfo, Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::Json;
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use note_core::doc::html::{Links, PageRef, blocks_to_html, escape, icon_text};
use note_core::doc::{Block, BlockDoc, BlockType};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use yrs::Transact;

use super::{Host, Speech, Spoken, Unspoken};
use crate::db::{self, id_str, optional};
use crate::error::{ApiResult, AppError};
use note_core::api::Id;

#[derive(serde::Deserialize)]
pub struct Part {
    #[serde(default)]
    part: Option<String>,
}

/// A page under the hosted one, as the reader sees it.
struct Node {
    parent: Option<Id>,
    title: String,
    icon: Option<String>,
    position: String,
}

/// The hosted page's tree: every page under it that isn't in the trash (nor under one that is).
async fn tree(host: &Host) -> ApiResult<HashMap<Id, Node>> {
    let root = host.page;
    host.state
        .db
        .run(move |c| {
            let mut stmt = c.prepare(
                "WITH RECURSIVE tree (id) AS (
                   SELECT id FROM pages WHERE id = ?
                   UNION SELECT p.id FROM pages p JOIN tree t ON p.parent_id = t.id
                 )
                 SELECT id, parent_id, title, icon, position, deleted_at FROM pages WHERE id IN (SELECT id FROM tree)",
            )?;
            let rows: Vec<(Id, Node, bool)> = stmt
                .query_map([id_str(root)], |r| {
                    let deleted: Option<String> = r.get("deleted_at")?;
                    Ok((db::get_id(r, "id")?, Node { parent: db::get_opt_id(r, "parent_id")?, title: r.get("title")?, icon: r.get("icon")?, position: r.get("position")? }, deleted.is_some()))
                })?
                .collect::<Result<_, _>>()?;
            let deleted: HashSet<Id> = rows.iter().filter(|(_, _, d)| *d).map(|(id, _, _)| *id).collect();
            let mut nodes: HashMap<Id, Node> = rows.into_iter().map(|(id, n, _)| (id, n)).collect();
            // Kept: the pages whose way up to the hosted page has nothing in the trash.
            let mut alive: HashSet<Id> = HashSet::new();
            if nodes.contains_key(&root) && !deleted.contains(&root) {
                alive.insert(root);
                let mut grew = true;
                while grew {
                    grew = false;
                    for (id, n) in &nodes {
                        if !alive.contains(id) && !deleted.contains(id) && n.parent.is_some_and(|p| alive.contains(&p)) {
                            alive.insert(*id);
                            grew = true;
                        }
                    }
                }
            }
            nodes.retain(|id, _| alive.contains(id));
            Ok(nodes)
        })
        .await
}

fn href(host: &Host, page: Id) -> String {
    if page == host.page { format!("/p/{}/", host.key) } else { format!("/p/{}/{page}", host.key) }
}

struct HostedLinks<'a> {
    host: &'a Host,
    tree: &'a HashMap<Id, Node>,
}

impl Links for HostedLinks<'_> {
    fn page(&self, id: &str) -> Option<PageRef> {
        let id: Id = id.parse().ok()?;
        let node = self.tree.get(&id)?;
        Some(PageRef { href: href(self.host, id), title: node.title.clone(), icon: node.icon.clone() })
    }

    fn asset(&self, id: &str) -> String {
        format!("/p/{}/files/{id}", self.host.key)
    }

    fn block_attrs(&self, block: &Block) -> String {
        format!(" data-b=\"{}\"", escape(&block.id))
    }
}

/// A page's body as blocks (from memory when it's open in Notes).
async fn blocks(host: &Host, page: Id) -> ApiResult<Vec<Block>> {
    let state = host.state.docs.read_state(&host.state, page).await?;
    let doc = crate::docs::doc_from_state(state.as_deref());
    Ok(BlockDoc::new(&doc).read(&doc.transact()).blocks)
}

fn untitled(title: &str) -> &str {
    if title.trim().is_empty() { "Untitled" } else { title }
}

/// What `<main>` shows for a page, and its title; `None` when it isn't in the hosted tree.
async fn view(host: &Host, page: Id) -> ApiResult<Option<(String, String)>> {
    let tree = tree(host).await?;
    let Some(node) = tree.get(&page) else { return Ok(None) };
    let body = blocks(host, page).await?;
    let links = HostedLinks { host, tree: &tree };
    let mut html = String::new();
    // The way down from the hosted page.
    if page != host.page {
        let mut chain = Vec::new();
        let mut cur = node.parent;
        while let Some(id) = cur {
            let Some(n) = tree.get(&id) else { break };
            chain.push((id, n));
            if id == host.page || chain.len() > 100 {
                break;
            }
            cur = n.parent;
        }
        chain.reverse();
        html.push_str("<nav class=\"crumbs\">");
        for (id, n) in chain {
            let icon = icon_text(n.icon.as_deref());
            let icon = if icon.is_empty() { String::new() } else { format!("{icon} ") };
            html.push_str(&format!("<a href=\"{}\">{icon}{}</a><span class=\"sep\">›</span>", escape(&href(host, id)), escape(untitled(&n.title))));
        }
        html.push_str("</nav>");
    }
    let icon = icon_text(node.icon.as_deref());
    let icon = if icon.is_empty() { String::new() } else { format!("<span class=\"icon\">{icon}</span>") };
    html.push_str(&format!("<h1 class=\"title\" data-b=\"\">{icon}{}</h1>", escape(untitled(&node.title))));
    html.push_str(&format!("<article class=\"body\">{}</article>", blocks_to_html(&body, &links)));
    // Pages inside that the body doesn't show as blocks.
    let shown: HashSet<String> = note_core::doc::DocView { blocks: body }.walk().into_iter().filter(|(b, _)| b.kind == BlockType::Subpage).map(|(b, _)| b.props.page.clone()).collect();
    let mut children: Vec<(&Id, &Node)> = tree.iter().filter(|(id, n)| n.parent == Some(page) && !shown.contains(&id.to_string())).collect();
    children.sort_by(|a, b| a.1.position.cmp(&b.1.position));
    if !children.is_empty() {
        html.push_str("<section class=\"inside\"><h2>Pages inside</h2>");
        for (id, n) in children {
            let icon = icon_text(n.icon.as_deref());
            let icon = if icon.is_empty() { "📄".to_owned() } else { icon };
            html.push_str(&format!("<p class=\"subpage\"><a href=\"{}\"><span class=\"icon\">{icon}</span>{}</a></p>", escape(&href(host, *id)), escape(untitled(&n.title))));
        }
        html.push_str("</section>");
    }
    Ok(Some((untitled(&node.title).to_owned(), html)))
}

fn nonce() -> String {
    base64::engine::general_purpose::STANDARD.encode(rand::random::<[u8; 16]>())
}

/// An HTML answer with the headers every hosted page gets.
fn html(status: StatusCode, body: String, nonce: Option<&str>) -> Response {
    let script = nonce.map(|n| format!(" script-src 'nonce-{n}';")).unwrap_or_default();
    let csp = format!("default-src 'none'; img-src 'self' http: https: data:; media-src blob:; style-src 'unsafe-inline';{script} connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'");
    let mut res = (status, body).into_response();
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/html; charset=utf-8"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    h.insert("X-Content-Type-Options", HeaderValue::from_static("nosniff"));
    if let Ok(v) = HeaderValue::from_str(&csp) {
        h.insert(header::CONTENT_SECURITY_POLICY, v);
    }
    res
}

/// A whole document: the styles, `body` in `<main>`, and the script when it's a live page;
/// **Read aloud** when `voice` is where its speech is.
fn document(title: &str, body: &str, live: Option<(&str, &str)>, voice: Option<&str>, footer: &str) -> String {
    let script = match live {
        Some((nonce, tag)) => format!("<script nonce=\"{nonce}\">{}</script>", SCRIPT.replace("__TAG__", &escape(tag))),
        None => String::new(),
    };
    let (class, tools, bar) = match voice {
        Some(src) => (" class=\"voiced\"", format!("<div class=\"tools\" id=\"voice\" data-src=\"{}\">{READ_ALOUD}</div>", escape(src)), VOICE_BAR),
        None => ("", String::new(), ""),
    };
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <meta name=\"referrer\" content=\"no-referrer\"><title>{}</title><style>{STYLE}</style></head>\
         <body{class}><div id=\"status\" hidden></div>{tools}<main id=\"page\">{body}</main><footer>{footer}</footer>{bar}{script}</body></html>",
        escape(title)
    )
}

fn notice(status: StatusCode, title: &str, text: &str) -> Response {
    html(status, document(title, &format!("<h1 class=\"title\">{}</h1><p class=\"muted\">{}</p>", escape(title), escape(text)), None, None, "Notes"), None)
}

fn gone() -> Response {
    notice(StatusCode::GONE, "Not hosted", "This link doesn't open anything here any more. Whoever shared it may have stopped hosting the page.")
}

/// The address alone, without a page's link.
pub async fn home() -> Response {
    notice(StatusCode::OK, "A page from Notes", "This computer is hosting a page from Notes. Open the link you were given to read it.")
}

pub async fn root(State(host): State<Arc<Host>>, ConnectInfo(from): ConnectInfo<SocketAddr>, Path(key): Path<String>, headers: HeaderMap, Query(q): Query<Part>) -> Response {
    let page = host.page;
    show(&host, from, &key, page, &headers, q.part.is_some()).await
}

pub async fn page(
    State(host): State<Arc<Host>>,
    ConnectInfo(from): ConnectInfo<SocketAddr>,
    Path((key, page)): Path<(String, String)>,
    headers: HeaderMap,
    Query(q): Query<Part>,
) -> Response {
    let Ok(page) = page.parse::<Id>() else {
        return if host.key_matches(&key) { notice(StatusCode::NOT_FOUND, "Not here", "There's no such page in what's hosted.") } else { gone() };
    };
    show(&host, from, &key, page, &headers, q.part.is_some()).await
}

async fn show(host: &Host, from: SocketAddr, key: &str, page: Id, headers: &HeaderMap, part: bool) -> Response {
    if !host.key_matches(key) {
        return gone();
    }
    host.reading(from.ip());
    let (title, body) = match view(host, page).await {
        Ok(Some(v)) => v,
        Ok(None) => return notice(StatusCode::NOT_FOUND, "Not here", "This page was removed, or moved out of what's hosted."),
        Err(e) => return notice(e.status, "Something went wrong", &e.message),
    };
    let json = serde_json::json!({ "title": title, "html": body }).to_string();
    let tag = format!("\"{}\"", Sha256::digest(json.as_bytes()).iter().take(12).map(|b| format!("{b:02x}")).collect::<String>());
    if part {
        if headers.get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok()) == Some(tag.as_str()) {
            let mut res = StatusCode::NOT_MODIFIED.into_response();
            res.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            return res;
        }
        let mut res = (StatusCode::OK, json).into_response();
        let h = res.headers_mut();
        h.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json"));
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        if let Ok(v) = HeaderValue::from_str(&tag) {
            h.insert(header::ETAG, v);
        }
        return res;
    }
    let nonce = nonce();
    let footer = format!("Hosted from Notes by {} · changes show up as they're made", escape(&host.owner_name));
    let voice = host.speech.get().map(|_| format!("/p/{}/speech/{page}", host.key));
    html(StatusCode::OK, document(&title, &body, Some((&nonce, &tag)), voice.as_deref(), &footer), Some(&nonce))
}

/// A short answer to the page's script.
fn plain(status: StatusCode, text: &str) -> Response {
    let mut res = (status, text.to_owned()).into_response();
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/plain; charset=utf-8"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

/// The voices and the page, when the link's key is right and the page is in what's hosted:
/// the pieces it's read in, and a tag for their wording.
async fn spoken(host: &Host, key: &str, page: &str) -> Result<(Arc<dyn Speech>, Vec<Spoken>, String), Box<Response>> {
    if !host.key_matches(key) {
        return Err(Box::new(gone()));
    }
    let missing = || Box::new(plain(StatusCode::NOT_FOUND, "This page was removed, or moved out of what’s hosted."));
    let (Some(speech), Ok(page)) = (host.speech.get(), page.parse::<Id>()) else { return Err(missing()) };
    let tree = tree(host).await.map_err(|e| Box::new(plain(e.status, &e.message)))?;
    let Some(node) = tree.get(&page) else { return Err(missing()) };
    let body = blocks(host, page).await.map_err(|e| Box::new(plain(e.status, &e.message)))?;
    // Equations wait on their own thread for their words. An untitled page's title isn't read.
    let (title, speech) = (node.title.clone(), speech.clone());
    let (pieces, speech) = tokio::task::spawn_blocking(move || (speech.pieces(&title, &body), speech)).await.map_err(|e| Box::new(plain(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string())))?;
    let mut hash = Sha256::new();
    for p in &pieces {
        for part in [&p.block, &p.lang, &p.text] {
            hash.update(part.as_bytes());
            hash.update([0]);
        }
    }
    let tag = hash.finalize().iter().take(10).map(|b| format!("{b:02x}")).collect();
    Ok((speech, pieces, tag))
}

/// What a page says, for **Read aloud**: the block of each piece (shown as it's read), the
/// wording's tag, and the voices to choose from. The voices start meanwhile if they aren't
/// running.
pub async fn speech(State(host): State<Arc<Host>>, Path((key, page)): Path<(String, String)>) -> Response {
    let (speech, pieces, tag) = match spoken(&host, &key, &page).await {
        Ok(v) => v,
        Err(res) => return *res,
    };
    speech.start();
    let (voices, voice) = speech.voices();
    let mut res = Json(serde_json::json!({ "tag": tag, "blocks": pieces.iter().map(|p| &p.block).collect::<Vec<_>>(), "voices": voices, "voice": voice })).into_response();
    res.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

#[derive(serde::Deserialize)]
pub struct Wording {
    #[serde(default)]
    v: String,
    voice: Option<String>,
}

/// One piece's audio (WAV), in the voice chosen (else the host's). 409 when the page's wording changed since it
/// was listed, 503 while the voices are getting ready.
pub async fn speech_audio(State(host): State<Arc<Host>>, Path((key, page, n)): Path<(String, String, usize)>, Query(q): Query<Wording>) -> Response {
    let (speech, pieces, tag) = match spoken(&host, &key, &page).await {
        Ok(v) => v,
        Err(res) => return *res,
    };
    let Some(piece) = pieces.into_iter().nth(n).filter(|_| q.v == tag) else { return plain(StatusCode::CONFLICT, "The page changed.") };
    match speech.audio(piece, q.voice).await {
        Ok(wav) => {
            let mut res = (StatusCode::OK, wav).into_response();
            let h = res.headers_mut();
            h.insert(header::CONTENT_TYPE, HeaderValue::from_static("audio/wav"));
            h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            h.insert("X-Content-Type-Options", HeaderValue::from_static("nosniff"));
            res
        }
        Err(Unspoken::Starting) => {
            let mut res = plain(StatusCode::SERVICE_UNAVAILABLE, "Getting the voice ready (about 45 seconds the first time)…");
            res.headers_mut().insert(header::RETRY_AFTER, HeaderValue::from_static("2"));
            res
        }
        Err(Unspoken::Failed(e)) => plain(StatusCode::INTERNAL_SERVER_ERROR, &format!("Couldn’t read aloud: {e}")),
    }
}

pub async fn file(State(host): State<Arc<Host>>, Path((key, asset)): Path<(String, String)>) -> Response {
    if !host.key_matches(&key) {
        return gone();
    }
    let Ok(asset) = asset.parse::<Id>() else { return StatusCode::NOT_FOUND.into_response() };
    match serve_file(&host, asset).await {
        Ok(res) => res,
        Err(e) => e.status.into_response(),
    }
}

/// Whether a block of a page in the hosted tree shows the file (a vault's file is tied to the
/// first page that linked it, which may be elsewhere).
async fn shown_in_tree(host: &Host, asset: Id) -> ApiResult<bool> {
    let wanted = asset.to_string();
    for page in tree(host).await?.into_keys() {
        let body = blocks(host, page).await?;
        if (note_core::doc::DocView { blocks: body }).walk().iter().any(|(b, _)| matches!(b.kind, BlockType::Image | BlockType::File) && b.props.asset == wanted) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// An uploaded file: its workspace and page (either may be unset), path, name and type.
type AssetRow = (Option<Id>, Option<Id>, String, String, String);

/// A file of a page in the hosted tree, or one such a page shows; nothing else.
pub(super) async fn serve_file(host: &Host, id: Id) -> ApiResult<Response> {
    let not_found = || AppError::not_found("File not found");
    let row: Option<AssetRow> = host
        .state
        .db
        .run(move |c| {
            optional(c.query_row("SELECT workspace_id, page_id, path, file_name, mime FROM assets WHERE id = ?", [id_str(id)], |r| {
                Ok((db::get_opt_id(r, "workspace_id")?, db::get_opt_id(r, "page_id")?, r.get(2)?, r.get(3)?, r.get(4)?))
            }))
        })
        .await?;
    let (workspace, page, path, name, mime) = row.ok_or_else(not_found)?;
    let ours = match page {
        Some(page) if host.inside(page).await? && tree(host).await?.contains_key(&page) => true,
        _ => workspace == Some(host.workspace) && shown_in_tree(host, id).await?,
    };
    if !ours || path.split(['/', '\\']).any(|part| part == "..") {
        return Err(not_found());
    }
    let data = tokio::fs::read(host.state.config.assets_dir().join(&path)).await.map_err(|_| not_found())?;
    let mut res = axum::http::Response::new(Body::from(data));
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_str(&mime).unwrap_or(HeaderValue::from_static("application/octet-stream")));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=300"));
    h.insert("X-Content-Type-Options", HeaderValue::from_static("nosniff"));
    h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'; sandbox"));
    let disposition = crate::export_api::content_disposition(if mime.starts_with("image/") { "inline" } else { "attachment" }, &name);
    if let Ok(v) = HeaderValue::from_str(&disposition) {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    Ok(res)
}

/// **Read aloud** above the page, and the bar shown while it reads.
const READ_ALOUD: &str = r#"<button type="button" id="v-start" class="v-start"><svg viewBox="0 0 24 24" width="17" height="17" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M11 5 6 9H3v6h3l5 4z"/><path d="M15.5 8.5a5 5 0 0 1 0 7"/><path d="M18.5 5.5a9 9 0 0 1 0 13"/></svg>Read aloud</button>"#;
const VOICE_BAR: &str = r#"<div id="v-bar" class="v-bar" role="region" aria-label="Read aloud" hidden>
<button type="button" id="v-play" class="v-main" aria-label="Pause"></button>
<button type="button" id="v-prev" aria-label="Previous sentence"><svg viewBox="0 0 24 24" width="18" height="18" fill="currentColor" aria-hidden="true"><rect x="5" y="5" width="2.5" height="14" rx="1"/><path d="M19 6.2v11.6a.8.8 0 0 1-1.25.66L9.5 12.66a.8.8 0 0 1 0-1.32l8.25-5.8A.8.8 0 0 1 19 6.2z"/></svg></button>
<button type="button" id="v-next" aria-label="Next sentence"><svg viewBox="0 0 24 24" width="18" height="18" fill="currentColor" aria-hidden="true"><rect x="16.5" y="5" width="2.5" height="14" rx="1"/><path d="M5 6.2v11.6a.8.8 0 0 0 1.25.66l8.25-5.8a.8.8 0 0 0 0-1.32L6.25 5.54A.8.8 0 0 0 5 6.2z"/></svg></button>
<div class="v-info"><div id="v-text" class="v-text"></div><div class="v-track"><div id="v-fill"></div></div></div>
<select id="v-voice" class="v-voice" aria-label="Voice" hidden></select>
<button type="button" id="v-stop" aria-label="Stop reading"><svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><path d="M6 6l12 12M18 6 6 18"/></svg></button>
</div>"#;

/// Asks for the page again every 2 s and swaps in what changed, keeping open folds open; reads
/// it aloud when it has **Read aloud**.
const SCRIPT: &str = r#"(() => {
  let tag = '__TAG__';
  const main = document.getElementById('page');
  const status = document.getElementById('status');
  const say = (text) => { status.textContent = text; status.hidden = !text; };
  // The block being read aloud ("" for the title), marked again when the page is swapped.
  let reading = null;
  function mark(scroll) {
    main.querySelectorAll('.reading').forEach((e) => e.classList.remove('reading'));
    const el = reading !== null && main.querySelector('[data-b="' + CSS.escape(reading) + '"]');
    if (!el) return;
    el.classList.add('reading');
    if (scroll) el.scrollIntoView({ block: 'nearest', behavior: 'smooth' });
  }
  async function poll() {
    try {
      const r = await fetch(location.pathname + '?part=1', { cache: 'no-store', headers: { 'If-None-Match': tag } });
      if (r.status === 200) {
        tag = r.headers.get('ETag') || '';
        const v = await r.json();
        const open = [...main.querySelectorAll('details')].map((d) => d.open);
        main.innerHTML = v.html;
        main.querySelectorAll('details').forEach((d, i) => { if (i < open.length) d.open = open[i]; });
        mark(false);
        document.title = v.title;
        say('');
      } else if (r.status === 304) {
        say('');
      } else if (r.status === 410) {
        say('This page isn’t hosted any more.');
        return;
      } else if (r.status === 404) {
        say('This page was removed, or moved out of what’s hosted.');
      }
    } catch (e) {
      say('Can’t reach the computer hosting this page. Trying again…');
    }
    setTimeout(poll, 2000);
  }
  setTimeout(poll, 2000);

  // Read aloud: the computer hosting the page makes each piece's audio in its voice. It plays in
  // one <audio>, unlocked by the tap that starts reading (phones let only a tap start sound).
  const voice = document.getElementById('voice');
  if (!voice) return;
  const src = voice.dataset.src;
  const $ = (id) => document.getElementById(id);
  const startButton = $('v-start'), bar = $('v-bar'), playButton = $('v-play'), info = $('v-text'), fill = $('v-fill'), picker = $('v-voice');
  const PLAY = '<svg viewBox="0 0 24 24" width="18" height="18" fill="currentColor" aria-hidden="true"><path d="M8 5.5v13a1 1 0 0 0 1.5.9l10-6.5a1 1 0 0 0 0-1.7l-10-6.5A1 1 0 0 0 8 5.5z"/></svg>';
  const PAUSE = '<svg viewBox="0 0 24 24" width="18" height="18" fill="currentColor" aria-hidden="true"><rect x="6" y="5" width="4" height="14" rx="1"/><rect x="14" y="5" width="4" height="14" rx="1"/></svg>';
  const audio = new Audio();
  const loads = new Map();
  // session: one reading of one wording (a stop or a changed page ends it); run: one piece.
  let list = null, at = 0, session = 0, run = 0, paused = false, loaded = -1, quiet = null;
  const wait = (ms) => new Promise((ok) => setTimeout(ok, ms));
  const show = (text) => { info.textContent = text; };
  const icon = () => { playButton.innerHTML = paused ? PLAY : PAUSE; playButton.setAttribute('aria-label', paused ? 'Play' : 'Pause'); };
  const halt = (text) => { paused = true; icon(); show(text); };
  const failure = async (r) => (await r.text()) || 'Couldn’t read aloud.';
  function unlock() {
    if (!quiet) {
      const v = new DataView(new ArrayBuffer(46));
      const put = (k, s) => [...s].forEach((c, j) => v.setUint8(k + j, c.charCodeAt(0)));
      put(0, 'RIFF'); v.setUint32(4, 38, true); put(8, 'WAVEfmt '); v.setUint32(16, 16, true);
      v.setUint16(20, 1, true); v.setUint16(22, 1, true); v.setUint32(24, 8000, true); v.setUint32(28, 16000, true);
      v.setUint16(32, 2, true); v.setUint16(34, 16, true); put(36, 'data'); v.setUint32(40, 2, true);
      quiet = URL.createObjectURL(new Blob([v.buffer], { type: 'audio/wav' }));
    }
    audio.onended = null;
    audio.src = quiet;
    audio.play().catch(() => {});
  }
  async function fetchList() {
    const r = await fetch(src, { cache: 'no-store' });
    if (!r.ok) throw new Error(await failure(r));
    const got = await r.json();
    voices(got);
    return got;
  }
  // The host's voices, grouped as in Notes; the one chosen on this device is kept.
  function voices(got) {
    if (picker.options.length || !got.voices.length) return;
    let kept = null;
    try { kept = localStorage.getItem('notes-voice'); } catch (e) {}
    const groups = new Map();
    for (const v of got.voices) {
      if (!groups.has(v.group)) {
        const g = document.createElement('optgroup');
        g.label = v.group;
        groups.set(v.group, g);
        picker.append(g);
      }
      groups.get(v.group).append(new Option(v.label, v.id));
    }
    picker.value = got.voices.some((v) => v.id === kept) ? kept : got.voice;
    picker.hidden = false;
  }
  picker.onchange = () => {
    try { localStorage.setItem('notes-voice', picker.value); } catch (e) {}
    forget([]);
    if (list) play(at);
  };
  function load(i) {
    if (!loads.has(i)) {
      const mine = session, wording = list.tag;
      const p = (async () => {
        for (;;) {
          const voice = picker.value ? '&voice=' + encodeURIComponent(picker.value) : '';
          const r = await fetch(src + '/' + i + '?v=' + wording + voice, { cache: 'no-store' });
          if (mine !== session) throw 'stopped';
          if (r.status === 503) {
            if (i === at) show(await failure(r));
            await wait(2000);
            if (mine !== session) throw 'stopped';
            continue;
          }
          if (r.status === 409) throw 'changed';
          if (!r.ok) throw new Error(await failure(r));
          return URL.createObjectURL(await r.blob());
        }
      })();
      p.catch(() => {});
      loads.set(i, p);
    }
    return loads.get(i);
  }
  function forget(keep) {
    for (const [k, p] of loads) {
      if (!keep.includes(k)) { loads.delete(k); p.then((url) => URL.revokeObjectURL(url), () => {}); }
    }
  }
  async function play(i) {
    const step = ++run;
    audio.pause();
    loaded = -1;
    if (i >= list.blocks.length) return stop();
    at = i;
    reading = list.blocks[i];
    mark(true);
    fill.style.width = (100 * i / list.blocks.length) + '%';
    forget([i, i + 1]);
    show('Reading ' + (i + 1) + ' of ' + list.blocks.length);
    let url;
    try {
      url = await load(i);
    } catch (e) {
      if (step !== run || e === 'stopped') return;
      if (e === 'changed') return reload();
      loads.delete(i);
      return halt(e.message);
    }
    if (step !== run) return;
    if (!picker.options.length) fetchList().catch(() => {});
    if (i + 1 < list.blocks.length) load(i + 1);
    show('Reading ' + (i + 1) + ' of ' + list.blocks.length);
    audio.onended = () => { if (step === run) play(i + 1); };
    audio.src = url;
    loaded = i;
    if (!paused) audio.play().catch(() => halt('Tap play to listen.'));
  }
  // The page's wording changed: on from the same block.
  async function reload() {
    const block = reading, mine = ++session;
    forget([]);
    try {
      list = await fetchList();
    } catch (e) {
      if (mine === session) halt(e.message);
      return;
    }
    if (mine !== session) return;
    const j = list.blocks.indexOf(block);
    play(j < 0 ? Math.min(at, list.blocks.length) : j);
  }
  async function begin() {
    const mine = ++session;
    run++;
    paused = false;
    icon();
    startButton.style.visibility = 'hidden';
    bar.hidden = false;
    fill.style.width = '0';
    show('Getting ready…');
    let got;
    try {
      got = await fetchList();
    } catch (e) {
      if (mine === session) halt(e.message);
      return;
    }
    if (mine !== session) return;
    if (!got.blocks.length) return halt('There’s nothing to read on this page.');
    list = got;
    play(0);
  }
  function stop() {
    session++;
    run++;
    audio.pause();
    audio.onended = null;
    loaded = -1;
    forget([]);
    list = null;
    reading = null;
    mark(false);
    bar.hidden = true;
    startButton.style.visibility = '';
  }
  startButton.onclick = () => { unlock(); begin(); };
  playButton.onclick = () => {
    if (!list) { unlock(); return begin(); }
    paused = !paused;
    icon();
    if (paused) audio.pause();
    else if (loaded === at) audio.play().catch(() => halt('Tap play to listen.'));
    else play(at);
  };
  $('v-prev').onclick = () => { if (list) play(Math.max(0, at - 1)); };
  $('v-next').onclick = () => { if (list) play(at + 1); };
  $('v-stop').onclick = stop;
})();"#;

/// The look of Notes' pages: its fonts, colours and spacing, light or dark as the device is.
const STYLE: &str = "\
:root{color-scheme:light dark;--bg:#fff;--fg:#28282a;--muted:#787774;--faint:#a5a29c;--line:#e9e9e7;--card:#f7f7f5;--link:#2e75cc;\
--c-gray:#787774;--c-brown:#9f6b53;--c-orange:#d9730d;--c-yellow:#cb912f;--c-green:#448361;--c-blue:#337ea9;--c-purple:#9065b0;--c-pink:#c14c8a;--c-red:#d44c47;\
--h-gray:#f1f1ef;--h-brown:#f4eeee;--h-orange:#fbecdd;--h-yellow:#fbf3db;--h-green:#edf3ec;--h-blue:#e7f3f8;--h-purple:#f6f3f9;--h-pink:#faf1f5;--h-red:#fdebec}\
@media (prefers-color-scheme:dark){:root{--bg:#191919;--fg:#dededc;--muted:#9b9b9b;--faint:#6f6f6f;--line:#2f2f2f;--card:#252525;--link:#529cca;\
--c-gray:#9b9b9b;--c-brown:#ba856f;--c-orange:#c77d48;--c-yellow:#ca9849;--c-green:#529e72;--c-blue:#5e87c9;--c-purple:#9d68d3;--c-pink:#d15796;--c-red:#df5452;\
--h-gray:#2f2f2f;--h-brown:#4a3228;--h-orange:#5c3b23;--h-yellow:#564328;--h-green:#243d30;--h-blue:#143a4e;--h-purple:#3c2d49;--h-pink:#4e2c3c;--h-red:#522e2a}}\
*{box-sizing:border-box}html{-webkit-text-size-adjust:100%}[hidden]{display:none!important}\
body{margin:0;background:var(--bg);color:var(--fg);font:16px/1.65 -apple-system,BlinkMacSystemFont,'Segoe UI','Apple SD Gothic Neo','Noto Sans KR','Hiragino Sans','Noto Sans JP',sans-serif;overflow-wrap:break-word}\
main{max-width:740px;margin:0 auto;padding:56px 24px 40px}footer{max-width:740px;margin:0 auto;padding:16px 24px 48px;color:var(--faint);font-size:13px;border-top:1px solid var(--line)}\
#status{position:sticky;top:0;z-index:1;background:var(--card);color:var(--fg);border-bottom:1px solid var(--line);padding:8px 24px;font-size:14px;text-align:center}\
a{color:inherit;text-decoration:underline;text-decoration-color:var(--faint);text-underline-offset:2px}a:hover{text-decoration-color:currentColor}\
.crumbs{font-size:14px;color:var(--muted);margin-bottom:28px}.crumbs a{text-decoration:none}.crumbs a:hover{text-decoration:underline}.crumbs .sep{margin:0 8px;color:var(--faint)}\
.title{font-size:38px;line-height:1.2;margin:0 0 20px;font-weight:700}.title .icon{display:block;font-size:56px;line-height:1.1;margin-bottom:10px}\
.body>*:first-child{margin-top:0}p{margin:4px 0}p.blank{min-height:1.2em}.muted{color:var(--muted)}\
h2{font-size:28px;margin:30px 0 6px;line-height:1.3}h3{font-size:22px;margin:24px 0 4px;line-height:1.3}h4{font-size:18px;margin:18px 0 2px;line-height:1.3}\
ul,ol{margin:4px 0;padding-left:1.6em}li{margin:2px 0}ul.todo{list-style:none;padding-left:.2em}ul.todo li.checked{color:var(--muted);text-decoration:line-through}.box{text-decoration:none;display:inline-block;width:1.5em}\
.children{margin-left:1.6em}blockquote{margin:8px 0;padding:2px 0 2px 16px;border-left:3px solid currentColor}\
details{margin:4px 0}details>summary{cursor:pointer}details.toggle>*:not(summary){margin-left:1.4em}\
code{font:.88em ui-monospace,SFMono-Regular,Menlo,Consolas,monospace;background:var(--card);color:var(--c-red);padding:.15em .35em;border-radius:4px}\
.code{position:relative;margin:10px 0;background:var(--card);border-radius:6px}.code pre{margin:0;padding:16px 18px;overflow-x:auto}.code code{background:none;color:var(--fg);padding:0;font-size:14px;line-height:1.55}\
.code .lang{position:absolute;top:6px;right:10px;font-size:12px;color:var(--faint)}\
hr{border:0;border-top:1px solid var(--line);margin:18px 0}\
.callout{display:flex;gap:12px;margin:10px 0;padding:14px 16px;border-radius:6px;border-left:4px solid var(--accent);background:color-mix(in srgb,var(--accent) 9%,var(--bg))}.callout-emoji{font-size:1.2em;line-height:1.4}.callout-body{flex:1;min-width:0}\
.callout-indigo{--accent:#6366f1}.callout-rose{--accent:#f43f5e}.callout-teal{--accent:#14b8a6}.callout-amber{--accent:#f59e0b}.callout-red{--accent:#ef4444}.callout-slate{--accent:#64748b}.callout-green{--accent:#22c55e}.callout-violet{--accent:#8b5cf6}.callout-blue{--accent:#3b82f6}\
figure{margin:12px 0}figure img{display:block;max-width:100%;height:auto;border-radius:4px}figcaption{font-size:14px;color:var(--muted);margin-top:6px}\
.file a,.subpage a{display:inline-flex;align-items:center;gap:8px;text-decoration:none;padding:3px 6px;margin-left:-6px;border-radius:5px}.file a:hover,.subpage a:hover{background:var(--card)}\
.subpage a{text-decoration:underline;text-decoration-color:var(--line)}.subpage .icon{text-decoration:none}\
.table{overflow-x:auto;margin:10px 0}table{border-collapse:collapse;min-width:50%}th,td{border:1px solid var(--line);padding:6px 10px;text-align:left;vertical-align:top}th{background:var(--card);font-weight:600}\
.equation{margin:12px 0;text-align:center;font-family:'Latin Modern Math','STIX Two Math','Cambria Math',serif;font-size:1.15em}.math{font-family:'Latin Modern Math','STIX Two Math','Cambria Math',serif}\
.quiz{margin:12px 0;padding:14px 16px;border:1px solid var(--line);border-radius:8px}.quiz-kind{font-size:12px;color:var(--muted);text-transform:uppercase;letter-spacing:.04em}.quiz-stem{font-weight:600;margin:4px 0 8px}\
.choices{list-style:none;padding:0}.choices li{padding:6px 10px;margin:4px 0;border:1px solid var(--line);border-radius:6px}details.answer summary{color:var(--link)}\
.page-link{color:var(--fg)}a.page-link{text-decoration-color:var(--muted)}\
.inside{margin-top:36px;border-top:1px solid var(--line);padding-top:12px}.inside h2{font-size:14px;color:var(--muted);font-weight:600;margin:0 0 6px}\
.c-gray{color:var(--c-gray)}.c-brown{color:var(--c-brown)}.c-orange{color:var(--c-orange)}.c-yellow{color:var(--c-yellow)}.c-green{color:var(--c-green)}.c-blue{color:var(--c-blue)}.c-purple{color:var(--c-purple)}.c-pink{color:var(--c-pink)}.c-red{color:var(--c-red)}\
.h-gray{background:var(--h-gray)}.h-brown{background:var(--h-brown)}.h-orange{background:var(--h-orange)}.h-yellow{background:var(--h-yellow)}.h-green{background:var(--h-green)}.h-blue{background:var(--h-blue)}.h-purple{background:var(--h-purple)}.h-pink{background:var(--h-pink)}.h-red{background:var(--h-red)}\
.tools{max-width:740px;margin:0 auto;padding:14px 24px 0;display:flex;justify-content:flex-end}.tools+main{padding-top:28px}\
.v-start{display:inline-flex;align-items:center;gap:7px;font:inherit;font-size:14px;color:var(--muted);background:none;border:0;border-radius:6px;padding:5px 9px;cursor:pointer}.v-start:hover{background:var(--card);color:var(--fg)}\
.v-bar{position:fixed;left:50%;bottom:16px;transform:translateX(-50%);z-index:2;width:min(560px,calc(100% - 24px));display:flex;align-items:center;gap:4px;padding:8px 10px;background:var(--bg);border:1px solid var(--line);border-radius:12px;box-shadow:0 8px 28px rgba(0,0,0,.14)}\
.v-bar button{flex:none;display:inline-flex;align-items:center;justify-content:center;width:34px;height:34px;padding:0;border:0;border-radius:8px;background:none;color:var(--muted);cursor:pointer}.v-bar button:hover{background:var(--card);color:var(--fg)}\
.v-bar .v-main,.v-bar .v-main:hover{width:40px;height:40px;margin-right:4px;border-radius:50%;background:var(--fg);color:var(--bg)}\
.v-info{flex:1;min-width:0;padding:0 8px}.v-voice{flex:none;max-width:112px;font:inherit;font-size:13px;color:var(--fg);background:var(--card);border:0;border-radius:6px;padding:6px 6px;cursor:pointer}.v-text{font-size:13px;line-height:1.35;color:var(--muted);display:-webkit-box;-webkit-box-orient:vertical;-webkit-line-clamp:2;overflow:hidden}\
.v-track{height:3px;margin-top:6px;border-radius:2px;background:var(--line);overflow:hidden}#v-fill{height:100%;width:0;background:var(--fg);transition:width .3s}\
.reading{background:var(--h-blue);border-radius:4px}[data-b]{scroll-margin:24px 0 104px}body.voiced footer{padding-bottom:104px}\
@media (max-width:560px){main{padding:32px 18px 28px}.tools+main{padding-top:20px}.title{font-size:30px}h2{font-size:24px}\
.v-bar{flex-wrap:wrap;row-gap:8px}.v-info{order:9;flex-basis:100%;padding:0 4px 2px}.v-voice,#v-stop{margin-left:auto}.v-voice{max-width:160px}.v-voice:not([hidden])+#v-stop{margin-left:0}}";
