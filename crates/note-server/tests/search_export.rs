//! Search (titles, bodies, Korean, visibility, snippets), uploaded files (limits, types,
//! access) and export (a page as Markdown, trees and workspaces as zips).

mod common;

use std::collections::BTreeMap;
use std::io::Read;
use std::time::Duration;

use common::*;
use note_core::api::{
    Asset, CalendarEvent, EventColor, EventInput, HealthData, HealthEntry, HealthInput, Id, Intensity, MealData, MealType, Role, ShareRole,
    SleepData, UpdatePage, WorkoutData,
};

/// A word no other page contains.
fn word() -> String {
    format!("w{}", &Id::new_v4().simple().to_string()[..10])
}

/// A page with a title and body text, saved and indexed.
async fn page_with(server: &Server, user: &User, ws: Id, title: &str, body: &[&str]) -> Id {
    let page = user.create_page(ws, None, title).await.id;
    if !body.is_empty() {
        write_body(server, user, page, body).await;
    }
    page
}

#[tokio::test(flavor = "multi_thread")]
async fn search_finds_titles_and_bodies_title_hits_first_with_snippets() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let ws = owner.ws;
    let w = word();
    let body_hit = page_with(&server, &owner, ws, "Notes", &[&format!("we discussed {w} today")]).await;
    let title_hit = page_with(&server, &owner, ws, &format!("Plan {w}"), &["nothing relevant here"]).await;
    page_with(&server, &owner, ws, "Unrelated", &["other words"]).await;

    let hits = owner.search(ws, &w).await.unwrap();
    assert_eq!(hits.iter().map(|h| h.id).collect::<Vec<_>>(), vec![title_hit, body_hit]);
    assert_eq!(hits[0].title, format!("Plan {w}"));
    assert_eq!(hits[0].workspace_id, ws);
    // Any case, any part of a word (three letters or more use the index, shorter a scan).
    assert_eq!(owner.search_ids(ws, &w.to_uppercase()).await.len(), 2);
    assert_eq!(owner.search_ids(ws, &w[2..8]).await.len(), 2);
    assert_eq!(owner.search_ids(ws, "discuss").await, vec![body_hit]);

    // Snippets show the text around the first hit, marked.
    let w = word();
    page_with(&server, &owner, ws, "Snippet", &[&format!("alpha beta gamma {w} delta epsilon")]).await;
    let hit = owner.search(ws, &w).await.unwrap().remove(0);
    let text: String = hit.snippet.iter().map(|p| p.text.as_str()).collect();
    assert_eq!(text, format!("alpha beta gamma {w} delta epsilon"));
    let marked: Vec<&str> = hit.snippet.iter().filter(|p| p.hit).map(|p| p.text.as_str()).collect();
    assert_eq!(marked, vec![w.as_str()]);

    // In a long body: a window around the first hit, every hit in it marked.
    let prefix = word();
    let long = format!("start {}{prefix}suffix end {prefix}", "x ".repeat(100));
    page_with(&server, &owner, ws, "Partial", &[&long]).await;
    let hit = owner.search(ws, &prefix).await.unwrap().remove(0);
    let text: String = hit.snippet.iter().map(|p| p.text.as_str()).collect();
    assert!(text.starts_with('…'), "{text}");
    assert!(text.contains(&format!("{prefix}suffix")), "{text}");
    assert!(text.chars().count() <= 122, "{} chars: {text}", text.chars().count());
    let marked: Vec<&str> = hit.snippet.iter().filter(|p| p.hit).map(|p| p.text.as_str()).collect();
    assert_eq!(marked, vec![prefix.as_str(), prefix.as_str()]);
    // A title-only hit has no body to show.
    let title_only = word();
    owner.create_page(ws, None, &title_only).await;
    assert!(owner.search(ws, &title_only).await.unwrap()[0].snippet.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn search_matches_korean_substrings_every_term_and_quoted_phrases() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let ws = owner.ws;
    let minutes = page_with(&server, &owner, ws, "Minutes", &["회의록 정리"]).await;
    let weekly = page_with(&server, &owner, ws, "주간 회의", &[]).await;
    let other = page_with(&server, &owner, ws, "회사 소식", &["오늘은 운동을 했다"]).await;

    let mut both = owner.search_ids(ws, "회의").await;
    both.sort();
    let mut expected = vec![minutes, weekly];
    expected.sort();
    assert_eq!(both, expected);
    assert_eq!(owner.search_ids(ws, "회의록").await, vec![minutes]);
    assert_eq!(owner.search_ids(ws, "정리").await, vec![minutes]);
    assert_eq!(owner.search_ids(ws, "운동").await, vec![other]);
    assert_eq!(owner.search_ids(ws, "회").await.len(), 3);
    // Several terms must all match (in the title or the body).
    assert_eq!(owner.search_ids(ws, "주간 회의").await, vec![weekly]);
    assert_eq!(owner.search_ids(ws, "Minutes 정리").await, vec![minutes]);
    assert!(owner.search_ids(ws, "주간 정리").await.is_empty());
    // Snippets mark Korean hits too.
    let hits = owner.search(ws, "운동").await.unwrap();
    let marked: Vec<&str> = hits[0].snippet.iter().filter(|p| p.hit).map(|p| p.text.as_str()).collect();
    assert_eq!(marked, vec!["운동"]);

    // Quotes keep phrases.
    let both = page_with(&server, &owner, ws, "First", &["alpha beta gamma"]).await;
    let alpha = page_with(&server, &owner, ws, "Second", &["alpha only"]).await;
    let beta = page_with(&server, &owner, ws, "Third", &["gamma beta"]).await;

    assert_eq!(owner.search_ids(ws, "alpha beta").await, vec![both]);
    assert_eq!(owner.search_ids(ws, "beta   alpha").await, vec![both]);
    assert_eq!(owner.search_ids(ws, "\"alpha beta\"").await, vec![both]);
    assert!(owner.search_ids(ws, "\"beta alpha\"").await.is_empty());
    let mut ids = owner.search_ids(ws, "ALPHA").await;
    ids.sort();
    let mut expected = vec![both, alpha];
    expected.sort();
    assert_eq!(ids, expected);
    assert_eq!(owner.search_ids(ws, "gamma be").await.len(), 2);
    assert!(owner.search_ids(ws, "gamma beta delta").await.is_empty());
    assert_eq!(owner.search_ids(ws, "\"gamma beta\"").await, vec![beta]);
}

