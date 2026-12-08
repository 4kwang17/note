//! Imports: a workspace export comes back whole (pages and files); Notion and Obsidian files;
//! who may import; large uploads.

mod common;

use std::io::Write;

use common::*;
use note_core::api::{CreatePage, Id, ImportOptions, ImportResult, Page, Role};
use note_core::doc::BlockType;

fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, data) in files {
        w.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
        w.write_all(data).unwrap();
    }
    w.finish().unwrap().into_inner()
}

fn by_title<'a>(pages: &'a [Page], ws: Id, title: &str) -> &'a Page {
    pages.iter().find(|p| p.workspace_id == ws && p.title == title && p.is_live()).unwrap_or_else(|| panic!("no page {title:?}"))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_workspace_export_comes_back_whole() {
    let server = Server::start().await;
    let ann = server.signup_named("ann@example.com", "Ann").await;
    let ws = ann.ws;

    // Pages: a parent with a sub-page (made from the sidebar, so its body shows it) and an
    // uploaded image.
    let trip: Page = ann.api.post("/api/pages", &CreatePage { workspace_id: ws, title: "Trip".into(), icon: Some("✈️".into()), ..Default::default() }).await.unwrap();
    let _packing: Page = ann.api.post("/api/pages", &CreatePage { workspace_id: ws, parent_id: Some(trip.id), title: "Packing".into(), add_block: true, ..Default::default() }).await.unwrap();
    let asset = ann.upload(trip.id, "map.png", "image/png", PNG).await.unwrap();
    {
        let mut live = server.live(&ann).await;
        let doc = live.open(trip.id).await.unwrap();
        live.edit(&doc, append_image(asset.id, "The map")).await;
        live.edit(&doc, append("Bring snacks")).await;
        live.close().await;
    }
    write_body(&server, &ann, trip.id, &["Last line"]).await;

    let zip = ann.api.download_query("/api/export", &[("scope", "workspace"), ("workspace", &ws.to_string())]).await.unwrap().bytes;

    // Into a new workspace.
    let ws2 = ann.workspace("Copy").await;
    let result = ann.api.import(ws2, vec![("export.zip", zip)], &ImportOptions::default()).await.unwrap();
    assert_eq!(result.files, 1, "{result:?}");
    assert!(result.warnings.is_empty(), "{:?}", result.warnings);
    let tree = ann.tree(ws2).await;
    let trip2 = by_title(&tree.pages, ws2, "Trip");
    assert_eq!(trip2.icon.as_deref(), Some("✈️"));
    let packing2 = by_title(&tree.pages, ws2, "Packing");
    assert_eq!(packing2.parent_id, Some(trip2.id));
    assert_eq!(result.first.map(|f| tree.pages.iter().any(|p| p.id == f)), Some(true));

    // The body: the sub-page block once, the image as a new upload, the text.
    let body = server.body(&ann, trip2.id).await;
    assert_eq!(body.subpages(), vec![packing2.id]);
    assert!(!body.texts().iter().any(|t| t.contains("Packing")), "no leftover link to the sub-page: {:?}", body.texts());
    assert!(body.texts().contains(&"Bring snacks".to_owned()));
    let view = body.view();
    let image = view.walk().into_iter().map(|(b, _)| b).find(|b| b.kind == BlockType::Image).cloned().expect("image");
    assert_eq!(image.props.caption, "The map");
    let new_asset: Id = image.props.asset.parse().unwrap();
    assert_ne!(new_asset, asset.id);
    assert_eq!(ann.api.download(&format!("/api/assets/{new_asset}")).await.unwrap().bytes, PNG);

    // Searchable.
    assert!(ann.search_ids(ws2, "snacks").await.contains(&trip2.id));

}

