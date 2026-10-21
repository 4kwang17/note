//! Files attached to pages get new contents when they were saved in another program (the
//! app sends them back): same id and name, only for editors of the page. The gallery lists
//! the pictures and videos on the pages one can see.

mod common;

use common::*;
use note_core::api::{Asset, Id, MediaItem, MediaKind, ShareRole};
use note_core::doc::{BlockProps, BlockType, NewBlock, Placement, ROOT};

#[tokio::test(flavor = "multi_thread")]
async fn saving_a_file_elsewhere_replaces_its_contents() {
    let server = Server::start().await;
    let owner = server.signup_named("owner@example.com", "Owner").await;
    let viewer = server.signup_named("viewer@example.com", "Viewer").await;
    let editor = server.signup_named("editor@example.com", "Editor").await;
    let outsider = server.signup_named("outsider@example.com", "Outsider").await;
    let page = owner.page("Reading").await;
    owner.share(page, editor.email(), ShareRole::Editor).await;
    owner.share(page, viewer.email(), ShareRole::Viewer).await;
    let file = owner.upload(page, "paper.pdf", "application/pdf", b"%PDF-1.7 first").await.unwrap();
    let path = format!("/api/assets/{}", file.id);

    // An editor of the page saves it: same id and name, the new contents.
    let saved: Asset = editor.api.replace(&path, "paper.pdf", "application/pdf", b"%PDF-1.7 with notes".to_vec()).await.unwrap();
    assert_eq!((saved.id, saved.file_name.as_str(), saved.size), (file.id, "paper.pdf", 19));
    let got = owner.api.download(&path).await.unwrap();
    assert_eq!(got.bytes, b"%PDF-1.7 with notes");
    assert!(got.disposition.contains("paper.pdf"));

    // Viewers can't, and others don't learn the file exists.
    expect_status(viewer.api.replace::<Asset>(&path, "paper.pdf", "application/pdf", b"x".to_vec()).await, StatusCode::FORBIDDEN);
    expect_status(outsider.api.replace::<Asset>(&path, "paper.pdf", "application/pdf", b"x".to_vec()).await, StatusCode::NOT_FOUND);
    // The upload rules hold: the stored name decides, and the size limit.
    expect_status(owner.api.replace::<Asset>(&path, "paper.pdf", "image/svg+xml", b"<svg/>".to_vec()).await, StatusCode::BAD_REQUEST);
    let big = vec![0u8; note_core::api::MAX_UPLOAD_BYTES as usize + 1];
    expect_status(owner.api.replace::<Asset>(&path, "paper.pdf", "application/pdf", big).await, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(owner.api.download(&path).await.unwrap().bytes, b"%PDF-1.7 with notes");
}

/// Adds a block showing `asset` at the end of `page`.
async fn show(server: &Server, user: &User, page: Id, kind: BlockType, asset: &Asset) {
    let mut live = server.live(user).await;
    let doc = live.open(page).await.unwrap();
    let block = NewBlock::new(kind).with_props(BlockProps { asset: asset.id.to_string(), name: asset.file_name.clone(), ..Default::default() });
    live.edit(&doc, move |blocks, txn| {
        blocks.insert(txn, &block, &Placement::End(ROOT.into()));
    })
    .await;
    live.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_gallery_lists_pictures_and_videos_on_visible_pages() {
    let server = Server::start().await;
    let owner = server.signup_named("owner@example.com", "Owner").await;
    let friend = server.signup_named("friend@example.com", "Friend").await;
    let trip = owner.page("Trip").await;
    let secret = owner.page("Secret").await;
    let old = owner.page("Old").await;
    let photo = owner.upload(trip, "photo.png", "image/png", PNG).await.unwrap();
    let clip = owner.upload(trip, "clip.MP4", "application/octet-stream", b"....ftypisom").await.unwrap();
    let paper = owner.upload(trip, "paper.pdf", "application/pdf", b"%PDF-1.7").await.unwrap();
    let hidden = owner.upload(secret, "hidden.png", "image/png", PNG).await.unwrap();
    let gone = owner.upload(old, "gone.png", "image/png", PNG).await.unwrap();
    show(&server, &owner, trip, BlockType::Image, &photo).await;
    show(&server, &owner, trip, BlockType::File, &clip).await;
    show(&server, &owner, trip, BlockType::File, &paper).await;
    show(&server, &owner, secret, BlockType::Image, &hidden).await;
    show(&server, &owner, old, BlockType::Image, &gone).await;
    owner.trash(old).await.unwrap();
    // The clip came last: it is listed first.
    server.sql("UPDATE assets SET created_at = '2026-01-01T00:00:00.000Z' WHERE id = ?", [photo.id.to_string()]);
    server.sql("UPDATE assets SET created_at = '2026-02-01T00:00:00.000Z' WHERE id = ?", [clip.id.to_string()]);
    server.sql("UPDATE assets SET created_at = '2025-12-01T00:00:00.000Z' WHERE id = ?", [hidden.id.to_string()]);

    // The owner: pictures and videos of live pages, not other files or trashed pages.
    let media = |items: &[MediaItem]| items.iter().map(|m| (m.file_name.clone(), m.kind, m.page_id)).collect::<Vec<_>>();
    let mine: Vec<MediaItem> = owner.api.get(&format!("/api/workspaces/{}/media", owner.ws)).await.unwrap();
    assert_eq!(media(&mine), vec![("clip.MP4".into(), MediaKind::Video, trip), ("photo.png".into(), MediaKind::Image, trip), ("hidden.png".into(), MediaKind::Image, secret)]);
    assert_eq!((mine[1].asset, mine[1].size), (photo.id, PNG.len() as u64));

    // Someone Trip is shared with sees its files from their own workspace, not Secret's.
    owner.share(trip, friend.email(), ShareRole::Viewer).await;
    let theirs: Vec<MediaItem> = friend.api.get(&format!("/api/workspaces/{}/media", friend.ws)).await.unwrap();
    assert_eq!(media(&theirs), vec![("clip.MP4".into(), MediaKind::Video, trip), ("photo.png".into(), MediaKind::Image, trip)]);
    assert_eq!(friend.api.download(&format!("/api/assets/{}", theirs[1].asset)).await.unwrap().bytes, PNG);
    expect_status(friend.api.get::<Vec<MediaItem>>(&format!("/api/workspaces/{}/media", owner.ws)).await, StatusCode::NOT_FOUND);
}