#[tokio::test(flavor = "multi_thread")]
async fn search_finds_my_pages_and_pages_shared_with_me_only() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let member = server.signup("member@example.com").await;
    let viewer = server.signup("viewer@example.com").await;
    let outsider = server.signup("outsider@example.com").await;
    server.add_member(&owner, owner.ws, &member, Role::Editor).await;
    let needle = word();
    let shared = page_with(&server, &owner, owner.ws, "Shared", &[&format!("a {needle} here")]).await;
    let private = page_with(&server, &owner, owner.ws, "Private", &[&format!("private {needle}")]).await;
    let members = page_with(&server, &member, owner.ws, "Member private", &[&format!("member {needle}")]).await;
    let elsewhere = page_with(&server, &member, member.ws, "Member elsewhere", &[&format!("elsewhere {needle}")]).await;
    owner.share(shared, viewer.email(), ShareRole::Viewer).await;
    // The viewer's own sub-page under the shared one (they can edit there through another share).
    owner.share(shared, viewer.email(), ShareRole::Editor).await;
    let viewers = viewer.create_page(owner.ws, Some(shared), &format!("Viewer's {needle}")).await.id;

    let mut ids = owner.search_ids(owner.ws, &needle).await;
    ids.sort();
    let mut expected = vec![shared, private, viewers];
    expected.sort();
    assert_eq!(ids, expected);
    assert_eq!(member.search_ids(owner.ws, &needle).await, vec![members]);
    // My own pages in other workspaces aren't "shared with me".
    assert_eq!(member.search_ids(member.ws, &needle).await, vec![elsewhere]);
    // Shared pages show up in the invitee's own workspace's search.
    let mut ids = viewer.search_ids(viewer.ws, &needle).await;
    ids.sort();
    let mut expected = vec![shared, viewers];
    expected.sort();
    assert_eq!(ids, expected);
    assert!(viewer.search_ids(viewer.ws, "").await.contains(&shared));
    expect_status(viewer.search(owner.ws, &needle).await, StatusCode::NOT_FOUND);
    assert!(outsider.search_ids(outsider.ws, &needle).await.is_empty());
    expect_status(outsider.search(owner.ws, &needle).await, StatusCode::NOT_FOUND);

    // Losing the share loses the hits.
    owner.unshare(shared, viewer.email()).await.unwrap();
    assert!(!viewer.search_ids(viewer.ws, &needle).await.contains(&shared));
    assert!(!viewer.search_ids(viewer.ws, "").await.contains(&shared));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_empty_query_lists_recent_pages() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let ws = owner.workspace("Recent").await;
    let first = owner.create_page(ws, None, "First").await.id;
    let second = owner.create_page(ws, None, "Second").await.id;
    let third = owner.create_page(ws, None, "Third").await.id;
    let gone = owner.create_page(ws, None, "Gone").await.id;
    owner.trash(gone).await.unwrap();
    for (page, title) in [(first, "First!"), (third, "Third!"), (second, "Second!")] {
        tokio::time::sleep(Duration::from_millis(5)).await;
        owner.rename(page, title).await.unwrap();
    }
    for q in ["", "   ", "\"\""] {
        let hits = owner.search(ws, q).await.unwrap();
        assert_eq!(hits.iter().map(|h| h.id).collect::<Vec<_>>(), vec![second, third, first], "query {q:?}");
        assert!(hits.iter().all(|h| h.snippet.is_empty()));
    }
}

