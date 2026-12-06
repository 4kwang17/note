//! Hosting a page on the local network: a listener per page behind a secret link, read in a
//! browser, joined from Notes as a guest who can reach that page and its sub-pages only.

mod common;

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use common::*;
use note_core::api::{Access, AuthResponse, CreatePage, HostedInfo, Id, JoinHosted, Me, Member, Page, PageTree, ServerMsg, ShareRole, SignupRequest};
use note_server::hosted::{self, Hosted, Speech, Spoken, Unspoken, VoiceChoice};

async fn host(server: &Server, owner: &User, page: Id, role: ShareRole) -> Hosted {
    hosted::start(server.state().clone(), page, owner.id(), role, SocketAddr::from(([127, 0, 0, 1], 0))).await.expect("hosting starts")
}

fn base(h: &Hosted) -> String {
    format!("http://{}", h.addr)
}

/// A page from the hosted listener, as a browser gets it.
async fn browse(h: &Hosted, path: &str) -> ApiResult<Download> {
    Api::new(&base(h)).download(path).await
}

fn text(d: &Download) -> String {
    String::from_utf8_lossy(&d.bytes).into_owned()
}

/// Joins from Notes: a client of the hosted listener with the guest's session.
async fn join(h: &Hosted, name: &str) -> (Api, AuthResponse) {
    let auth: AuthResponse = Api::new(&base(h)).post("/api/hosted/join", &JoinHosted { key: h.key().into(), name: name.into() }).await.expect("join");
    (Api::new(&base(h)).with_token(&auth.token), auth)
}

/// The owner's trip: Trip (with Day 1 under it), and a page of theirs beside it.
struct Fixture {
    server: Server,
    owner: User,
    trip: Id,
    day: Id,
    secret: Id,
}

async fn fixture() -> Fixture {
    let server = Server::start().await;
    let owner = server.signup_named("owner@example.com", "Mina").await;
    let trip = owner.page("Trip").await;
    let day = owner.sub_page(trip, "Day 1").await;
    let secret = owner.page("Secret").await;
    Fixture { server, owner, trip, day, secret }
}

#[tokio::test]
async fn a_browser_reads_the_hosted_page_and_nothing_else() {
    let Fixture { server, owner, trip, day, secret } = fixture().await;
    let picture = owner.upload(trip, "map.png", "image/png", PNG).await.expect("upload");
    let hidden = owner.upload(secret, "hidden.png", "image/png", PNG).await.expect("upload");
    let mut live = server.live(&owner).await;
    let doc = live.open(trip).await.expect("open");
    live.edit(&doc, append("Pack <light>")).await;
    live.edit(&doc, append_link("Secret", secret)).await;
    live.edit(&doc, append_image(picture.id, "The map")).await;
    let h = host(&server, &owner, trip, ShareRole::Viewer).await;
    let key = h.key().to_owned();

    // The page, live from memory, with its picture and its page inside.
    let page = eventually("the edits to reach the server", || async {
        let page = browse(&h, &format!("/p/{key}/")).await.expect("the page");
        text(&page).contains("The map").then_some(page)
    })
    .await;
    let html = text(&page);
    assert!(page.content_type.starts_with("text/html"));
    assert!(html.contains("<h1 class=\"title\" data-b=\"\">Trip</h1>"), "{html}");
    assert!(html.contains("Pack &lt;light&gt;"), "{html}");
    assert!(html.contains(&format!("/p/{key}/files/{}", picture.id)));
    assert!(html.contains(&format!("href=\"/p/{key}/{day}\"")), "the page inside is listed");
    assert!(html.contains("<span class=\"page-link\">Secret</span>"), "a link out of the hosted tree stays text");
    assert!(!html.contains(&secret.to_string()));
    assert_eq!(page.headers["referrer-policy"], "no-referrer");
    let csp = page.headers["content-security-policy"].to_str().unwrap().to_owned();
    assert!(csp.contains("script-src 'nonce-") && csp.contains("default-src 'none'"), "{csp}");
    assert!(html.contains("Hosted from Notes by Mina"));
    assert_eq!(h.readers(), 1);

    // A page under it shows the way back up.
    let sub = text(&browse(&h, &format!("/p/{key}/{day}")).await.expect("the page inside"));
    assert!(sub.contains("<h1 class=\"title\" data-b=\"\">Day 1</h1>") && sub.contains(&format!("href=\"/p/{key}/\">Trip</a>")), "{sub}");

    // Its file, but not another page's; no other page; nothing without the key.
    assert_eq!(browse(&h, &format!("/p/{key}/files/{}", picture.id)).await.expect("the picture").bytes, PNG);
    assert_eq!(expect_status(browse(&h, &format!("/p/{key}/files/{}", hidden.id)).await, StatusCode::NOT_FOUND), "");
    expect_status(browse(&h, &format!("/p/{key}/{secret}")).await, StatusCode::NOT_FOUND);
    expect_status(browse(&h, "/p/not-the-key/").await, StatusCode::GONE);
    expect_status(browse(&h, &format!("/p/not-the-key/files/{}", picture.id)).await, StatusCode::GONE);
    let home = text(&browse(&h, "/").await.expect("the bare address"));
    assert!(!home.contains("Trip"), "the bare address doesn't say what's hosted");
    // The server's own routes aren't open to a browser either.
    expect_status(browse(&h, &format!("/api/pages/{trip}")).await, StatusCode::UNAUTHORIZED);
    live.close().await;
    h.stop().await;
}

