//! The live channel (`/api/ws`): body sync between clients, catching up after working
//! offline, read-only and lost access, presence, saving (also across restarts) and what the
//! server derives from saved bodies (search text, `[[links]]`, backlinks).

mod common;

use std::time::Duration;

use common::*;
use note_core::api::{Access, ClientMsg, Cursor, Id, PageLink, Presence, Role, ServerMsg, ShareRole, Topic};

async fn ping(live: &mut Live) {
    live.send(&ClientMsg::Ping).await;
    live.wait_for("pong", |m| matches!(m, ServerMsg::Pong).then_some(())).await;
}

/// `page`'s saved search text.
fn saved_text(server: &Server, page: Id) -> String {
    server.sql_value("SELECT content_text FROM pages WHERE id = ?", [page.to_string()])
}

#[tokio::test(flavor = "multi_thread")]
async fn two_clients_see_each_others_updates() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let editor = server.signup("editor@example.com").await;
    let page = owner.page("Together").await;
    owner.share(page, editor.email(), ShareRole::Editor).await;

    let mut a = server.live(&owner).await;
    let mut b = server.live(&editor).await;
    let doc_a = a.open(page).await.unwrap();
    let doc_b = b.open(page).await.unwrap();
    assert_eq!((doc_a.access, doc_b.access), (Access::Full, Access::Edit));

    a.edit(&doc_a, append("Hello from A")).await;
    b.receive_until(&doc_b, "A's line", |d| d.texts() == vec!["Hello from A"]).await;
    b.edit(&doc_b, append("Hi from B")).await;
    a.receive_until(&doc_a, "B's line", |d| d.texts() == vec!["Hello from A", "Hi from B"]).await;
    assert_eq!(doc_a.view(), doc_b.view());
    // The sender doesn't get its own update back.
    a.assert_none("an echo", |m| matches!(m, ServerMsg::Update { .. })).await;
    // A third client opening the page gets the merged body.
    assert_eq!(server.body(&owner, page).await.view(), doc_a.view());
}

#[tokio::test(flavor = "multi_thread")]
async fn offline_edits_catch_up_through_the_state_vector_exchange() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let editor = server.signup("editor@example.com").await;
    let page = owner.page("Offline").await;
    owner.share(page, editor.email(), ShareRole::Editor).await;

    let mut a = server.live(&owner).await;
    let mut doc_a = a.open(page).await.unwrap();
    a.close().await;
    // A works offline while B keeps editing.
    doc_a.change(append("written offline"));
    let mut b = server.live(&editor).await;
    let doc_b = b.open(page).await.unwrap();
    b.edit(&doc_b, append("written online")).await;
    ping(&mut b).await;

    // A comes back: subscribing with its state vector brings B's edit…
    let mut a = server.live(&owner).await;
    a.subscribe(&mut doc_a).await.unwrap();
    let texts = doc_a.texts();
    assert!(texts.contains(&"written offline".to_owned()) && texts.contains(&"written online".to_owned()), "{texts:?}");
    // …and A sends what the server is missing.
    a.push_missing(&doc_a).await;
    b.receive_until(&doc_b, "A's offline line", |d| d.texts().contains(&"written offline".to_owned())).await;
    assert_eq!(doc_a.view(), doc_b.view());
    assert_eq!(server.body(&editor, page).await.view(), doc_a.view());

    // Subscribing again with an up-to-date state vector brings nothing new.
    let mut c = server.live(&owner).await;
    let before = doc_a.view();
    c.subscribe(&mut doc_a).await.unwrap();
    assert_eq!(doc_a.view(), before);
}