// ---------------------------------------------------------------------------
// Files
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn files_follow_the_page_and_its_editors_replace_them() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let editor = server.signup("editor@example.com").await;
    let viewer = server.signup("viewer@example.com").await;
    let member = server.signup("member@example.com").await;
    let outsider = server.signup("outsider@example.com").await;
    server.add_member(&owner, owner.ws, &member, Role::Editor).await;
    let page = owner.page("Assets").await;
    owner.share(page, editor.email(), ShareRole::Editor).await;
    owner.share(page, viewer.email(), ShareRole::Viewer).await;

    // An image is recognised by its bytes, whatever it was declared as.
    let pic: Asset = editor.upload(page, "pic.png", "application/octet-stream", PNG).await.unwrap();
    assert_eq!((pic.page_id, pic.file_name.as_str(), pic.mime.as_str(), pic.size), (Some(page), "pic.png", "image/png", PNG.len() as u64));
    assert!(server.path(&format!("assets/{}/{page}/{}-pic.png", owner.ws, pic.id)).exists());

    let file = viewer.api.download(&format!("/api/assets/{}", pic.id)).await.unwrap();
    assert_eq!(file.bytes, PNG);
    assert_eq!(file.content_type, "image/png");
    assert!(file.disposition.starts_with("inline; filename=\"pic.png\""), "{}", file.disposition);
    assert_eq!(file.headers.get("x-content-type-options").unwrap(), "nosniff");
    for user in [&member, &outsider] {
        expect_status(user.api.download(&format!("/api/assets/{}", pic.id)).await, StatusCode::NOT_FOUND);
    }
    expect_status(server.api().download(&format!("/api/assets/{}", pic.id)).await, StatusCode::UNAUTHORIZED);
    expect_status(viewer.api.download(&format!("/api/assets/{}", Id::new_v4())).await, StatusCode::NOT_FOUND);

    // Uploading needs edit access.
    expect_status(viewer.upload(page, "nope.png", "image/png", PNG).await, StatusCode::FORBIDDEN);
    expect_status(member.upload(page, "nope.png", "image/png", PNG).await, StatusCode::NOT_FOUND);
    expect_status(outsider.upload(page, "nope.png", "image/png", PNG).await, StatusCode::NOT_FOUND);
    let stored: i64 = server.sql_value("SELECT count(*) FROM assets WHERE file_name = 'nope.png'", []);
    assert_eq!(stored, 0);

    // Anything that isn't a known image is stored as plain bytes and downloaded as a file.
    let text = owner.upload(page, "note.txt", "text/html", b"<b>hello</b>").await.unwrap();
    assert_eq!(text.mime, "application/octet-stream");
    let file = editor.api.download(&format!("/api/assets/{}", text.id)).await.unwrap();
    assert_eq!(file.content_type, "application/octet-stream");
    assert!(file.disposition.starts_with("attachment;"), "{}", file.disposition);
    let unicode = owner.upload(page, "사진 1.png", "image/png", PNG).await.unwrap();
    let file = owner.api.download(&format!("/api/assets/{}", unicode.id)).await.unwrap();
    assert!(file.disposition.contains("filename*=UTF-8''%EC%82%AC%EC%A7%84%201.png"), "{}", file.disposition);

    // A file saved in another program comes back from the app: same id and name, the new
    // contents. Only editors of the page may, and the upload rules hold (the stored name
    // decides, and the size limit).
    let pdf = owner.upload(page, "paper.pdf", "application/pdf", b"%PDF-1.7 first").await.unwrap();
    let path = format!("/api/assets/{}", pdf.id);
    let saved: Asset = editor.api.replace(&path, "paper.pdf", "application/pdf", b"%PDF-1.7 with notes".to_vec()).await.unwrap();
    assert_eq!((saved.id, saved.file_name.as_str(), saved.size), (pdf.id, "paper.pdf", 19));
    let got = owner.api.download(&path).await.unwrap();
    assert_eq!(got.bytes, b"%PDF-1.7 with notes");
    assert!(got.disposition.contains("paper.pdf"));
    expect_status(viewer.api.replace::<Asset>(&path, "paper.pdf", "application/pdf", b"x".to_vec()).await, StatusCode::FORBIDDEN);
    expect_status(outsider.api.replace::<Asset>(&path, "paper.pdf", "application/pdf", b"x".to_vec()).await, StatusCode::NOT_FOUND);
    expect_status(owner.api.replace::<Asset>(&path, "paper.pdf", "image/svg+xml", b"<svg/>".to_vec()).await, StatusCode::BAD_REQUEST);
    let big = vec![0u8; note_core::api::MAX_UPLOAD_BYTES as usize + 1];
    expect_status(owner.api.replace::<Asset>(&path, "paper.pdf", "application/pdf", big).await, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(owner.api.download(&path).await.unwrap().bytes, b"%PDF-1.7 with notes");

    // Access follows the page: unshared, the file is gone for the viewer.
    owner.unshare(page, viewer.email()).await.unwrap();
    expect_status(viewer.api.download(&format!("/api/assets/{}", pic.id)).await, StatusCode::NOT_FOUND);
    // Trashed pages keep their files.
    owner.trash(page).await.unwrap();
    assert_eq!(editor.api.download(&format!("/api/assets/{}", pic.id)).await.unwrap().bytes, PNG);
}