/// A stand-in for Notes' voices: each block's text (if any) is a piece; its "audio" names the voice and
/// the words. Getting ready when first asked.
#[derive(Default)]
struct Voices {
    ready: AtomicBool,
}

impl Speech for Voices {
    fn start(&self) {}

    fn voices(&self) -> (Vec<VoiceChoice>, String) {
        let voice = |id: &str| VoiceChoice { id: id.into(), label: id.into(), group: "Blue Archive".into() };
        (vec![voice("arona"), voice("plana")], "arona".into())
    }

    fn pieces(&self, _title: &str, blocks: &[note_core::doc::Block]) -> Vec<Spoken> {
        blocks.iter().filter(|b| !b.text.is_empty()).map(|b| Spoken { block: b.id.clone(), text: b.text.as_str().into(), lang: "en".into() }).collect()
    }

    fn audio(&self, piece: Spoken, voice: Option<String>) -> futures_util::future::BoxFuture<'static, Result<Vec<u8>, Unspoken>> {
        let ready = self.ready.swap(true, Ordering::SeqCst);
        Box::pin(async move { if ready { Ok(format!("{}: {}", voice.as_deref().unwrap_or("arona"), piece.text).into_bytes()) } else { Err(Unspoken::Starting) } })
    }
}

#[tokio::test]
async fn a_browser_reads_the_page_aloud_with_the_hosts_voices() {
    let Fixture { server, owner, trip, .. } = fixture().await;
    let mut live = server.live(&owner).await;
    let doc = live.open(trip).await.expect("open");
    live.edit(&doc, append("Bring a raincoat")).await;
    let h = host(&server, &owner, trip, ShareRole::Viewer).await;
    let key = h.key().to_owned();
    let speech = format!("/p/{key}/speech/{trip}");
    assert!(!text(&browse(&h, &format!("/p/{key}/")).await.expect("the page")).contains("id=\"v-start\""), "no voices, no Read aloud");
    expect_status(browse(&h, &speech).await, StatusCode::NOT_FOUND);

    h.read_aloud(Arc::new(Voices::default()));
    let page = eventually("the edit to reach the server", || async {
        let page = text(&browse(&h, &format!("/p/{key}/")).await.expect("the page"));
        page.contains("Bring a raincoat").then_some(page)
    })
    .await;
    assert!(page.contains("id=\"v-start\"") && page.contains(&format!("data-src=\"{speech}\"")), "{page}");
    let csp = browse(&h, &format!("/p/{key}/")).await.unwrap().headers["content-security-policy"].to_str().unwrap().to_owned();
    assert!(csp.contains("media-src blob:"), "{csp}");

    let audio = |n: usize, tag: &str, voice: &str| {
        let path = format!("{speech}/{n}?v={tag}&voice={voice}");
        let h = &h;
        async move { browse(h, &path).await }
    };
    expect_status(audio(0, "old", "arona").await, StatusCode::CONFLICT);
    let list: serde_json::Value = serde_json::from_slice(&browse(&h, &speech).await.expect("the pieces").bytes).unwrap();
    let blocks = list["blocks"].as_array().unwrap();
    let raincoat = blocks.iter().position(|b| page.contains(&format!("data-b=\"{}\"", b.as_str().unwrap()))).expect("each piece names a block on the page");
    let tag = list["tag"].as_str().unwrap();
    assert_eq!((list["voice"].as_str(), list["voices"].as_array().map(Vec::len)), (Some("arona"), Some(2)));

    // While the voices get ready the browser is told to ask again; then the reader's choice of
    // voice reads.
    let starting = reqwest::get(format!("{}{speech}/{raincoat}?v={tag}", base(&h))).await.unwrap();
    assert_eq!((starting.status(), starting.headers()["retry-after"].to_str().unwrap()), (StatusCode::SERVICE_UNAVAILABLE, "2"));
    let wav = audio(raincoat, tag, "plana").await.expect("the audio");
    assert_eq!((wav.content_type.as_str(), String::from_utf8_lossy(&wav.bytes).as_ref()), ("audio/wav", "plana: Bring a raincoat"));
    // The page changed since it was listed: the browser lists it again.
    live.edit(&doc, append("And boots")).await;
    eventually("the edit to reach the server", || async { matches!(audio(raincoat, tag, "arona").await, Err((StatusCode::CONFLICT, _))).then_some(()) }).await;
    expect_status(browse(&h, &format!("/p/not-the-key/speech/{trip}")).await, StatusCode::GONE);
    live.close().await;
    h.stop().await;
}

