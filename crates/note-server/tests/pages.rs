//! The page tree: privacy, creating, renaming, moving (and the rules for editors of shared
//! pages), the trash, deleting forever, favorites, breadcrumbs and sub-page blocks.

mod common;

use common::*;
use note_core::api::{Access, CreatePage, Id, Page, Role, ServerMsg, ShareRole, Topic, UpdatePage};

async fn create(user: &User, ws: Id, parent: Option<Id>, title: &str, add_block: bool) -> Page {
    let req = CreatePage { workspace_id: ws, parent_id: parent, title: title.into(), add_block, ..Default::default() };
    user.api.post("/api/pages", &req).await.unwrap_or_else(|e| panic!("creating {title}: {e:?}"))
}

async fn parent_of(user: &User, page: Id) -> Option<Id> {
    user.detail(page).await.unwrap().page.parent_id
}

async fn is_trashed(user: &User, page: Id) -> bool {
    user.detail(page).await.unwrap().page.deleted_at.is_some()
}

/// Owner, a workspace editor, a workspace viewer and an outsider.
async fn team(server: &Server) -> (User, User, User, User) {
    let owner = server.signup_named("owner@example.com", "Owner").await;
    let editor = server.signup_named("editor@example.com", "Editor").await;
    let viewer = server.signup_named("viewer@example.com", "Viewer").await;
    let outsider = server.signup_named("outsider@example.com", "Outsider").await;
    server.add_member(&owner, owner.ws, &editor, Role::Editor).await;
    server.add_member(&owner, owner.ws, &viewer, Role::Viewer).await;
    (owner, editor, viewer, outsider)
}