#[tokio::test(flavor = "multi_thread")]
async fn uploads_have_a_size_limit_refuse_risky_types_and_stay_in_their_page_folder() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let page = owner.page("Uploads").await;

    let max = 10 * 1024 * 1024;
    let ok = owner.upload(page, "big.bin", "application/octet-stream", &vec![7u8; max]).await.unwrap();
    assert_eq!(ok.size, max as u64);
    let message = expect_status(owner.upload(page, "bigger.bin", "application/octet-stream", &vec![7u8; max + 1]).await, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(message, "File is larger than 10 MB");
    let message = expect_status(owner.upload(page, "huge.bin", "application/octet-stream", &vec![7u8; 12 * 1024 * 1024]).await, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(message, "File is larger than 10 MB");

    for (name, mime) in [
        ("evil.html", "text/html"),
        ("evil.HTM", "application/octet-stream"),
        ("evil.html.", "text/plain"),
        ("x.svg", "application/octet-stream"),
        ("pic.png", "image/svg+xml"),
        ("x.bmp", "image/bmp"),
        ("run.exe", "application/octet-stream"),
        ("script.js", "text/javascript"),
        ("go.sh", "text/plain"),
        ("do.bat", "text/plain"),
    ] {
        let message = expect_status(owner.upload(page, name, mime, b"content").await, StatusCode::BAD_REQUEST);
        assert!(message.contains("not allowed") || message.contains("Unsupported"), "{name}: {message}");
    }
    // A form without the file.
    let form = reqwest::multipart::Form::new().text("other", "value");
    let res = reqwest::Client::new().post(format!("{}/api/pages/{page}/assets", server.base)).bearer_auth(&owner.token).multipart(form).send().await.unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);

    let stored: i64 = server.sql_value("SELECT count(*) FROM assets", []);
    assert_eq!(stored, 1);
    let files = std::fs::read_dir(server.path(&format!("assets/{}/{page}", owner.ws))).unwrap().count();
    assert_eq!(files, 1);

    // Odd file names stay in the page folder, and are exported and removed with it.
    let page = owner.page("Odd names").await;
    let folder = server.path(&format!("assets/{}/{page}", owner.ws));

    // Path tricks are stripped from the stored name.
    let sneaky = owner.upload(page, "../../../escape.txt", "text/plain", b"sneaky").await.unwrap();
    assert!(folder.join(format!("{}-escape.txt", sneaky.id)).exists());
    assert_eq!(owner.api.download(&format!("/api/assets/{}", sneaky.id)).await.unwrap().bytes, b"sneaky");

    // Dots inside a name are just dots.
    let dotted = owner.upload(page, "notes..v2.txt", "text/plain", b"v2").await.unwrap();
    let stored = folder.join(format!("{}-notes..v2.txt", dotted.id));
    assert!(stored.exists());
    let mut live = server.live(&owner).await;
    let doc = live.open(page).await.unwrap();
    live.edit(&doc, |blocks, txn| {
        let mut file = note_core::doc::NewBlock::new(note_core::doc::BlockType::File);
        file.props.asset = dotted.id.to_string();
        file.props.name = "notes..v2.txt".into();
        blocks.insert(txn, &file, &note_core::doc::Placement::End(note_core::doc::ROOT.into()));
    })
    .await;
    live.close().await;
    let files = unzip(&export(&owner, &[("scope", "page"), ("page", &page.to_string())]).await.unwrap().bytes);
    assert_eq!(files.get(&format!("assets/{}-notes..v2.txt", dotted.id)).map(Vec::as_slice), Some(&b"v2"[..]), "{:?}", files.keys());
    assert!(!files.contains_key("_export-errors.txt"), "{}", text(&files, "_export-errors.txt"));

    owner.trash(page).await.unwrap();
    owner.delete_forever(page).await.unwrap();
    assert!(!stored.exists(), "the file of a page deleted forever is still stored");
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
}