#[tokio::test]
async fn the_browser_page_follows_edits() {
    let Fixture { server, owner, trip, .. } = fixture().await;
    let h = host(&server, &owner, trip, ShareRole::Viewer).await;
    let path = format!("/p/{}/?part=1", h.key());
    let first = browse(&h, &path).await.expect("the part");
    let tag = first.headers["etag"].to_str().unwrap().to_owned();
    let unchanged = reqwest::Client::new().get(format!("{}{path}", base(&h))).header("If-None-Match", &tag).send().await.unwrap();
    assert_eq!(unchanged.status(), StatusCode::NOT_MODIFIED);

    let mut live = server.live(&owner).await;
    let doc = live.open(trip).await.expect("open");
    live.edit(&doc, append("Bring a raincoat")).await;
    let changed = reqwest::Client::new().get(format!("{}{path}", base(&h))).header("If-None-Match", &tag).send().await.unwrap();
    assert_eq!(changed.status(), StatusCode::OK, "an edit shows before it's saved");
    let part: serde_json::Value = changed.json().await.unwrap();
    assert_eq!(part["title"], "Trip");
    assert!(part["html"].as_str().unwrap().contains("Bring a raincoat"));

    // Trashed: the page is gone from the link.
    owner.trash(trip).await.expect("trash");
    expect_status(browse(&h, &path).await, StatusCode::NOT_FOUND);
    live.close().await;
    h.stop().await;
}