#[tokio::test(flavor = "multi_thread")]
async fn pages_are_private_to_their_creator() {
    let server = Server::start().await;
    let (owner, editor, viewer, outsider) = team(&server).await;
    let ws = owner.ws;
    let root = owner.page("Root").await;
    let child = owner.sub_page(root, "Child").await;
    assert_eq!(owner.access(root).await, Some(Access::Full));
    assert_eq!(owner.access(child).await, Some(Access::Full));

    // Workspace members don't see each other's pages, not even the getting-started page.
    for member in [&editor, &viewer] {
        assert!(member.tree(ws).await.pages.is_empty());
    }
    expect_status(outsider.try_tree(ws).await, StatusCode::NOT_FOUND);

    let nf = StatusCode::NOT_FOUND;
    for user in [&editor, &viewer, &outsider] {
        for page in [root, child] {
            assert_eq!(user.access(page).await, None);
            expect_status(user.rename(page, "hacked").await, nf);
            expect_status(user.api.patch::<Page>(&format!("/api/pages/{page}"), &UpdatePage { title: None, icon: Some(Some("🔥".into())) }).await, nf);
            expect_status(user.move_page(page, None, "a5").await, nf);
            expect_status(user.trash(page).await, nf);
            expect_status(user.restore(page).await, nf);
            expect_status(user.delete_forever(page).await, nf);
            expect_status(user.favorite(page, true).await, nf);
            expect_status(user.backlinks(page).await, nf);
            expect_status(user.shares(page).await, nf);
            expect_status(user.try_share(page, "x@example.com", ShareRole::Viewer).await, nf);
            expect_status(user.unshare(page, "x@example.com").await, nf);
            expect_status(user.try_create_page(ws, Some(page), "Sneaky child").await, nf);
            expect_status(user.upload(page, "a.txt", "text/plain", b"x").await, nf);
            expect_status(user.api.download_query("/api/export", &[("scope", "page"), ("page", &page.to_string())]).await, nf);
            let mut live = server.live(user).await;
            assert!(live.open(page).await.is_err());
        }
    }
    let detail = owner.detail(root).await.unwrap();
    assert_eq!((detail.page.title.as_str(), detail.page.deleted_at), ("Root", None));
    assert_eq!(owner.tree(ws).await.favorites, Vec::<Id>::new());

    // The same holds the other way round: a member's page in the owner's workspace is theirs.
    let theirs = editor.create_page(ws, None, "Editor's own").await.id;
    assert_eq!(editor.access(theirs).await, Some(Access::Full));
    assert_eq!(owner.access(theirs).await, None);
    assert!(!owner.tree_ids(ws).await.contains(&theirs));
    assert_eq!(viewer.access(theirs).await, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn creating_pages_needs_edit_rights_where_they_go() {
    let server = Server::start().await;
    let (owner, editor, viewer, outsider) = team(&server).await;
    let ws = owner.ws;

    // Top level: the workspace role decides.
    expect_status(viewer.try_create_page(ws, None, "Nope").await, StatusCode::FORBIDDEN);
    expect_status(outsider.try_create_page(ws, None, "Nope").await, StatusCode::NOT_FOUND);
    let top = editor.create_page(ws, None, "Editor top").await;
    assert_eq!((top.created_by, top.access, top.parent_id), (Some(editor.id()), Access::Full, None));

    // Sub-pages: edit access to the parent decides, whatever the workspace role.
    let root = owner.page("Root").await;
    expect_status(editor.try_create_page(ws, Some(root), "Nope").await, StatusCode::NOT_FOUND);
    owner.share(root, viewer.email(), ShareRole::Editor).await;
    owner.share(root, outsider.email(), ShareRole::Viewer).await;
    let by_viewer = viewer.create_page(ws, Some(root), "By a workspace viewer").await;
    assert_eq!((by_viewer.created_by, by_viewer.access), (Some(viewer.id()), Access::Full));
    expect_status(outsider.try_create_page(ws, Some(root), "Nope").await, StatusCode::FORBIDDEN);
    // The owner owns it too, through the parent.
    assert_eq!(owner.access(by_viewer.id).await, Some(Access::Full));

    // The parent must be live and in the same workspace.
    let other_ws = owner.workspace("Elsewhere").await;
    expect_status(owner.try_create_page(other_ws, Some(root), "Wrong workspace").await, StatusCode::BAD_REQUEST);
    let gone = owner.sub_page(root, "Gone").await;
    owner.trash(gone).await.unwrap();
    expect_status(owner.try_create_page(ws, Some(gone), "Under the trash").await, StatusCode::BAD_REQUEST);

    // Client-chosen ids, once.
    let id = Id::new_v4();
    let req = CreatePage { id: Some(id), workspace_id: ws, title: "Chosen id".into(), ..Default::default() };
    let made: Page = owner.api.post("/api/pages", &req).await.unwrap();
    assert_eq!(made.id, id);
    expect_status(owner.api.post::<Page>("/api/pages", &req).await, StatusCode::CONFLICT);
    let elsewhere = CreatePage { id: Some(id), workspace_id: outsider.ws, title: "Same id".into(), ..Default::default() };
    expect_status(outsider.api.post::<Page>("/api/pages", &elsewhere).await, StatusCode::CONFLICT);

    // Titles, icons and positions are checked.
    expect_status(owner.try_create_page(ws, None, &"x".repeat(501)).await, StatusCode::BAD_REQUEST);
    let lines = owner.create_page(ws, None, "two\nlines\r").await;
    assert_eq!(lines.title, "two lines ");
    for icon in ["ms:Not-A-Symbol", "🍕🍕🍕🍕🍕🍕🍕🍕🍕"] {
        let req = CreatePage { workspace_id: ws, icon: Some(icon.into()), ..Default::default() };
        expect_status(owner.api.post::<Page>("/api/pages", &req).await, StatusCode::BAD_REQUEST);
    }
    let req = CreatePage { workspace_id: ws, icon: Some("ms:home".into()), position: Some("!!".into()), ..Default::default() };
    expect_status(owner.api.post::<Page>("/api/pages", &req).await, StatusCode::BAD_REQUEST);
    let req = CreatePage { workspace_id: ws, icon: Some("ms:home".into()), ..Default::default() };
    assert_eq!(owner.api.post::<Page>("/api/pages", &req).await.unwrap().icon.as_deref(), Some("ms:home"));

    // New pages go after their siblings.
    let a = owner.create_page(ws, Some(root), "A").await;
    let b = owner.create_page(ws, Some(root), "B").await;
    assert!(a.position < b.position && by_viewer.position < a.position);
}

#[tokio::test(flavor = "multi_thread")]
async fn renaming_and_icons() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let page = owner.page("Before").await;
    let before = owner.detail(page).await.unwrap().page;

    let renamed = owner.rename(page, "After").await.unwrap();
    assert_eq!(renamed.title, "After");
    assert!(renamed.updated_at >= before.updated_at);
    let iconed: Page = owner.api.patch(&format!("/api/pages/{page}"), &UpdatePage { title: None, icon: Some(Some("🍕".into())) }).await.unwrap();
    assert_eq!((iconed.title.as_str(), iconed.icon.as_deref()), ("After", Some("🍕")));
    let cleared: Page = owner.api.patch(&format!("/api/pages/{page}"), &UpdatePage { title: None, icon: Some(None) }).await.unwrap();
    assert_eq!(cleared.icon, None);
    expect_status(owner.rename(page, &"x".repeat(501)).await, StatusCode::BAD_REQUEST);
    expect_status(owner.rename(Id::new_v4(), "Ghost").await, StatusCode::NOT_FOUND);
    // The search follows the title.
    assert_eq!(owner.search_ids(owner.ws, "After").await, vec![page]);
    assert!(owner.search_ids(owner.ws, "Before").await.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn owners_move_pages_within_their_workspace() {
    let server = Server::start().await;
    let (owner, _editor, viewer, _outsider) = team(&server).await;
    let ws = owner.ws;
    let a = owner.page("A").await;
    let b = owner.sub_page(a, "B").await;
    let c = owner.sub_page(b, "C").await;
    let d = owner.page("D").await;

    // Into itself or its own subtree: refused.
    for target in [a, b, c] {
        let message = expect_status(owner.move_page(a, Some(target), "a0").await, StatusCode::BAD_REQUEST);
        assert!(message.contains("into itself"), "{message}");
    }
    assert_eq!(parent_of(&owner, a).await, None);

    // Anywhere else in the workspace, and back to the top.
    let moved = owner.move_page(c, Some(d), "a0").await.unwrap();
    assert_eq!((moved.parent_id, moved.position.as_str()), (Some(d), "a0"));
    owner.move_page(c, None, "aZ").await.unwrap();
    assert_eq!(parent_of(&owner, c).await, None);
    // Reordering among siblings.
    assert_eq!(owner.move_page(c, None, "a5").await.unwrap().position, "a5");
    expect_status(owner.move_page(c, None, "not a key!").await, StatusCode::BAD_REQUEST);

    // Never into another workspace, a trashed page, or an unknown page.
    let other_ws = owner.workspace("Other").await;
    let foreign = owner.create_page(other_ws, None, "Foreign").await.id;
    expect_status(owner.move_page(c, Some(foreign), "a0").await, StatusCode::BAD_REQUEST);
    expect_status(owner.move_page(foreign, Some(a), "a0").await, StatusCode::BAD_REQUEST);
    let trashed = owner.page("Trashed").await;
    owner.trash(trashed).await.unwrap();
    expect_status(owner.move_page(c, Some(trashed), "a0").await, StatusCode::BAD_REQUEST);
    expect_status(owner.move_page(c, Some(Id::new_v4()), "a0").await, StatusCode::FORBIDDEN);
    expect_status(owner.move_page(Id::new_v4(), None, "a0").await, StatusCode::NOT_FOUND);
    assert_eq!(parent_of(&owner, c).await, None);

    // The top level needs the workspace edit role: a workspace viewer's own page (made
    // under a page shared with them) can't go there.
    owner.share(a, viewer.email(), ShareRole::Editor).await;
    let mine = viewer.create_page(ws, Some(a), "Viewer's").await.id;
    assert_eq!(viewer.access(mine).await, Some(Access::Full));
    expect_status(viewer.move_page(mine, None, "a0").await, StatusCode::FORBIDDEN);
    assert_eq!(parent_of(&viewer, mine).await, Some(a));
    // As a workspace editor they may.
    let _: () = owner.api.patch(&format!("/api/workspaces/{ws}/members/{}", viewer.id()), &note_core::api::UpdateMember { role: Role::Editor }).await.unwrap();
    viewer.move_page(mine, None, "a0").await.unwrap();
    // Out of the shared page, it is theirs alone again.
    assert_eq!(owner.access(mine).await, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn editors_move_pages_only_inside_the_page_shared_with_them() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let editor = server.signup("editor@example.com").await;
    let ws = owner.ws;
    let root = owner.page("Move root").await;
    let a = owner.sub_page(root, "A").await;
    let b = owner.sub_page(root, "B").await;
    let private = owner.page("Private").await;
    let editor_own = editor.page("Editor own").await;
    owner.share(root, editor.email(), ShareRole::Editor).await;

    let forbidden = StatusCode::FORBIDDEN;
    let message = expect_status(editor.move_page(a, None, "a0").await, forbidden);
    assert!(message.contains("can't move this page"), "{message}");
    assert!(editor.move_page(a, Some(editor_own), "a0").await.is_err());
    expect_status(editor.move_page(a, Some(private), "a0").await, forbidden);
    assert_eq!(parent_of(&owner, a).await, Some(root));

    // Inside the shared page is fine.
    editor.move_page(a, Some(b), "a0").await.unwrap();
    assert_eq!(parent_of(&owner, a).await, Some(b));

    // A sub-page the editor made is theirs, yet can't leave for the top level of a
    // workspace they don't belong to…
    let mine = editor.create_page(ws, Some(b), "Mine").await.id;
    assert_eq!(editor.access(mine).await, Some(Access::Full));
    expect_status(editor.move_page(mine, None, "a0").await, forbidden);
    assert_eq!(parent_of(&editor, mine).await, Some(b));
    // …and the owner's pages can't become theirs by moving under it.
    expect_status(editor.move_page(a, Some(mine), "a0").await, forbidden);
    assert_eq!(parent_of(&owner, a).await, Some(b));
    assert_eq!(editor.access(a).await, Some(Access::Edit));
    // Their own pages may nest under each other.
    let mine2 = editor.create_page(ws, Some(b), "Mine 2").await.id;
    editor.move_page(mine2, Some(mine), "a0").await.unwrap();

    // The shared page itself stays where the owner put it: no moving, reordering or trashing.
    expect_status(editor.move_page(root, Some(a), "a0").await, forbidden);
    let position = owner.detail(root).await.unwrap().page.position;
    let later = note_core::position::key_between(Some(&position), None).unwrap();
    expect_status(editor.move_page(root, None, &later).await, forbidden);
    expect_status(editor.trash(root).await, forbidden);
    let root_now = owner.detail(root).await.unwrap().page;
    assert_eq!((root_now.parent_id, root_now.position, root_now.deleted_at), (None, position, None));
    // Its sub-pages may be reordered.
    editor.move_page(b, Some(root), "a5").await.unwrap();

    // Cycles are refused for editors too.
    let c = owner.sub_page(root, "C").await;
    let d = owner.sub_page(root, "D").await;
    owner.move_page(c, Some(d), "a0").await.unwrap();
    expect_status(editor.move_page(d, Some(c), "a0").await, StatusCode::BAD_REQUEST);
    assert_eq!(parent_of(&owner, d).await, Some(root));
}

#[tokio::test(flavor = "multi_thread")]
async fn owners_cannot_move_pages_under_pages_they_only_view() {
    let server = Server::start().await;
    let (owner, member, _viewer, _outsider) = team(&server).await;
    let ws = owner.ws;
    let member_page = member.create_page(ws, None, "Member page").await.id;
    let mine = owner.page("Owner page").await;
    member.share(member_page, owner.email(), ShareRole::Viewer).await;

    expect_status(owner.move_page(mine, Some(member_page), "a0").await, StatusCode::FORBIDDEN);
    assert_eq!(parent_of(&owner, mine).await, None);

    member.share(member_page, owner.email(), ShareRole::Editor).await;
    owner.move_page(mine, Some(member_page), "a0").await.unwrap();
    assert_eq!(parent_of(&owner, mine).await, Some(member_page));
    assert_eq!(owner.access(mine).await, Some(Access::Full));
}

#[tokio::test(flavor = "multi_thread")]
async fn trash_and_restore_take_the_whole_subtree() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let a = owner.page("A").await;
    let b = owner.sub_page(a, "B").await;
    let c = owner.sub_page(b, "C").await;
    let sibling = owner.page("Sibling").await;

    owner.trash(a).await.unwrap();
    for page in [a, b, c] {
        assert!(is_trashed(&owner, page).await);
    }
    assert!(!is_trashed(&owner, sibling).await);
    // Trashed pages stay in the tree (for the trash), and out of search.
    let tree = owner.tree(owner.ws).await;
    assert!(tree.pages.iter().filter(|p| [a, b, c].contains(&p.id)).all(|p| !p.is_live()));
    assert!(owner.search_ids(owner.ws, "A").await.iter().all(|id| ![a, b, c].contains(id)));

    let restored = owner.restore(a).await.unwrap();
    assert!(restored.is_live());
    for page in [a, b, c] {
        assert!(!is_trashed(&owner, page).await);
    }
    assert_eq!(parent_of(&owner, b).await, Some(a));
    assert_eq!(parent_of(&owner, c).await, Some(b));

    // A page whose parent is still in the trash comes back at the top level (for its owner).
    owner.trash(a).await.unwrap();
    let restored = owner.restore(b).await.unwrap();
    assert_eq!((restored.parent_id, restored.deleted_at), (None, None));
    assert!(is_trashed(&owner, a).await);
    assert!(!is_trashed(&owner, c).await);
    assert_eq!(parent_of(&owner, c).await, Some(b));
    expect_status(owner.trash(Id::new_v4()).await, StatusCode::NOT_FOUND);
}

#[tokio::test(flavor = "multi_thread")]
async fn restoring_after_an_undo_leaves_the_parents_body_alone() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let a = owner.page("A").await;
    let b = owner.sub_page(a, "B").await;
    let c = owner.sub_page(a, "C").await;
    owner.trash(b).await.unwrap();
    owner.trash(c).await.unwrap();
    assert_eq!(server.body(&owner, a).await.subpages(), Vec::<Id>::new());

    // Restored from the trash: the block comes back.
    owner.restore(b).await.unwrap();
    assert_eq!(server.body(&owner, a).await.subpages(), vec![b]);
    // An undo already put it back (or will): no second block.
    let restored: Page = owner.api.post(&format!("/api/pages/{c}/restore"), &note_core::api::RestorePage { keep_parent_body: true }).await.unwrap();
    assert!(restored.is_live());
    assert_eq!(server.body(&owner, a).await.subpages(), vec![b]);
}

#[tokio::test(flavor = "multi_thread")]
async fn invitees_trash_and_restore_sub_pages_but_not_the_shared_page() {
    let server = Server::start().await;
    let (owner, member, viewer, _outsider) = team(&server).await;
    let editor = server.signup("invitee@example.com").await;
    let root = owner.page("Restore root").await;
    let parent = owner.sub_page(root, "Restore parent").await;
    let child = owner.sub_page(parent, "Restore child").await;
    owner.share(root, editor.email(), ShareRole::Editor).await;
    owner.share(root, viewer.email(), ShareRole::Viewer).await;
    // A workspace editor who has the page only through a share.
    owner.share(root, member.email(), ShareRole::Editor).await;

    expect_status(viewer.trash(parent).await, StatusCode::FORBIDDEN);
    editor.trash(parent).await.unwrap();
    assert!(is_trashed(&owner, child).await);
    expect_status(viewer.restore(parent).await, StatusCode::FORBIDDEN);

    // Restoring a page whose parent is in the trash: invitees are told to restore the
    // parent first; the owner gets it back at the top level.
    for user in [&editor, &member] {
        let message = expect_status(user.restore(child).await, StatusCode::BAD_REQUEST);
        assert!(message.contains("parent"), "{message}");
    }
    assert_eq!(parent_of(&owner, child).await, Some(parent));
    assert!(is_trashed(&owner, child).await);
    let back = owner.restore(child).await.unwrap();
    assert_eq!((back.parent_id, back.deleted_at), (None, None));
    // The parent itself (its own parent is live) restores normally for the editor.
    let back = editor.restore(parent).await.unwrap();
    assert_eq!((back.parent_id, back.deleted_at), (Some(root), None));

    // The shared page itself: only its owner trashes or restores it.
    expect_status(editor.trash(root).await, StatusCode::FORBIDDEN);
    owner.trash(root).await.unwrap();
    expect_status(editor.restore(root).await, StatusCode::FORBIDDEN);
    expect_status(member.restore(root).await, StatusCode::FORBIDDEN);
    assert!(is_trashed(&owner, root).await);
    owner.restore(root).await.unwrap();
    assert!(!is_trashed(&owner, root).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_forever_needs_ownership_and_the_trash() {
    let server = Server::start().await;
    let (owner, member, viewer, _outsider) = team(&server).await;
    let editor = server.signup("invitee@example.com").await;
    let ws = owner.ws;
    let doomed = owner.page("Doomed").await;
    let doomed_child = owner.sub_page(doomed, "Doomed child").await;
    let keep = owner.page("Kept").await;
    owner.share(doomed, editor.email(), ShareRole::Editor).await;
    owner.share(doomed, viewer.email(), ShareRole::Viewer).await;
    let files = [
        owner.upload(doomed, "a.txt", "text/plain", b"a").await.unwrap(),
        editor.upload(doomed_child, "b.png", "image/png", PNG).await.unwrap(),
    ];
    let kept_file = owner.upload(keep, "c.txt", "text/plain", b"c").await.unwrap();
    let path_of = |page: Id, file: &note_core::api::Asset| server.path(&format!("assets/{ws}/{page}/{}-{}", file.id, file.file_name));
    assert!(path_of(doomed, &files[0]).exists() && path_of(doomed_child, &files[1]).exists());
    owner.favorite(doomed, true).await.unwrap();

    let message = expect_status(owner.delete_forever(doomed).await, StatusCode::BAD_REQUEST);
    assert!(message.contains("trash"), "{message}");
    owner.trash(doomed).await.unwrap();
    expect_status(editor.delete_forever(doomed).await, StatusCode::FORBIDDEN);
    expect_status(viewer.delete_forever(doomed).await, StatusCode::FORBIDDEN);
    expect_status(member.delete_forever(doomed).await, StatusCode::NOT_FOUND);
    assert!(owner.detail(doomed).await.is_ok());

    owner.delete_forever(doomed).await.unwrap();
    for page in [doomed, doomed_child] {
        expect_status(owner.detail(page).await, StatusCode::NOT_FOUND);
    }
    for file in &files {
        expect_status(owner.api.download(&format!("/api/assets/{}", file.id)).await, StatusCode::NOT_FOUND);
    }
    assert!(!path_of(doomed, &files[0]).exists());
    assert!(!path_of(doomed_child, &files[1]).exists());
    assert!(path_of(keep, &kept_file).exists());
    assert!(owner.tree(ws).await.favorites.is_empty());
    let rows: i64 = server.sql_value("SELECT count(*) FROM page_search WHERE page_id IN (?, ?)", [doomed.to_string(), doomed_child.to_string()]);
    assert_eq!(rows, 0);
    expect_status(owner.delete_forever(doomed).await, StatusCode::NOT_FOUND);

    // An invitee's own sub-page is theirs to delete forever.
    let shared = owner.page("Shared").await;
    owner.share(shared, editor.email(), ShareRole::Editor).await;
    let mine = editor.create_page(ws, Some(shared), "Mine").await.id;
    editor.trash(mine).await.unwrap();
    editor.delete_forever(mine).await.unwrap();
    expect_status(owner.detail(mine).await, StatusCode::NOT_FOUND);
}

#[tokio::test(flavor = "multi_thread")]
async fn favorites_follow_visibility() {
    let server = Server::start().await;
    let (owner, member, viewer, _outsider) = team(&server).await;
    let fav = owner.page("Favorite me").await;
    let second = owner.page("Me too").await;
    owner.share(fav, viewer.email(), ShareRole::Viewer).await;
    owner.share(second, viewer.email(), ShareRole::Viewer).await;

    let mut live = server.live(&viewer).await;
    viewer.favorite(fav, true).await.unwrap();
    live.invalidated(Topic::Favorites).await;
    viewer.favorite(second, true).await.unwrap();
    viewer.favorite(fav, true).await.unwrap();
    // In the order they were added, in whichever workspace's sidebar.
    assert_eq!(viewer.tree(viewer.ws).await.favorites, vec![fav, second]);
    assert_eq!(viewer.tree(owner.ws).await.favorites, vec![fav, second]);
    // Others' favorites are their own.
    assert!(owner.tree(owner.ws).await.favorites.is_empty());
    expect_status(member.favorite(fav, true).await, StatusCode::NOT_FOUND);

    // Losing access hides the favorite; it comes back with the access.
    owner.unshare(fav, viewer.email()).await.unwrap();
    assert_eq!(viewer.tree(viewer.ws).await.favorites, vec![second]);
    owner.share(fav, viewer.email(), ShareRole::Viewer).await;
    assert_eq!(viewer.tree(viewer.ws).await.favorites, vec![fav, second]);

    viewer.favorite(fav, false).await.unwrap();
    assert_eq!(viewer.tree(viewer.ws).await.favorites, vec![second]);
}

#[tokio::test(flavor = "multi_thread")]
async fn breadcrumbs_show_only_visible_ancestors() {
    let server = Server::start().await;
    let (owner, member, viewer, _outsider) = team(&server).await;
    let invitee = server.signup("invitee@example.com").await;
    let root = owner.page("Root").await;
    let middle = owner.sub_page(root, "Middle").await;
    let leaf = owner.sub_page(middle, "Leaf").await;
    owner.share(middle, invitee.email(), ShareRole::Viewer).await;
    owner.share(middle, member.email(), ShareRole::Editor).await;

    let crumbs = |d: note_core::api::PageDetail| d.ancestors.iter().map(|c| c.title.clone()).collect::<Vec<_>>();
    let mine = owner.detail(leaf).await.unwrap();
    assert_eq!(crumbs(mine.clone()), vec!["Root", "Middle"]);
    assert_eq!(mine.workspace_role, Some(Role::Owner));
    assert!(owner.detail(root).await.unwrap().ancestors.is_empty());

    let theirs = invitee.detail(leaf).await.unwrap();
    assert_eq!(crumbs(theirs.clone()), vec!["Middle"]);
    assert_eq!(theirs.ancestors[0].id, middle);
    assert_eq!((theirs.page.access, theirs.workspace_role), (Access::View, None));
    assert!(invitee.detail(middle).await.unwrap().ancestors.is_empty());
    expect_status(invitee.detail(root).await, StatusCode::NOT_FOUND);

    let members = member.detail(leaf).await.unwrap();
    assert_eq!(crumbs(members.clone()), vec!["Middle"]);
    assert_eq!((members.page.access, members.workspace_role), (Access::Edit, Some(Role::Editor)));
    expect_status(viewer.detail(leaf).await, StatusCode::NOT_FOUND);
}

#[tokio::test(flavor = "multi_thread")]
async fn sub_page_blocks_follow_the_tree() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let editor = server.signup("editor@example.com").await;
    let ws = owner.ws;
    let parent = owner.page("Parent").await;

    // Sidebar creation adds a block (in place of the lone empty paragraph).
    let c = create(&owner, ws, Some(parent), "C", true).await.id;
    let body = server.body(&owner, parent).await;
    assert_eq!(body.subpages(), vec![c]);
    assert_eq!(body.kinds(), vec![note_core::doc::BlockType::Subpage]);
    let d = create(&owner, ws, Some(parent), "D", true).await.id;
    assert_eq!(server.body(&owner, parent).await.subpages(), vec![c, d]);
    // The editor's `/page` command adds its own block: none from the server.
    let e = create(&owner, ws, Some(parent), "E", false).await.id;
    assert_eq!(server.body(&owner, parent).await.subpages(), vec![c, d]);

    // Trash removes the block, restore brings it back.
    owner.trash(c).await.unwrap();
    assert_eq!(server.body(&owner, parent).await.subpages(), vec![d]);
    owner.restore(c).await.unwrap();
    assert_eq!(server.body(&owner, parent).await.subpages(), vec![d, c]);

    // Moving takes it along.
    let other = owner.page("Other parent").await;
    owner.move_page(d, Some(other), "a0").await.unwrap();
    assert_eq!(server.body(&owner, parent).await.subpages(), vec![c]);
    assert_eq!(server.body(&owner, other).await.subpages(), vec![d]);
    owner.move_page(e, Some(other), "a1").await.unwrap();
    assert_eq!(server.body(&owner, other).await.subpages(), vec![d, e]);
    // Reordering within the same parent changes nothing.
    owner.move_page(d, Some(other), "a2").await.unwrap();
    assert_eq!(server.body(&owner, other).await.subpages(), vec![d, e]);
    owner.move_page(e, None, "aZ").await.unwrap();
    assert_eq!(server.body(&owner, other).await.subpages(), vec![d]);

    // A parent with text keeps it; the block goes after it.
    let notes = owner.page("Notes").await;
    write_body(&server, &owner, notes, &["Intro"]).await;
    let f = create(&owner, ws, Some(notes), "F", true).await.id;
    let body = server.body(&owner, notes).await;
    assert_eq!(body.texts(), vec!["Intro"]);
    assert_eq!(body.subpages(), vec![f]);
    let kinds = body.kinds();
    assert_eq!(kinds.last(), Some(&note_core::doc::BlockType::Subpage));

    // An invitee's new sub-page shows in the owner's page too.
    owner.share(notes, editor.email(), ShareRole::Editor).await;
    let g = create(&editor, ws, Some(notes), "G", true).await.id;
    assert_eq!(server.body(&owner, notes).await.subpages(), vec![f, g]);
}

#[tokio::test(flavor = "multi_thread")]
async fn sub_page_blocks_reach_open_editors() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let parent = owner.page("Parent").await;
    let mut live = server.live(&owner).await;
    let doc = live.open(parent).await.unwrap();

    let child = create(&owner, owner.ws, Some(parent), "Child", true).await.id;
    live.receive_until(&doc, "the sub-page block", |d| d.subpages() == vec![child]).await;
    owner.trash(child).await.unwrap();
    live.receive_until(&doc, "the block to go", |d| d.subpages().is_empty()).await;
    // The open copy and the server agree.
    assert_eq!(server.body(&owner, parent).await.view(), doc.view());
}

#[tokio::test(flavor = "multi_thread")]
async fn tree_changes_are_announced_to_the_workspace_and_sharees() {
    let server = Server::start().await;
    let (owner, member, _viewer, outsider) = team(&server).await;
    let invitee = server.signup("invitee@example.com").await;
    let shared = owner.page("Shared").await;
    owner.share(shared, invitee.email(), ShareRole::Viewer).await;

    let mut lives = Vec::new();
    for user in [&owner, &member, &invitee, &outsider] {
        lives.push(server.live(user).await);
    }
    owner.rename(shared, "Renamed").await.unwrap();
    let topic = Topic::Pages { workspace: owner.ws };
    for live in &mut lives[..3] {
        live.invalidated(topic.clone()).await;
    }
    lives[3].not_invalidated(topic).await;
    // Nothing about the page itself goes to people who can't see it.
    lives[3].assert_none("anything", |m| !matches!(m, ServerMsg::Pong)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn racing_moves_never_make_a_cycle() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let editor = server.signup("editor@example.com").await;
    let root = owner.page("Shared root").await;
    owner.share(root, editor.email(), ShareRole::Editor).await;
    for _ in 0..10 {
        let a = owner.sub_page(root, "A").await;
        let b = owner.sub_page(root, "B").await;
        let (ab, ba) = tokio::join!(owner.move_page(a, Some(b), "a0"), editor.move_page(b, Some(a), "a0"));
        assert_eq!([ab.is_ok(), ba.is_ok()].iter().filter(|ok| **ok).count(), 1, "{ab:?} {ba:?}");
        let pa = parent_of(&owner, a).await;
        let pb = parent_of(&owner, b).await;
        assert!(!(pa == Some(b) && pb == Some(a)), "a cycle");
        // Both still reachable from the root.
        assert!(pa == Some(root) || pb == Some(root));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_deleted_pages_id_taken_elsewhere_reaches_none_of_its_old_files() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let outsider = server.signup("outsider@example.com").await;
    let page = owner.page("Gone").await;
    let file = owner.upload(page, "left.png", "image/png", PNG).await.unwrap();
    owner.trash(page).await.unwrap();
    owner.delete_forever(page).await.unwrap();

    // Page ids are chosen by clients, so someone else may take it in their own workspace.
    let req = CreatePage { id: Some(page), workspace_id: outsider.ws, title: "Reborn".into(), ..Default::default() };
    let reborn: Page = outsider.api.post("/api/pages", &req).await.unwrap();
    assert_eq!((reborn.id, reborn.access), (page, Access::Full));
    expect_status(outsider.api.download(&format!("/api/assets/{}", file.id)).await, StatusCode::NOT_FOUND);
    assert!(!server.path(&format!("assets/{}/{page}/{}-left.png", owner.ws, file.id)).exists());
    // Its body starts fresh, and its own uploads go to its own workspace's folder.
    assert!(server.body(&outsider, page).await.texts().is_empty());
    let mine = outsider.upload(page, "new.png", "image/png", PNG).await.unwrap();
    assert!(server.path(&format!("assets/{}/{page}/{}-new.png", outsider.ws, mine.id)).exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_editor_cannot_trash_a_page_shared_with_them_directly_inside_another() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let editor = server.signup("editor@example.com").await;
    let top = owner.page("Top").await;
    let middle = owner.sub_page(top, "Middle").await;
    let inner = owner.sub_page(middle, "Inner").await;
    let other = owner.sub_page(top, "Other").await;
    owner.share(top, editor.email(), ShareRole::Editor).await;
    owner.share(inner, editor.email(), ShareRole::Editor).await;
    // "Middle" holds "Inner", which was shared with the editor directly: that's its owner's
    // to trash.
    expect_status(editor.trash(middle).await, StatusCode::FORBIDDEN);
    assert!(!is_trashed(&owner, middle).await && !is_trashed(&owner, inner).await);
    // Pages that came only with "Top" are the editor's to trash.
    editor.trash(other).await.unwrap();
    assert!(is_trashed(&owner, other).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn restoring_brings_back_the_blocks_of_sub_pages_trashed_earlier() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let top = owner.page("Top").await;
    let child = create(&owner, owner.ws, Some(top), "Child", true).await.id;
    let grandchild = create(&owner, owner.ws, Some(child), "Grandchild", true).await.id;
    // The child goes to the trash on its own (its block leaves "Top"), later "Top" too.
    owner.trash(child).await.unwrap();
    eventually("the child's block to leave Top", || async { (!server.body(&owner, top).await.subpages().contains(&child)).then_some(()) }).await;
    owner.trash(top).await.unwrap();
    owner.restore(top).await.unwrap();
    assert!(!is_trashed(&owner, child).await && !is_trashed(&owner, grandchild).await, "the whole subtree is back");
    eventually("the child's block in Top", || async { server.body(&owner, top).await.subpages().contains(&child).then_some(()) }).await;
    assert_eq!(server.body(&owner, child).await.subpages(), vec![grandchild], "the grandchild's block stayed, once");
}

#[tokio::test(flavor = "multi_thread")]
async fn links_leave_out_trashed_pages() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let a = owner.page("A").await;
    let b = owner.page("B").await;
    let mut live = server.live(&owner).await;
    let doc = live.open(a).await.unwrap();
    live.edit(&doc, append_link("B", b)).await;
    eventually("the link", || async { owner.links(owner.ws).await.unwrap().iter().any(|l| l.source == a && l.target == b).then_some(()) }).await;
    owner.trash(b).await.unwrap();
    assert!(owner.links(owner.ws).await.unwrap().is_empty(), "a link to a trashed page isn't drawn");
    owner.restore(b).await.unwrap();
    assert_eq!(owner.links(owner.ws).await.unwrap().len(), 1, "…and is back with it");
    live.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn copying_a_page_copies_its_sub_pages_and_files() {
    use note_core::api::{Asset, CopyPage};
    use note_core::doc::{BlockProps, BlockType, NewBlock, Placement, ROOT};
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let ws = owner.ws;
    let home = owner.page("Home").await;
    let a = create(&owner, ws, Some(home), "A", true).await.id;
    let a1 = create(&owner, ws, Some(a), "A1", true).await.id;
    let gone = create(&owner, ws, Some(a), "Gone", true).await.id;
    owner.trash(gone).await.unwrap();
    let file: Asset = owner.upload(a, "pic.png", "image/png", PNG).await.unwrap();
    let mut live = server.live(&owner).await;
    let doc = live.open(a).await.unwrap();
    let image = NewBlock::new(BlockType::Image).with_props(BlockProps { asset: file.id.to_string(), ..Default::default() });
    live.edit(&doc, move |blocks, txn| {
        blocks.insert(txn, &image, &Placement::End(ROOT.into()));
    })
    .await;
    live.close().await;

    // Pasted under Home: a copy of A with a copy of A1 (not of the page trashed before), and
    // of the file. Home's body is the pasting client's to change.
    let pasted = Id::new_v4();
    let copy: Page = owner.api.post(&format!("/api/pages/{a}/copy"), &CopyPage { id: pasted, parent_id: Some(home) }).await.unwrap();
    assert_eq!((copy.id, copy.parent_id, copy.title.as_str()), (pasted, Some(home), "A"));
    let body = eventually("the copy's body", || async {
        let body = server.body(&owner, pasted).await;
        (body.subpages().len() == 1).then_some(body)
    })
    .await;
    let a1_copy = body.subpages()[0];
    assert_ne!(a1_copy, a1);
    let detail = owner.detail(a1_copy).await.unwrap();
    assert_eq!((detail.page.title.as_str(), detail.page.parent_id), ("A1", Some(pasted)));
    let view = body.view();
    let copied_file = view.walk().into_iter().find(|(b, _)| b.kind == BlockType::Image).map(|(b, _)| b.props.asset.clone()).unwrap();
    assert_ne!(copied_file, file.id.to_string());
    assert_eq!(server.body(&owner, home).await.subpages(), vec![a]);
    expect_status(owner.api.post::<Page>(&format!("/api/pages/{a}/copy"), &CopyPage { id: pasted, parent_id: Some(home) }).await, StatusCode::CONFLICT);

    // The original deleted for good: the copy keeps its pages and its file.
    owner.trash(a).await.unwrap();
    owner.delete_forever(a).await.unwrap();
    assert!(!is_trashed(&owner, pasted).await && !is_trashed(&owner, a1_copy).await);
    assert_eq!(owner.api.download(&format!("/api/assets/{copied_file}")).await.unwrap().bytes, PNG);

    // A cut leaves the page in the trash: pasting copies it with the pages that went with it.
    let b = create(&owner, ws, Some(home), "B", true).await.id;
    create(&owner, ws, Some(b), "B1", true).await;
    owner.trash(b).await.unwrap();
    let pasted = Id::new_v4();
    let copy: Page = owner.api.post(&format!("/api/pages/{b}/copy"), &CopyPage { id: pasted, parent_id: Some(home) }).await.unwrap();
    assert!(copy.is_live());
    assert_eq!(server.body(&owner, pasted).await.subpages().len(), 1);
}