#[tokio::test(flavor = "multi_thread")]
async fn notion_and_obsidian_files() {
    let server = Server::start().await;
    let ann = server.signup("ann@example.com").await;
    let ws = ann.workspace("Imports").await;

    // A Notion export, zipped inside the download as Notion does.
    let home = "aaaabbbbccccddddeeeeffff00001111";
    let task = "aaaabbbbccccddddeeeeffff00002222";
    let db = "aaaabbbbccccddddeeeeffff00003333";
    let inner = zip_of(&[
        (&format!("Home {home}.md"), format!("# Home\n\n[Tasks](Home%20{home}/Tasks%20{db}.csv)\n\n![chart](Home%20{home}/chart.png)\n").as_bytes()),
        (&format!("Home {home}/chart.png"), PNG),
        (&format!("Home {home}/Tasks {db}_all.csv"), b"Name,Status\nWrite docs,Done\n"),
        (&format!("Home {home}/Tasks {db}/Write docs {task}.md"), b"# Write docs\n\nStatus: Done\n\nFirst draft\n"),
    ]);
    let outer = zip_of(&[("Export-1-Part-1.zip", &inner)]);
    let r = ann.api.import(ws, vec![("Export-1.zip", outer)], &ImportOptions::default()).await.unwrap();
    assert_eq!((r.pages, r.files), (3, 2), "the picture and the database's spreadsheet: {r:?}");
    let tree = ann.tree(ws).await;
    let home_page = by_title(&tree.pages, ws, "Home");
    let tasks = by_title(&tree.pages, ws, "Tasks");
    let row = by_title(&tree.pages, ws, "Write docs");
    assert_eq!((tasks.parent_id, row.parent_id), (Some(home_page.id), Some(tasks.id)));
    assert_eq!(server.body(&ann, home_page.id).await.subpages(), vec![tasks.id]);
    // The database: its spreadsheet file, then its rows.
    let body = server.body(&ann, tasks.id).await;
    assert_eq!(body.subpages(), vec![row.id]);
    let sheet = body.view().blocks.into_iter().find(|b| b.kind == BlockType::File).expect("the spreadsheet");
    assert_eq!(sheet.props.name, "Tasks.xlsx");
    let file = ann.api.download(&format!("/api/assets/{}", sheet.props.asset)).await.unwrap();
    assert!(file.bytes.starts_with(b"PK") && file.disposition.contains("Tasks.xlsx"));

    // An Obsidian vault picked as a folder: one field per file.
    let r = ann
        .api
        .import(
            ws,
            vec![("Vault/.obsidian/app.json", b"{}".to_vec()), ("Vault/Inbox.md", b"See [[Ideas]]\n".to_vec()), ("Vault/Notes/Ideas.md", b"Back to [[Inbox]]\n".to_vec()), ("Vault/일기 2026.md", b"# \xec\x9d\xbc\xea\xb8\xb0\n".to_vec())],
            &ImportOptions::default(),
        )
        .await
        .unwrap();
    assert_eq!(r.pages, 5, "the vault, Inbox, the Notes folder, Ideas and the diary");
    assert!(ann.tree(ws).await.pages.iter().any(|p| p.title == "일기 2026"), "names keep their letters");
    let tree = ann.tree(ws).await;
    let (inbox, ideas) = (by_title(&tree.pages, ws, "Inbox"), by_title(&tree.pages, ws, "Ideas"));
    assert_eq!(ann.backlinks(ideas.id).await.unwrap().iter().map(|c| c.id).collect::<Vec<_>>(), vec![inbox.id]);
    assert_eq!(by_title(&tree.pages, ws, "Vault").parent_id, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn who_may_import_and_what_is_refused() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let viewer = server.signup("viewer@example.com").await;
    server.add_member(&owner, owner.ws, &viewer, Role::Viewer).await;
    let md = || vec![("a.md", b"# A\n".to_vec())];
    expect_status(viewer.api.import(owner.ws, md(), &ImportOptions::default()).await, StatusCode::FORBIDDEN);
    // Inside a page the viewer may edit through a share: allowed.
    let shared = owner.page("Shared").await;
    owner.share(shared, viewer.email(), note_core::api::ShareRole::Editor).await;
    let r = viewer.api.import(owner.ws, md(), &ImportOptions { parent: Some(shared) }).await.unwrap();
    assert_eq!(r.pages, 1);
    let tree = owner.tree(owner.ws).await;
    let a = by_title(&tree.pages, owner.ws, "A");
    assert_eq!(a.parent_id, Some(shared));
    assert_eq!(server.body(&owner, shared).await.subpages(), vec![a.id]);

    let msg = expect_status(owner.api.import(owner.ws, vec![("x.bin", b"\x00\x01".to_vec())], &ImportOptions::default()).await, StatusCode::BAD_REQUEST);
    assert!(msg.contains("Nothing to import"), "{msg}");
    expect_status(owner.api.import(owner.ws, vec![("x.zip", b"PK garbage".to_vec())], &ImportOptions::default()).await, StatusCode::BAD_REQUEST);
    expect_status::<ImportResult>(owner.api.post(&format!("/api/workspaces/{}/import", owner.ws), &()).await, StatusCode::BAD_REQUEST);

    // Bigger than other uploads (11 MB) is fine; a file over 10 MB inside is left out.
    let big = vec![b'x'; 12 * 1024 * 1024];
    let zip = zip_of(&[("Big.md", b"[huge.bin](huge.bin)\n"), ("huge.bin", &big)]);
    assert!(zip.len() < 11 * 1024 * 1024, "deflated");
    let r = owner.api.import(owner.ws, vec![("big.zip", zip), ("raw.bin", big)], &ImportOptions::default()).await.unwrap();
    assert_eq!((r.pages, r.files), (1, 0));
    assert!(r.warnings.iter().any(|w| w.contains("over 10 MB")), "{:?}", r.warnings);
}