#[tokio::test]
async fn only_the_owner_hosts_and_a_guest_from_notes_reaches_only_the_hosted_tree() {
    let Fixture { server, owner, trip, day, secret } = fixture().await;
    let h = host(&server, &owner, trip, ShareRole::Viewer).await;

    let info: HostedInfo = Api::new(&base(&h)).get(&format!("/api/hosted?key={}", h.key())).await.expect("info");
    assert_eq!(info, HostedInfo { title: "Trip".into(), icon: None, host: "Mina".into(), can_edit: false });
    expect_status(Api::new(&base(&h)).get::<HostedInfo>("/api/hosted?key=wrong").await, StatusCode::NOT_FOUND);
    expect_status(Api::new(&base(&h)).post::<AuthResponse>("/api/hosted/join", &JoinHosted { key: "wrong".into(), name: "Jun".into() }).await, StatusCode::NOT_FOUND);

    let (guest, auth) = join(&h, "  Jun ").await;
    assert_eq!(auth.user.name, "Jun");
    assert_eq!(h.guests(), vec!["Jun".to_owned()]);
    let me: Me = guest.get("/api/me").await.expect("me");
    let ws = me.workspaces.first().expect("the hosted page as a workspace").id;
    assert_eq!(me.workspaces[0].name, "Trip");
    let tree: PageTree = guest.get(&format!("/api/workspaces/{ws}/pages")).await.expect("tree");
    let mut ids: Vec<Id> = tree.pages.iter().map(|p| p.id).collect();
    ids.sort();
    let mut want = vec![trip, day];
    want.sort();
    assert_eq!(ids, want, "the hosted page and its sub-page, nothing else");
    assert!(tree.pages.iter().all(|p| p.access == Access::View));
    assert_eq!(tree.shares.len(), 1, "it shows as shared with them");
    let members: Vec<Member> = guest.get(&format!("/api/workspaces/{ws}/members")).await.expect("members");
    assert!(members.is_empty());

    // Pages: theirs to read; the owner's other pages unknown.
    let _: note_core::api::PageDetail = guest.get(&format!("/api/pages/{day}")).await.expect("the sub-page");
    expect_status(guest.get::<serde_json::Value>(&format!("/api/pages/{secret}")).await, StatusCode::NOT_FOUND);
    // Routes guests have no use for are closed, whatever the access rules would say.
    for path in ["/api/workspaces".to_owned(), format!("/api/pages/{trip}/shares"), format!("/api/export?scope=page&page={trip}"), format!("/api/workspaces/{ws}/events"), format!("/api/workspaces/{ws}/search?q=Trip")] {
        expect_status(guest.get::<serde_json::Value>(&path).await, StatusCode::NOT_FOUND);
    }
    expect_status(guest.delete::<()>(&format!("/api/pages/{day}")).await, StatusCode::NOT_FOUND);
    // A viewer can't add pages.
    let sub = CreatePage { workspace_id: ws, parent_id: Some(trip), title: "Mine".into(), ..Default::default() };
    expect_status(guest.post::<Page>("/api/pages", &sub).await, StatusCode::FORBIDDEN);

    // The owner's own session isn't let in here.
    expect_status(Api::new(&base(&h)).with_token(&owner.token).get::<Me>("/api/me").await, StatusCode::UNAUTHORIZED);
    expect_status(Api::new(&base(&h)).with_token(&owner.token).get::<serde_json::Value>(&format!("/api/pages/{secret}")).await, StatusCode::UNAUTHORIZED);

    // Live: the page opens read-only; the other page doesn't open.
    let mut live = Live::connect(&base(&h), &auth.token).await;
    let mut doc = LiveDoc::new(trip);
    assert_eq!(live.subscribe(&mut doc).await, Ok(Access::View));
    assert!(live.open(secret).await.is_err());
    live.close().await;
    h.stop().await;

    // Only the page's owner hosts it, not an editor it's shared with.
    let friend = server.signup("friend@example.com").await;
    owner.share(trip, friend.email(), ShareRole::Editor).await;
    let res = hosted::start(server.state().clone(), trip, friend.id(), ShareRole::Viewer, SocketAddr::from(([127, 0, 0, 1], 0))).await;
    assert!(res.is_err(), "an editor can't host someone else's page");
}

