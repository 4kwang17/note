//! Files attached to pages get new contents when they were saved in another program (the
//! app sends them back): same id and name, only for editors of the page.

mod common;

use common::*;
use note_core::api::{Asset, ShareRole};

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
