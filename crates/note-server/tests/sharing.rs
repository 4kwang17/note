//! Sharing pages by email (spec: page sharing): who gets which access, inheritance down the
//! tree, managing shares, creator-less pages and what the sidebar is given.

mod common;

use common::*;
use note_core::api::{Access, Id, InheritedShare, PageShare, Role, ServerMsg, ShareEntry, ShareRole, Topic};

/// Owner with a page "Root" and its sub-page "Child", shared with an editor and a viewer
/// (who are not workspace members); plus a workspace editor and an outsider.
struct Setup {
    owner: User,
    editor: User,
    viewer: User,
    member: User,
    outsider: User,
    root: Id,
    child: Id,
}

async fn setup(server: &Server) -> Setup {
    let owner = server.signup_named("owner@example.com", "Olive Owner").await;
    let editor = server.signup_named("editor@example.com", "Ed Invitee").await;
    let viewer = server.signup_named("viewer@example.com", "Vi Invitee").await;
    let member = server.signup_named("member@example.com", "Mem Ber").await;
    let outsider = server.signup_named("outsider@example.com", "Out Sider").await;
    server.add_member(&owner, owner.ws, &member, Role::Editor).await;
    let root = owner.page("Root").await;
    let child = owner.sub_page(root, "Child").await;
    owner.share(root, editor.email(), ShareRole::Editor).await;
    owner.share(root, viewer.email(), ShareRole::Viewer).await;
    Setup { owner, editor, viewer, member, outsider, root, child }
}

#[tokio::test(flavor = "multi_thread")]
async fn shares_give_view_or_edit_access_to_the_page_and_its_sub_pages() {
    let server = Server::start().await;
    let Setup { owner, editor, viewer, member, outsider, root, child } = setup(&server).await;
    let ws = owner.ws;

    for (user, access) in [(&owner, Some(Access::Full)), (&editor, Some(Access::Edit)), (&viewer, Some(Access::View)), (&member, None), (&outsider, None)] {
        assert_eq!(user.access(root).await, access, "{}", user.email());
        assert_eq!(user.access(child).await, access, "{}", user.email());
    }

    // Viewers read, nothing more.
    let forbidden = StatusCode::FORBIDDEN;
    expect_status(viewer.rename(child, "hacked").await, forbidden);
    expect_status(viewer.try_create_page(ws, Some(child), "nope").await, forbidden);
    expect_status(viewer.trash(child).await, forbidden);
    expect_status(viewer.delete_forever(child).await, forbidden);
    expect_status(viewer.upload(child, "a.txt", "text/plain", b"a").await, forbidden);
    expect_status(viewer.try_share(child, "new@example.com", ShareRole::Viewer).await, forbidden);
    expect_status(viewer.move_page(child, Some(root), "a5").await, forbidden);
    assert_eq!(owner.detail(child).await.unwrap().page.title, "Child");

    // Editors edit and add sub-pages, which are theirs and still the owner's.
    assert_eq!(editor.rename(child, "Child (edited)").await.unwrap().title, "Child (edited)");
    let grandchild = editor.create_page(ws, Some(child), "Grandchild").await.id;
    for (user, access) in [(&editor, Access::Full), (&owner, Access::Full), (&viewer, Access::View)] {
        assert_eq!(user.access(grandchild).await, Some(access));
    }
    assert_eq!(member.access(grandchild).await, None);
    // Only owners delete forever or share.
    expect_status(editor.delete_forever(child).await, forbidden);
    expect_status(editor.try_share(child, "new@example.com", ShareRole::Viewer).await, forbidden);
    assert!(owner.detail(child).await.is_ok());

    // Invitees find the pages in their own sidebar.
    let tree = viewer.tree(viewer.ws).await;
    let shared: Vec<(Id, Access)> = tree.pages.iter().filter(|p| p.workspace_id == ws).map(|p| (p.id, p.access)).collect();
    assert_eq!(shared.len(), 3);
    assert!(shared.contains(&(root, Access::View)) && shared.contains(&(child, Access::View)) && shared.contains(&(grandchild, Access::View)));
}