#[tokio::test(flavor = "multi_thread")]
async fn viewers_updates_are_refused_and_not_applied() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let viewer = server.signup("viewer@example.com").await;
    let page = owner.page("Read only").await;
    owner.share(page, viewer.email(), ShareRole::Viewer).await;

    let mut a = server.live(&owner).await;
    let doc_a = a.open(page).await.unwrap();
    let mut v = server.live(&viewer).await;
    let doc_v = v.open(page).await.unwrap();
    assert_eq!(doc_v.access, Access::View);

    v.edit(&doc_v, append("viewer was here")).await;
    let reason = v.denied(page).await;
    assert_eq!(reason, "You can't edit this page");
    a.assert_none("the viewer's update", |m| matches!(m, ServerMsg::Update { .. })).await;
    assert!(server.body(&owner, page).await.texts().is_empty());

    // The viewer still follows the owner's edits.
    a.edit(&doc_a, append("owner's line")).await;
    v.receive_until(&doc_v, "the owner's line", |d| d.texts().contains(&"owner's line".to_owned())).await;
    // An update without a subscription goes nowhere either (it is dropped quietly).
    let other = owner.page("Elsewhere").await;
    v.send_update(other, &doc_v.full_state()).await;
    ping(&mut v).await;
    assert!(server.body(&owner, other).await.texts().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn people_without_access_are_denied() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let member = server.signup("member@example.com").await;
    let outsider = server.signup("outsider@example.com").await;
    server.add_member(&owner, owner.ws, &member, Role::Editor).await;
    let page = owner.page("Private").await;
    let mut a = server.live(&owner).await;
    let doc_a = a.open(page).await.unwrap();

    for user in [&member, &outsider] {
        let mut live = server.live(user).await;
        let reason = live.open(page).await.err().expect("denied");
        assert_eq!(reason, "You don't have access to this page");
        // Their updates go nowhere.
        let fake = LiveDoc::new(page);
        fake.change(append("injected"));
        live.send_update(page, &fake.full_state()).await;
        ping(&mut live).await;
        a.assert_none("the injected update", |m| matches!(m, ServerMsg::Update { .. })).await;
        a.edit(&doc_a, append(&format!("not for {}", user.email()))).await;
        live.assert_none("an update", |m| matches!(m, ServerMsg::Update { .. })).await;
    }
    assert!(!server.body(&owner, page).await.texts().contains(&"injected".to_owned()));
    let mut live = server.live(&owner).await;
    assert!(live.open(Id::new_v4()).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn share_changes_while_subscribed_change_the_access() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let user = server.signup("user@example.com").await;
    let root = owner.page("Root").await;
    let child = owner.sub_page(root, "Child").await;
    owner.share(root, user.email(), ShareRole::Viewer).await;

    let mut a = server.live(&owner).await;
    let doc_a = a.open(child).await.unwrap();
    let mut u = server.live(&user).await;
    let doc_u = u.open(child).await.unwrap();
    assert_eq!(doc_u.access, Access::View);

    // Viewer → editor: told, and edits go through.
    owner.share(root, user.email(), ShareRole::Editor).await;
    let access = u
        .wait_for("access changed", |m| match m {
            ServerMsg::AccessChanged { page, access } if *page == child => Some(*access),
            _ => None,
        })
        .await;
    assert_eq!(access, Access::Edit);
    u.edit(&doc_u, append("now an editor")).await;
    a.receive_until(&doc_a, "the new editor's line", |d| d.texts() == vec!["now an editor"]).await;

    // Editor → viewer: told, and edits are refused again.
    owner.share(root, user.email(), ShareRole::Viewer).await;
    let access = u
        .wait_for("access changed", |m| match m {
            ServerMsg::AccessChanged { page, access } if *page == child => Some(*access),
            _ => None,
        })
        .await;
    assert_eq!(access, Access::View);
    u.edit(&doc_u, append("still an editor?")).await;
    u.denied(child).await;
    a.assert_none("the refused line", |m| matches!(m, ServerMsg::Update { .. })).await;

    // Unsharing ends the subscription.
    owner.unshare(root, user.email()).await.unwrap();
    let reason = u.denied(child).await;
    assert_eq!(reason, "You no longer have access to this page");
    a.edit(&doc_a, append("after the unshare")).await;
    u.assert_none("an update", |m| matches!(m, ServerMsg::Update { .. })).await;
    u.edit(&doc_u, append("let me in")).await;
    ping(&mut u).await;
    // Others' subscriptions are untouched.
    ping(&mut a).await;
    assert!(!server.body(&owner, child).await.texts().contains(&"let me in".to_owned()));
}

#[tokio::test(flavor = "multi_thread")]
async fn moving_a_page_out_of_a_shared_page_ends_the_invitees_subscription() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let user = server.signup("user@example.com").await;
    let root = owner.page("Shared root").await;
    let child = owner.sub_page(root, "Moving out").await;
    owner.share(root, user.email(), ShareRole::Editor).await;
    let mut u = server.live(&user).await;
    u.open(child).await.unwrap();

    owner.move_page(child, None, "a5").await.unwrap();
    u.denied(child).await;
    assert_eq!(user.access(child).await, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_a_page_forever_ends_its_subscriptions() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let user = server.signup("user@example.com").await;
    let page = owner.page("Doomed").await;
    let child = owner.sub_page(page, "Doomed child").await;
    owner.share(page, user.email(), ShareRole::Viewer).await;
    let mut u = server.live(&user).await;
    u.open(child).await.unwrap();

    owner.trash(page).await.unwrap();
    owner.delete_forever(page).await.unwrap();
    assert_eq!(u.denied(child).await, "This page was deleted");
    assert!(u.open(child).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn presence_is_relayed_and_cleared() {
    let server = Server::start().await;
    let owner = server.signup_named("owner@example.com", "Olive").await;
    let viewer = server.signup("viewer@example.com").await;
    let page = owner.page("Cursors").await;
    owner.share(page, viewer.email(), ShareRole::Viewer).await;

    let mut a = server.live(&owner).await;
    let mut b = server.live(&viewer).await;
    a.open(page).await.unwrap();
    b.open(page).await.unwrap();

    let cursor = Cursor { block: "block-1".into(), cell: None, anchor: 2, head: 5 };
    a.send(&ClientMsg::Presence { page, cursor: Some(cursor.clone()) }).await;
    let a_conn = a.connection;
    let seen = b
        .wait_for("A's presence", |m| match m {
            ServerMsg::Presence { page: p, connection, presence: Some(presence) } if *p == page && *connection == a_conn => Some(presence.clone()),
            _ => None,
        })
        .await;
    assert_eq!(seen, Presence { user: owner.id(), name: "Olive".into(), color: seen.color, cursor: Some(cursor.clone()) });
    // Viewers share their cursor too; the name falls back to the email.
    b.send(&ClientMsg::Presence { page, cursor: None }).await;
    let b_conn = b.connection;
    let theirs = a
        .wait_for("B's presence", |m| match m {
            ServerMsg::Presence { connection, presence: Some(p), .. } if *connection == b_conn => Some(p.clone()),
            _ => None,
        })
        .await;
    assert_eq!((theirs.user, theirs.name.as_str()), (viewer.id(), "viewer"));
    a.assert_none("its own presence", |m| matches!(m, ServerMsg::Presence { connection, .. } if *connection == a_conn)).await;

    // Someone joining later is told who is there.
    let mut c = server.live(&owner).await;
    c.open(page).await.unwrap();
    let mut seen = Vec::new();
    for _ in 0..2 {
        seen.push(c.wait_for("presence", |m| match m {
            ServerMsg::Presence { connection, presence: Some(_), .. } => Some(*connection),
            _ => None,
        }).await);
    }
    seen.sort();
    assert_eq!(seen, { let mut v = vec![a_conn, b_conn]; v.sort(); v });

    // Leaving clears it: by unsubscribing…
    b.unsubscribe(page).await;
    a.wait_for("B gone", |m| matches!(m, ServerMsg::Presence { connection, presence: None, .. } if *connection == b_conn).then_some(())).await;
    // …or by disconnecting.
    a.close().await;
    c.wait_for("A gone", |m| matches!(m, ServerMsg::Presence { connection, presence: None, .. } if *connection == a_conn).then_some(())).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn bodies_persist_across_a_restart() {
    let mut server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let page = owner.page("Durable").await;
    let mut live = server.live(&owner).await;
    let doc = live.open(page).await.unwrap();
    live.edit(&doc, append("first line")).await;
    live.edit(&doc, append("second line")).await;
    ping(&mut live).await;
    live.close().await;

    // Stopping saves what is open; the new server reads it back.
    server.restart().await;
    let body = server.body(&owner, page).await;
    assert_eq!(body.texts(), vec!["first line", "second line"]);
    assert_eq!(body.view(), doc.view());
    assert_eq!(owner.search_ids(owner.ws, "second line").await, vec![page]);
}

#[tokio::test(flavor = "multi_thread")]
async fn stopping_waits_for_a_save_in_progress() {
    let mut server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let page = owner.page("Saved on quit").await;
    let mut live = server.live(&owner).await;
    let doc = live.open(page).await.unwrap();

    // Another writer holds the database, so the next save has to wait for it…
    let lock = rusqlite::Connection::open(server.path("notes.sqlite3")).unwrap();
    lock.busy_timeout(Duration::from_secs(5)).unwrap();
    lock.execute_batch("BEGIN IMMEDIATE").unwrap();
    live.edit(&doc, append("the last words")).await;
    ping(&mut live).await;
    live.close().await;
    // …and the background saver (every second) is now waiting.
    tokio::time::sleep(Duration::from_millis(1500)).await;

    // Stopping meanwhile must not return before that save is done.
    let stopping = tokio::spawn(async move {
        server.stop().await;
        server
    });
    tokio::time::sleep(Duration::from_millis(300)).await;
    let returned_early = stopping.is_finished();
    lock.execute_batch("ROLLBACK").unwrap();
    let mut server = stopping.await.unwrap();
    assert!(!returned_early, "stop() returned while the page was still being saved");
    let file = rusqlite::Connection::open(server.path("notes.sqlite3")).unwrap();
    let text: String = file.query_row("SELECT content_text FROM pages WHERE id = ?", [page.to_string()], |r| r.get(0)).unwrap();
    assert_eq!(text, "the last words");
    drop(file);
    server.restart().await;
    assert_eq!(server.body(&owner, page).await.texts(), vec!["the last words"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn saved_bodies_update_the_search_text() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let page = owner.page("Zoo").await;
    let mut live = server.live(&owner).await;
    let doc = live.open(page).await.unwrap();
    live.edit(&doc, append("we saw a zebra crossing")).await;

    let hits = eventually("the body in search", || async {
        let hits = owner.search(owner.ws, "zebra").await.unwrap();
        (!hits.is_empty()).then_some(hits)
    })
    .await;
    assert_eq!(hits[0].id, page);
    let marked: Vec<&str> = hits[0].snippet.iter().filter(|p| p.hit).map(|p| p.text.as_str()).collect();
    assert_eq!(marked, vec!["zebra"]);

    // Edits replace the old text.
    live.edit(&doc, |blocks, txn| {
        let view = blocks.read(txn);
        let id = view.blocks.iter().find(|b| b.text.as_str().contains("zebra")).unwrap().id.clone();
        blocks.set_text(txn, &note_core::doc::TextTarget::block(&id), &note_core::rich::RichText::plain("a giraffe now"));
    })
    .await;
    eventually("the new text", || async { owner.search_ids(owner.ws, "giraffe").await.contains(&page).then_some(()) }).await;
    assert!(owner.search_ids(owner.ws, "zebra").await.is_empty());
    assert_eq!(saved_text(&server, page), "a giraffe now");
}

#[tokio::test(flavor = "multi_thread")]
async fn saved_bodies_update_links_and_backlinks() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let ws = owner.ws;
    let source = owner.page("Source").await;
    let target = owner.page("Target").await;
    let other = owner.page("Other").await;
    let other_ws = owner.workspace("Elsewhere").await;
    let foreign = owner.create_page(other_ws, None, "Foreign").await.id;

    let mut notices = server.live(&owner).await;
    let mut live = server.live(&owner).await;
    let doc = live.open(source).await.unwrap();
    live.edit(&doc, append_link("Target", target)).await;
    live.edit(&doc, append_link("Foreign", foreign)).await;
    live.edit(&doc, append_link("Myself", source)).await;

    let links = eventually("the link", || async {
        let links = owner.links(ws).await.unwrap();
        (!links.is_empty()).then_some(links)
    })
    .await;
    // Only links to other pages of the same workspace count.
    assert_eq!(links, vec![PageLink { source, target }]);
    notices.invalidated(Topic::Links { workspace: ws }).await;
    let back = owner.backlinks(target).await.unwrap();
    assert_eq!(back.iter().map(|c| (c.id, c.title.as_str())).collect::<Vec<_>>(), vec![(source, "Source")]);
    assert!(owner.backlinks(other).await.unwrap().is_empty());

    // Changing the links replaces them.
    live.edit(&doc, append_link("Other", other)).await;
    let target_id = target.to_string();
    live.edit(&doc, |blocks, txn| {
        let view = blocks.read(txn);
        for b in view.blocks.iter().filter(|b| b.text.segments().any(|s| s.marks.page.as_deref() == Some(target_id.as_str()))) {
            blocks.remove(txn, &b.id);
        }
    })
    .await;
    eventually("the new links", || async {
        let links = owner.links(ws).await.unwrap();
        (links == vec![PageLink { source, target: other }]).then_some(())
    })
    .await;
    assert!(owner.backlinks(target).await.unwrap().is_empty());

    // Deleting a target forever drops the links to it.
    let doomed = owner.page("Doomed target").await;
    live.edit(&doc, append_link("Doomed", doomed)).await;
    eventually("the link to the doomed page", || async { owner.links(ws).await.unwrap().iter().any(|l| l.target == doomed).then_some(()) }).await;
    owner.trash(doomed).await.unwrap();
    owner.delete_forever(doomed).await.unwrap();
    assert_eq!(owner.links(ws).await.unwrap(), vec![PageLink { source, target: other }]);

    // Trashed sources don't count as backlinks; deleted ones lose their links.
    owner.trash(source).await.unwrap();
    assert!(owner.backlinks(other).await.unwrap().is_empty());
    owner.delete_forever(source).await.unwrap();
    assert!(owner.links(ws).await.unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn links_and_backlinks_come_only_from_visible_pages() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let viewer = server.signup("viewer@example.com").await;
    let member = server.signup("member@example.com").await;
    server.add_member(&owner, owner.ws, &member, Role::Editor).await;
    let target = owner.page("Target").await;
    let shared_source = owner.page("Shared source").await;
    let private_source = owner.page("Private source").await;
    for page in [target, shared_source] {
        owner.share(page, viewer.email(), ShareRole::Viewer).await;
    }
    let mut live = server.live(&owner).await;
    for source in [shared_source, private_source] {
        let doc = live.open(source).await.unwrap();
        live.edit(&doc, append_link("Target", target)).await;
    }
    eventually("both links", || async { (owner.links(owner.ws).await.unwrap().len() == 2).then_some(()) }).await;

    let mut sources: Vec<Id> = owner.backlinks(target).await.unwrap().iter().map(|c| c.id).collect();
    sources.sort();
    let mut expected = vec![shared_source, private_source];
    expected.sort();
    assert_eq!(sources, expected);
    let theirs: Vec<Id> = viewer.backlinks(target).await.unwrap().iter().map(|c| c.id).collect();
    assert_eq!(theirs, vec![shared_source]);
    // The graph of the viewer's own workspace includes what is shared with them.
    assert_eq!(viewer.links(viewer.ws).await.unwrap(), vec![PageLink { source: shared_source, target }]);
    expect_status(viewer.links(owner.ws).await, StatusCode::NOT_FOUND);
    // A member who sees none of the pages sees none of the links.
    expect_status(member.backlinks(target).await, StatusCode::NOT_FOUND);
    assert!(member.links(owner.ws).await.unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_live_channel_needs_a_valid_session() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    assert!(Live::try_connect(&server.base, None).await.is_err());
    assert!(Live::try_connect(&server.base, Some("not-a-session")).await.is_err());
    let mut live = Live::try_connect(&server.base, Some(&owner.token)).await.unwrap();
    assert_eq!(live.user, owner.id());
    ping(&mut live).await;
    // The token may also come in the query (browsers can't set headers on WebSockets).
    let url = format!("{}/api/ws?token={}", server.base.replacen("http://", "ws://", 1), owner.token);
    assert!(tokio_tungstenite::connect_async(url).await.is_ok());
}

#[tokio::test(flavor = "multi_thread")]
async fn bad_messages_are_ignored() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let page = owner.page("Robust").await;
    let mut live = server.live(&owner).await;
    let doc = live.open(page).await.unwrap();

    use futures_util::SinkExt;
    let mut raw = tokio_tungstenite::connect_async({
        use tokio_tungstenite::tungstenite::client::IntoClientRequest;
        let mut req = format!("{}/api/ws", server.base.replacen("http://", "ws://", 1)).into_client_request().unwrap();
        req.headers_mut().insert("Authorization", format!("Bearer {}", owner.token).parse().unwrap());
        req
    })
    .await
    .unwrap()
    .0;
    raw.send(tokio_tungstenite::tungstenite::Message::text("{not json")).await.unwrap();
    raw.send(tokio_tungstenite::tungstenite::Message::binary(vec![1, 2, 3])).await.unwrap();
    // A garbage update for a page the connection follows.
    live.send_update(page, &[0xff, 0x00, 0x13, 0x37]).await;
    ping(&mut live).await;
    // Still working, body untouched.
    live.edit(&doc, append("still fine")).await;
    assert_eq!(server.body(&owner, page).await.texts(), vec!["still fine"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn losing_workspace_ownership_while_subscribed_ends_access_to_creator_less_pages() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let co_owner = server.signup("coowner@example.com").await;
    let leaver = server.signup("leaver@example.com").await;
    let ws = owner.ws;
    server.add_member(&owner, ws, &co_owner, Role::Owner).await;
    server.add_member(&owner, ws, &leaver, Role::Editor).await;
    let page = leaver.create_page(ws, None, "Left behind").await.id;
    server.sql("DELETE FROM users WHERE id = ?", [leaver.id().to_string()]);

    // Creator-less pages belong to the workspace owners…
    let mut live = server.live(&co_owner).await;
    let doc = live.open(page).await.unwrap();
    assert_eq!(doc.access, Access::Full);
    // …so stepping down as owner ends the access, open page included.
    let _: () = owner.api.patch(&format!("/api/workspaces/{ws}/members/{}", co_owner.id()), &note_core::api::UpdateMember { role: Role::Editor }).await.unwrap();
    assert_eq!(co_owner.access(page).await, None);
    live.denied(page).await;
    live.edit(&doc, append("still here?")).await;
    ping(&mut live).await;
    assert!(server.body(&owner, page).await.texts().is_empty());

    // Being removed from the workspace does the same.
    let _: () = owner.api.patch(&format!("/api/workspaces/{ws}/members/{}", co_owner.id()), &note_core::api::UpdateMember { role: Role::Owner }).await.unwrap();
    let mut live = server.live(&co_owner).await;
    live.open(page).await.unwrap();
    let _: () = owner.api.delete(&format!("/api/workspaces/{ws}/members/{}", co_owner.id())).await.unwrap();
    live.denied(page).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn losing_access_while_subscribed_clears_ones_presence() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let viewer = server.signup("viewer@example.com").await;
    let page = owner.page("Cursors").await;
    owner.share(page, viewer.email(), ShareRole::Viewer).await;
    let mut a = server.live(&owner).await;
    let mut b = server.live(&viewer).await;
    a.open(page).await.unwrap();
    b.open(page).await.unwrap();
    b.send(&ClientMsg::Presence { page, cursor: Some(Cursor { block: "x".into(), cell: None, anchor: 0, head: 0 }) }).await;
    let b_conn = b.connection;
    a.wait_for("B's presence", |m| matches!(m, ServerMsg::Presence { connection, presence: Some(_), .. } if *connection == b_conn).then_some(())).await;

    owner.unshare(page, viewer.email()).await.unwrap();
    b.denied(page).await;
    // The others stop showing B's cursor.
    a.wait_for("B's presence cleared", |m| matches!(m, ServerMsg::Presence { connection, presence: None, .. } if *connection == b_conn).then_some(()))
        .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn stopping_closes_live_connections() {
    let mut server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let page = owner.page("Stopping").await;
    let mut live = server.live(&owner).await;
    let doc = live.open(page).await.unwrap();
    live.edit(&doc, append("before stopping")).await;
    ping(&mut live).await;

    server.stop().await;
    assert!(live.closed_within(WAIT).await, "a stopped server keeps serving its live connections");
    // What was sent before stopping is saved.
    let file = rusqlite::Connection::open(server.path("notes.sqlite3")).unwrap();
    let text: String = file.query_row("SELECT content_text FROM pages WHERE id = ?", [page.to_string()], |r| r.get(0)).unwrap();
    assert_eq!(text, "before stopping");
}