#[tokio::test]
async fn the_host_lets_guests_edit_and_their_pages_stay() {
    let Fixture { server, owner, trip, .. } = fixture().await;
    let h = host(&server, &owner, trip, ShareRole::Viewer).await;
    let (guest, auth) = join(&h, "Jun").await;
    let mut live = Live::connect(&base(&h), &auth.token).await;
    let mut doc = LiveDoc::new(trip);
    assert_eq!(live.subscribe(&mut doc).await, Ok(Access::View));

    h.set_role(ShareRole::Editor).await.expect("role");
    live.wait_for("access to change", |m| matches!(m, ServerMsg::AccessChanged { access: Access::Edit, .. }).then_some(())).await;
    let info: HostedInfo = Api::new(&base(&h)).get(&format!("/api/hosted?key={}", h.key())).await.expect("info");
    assert!(info.can_edit);
    live.edit(&doc, append("From Jun")).await;
    eventually("the guest's edit to reach the owner", || async { server.body(&owner, trip).await.texts().iter().any(|t| t == "From Jun").then_some(()) }).await;

    // A page inside, but not one at the top of the workspace.
    let me: Me = guest.get("/api/me").await.expect("me");
    let ws = me.workspaces[0].id;
    let made: Page = guest.post("/api/pages", &CreatePage { workspace_id: ws, parent_id: Some(trip), title: "Jun's list".into(), ..Default::default() }).await.expect("a page inside");
    let top = CreatePage { workspace_id: ws, parent_id: None, title: "Loose".into(), ..Default::default() };
    assert!(guest.post::<Page>("/api/pages", &top).await.is_err());
    // Moving it out of the hosted tree isn't allowed.
    assert!(guest.post::<Page>(&format!("/api/pages/{}/move", made.id), &note_core::api::MovePage { parent_id: None, position: "a0".into() }).await.is_err());

    // Stopping removes the guest; what they made is the owner's.
    h.stop().await;
    assert!(live.closed_within(WAIT).await, "the guest's live channel ends");
    let users: i64 = server.sql_value("SELECT count(*) FROM users WHERE email LIKE '%@hosted.invalid'", []);
    let shares: i64 = server.sql_value("SELECT count(*) FROM page_shares", []);
    assert_eq!((users, shares), (0, 0));
    let creator: Option<String> = server.sql_value("SELECT created_by FROM pages WHERE id = ?", [made.id.to_string()]);
    assert_eq!(creator, None);
    assert!(owner.tree_ids(owner.ws).await.contains(&made.id));
}

#[tokio::test]
async fn hosted_pages_are_kept_apart_and_a_stopped_link_opens_nothing() {
    let Fixture { server, owner, trip, secret, .. } = fixture().await;
    let a = host(&server, &owner, trip, ShareRole::Editor).await;
    let b = host(&server, &owner, secret, ShareRole::Editor).await;
    assert_ne!(a.addr.port(), b.addr.port());
    assert_ne!(a.key(), b.key());
    let (guest_a, auth_a) = join(&a, "Jun").await;
    let (guest_b, _) = join(&b, "Sora").await;
    // A guest of one is nobody at the other, even for a page the other hosts.
    let other = Api::new(&base(&b)).with_token(&auth_a.token);
    expect_status(other.get::<Me>("/api/me").await, StatusCode::UNAUTHORIZED);
    expect_status(other.get::<serde_json::Value>(&format!("/api/pages/{secret}")).await, StatusCode::UNAUTHORIZED);
    expect_status(guest_a.get::<serde_json::Value>(&format!("/api/pages/{secret}")).await, StatusCode::NOT_FOUND);
    expect_status(guest_b.get::<serde_json::Value>(&format!("/api/pages/{trip}")).await, StatusCode::NOT_FOUND);
    // Each link opens its own page.
    expect_status(browse(&b, &format!("/p/{}/", a.key())).await, StatusCode::GONE);
    let (key_a, addr_a) = (a.key().to_owned(), a.addr);
    a.stop().await;
    // Stopping one leaves the other's guests.
    let me: Me = guest_b.get("/api/me").await.expect("b still hosted");
    assert_eq!(me.workspaces[0].name, "Secret");
    // During the moment the stopped one's listener stays: the session ended, the link is gone.
    expect_status(guest_a.get::<Me>("/api/me").await, StatusCode::UNAUTHORIZED);
    let api = Api::new(&format!("http://{addr_a}"));
    expect_status(api.download(&format!("/p/{key_a}/")).await, StatusCode::GONE);
    expect_status(api.post::<AuthResponse>("/api/hosted/join", &JoinHosted { key: key_a, name: "Late".into() }).await, StatusCode::NOT_FOUND);
    b.stop().await;
}