#[tokio::test(flavor = "multi_thread")]
async fn sub_pages_added_later_are_shared_too() {
    let server = Server::start().await;
    let Setup { owner, editor, viewer, member, root, .. } = setup(&server).await;
    let later = owner.sub_page(root, "Later").await;
    let deeper = owner.sub_page(later, "Deeper").await;
    for page in [later, deeper] {
        assert_eq!(viewer.access(page).await, Some(Access::View));
        assert_eq!(editor.access(page).await, Some(Access::Edit));
        assert_eq!(member.access(page).await, None);
    }
    // Moving a private page under the shared one shares it as well.
    let private = owner.page("Was private").await;
    assert_eq!(viewer.access(private).await, None);
    owner.move_page(private, Some(root), "a5").await.unwrap();
    assert_eq!(viewer.access(private).await, Some(Access::View));
    // And moving it out stops that.
    owner.move_page(private, None, "a5").await.unwrap();
    assert_eq!(viewer.access(private).await, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn shares_match_emails_case_insensitively_even_before_sign_up() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let page = owner.page("For Bob").await;
    let child = owner.sub_page(page, "Bob's child").await;
    let list = owner.share(page, "  Bob@X.Test ", ShareRole::Editor).await;
    assert_eq!(list.direct, vec![ShareEntry { email: "bob@x.test".into(), role: ShareRole::Editor, name: None }]);

    // Bob signs up later, typing his address differently.
    let bob = server.signup_named("BOB@x.TEST", "Bob").await;
    assert_eq!(bob.access(page).await, Some(Access::Edit));
    assert_eq!(bob.access(child).await, Some(Access::Edit));
    let mut live = server.live(&bob).await;
    assert_eq!(live.open(child).await.unwrap().access, Access::Edit);
    // Now the list shows his name.
    let list = owner.shares(page).await.unwrap();
    assert_eq!(list.direct[0].name.as_deref(), Some("Bob"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_strongest_share_on_the_chain_wins() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let user = server.signup("user@example.com").await;
    let root = owner.page("Chain root").await;
    let child = owner.sub_page(root, "Chain child").await;
    let leaf = owner.sub_page(child, "Chain leaf").await;
    owner.share(root, user.email(), ShareRole::Viewer).await;
    owner.share(child, user.email(), ShareRole::Editor).await;

    assert_eq!(user.access(root).await, Some(Access::View));
    assert_eq!(user.access(child).await, Some(Access::Edit));
    assert_eq!(user.access(leaf).await, Some(Access::Edit));
    // A viewer share below an editor share doesn't lower it.
    owner.share(leaf, user.email(), ShareRole::Viewer).await;
    assert_eq!(user.access(leaf).await, Some(Access::Edit));

    owner.unshare(child, user.email()).await.unwrap();
    assert_eq!(user.access(child).await, Some(Access::View));
    assert_eq!(user.access(leaf).await, Some(Access::View));
    owner.unshare(root, user.email()).await.unwrap();
    assert_eq!(user.access(child).await, None);
    assert_eq!(user.access(leaf).await, Some(Access::View));
    owner.unshare(leaf, user.email()).await.unwrap();
    assert_eq!(user.access(leaf).await, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_share_beats_the_workspace_role() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let ws_viewer = server.signup("wsviewer@example.com").await;
    server.add_member(&owner, owner.ws, &ws_viewer, Role::Viewer).await;
    let page = owner.page("Beats role").await;
    assert_eq!(ws_viewer.access(page).await, None);

    owner.share(page, ws_viewer.email(), ShareRole::Editor).await;
    assert_eq!(ws_viewer.rename(page, "Edited by a viewer").await.unwrap().title, "Edited by a viewer");
    // Still no top-level pages for a workspace viewer.
    expect_status(ws_viewer.try_create_page(owner.ws, None, "Nope").await, StatusCode::FORBIDDEN);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_owners_manage_shares_and_never_with_themselves() {
    let server = Server::start().await;
    let Setup { owner, editor, viewer, outsider, root, child, .. } = setup(&server).await;
    owner.share(root, "dave@example.com", ShareRole::Viewer).await;

    for user in [&editor, &viewer] {
        expect_status(user.try_share(root, "new@example.com", ShareRole::Viewer).await, StatusCode::FORBIDDEN);
        // Existing shares can't be changed or removed either (their own included).
        expect_status(user.try_share(root, "dave@example.com", ShareRole::Editor).await, StatusCode::FORBIDDEN);
        expect_status(user.unshare(root, "dave@example.com").await, StatusCode::FORBIDDEN);
        expect_status(user.unshare(root, user.email()).await, StatusCode::FORBIDDEN);
        expect_status(user.try_share(child, "new@example.com", ShareRole::Viewer).await, StatusCode::FORBIDDEN);
    }
    expect_status(outsider.try_share(root, "new@example.com", ShareRole::Viewer).await, StatusCode::NOT_FOUND);
    expect_status(outsider.unshare(root, "dave@example.com").await, StatusCode::NOT_FOUND);
    expect_status(owner.try_share(Id::new_v4(), "new@example.com", ShareRole::Viewer).await, StatusCode::NOT_FOUND);

    for me in [owner.email().to_owned(), format!("  {}  ", owner.email().to_uppercase())] {
        let message = expect_status(owner.try_share(root, &me, ShareRole::Editor).await, StatusCode::BAD_REQUEST);
        assert_eq!(message, "You can't share a page with yourself");
    }
    for bad in ["nope", "@example.com", "a b@example.com", ""] {
        expect_status(owner.try_share(root, bad, ShareRole::Viewer).await, StatusCode::BAD_REQUEST);
    }

    let list = owner.shares(root).await.unwrap();
    let mut emails: Vec<(&str, ShareRole)> = list.direct.iter().map(|s| (s.email.as_str(), s.role)).collect();
    emails.sort_by_key(|(e, _)| *e);
    assert_eq!(emails, vec![("dave@example.com", ShareRole::Viewer), ("editor@example.com", ShareRole::Editor), ("viewer@example.com", ShareRole::Viewer)]);
    assert_eq!(viewer.access(root).await, Some(Access::View));
    assert_eq!(editor.access(root).await, Some(Access::Edit));
}

#[tokio::test(flavor = "multi_thread")]
async fn re_sharing_changes_the_role_and_unsharing_takes_access_away() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let carol = server.signup_named("carol@example.com", "Carol").await;
    let page = owner.page("Carol's").await;
    let child = owner.sub_page(page, "Carol's child").await;

    owner.share(page, "carol@example.com", ShareRole::Viewer).await;
    assert_eq!(carol.access(child).await, Some(Access::View));
    let list = owner.share(page, "CAROL@example.com", ShareRole::Editor).await;
    assert_eq!(list.direct, vec![ShareEntry { email: "carol@example.com".into(), role: ShareRole::Editor, name: Some("Carol".into()) }]);
    assert_eq!(carol.access(child).await, Some(Access::Edit));

    let list = owner.unshare(page, " Carol@Example.com ").await.unwrap();
    assert!(list.direct.is_empty());
    assert_eq!(carol.access(page).await, None);
    assert_eq!(carol.access(child).await, None);
    assert!(!carol.tree_ids(carol.ws).await.contains(&page));
    // Unsharing someone who has no share is harmless.
    owner.unshare(page, "nobody@example.com").await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_holds_at_most_50_shares() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let editor = server.signup("editor@example.com").await;
    let page = owner.page("Popular").await;
    owner.share(page, editor.email(), ShareRole::Editor).await;
    for n in 1..=49 {
        server.sql(
            "INSERT INTO page_shares (page_id, email, role, created_at) VALUES (?, ?, 'viewer', '2026-01-01T00:00:00.000Z')",
            [page.to_string(), format!("person{n}@example.com")],
        );
    }

    // Non-owners are refused as such, not with the limit.
    let message = expect_status(editor.try_share(page, "one-too-many@example.com", ShareRole::Viewer).await, StatusCode::FORBIDDEN);
    assert!(!message.contains("maximum"), "{message}");
    let message = expect_status(owner.try_share(page, "one-too-many@example.com", ShareRole::Viewer).await, StatusCode::BAD_REQUEST);
    assert_eq!(message, "This page is shared with the maximum of 50 people");
    // Existing shares can still change role.
    owner.share(page, "person7@example.com", ShareRole::Editor).await;
    let list = owner.shares(page).await.unwrap();
    assert_eq!(list.direct.len(), 50);
    assert_eq!(list.direct.iter().find(|s| s.email == "person7@example.com").unwrap().role, ShareRole::Editor);
    // Making room lets a new one in.
    owner.unshare(page, "person1@example.com").await.unwrap();
    owner.share(page, "one-too-many@example.com", ShareRole::Viewer).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn share_lists_show_the_owner_and_inherited_shares() {
    let server = Server::start().await;
    let owner = server.signup_named("owner@example.com", "Olive").await;
    let bob = server.signup_named("bob@example.com", "Bob Builder").await;
    let stranger = server.signup("stranger@example.com").await;
    let parent = owner.page("Parent page").await;
    let child = owner.sub_page(parent, "Child page").await;
    owner.share(parent, bob.email(), ShareRole::Viewer).await;
    owner.share(child, "carol@example.com", ShareRole::Editor).await;

    let list = owner.shares(child).await.unwrap();
    assert_eq!(list.owner.as_ref().map(|u| u.id), Some(owner.id()));
    assert_eq!(list.direct, vec![ShareEntry { email: "carol@example.com".into(), role: ShareRole::Editor, name: None }]);
    assert_eq!(
        list.inherited,
        vec![InheritedShare { page_id: parent, page_title: "Parent page".into(), email: "bob@example.com".into(), role: ShareRole::Viewer }]
    );
    assert!(list.can_manage);

    let list = owner.shares(parent).await.unwrap();
    assert_eq!(list.direct, vec![ShareEntry { email: "bob@example.com".into(), role: ShareRole::Viewer, name: Some("Bob Builder".into()) }]);
    assert!(list.inherited.is_empty());

    // Invitees read the list (and learn their role) but can't manage it.
    let seen = bob.shares(child).await.unwrap();
    assert!(!seen.can_manage);
    assert_eq!(seen.owner.as_ref().map(|u| u.name.as_str()), Some("Olive"));
    assert_eq!(seen.inherited.len(), 1);
    expect_status(stranger.shares(child).await, StatusCode::NOT_FOUND);
}

#[tokio::test(flavor = "multi_thread")]
async fn creator_less_pages_belong_to_the_workspace_owners() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let leaver = server.signup("leaver@example.com").await;
    let colleague = server.signup("colleague@example.com").await;
    let co_owner = server.signup("coowner@example.com").await;
    let ws = owner.ws;
    server.add_member(&owner, ws, &leaver, Role::Editor).await;
    server.add_member(&owner, ws, &colleague, Role::Editor).await;
    server.add_member(&owner, ws, &co_owner, Role::Owner).await;
    let page = leaver.create_page(ws, None, "Left behind").await.id;
    let sub = leaver.sub_page(page, "Left behind too").await;
    assert_eq!(owner.access(page).await, None);

    // The account is deleted: its pages lose their creator.
    assert_eq!(server.sql("DELETE FROM users WHERE id = ?", [leaver.id().to_string()]), 1);
    expect_status(leaver.api.get::<note_core::api::Me>("/api/me").await, StatusCode::UNAUTHORIZED);
    for user in [&owner, &co_owner] {
        assert_eq!(user.access(page).await, Some(Access::Full));
        assert_eq!(user.access(sub).await, Some(Access::Full));
        let tree = user.tree(ws).await;
        let found = tree.pages.iter().find(|p| p.id == page).expect("in the owners' sidebar");
        assert_eq!((found.created_by, found.access), (None, Access::Full));
    }
    assert_eq!(colleague.access(page).await, None);
    assert!(!colleague.tree_ids(ws).await.contains(&page));

    // The owners manage it like their own.
    owner.rename(page, "Adopted").await.unwrap();
    owner.share(page, colleague.email(), ShareRole::Editor).await;
    assert_eq!(colleague.access(sub).await, Some(Access::Edit));
    co_owner.trash(page).await.unwrap();
    owner.delete_forever(page).await.unwrap();
    expect_status(co_owner.detail(sub).await, StatusCode::NOT_FOUND);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_page_tree_lists_shares_favorites_and_pages_shared_from_other_workspaces() {
    let server = Server::start().await;
    let alice = server.signup_named("alice@example.com", "Alice").await;
    let bob = server.signup_named("bob@example.com", "Bob").await;
    let welcome_a = alice.tree(alice.ws).await.pages[0].id;
    let welcome_b = bob.tree(bob.ws).await.pages[0].id;
    let shared = alice.page("Trip plan").await;
    let packing = alice.sub_page(shared, "Packing list").await;
    let private = alice.page("Private").await;
    alice.share(shared, bob.email(), ShareRole::Editor).await;
    let bobs = bob.create_page(alice.ws, Some(packing), "Bob's notes").await.id;
    bob.favorite(shared, true).await.unwrap();

    // Bob's own sidebar: his pages, plus the shared tree from Alice's workspace.
    let tree = bob.tree(bob.ws).await;
    let ids: Vec<Id> = tree.pages.iter().map(|p| p.id).collect();
    for id in [welcome_b, shared, packing, bobs] {
        assert!(ids.contains(&id), "{id} missing from {ids:?}");
    }
    assert!(!ids.contains(&private) && !ids.contains(&welcome_a));
    let access = |id: Id| tree.pages.iter().find(|p| p.id == id).unwrap().access;
    assert_eq!((access(shared), access(packing), access(bobs), access(welcome_b)), (Access::Edit, Access::Edit, Access::Full, Access::Full));
    assert_eq!(tree.shares, vec![PageShare { page_id: shared, email: "bob@example.com".into(), role: ShareRole::Editor, created_by: Some(alice.id()) }]);
    assert_eq!(tree.sharer_names.get(&alice.id()).map(String::as_str), Some("Alice"));
    assert_eq!(tree.favorites, vec![shared]);

    // Alice's: all of her workspace she owns, with the shares on her pages.
    let tree = alice.tree(alice.ws).await;
    let ids: Vec<Id> = tree.pages.iter().map(|p| p.id).collect();
    for id in [welcome_a, shared, packing, bobs, private] {
        assert!(ids.contains(&id));
    }
    assert!(!ids.contains(&welcome_b));
    assert_eq!(tree.shares.len(), 1);
    assert!(tree.sharer_names.is_empty() && tree.favorites.is_empty());

    // Bob isn't a member of Alice's workspace.
    expect_status(bob.try_tree(alice.ws).await, StatusCode::NOT_FOUND);
    // As a member he'd see just what is shared with him there.
    server.add_member(&alice, alice.ws, &bob, Role::Viewer).await;
    let mut ids = bob.tree_ids(alice.ws).await;
    ids.sort();
    let mut expected = vec![shared, packing, bobs];
    expected.sort();
    assert_eq!(ids, expected);

    // Unsharing takes the tree out of Bob's sidebar.
    alice.unshare(shared, bob.email()).await.unwrap();
    let ids = bob.tree_ids(bob.ws).await;
    assert!(!ids.contains(&shared) && !ids.contains(&packing));
    assert!(bob.tree(bob.ws).await.shares.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn sharing_changes_are_announced() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let invitee = server.signup("invitee@example.com").await;
    let outsider = server.signup("outsider@example.com").await;
    let page = owner.page("News").await;
    let mut owner_live = server.live(&owner).await;
    let mut invitee_live = server.live(&invitee).await;
    let mut outsider_live = server.live(&outsider).await;

    owner.share(page, invitee.email(), ShareRole::Viewer).await;
    invitee_live.invalidated(Topic::Shares).await;
    invitee_live.invalidated(Topic::Pages { workspace: owner.ws }).await;
    owner_live.invalidated(Topic::Shares).await;
    owner.unshare(page, invitee.email()).await.unwrap();
    invitee_live.invalidated(Topic::Shares).await;
    outsider_live.assert_none("a notice", |m| matches!(m, ServerMsg::Invalidate(_))).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn racing_shares_never_pass_the_limit() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let page = owner.page("Nearly full").await;
    for n in 1..=48 {
        server.sql(
            "INSERT INTO page_shares (page_id, email, role, created_at) VALUES (?, ?, 'viewer', '2026-01-01T00:00:00.000Z')",
            [page.to_string(), format!("person{n}@example.com")],
        );
    }
    let emails: Vec<String> = (0..6).map(|n| format!("racer{n}@example.com")).collect();
    let results = futures_util::future::join_all(emails.iter().map(|e| owner.try_share(page, e, ShareRole::Viewer))).await;
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 2);
    let count: i64 = server.sql_value("SELECT count(*) FROM page_shares WHERE page_id = ?", [page.to_string()]);
    assert_eq!(count, 50);
}

/// Every page endpoint against every kind of caller, on a sub-page of a shared page
/// (spec: page sharing §2.3).
#[tokio::test(flavor = "multi_thread")]
async fn the_access_matrix() {
    use note_core::api::{CreatePage, MovePage, Page, PageDetail, UpdatePage};

    let server = Server::start().await;
    let Setup { owner, editor, viewer, member, outsider, root, child } = setup(&server).await;
    let ws = owner.ws;
    let file = owner.upload(child, "f.txt", "text/plain", b"f").await.unwrap();
    let ok = StatusCode::OK;
    let (forbidden, not_found) = (StatusCode::FORBIDDEN, StatusCode::NOT_FOUND);
    let status = |r: Result<(), (StatusCode, String)>| r.err().map_or(StatusCode::OK, |e| e.0);
    let unit = |r: ApiResult<serde_json::Value>| status(r.map(|_| ()));

    // (caller, read, write, share-manage)
    let cases = [(&owner, ok, ok, ok), (&editor, ok, ok, forbidden), (&viewer, ok, forbidden, forbidden), (&member, not_found, not_found, not_found), (&outsider, not_found, not_found, not_found)];
    for (user, read, write, manage) in cases {
        let who = user.email();
        let api = &user.api;
        assert_eq!(unit(api.get::<PageDetail>(&format!("/api/pages/{child}")).await.map(|_| serde_json::Value::Null)), read, "{who} detail");
        assert_eq!(unit(api.get(&format!("/api/pages/{child}/backlinks")).await), read, "{who} backlinks");
        assert_eq!(unit(api.get(&format!("/api/pages/{child}/shares")).await), read, "{who} shares");
        assert_eq!(unit(api.put(&format!("/api/pages/{child}/favorite"), &note_core::api::SetFavorite { favorite: true }).await), read, "{who} favorite");
        assert_eq!(status(api.download(&format!("/api/assets/{}", file.id)).await.map(|_| ())), read, "{who} file");
        assert_eq!(status(api.download_query("/api/export", &[("scope", "tree"), ("page", &child.to_string())]).await.map(|_| ())), read, "{who} export");

        let renamed = api.patch::<Page>(&format!("/api/pages/{child}"), &UpdatePage { title: Some(format!("by {who}")), icon: None }).await;
        assert_eq!(status(renamed.map(|_| ())), write, "{who} rename");
        let created = api.post::<Page>("/api/pages", &CreatePage { workspace_id: ws, parent_id: Some(child), title: "sub".into(), ..Default::default() }).await;
        assert_eq!(status(created.map(|_| ())), write, "{who} create sub-page");
        let reordered = api.post::<Page>(&format!("/api/pages/{child}/move"), &MovePage { parent_id: Some(root), position: "a1".into() }).await;
        assert_eq!(status(reordered.map(|_| ())), write, "{who} reorder");
        assert_eq!(status(user.upload(child, "g.txt", "text/plain", b"g").await.map(|_| ())), write, "{who} upload");
        assert_eq!(status(user.trash(child).await), write, "{who} trash");
        if write == ok {
            assert_eq!(status(user.restore(child).await.map(|_| ())), ok, "{who} restore");
        } else {
            owner.trash(child).await.unwrap();
            assert_eq!(status(user.restore(child).await.map(|_| ())), write, "{who} restore");
            owner.restore(child).await.unwrap();
        }

        assert_eq!(status(user.try_share(child, "someone@example.com", ShareRole::Viewer).await.map(|_| ())), manage, "{who} share");
        assert_eq!(status(user.unshare(child, "someone@example.com").await.map(|_| ())), manage, "{who} unshare");
        // Deleting forever: owners only, on a trashed page.
        let doomed = owner.sub_page(child, "Doomed").await;
        owner.trash(doomed).await.unwrap();
        assert_eq!(status(user.delete_forever(doomed).await), manage, "{who} delete forever");
        if manage != ok {
            owner.delete_forever(doomed).await.unwrap();
        }

        // Live: the access the page opens with, and whether edits count.
        let mut live = server.live(user).await;
        let opened = live.open(child).await;
        match read {
            StatusCode::OK => assert_eq!(opened.unwrap().access, user.access(child).await.unwrap(), "{who} live access"),
            _ => assert!(opened.is_err(), "{who} opened the page"),
        }
    }
    // The child is where it was, and live.
    let page = owner.detail(child).await.unwrap().page;
    assert_eq!((page.parent_id, page.deleted_at), (Some(root), None));
}