// ---------------------------------------------------------------------------
// Export
// ---------------------------------------------------------------------------

fn unzip(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("a zip");
    let mut files = BTreeMap::new();
    for i in 0..archive.len() {
        let mut file = archive.by_index(i).unwrap();
        let mut data = Vec::new();
        file.read_to_end(&mut data).unwrap();
        files.insert(file.name().unwrap().into_owned(), data);
    }
    files
}

fn text(files: &BTreeMap<String, Vec<u8>>, path: &str) -> String {
    String::from_utf8(files.get(path).unwrap_or_else(|| panic!("{path} missing from {:?}", files.keys())).clone()).unwrap()
}

async fn export(user: &User, query: &[(&str, &str)]) -> ApiResult<Download> {
    user.api.download_query("/api/export", query).await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_exports_as_markdown_or_with_its_files_as_a_zip() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let viewer = server.signup("viewer@example.com").await;
    let member = server.signup("member@example.com").await;
    server.add_member(&owner, owner.ws, &member, Role::Editor).await;
    let page = owner.page("Trip").await;
    let _: note_core::api::Page = owner.api.patch(&format!("/api/pages/{page}"), &UpdatePage { title: None, icon: Some(Some("🧳".into())) }).await.unwrap();
    owner.sub_page(page, "Packing").await;
    let mut live = server.live(&owner).await;
    let doc = live.open(page).await.unwrap();
    live.edit(&doc, append("Pack light")).await;
    live.edit(&doc, append("Bring a map")).await;
    live.close().await;
    let id = page.to_string();

    // Straight from the open page, saved or not.
    let file = export(&owner, &[("scope", "page"), ("page", &id)]).await.unwrap();
    assert_eq!(file.content_type, "text/markdown; charset=utf-8");
    assert!(file.disposition.starts_with("attachment; filename=\"Trip.md\""), "{}", file.disposition);
    let md = String::from_utf8(file.bytes).unwrap();
    assert!(md.starts_with("# 🧳 Trip\n\n"), "{md}");
    assert!(md.contains("Pack light") && md.contains("Bring a map"), "{md}");
    assert!(!md.contains("Packing"), "a page export leaves sub-pages out: {md}");

    owner.share(page, viewer.email(), ShareRole::Viewer).await;
    assert_eq!(export(&viewer, &[("scope", "page"), ("page", &id)]).await.unwrap().bytes, md.as_bytes());
    expect_status(export(&member, &[("scope", "page"), ("page", &id)]).await, StatusCode::NOT_FOUND);
    expect_status(export(&owner, &[("scope", "page")]).await, StatusCode::BAD_REQUEST);
    expect_status(export(&owner, &[("scope", "page"), ("page", &Id::new_v4().to_string())]).await, StatusCode::NOT_FOUND);
    owner.trash(page).await.unwrap();
    expect_status(export(&owner, &[("scope", "page"), ("page", &id)]).await, StatusCode::BAD_REQUEST);

    // With files, a page exports as a zip; a file of another page can't be pulled in.
    let page = owner.page("Photos").await;
    let pic = owner.upload(page, "pic.png", "image/png", PNG).await.unwrap();
    let mut live = server.live(&owner).await;
    let doc = live.open(page).await.unwrap();
    live.edit(&doc, append_image(pic.id, "A pixel")).await;
    let other = owner.page("Other").await;
    let foreign = owner.upload(other, "secret.png", "image/png", PNG).await.unwrap();
    live.edit(&doc, append_image(foreign.id, "Not mine")).await;
    live.close().await;

    let file = export(&owner, &[("scope", "page"), ("page", &page.to_string())]).await.unwrap();
    assert_eq!(file.content_type, "application/zip");
    let files = unzip(&file.bytes);
    let asset_path = format!("assets/{}-pic.png", pic.id);
    assert_eq!(files.get(&asset_path).map(Vec::as_slice), Some(PNG));
    let md = text(&files, "Photos.md");
    assert!(md.contains(&format!("({asset_path})")), "{md}");
    assert!(!files.keys().any(|p| p.contains("secret")), "{:?}", files.keys());
    assert!(text(&files, "_export-errors.txt").contains(&foreign.id.to_string()));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tree_exports_as_a_zip_of_what_the_caller_sees() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let viewer = server.signup("viewer@example.com").await;
    let root = owner.page("Root").await;
    let a = owner.sub_page(root, "A").await;
    let b = owner.sub_page(root, "B").await;
    owner.sub_page(b, "B1").await;
    let gone = owner.sub_page(root, "Gone").await;
    owner.trash(gone).await.unwrap();
    write_body(&server, &owner, a, &["About A"]).await;

    let file = export(&owner, &[("scope", "tree"), ("page", &root.to_string())]).await.unwrap();
    assert_eq!(file.content_type, "application/zip");
    assert!(file.disposition.contains("Root"), "{}", file.disposition);
    let files = unzip(&file.bytes);
    assert_eq!(files.keys().cloned().collect::<Vec<_>>(), vec!["Root/A.md", "Root/B/B.md", "Root/B/B1.md", "Root/Root.md"]);
    let root_md = text(&files, "Root/Root.md");
    assert!(root_md.contains("## Sub-pages") && root_md.contains("(A.md)") && root_md.contains("(B/B.md)"), "{root_md}");
    assert!(text(&files, "Root/A.md").contains("About A"));

    // An invitee of the sub-page exports just that part.
    owner.share(b, viewer.email(), ShareRole::Viewer).await;
    expect_status(export(&viewer, &[("scope", "tree"), ("page", &root.to_string())]).await, StatusCode::NOT_FOUND);
    let files = unzip(&export(&viewer, &[("scope", "tree"), ("page", &b.to_string())]).await.unwrap().bytes);
    assert_eq!(files.keys().cloned().collect::<Vec<_>>(), vec!["B/B.md", "B/B1.md"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_workspace_exports_its_pages_calendar_and_health_logs() {
    let server = Server::start().await;
    let owner = server.signup_named("owner@example.com", "Olive").await;
    let member = server.signup_named("member@example.com", "Max").await;
    let outsider = server.signup("outsider@example.com").await;
    let ws = owner.ws;
    server.add_member(&owner, ws, &member, Role::Editor).await;
    let alpha = owner.page("Alpha").await;
    let beta = owner.page("Beta").await;
    let child = owner.sub_page(beta, "Child").await;
    let secret = member.create_page(ws, None, "Secret").await.id;
    let pic = owner.upload(alpha, "pic.png", "image/png", PNG).await.unwrap();
    let mut live = server.live(&owner).await;
    let doc = live.open(alpha).await.unwrap();
    live.edit(&doc, append_link("Beta", beta)).await;
    live.edit(&doc, append_link("Child", child)).await;
    live.edit(&doc, append_link("Secret", secret)).await;
    live.edit(&doc, append_image(pic.id, "")).await;
    live.close().await;

    let event = EventInput {
        title: "Launch".into(),
        all_day: true,
        starts_at: None,
        ends_at: None,
        start_date: chrono::NaiveDate::from_ymd_opt(2026, 10, 9),
        end_date: chrono::NaiveDate::from_ymd_opt(2026, 10, 9),
        page_id: Some(alpha),
        color: EventColor::Blue,
    };
    let _: CalendarEvent = owner.api.post(&format!("/api/workspaces/{ws}/events"), &event).await.unwrap();
    let day = chrono::NaiveDate::from_ymd_opt(2026, 10, 9).unwrap();
    let at = |h: u32| chrono::NaiveDate::from_ymd_opt(2026, 10, 9).unwrap().and_hms_opt(h, 0, 0).unwrap().and_utc();
    let entries = [
        HealthData::Sleep(SleepData { bed_at: at(0), wake_at: at(7), quality: Some(4) }),
        HealthData::Meal(MealData { meal: MealType::Lunch, description: "Bibimbap".into(), calories: Some(600), protein_g: Some(25), items: vec![] }),
        HealthData::Workout(WorkoutData { activity: "Run".into(), duration_sec: 1800, distance_km: Some(5.0), intensity: Intensity::Medium, calories: None }),
    ];
    for data in entries {
        let _: HealthEntry = member.api.post(&format!("/api/workspaces/{ws}/health"), &HealthInput { date: day, note: String::new(), data }).await.unwrap();
    }

    let ws_id = ws.to_string();
    let file = export(&owner, &[("scope", "workspace"), ("workspace", &ws_id)]).await.unwrap();
    assert_eq!(file.content_type, "application/zip");
    assert!(file.disposition.contains("Olive"), "{}", file.disposition);
    let files = unzip(&file.bytes);
    let paths: Vec<&str> = files.keys().map(String::as_str).collect();
    let asset_path = format!("assets/{}-pic.png", pic.id);
    for expected in ["Alpha.md", "Beta/Beta.md", "Beta/Child.md", "Getting started.md", "Calendar.md", "Health/Sleep.md", "Health/Diet.md", "Health/Workouts.md", asset_path.as_str()] {
        assert!(paths.contains(&expected), "{expected} missing from {paths:?}");
    }
    // Only what the exporting member can see.
    assert!(!paths.iter().any(|p| p.contains("Secret")), "{paths:?}");

    let alpha_md = text(&files, "Alpha.md");
    assert!(alpha_md.contains("[Beta](Beta/Beta.md)"), "{alpha_md}");
    assert!(alpha_md.contains("[Child](Beta/Child.md)"), "{alpha_md}");
    assert!(alpha_md.contains(&format!("({asset_path})")), "{alpha_md}");
    assert!(!alpha_md.contains(&secret.to_string()), "{alpha_md}");
    let calendar = text(&files, "Calendar.md");
    assert!(calendar.contains("## October 2026") && calendar.contains("**Launch**") && calendar.contains("[Alpha](Alpha.md)"), "{calendar}");
    assert!(text(&files, "Health/Sleep.md").contains("Max"));
    assert!(text(&files, "Health/Diet.md").contains("Bibimbap"));
    assert!(text(&files, "Health/Workouts.md").contains("Run"));
    assert!(text(&files, "Getting started.md").starts_with("# 👋 Getting started"));

    // The member's export has their page but not the owner's.
    let files = unzip(&export(&member, &[("scope", "workspace"), ("workspace", &ws_id)]).await.unwrap().bytes);
    assert!(files.contains_key("Secret.md") && !files.contains_key("Alpha.md"), "{:?}", files.keys());
    // The event is there, but not the title of a page the member can't see.
    let calendar = text(&files, "Calendar.md");
    assert!(calendar.contains("**Launch**") && !calendar.contains("Alpha"), "{calendar}");
    expect_status(export(&outsider, &[("scope", "workspace"), ("workspace", &ws_id)]).await, StatusCode::NOT_FOUND);
    expect_status(export(&owner, &[("scope", "workspace")]).await, StatusCode::BAD_REQUEST);
}

#[tokio::test(flavor = "multi_thread")]
async fn odd_queries_are_just_text_percent_and_underscore_included() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let ws = owner.ws;
    let page = owner.create_page(ws, None, "C++ (draft) NOT final: a*b \"quoted\" -x {y} ^z").await.id;
    for q in ["\"", "\"\"\"", "a\"b", "(", ")", "AND", "OR NOT", "NEAR(a b)", "*", "a*", "-x", "x:y", "^z", "{y}", "'", "''", "%_", "\\", "C++", "(draft)", "NOT final", "a*b", "-x {y}"] {
        let hits = owner.search(ws, q).await.unwrap_or_else(|e| panic!("{q:?}: {e:?}"));
        if ["C++", "(draft)", "NOT final", "a*b", "-x {y}", "{y}", "^z"].contains(&q) {
            assert_eq!(hits.iter().map(|h| h.id).collect::<Vec<_>>(), vec![page], "{q:?}");
        }
    }
    let long = "x".repeat(5000);
    assert!(owner.search(ws, &long).await.unwrap().is_empty());

    // Percent and underscore are taken literally.
    let w = word();
    let percent = owner.create_page(ws, None, &format!("{w} 50% done")).await.id;
    let not_percent = owner.create_page(ws, None, &format!("{w} 500 done")).await.id;
    let underscore = owner.create_page(ws, None, &format!("{w} snake_case")).await.id;
    let not_underscore = owner.create_page(ws, None, &format!("{w} snakeXcase")).await.id;

    for q in ["50%", "0%"] {
        let ids = owner.search_ids(ws, q).await;
        assert!(ids.contains(&percent) && !ids.contains(&not_percent), "{q}: {ids:?}");
    }
    for q in ["e_c", "_c"] {
        let ids = owner.search_ids(ws, q).await;
        assert!(ids.contains(&underscore) && !ids.contains(&not_underscore), "{q}: {ids:?}");
    }
    assert!(owner.search_ids(ws, "%").await == vec![percent]);
}