#[tokio::test]
async fn guests_left_behind_go_when_the_server_opens_again() {
    let Fixture { mut server, owner, trip, .. } = fixture().await;
    let h = host(&server, &owner, trip, ShareRole::Editor).await;
    let _ = join(&h, "Jun").await;
    // The app ended without stopping (the listener goes with the hosted page).
    drop(h);
    server.restart().await;
    let users: i64 = server.sql_value("SELECT count(*) FROM users WHERE email LIKE '%@hosted.invalid'", []);
    let shares: i64 = server.sql_value("SELECT count(*) FROM page_shares", []);
    assert_eq!((users, shares), (0, 0));
    // And nobody can make an account that looks like a guest's.
    let req = SignupRequest { email: "guest-x@hosted.invalid".into(), password: PASSWORD.into(), name: String::new() };
    expect_status(Api::new(&server.base).post::<AuthResponse>("/api/auth/signup", &req).await, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_vault_page_edited_by_a_guest_is_written_to_its_file() {
    let dir = tempfile::tempdir().expect("temp dir");
    let vault = dir.path().join("Vault");
    std::fs::create_dir_all(&vault).unwrap();
    std::fs::write(vault.join("Trip.md"), "Pack light\n").unwrap();
    std::fs::write(vault.join("Diary.md"), "Not for guests\n").unwrap();
    let server = note_server::embedded::start(note_server::Config::for_vault(&vault, dir.path().join("cache"))).await.expect("the vault opens");
    let st = server.state.clone();
    let owner = st.vault.as_ref().expect("a vault").user();
    let trip: Id = st.db.conn().unwrap().query_row("SELECT id FROM pages WHERE title = 'Trip'", [], |r| r.get::<_, String>(0)).unwrap().parse().unwrap();
    let h = hosted::start(st.clone(), trip, owner, ShareRole::Editor, SocketAddr::from(([127, 0, 0, 1], 0))).await.expect("hosting starts");

    let html = text(&browse(&h, &format!("/p/{}/", h.key())).await.expect("the page"));
    assert!(html.contains("Pack light") && !html.contains("Diary") && !html.contains("Not for guests"), "{html}");
    let (guest, auth) = join(&h, "Jun").await;
    let me: Me = guest.get("/api/me").await.expect("me");
    let tree: PageTree = guest.get(&format!("/api/workspaces/{}/pages", me.workspaces[0].id)).await.expect("tree");
    assert_eq!(tree.pages.iter().map(|p| p.title.as_str()).collect::<Vec<_>>(), vec!["Trip"]);
    let mut live = Live::connect(&base(&h), &auth.token).await;
    let doc = live.open(trip).await.expect("open");
    live.edit(&doc, append("From Jun")).await;
    eventually("the edit to reach the vault's file", || {
        let st = st.clone();
        let file = vault.join("Trip.md");
        async move {
            note_server::vault::sync_now(&st).await.ok()?;
            std::fs::read_to_string(&file).ok().filter(|t| t.contains("From Jun")).map(|_| ())
        }
    })
    .await;
    live.close().await;
    h.stop().await;
    server.stop().await;
    // Guests leave no trace in the vault's files, sidecars included.
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() { walk(&path, out) } else { out.push(path) }
        }
    }
    let mut files = Vec::new();
    walk(&vault, &mut files);
    for file in files {
        let text = String::from_utf8_lossy(&std::fs::read(&file).unwrap()).into_owned();
        assert!(!text.contains("hosted.invalid"), "{} mentions a guest", file.display());
    }
}
