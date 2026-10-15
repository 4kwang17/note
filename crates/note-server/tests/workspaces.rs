//! Workspaces, members and roles, invite links, and the 404 wall around workspaces one
//! isn't a member of.

mod common;

use common::*;
use note_core::api::{
    CalendarEvent, CreateInvite, CreateWorkspace, DailyNote, Food, HealthEntry, Id, Invite, InvitePreview, InviteStatus, Me, Member,
    OpenDailyNote, PageLink, PageTree, Role, SearchHit, Topic, UpdateMember, UpdateWorkspace, Workspace,
};

async fn invite(user: &User, ws: Id, role: Role, email: Option<&str>) -> ApiResult<Invite> {
    user.api.post(&format!("/api/workspaces/{ws}/invites"), &CreateInvite { role, email: email.map(Into::into) }).await
}

async fn accept(user: &User, token: &str) -> ApiResult<Workspace> {
    user.api.post(&format!("/api/invites/{token}/accept"), &()).await
}

async fn preview(server: &Server, token: &str) -> ApiResult<InvitePreview> {
    server.api().get(&format!("/api/invites/{token}")).await
}

async fn role_in(server: &Server, ws: Id, user: &User) -> Option<Role> {
    let role: Option<String> = server
        .db()
        .query_row("SELECT role FROM workspace_members WHERE workspace_id = ? AND user_id = ?", [ws.to_string(), user.id().to_string()], |r| {
            r.get(0)
        })
        .ok();
    role.and_then(|r| Role::parse(&r))
}

async fn set_role(by: &User, ws: Id, member: &User, role: Role) -> ApiResult<()> {
    by.api.patch(&format!("/api/workspaces/{ws}/members/{}", member.id()), &UpdateMember { role }).await
}

async fn remove(by: &User, ws: Id, member: &User) -> ApiResult<()> {
    by.api.delete(&format!("/api/workspaces/{ws}/members/{}", member.id())).await
}

async fn workspaces(user: &User) -> Vec<Workspace> {
    user.api.get("/api/workspaces").await.unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn owners_create_rename_and_delete_workspaces() {
    let server = Server::start().await;
    let owner = server.signup_named("owner@example.com", "Owner").await;
    let editor = server.signup("editor@example.com").await;
    let viewer = server.signup("viewer@example.com").await;
    let outsider = server.signup("outsider@example.com").await;

    let mut owner_live = server.live(&owner).await;
    let team: Workspace = owner.api.post("/api/workspaces", &CreateWorkspace { name: "  Team Space ".into(), icon: Some("🚀".into()) }).await.unwrap();
    assert_eq!((team.name.as_str(), team.icon.as_deref(), team.role), ("Team Space", Some("🚀"), Role::Owner));
    owner_live.invalidated(Topic::Workspaces).await;
    assert_eq!(workspaces(&owner).await.iter().map(|w| w.id).collect::<Vec<_>>(), vec![owner.ws, team.id]);
    for bad in ["", "   ", &"x".repeat(101)] {
        let res = owner.api.post::<Workspace>("/api/workspaces", &CreateWorkspace { name: bad.into(), icon: None }).await;
        expect_status(res, StatusCode::BAD_REQUEST);
    }

    server.add_member(&owner, team.id, &editor, Role::Editor).await;
    server.add_member(&owner, team.id, &viewer, Role::Viewer).await;
    assert_eq!(workspaces(&viewer).await.iter().find(|w| w.id == team.id).map(|w| w.role), Some(Role::Viewer));

    // Only owners rename; outsiders don't learn the workspace exists.
    let rename = UpdateWorkspace { name: Some("Hacked".into()), icon: None };
    expect_status(editor.api.patch::<Workspace>(&format!("/api/workspaces/{}", team.id), &rename).await, StatusCode::FORBIDDEN);
    expect_status(viewer.api.patch::<Workspace>(&format!("/api/workspaces/{}", team.id), &rename).await, StatusCode::FORBIDDEN);
    expect_status(outsider.api.patch::<Workspace>(&format!("/api/workspaces/{}", team.id), &rename).await, StatusCode::NOT_FOUND);

    let mut editor_live = server.live(&editor).await;
    let renamed: Workspace =
        owner.api.patch(&format!("/api/workspaces/{}", team.id), &UpdateWorkspace { name: Some(" Renamed ".into()), icon: Some(None) }).await.unwrap();
    assert_eq!((renamed.name.as_str(), renamed.icon), ("Renamed", None));
    editor_live.invalidated(Topic::Workspaces).await;
    assert_eq!(workspaces(&editor).await.iter().find(|w| w.id == team.id).unwrap().name, "Renamed");
    let blank = owner.api.patch::<Workspace>(&format!("/api/workspaces/{}", team.id), &UpdateWorkspace { name: Some(" ".into()), icon: None }).await;
    expect_status(blank, StatusCode::BAD_REQUEST);

    // Only owners delete.
    let page = owner.create_page(team.id, None, "Plans").await.id;
    let file = owner.upload(page, "notes.txt", "text/plain", b"hello").await.unwrap();
    expect_status(editor.api.delete::<()>(&format!("/api/workspaces/{}", team.id)).await, StatusCode::FORBIDDEN);
    expect_status(outsider.api.delete::<()>(&format!("/api/workspaces/{}", team.id)).await, StatusCode::NOT_FOUND);

    let _: () = owner.api.delete(&format!("/api/workspaces/{}", team.id)).await.unwrap();
    editor_live.invalidated(Topic::Workspaces).await;
    for user in [&owner, &editor, &viewer] {
        assert!(!workspaces(user).await.iter().any(|w| w.id == team.id));
        expect_status(user.api.get::<Vec<Member>>(&format!("/api/workspaces/{}/members", team.id)).await, StatusCode::NOT_FOUND);
    }
    expect_status(owner.detail(page).await, StatusCode::NOT_FOUND);
    expect_status(owner.api.download(&format!("/api/assets/{}", file.id)).await, StatusCode::NOT_FOUND);
    assert!(!server.path(&format!("assets/{}", team.id)).join(page.to_string()).read_dir().is_ok_and(|mut d| d.next().is_some()));
    // The personal workspace is untouched.
    assert_eq!(workspaces(&owner).await.len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn members_and_roles() {
    let server = Server::start().await;
    let owner = server.signup_named("owner@example.com", "Olive Owner").await;
    let editor = server.signup_named("editor@example.com", "Ed Editor").await;
    let viewer = server.signup_named("viewer@example.com", "Vi Viewer").await;
    let outsider = server.signup("outsider@example.com").await;
    let ws = owner.ws;
    server.add_member(&owner, ws, &viewer, Role::Viewer).await;
    server.add_member(&owner, ws, &editor, Role::Editor).await;

    // Owners first, then editors, then viewers; every member may list them.
    let members: Vec<Member> = viewer.api.get(&format!("/api/workspaces/{ws}/members")).await.unwrap();
    let listed: Vec<(&str, Role)> = members.iter().map(|m| (m.user.email.as_str(), m.role)).collect();
    assert_eq!(listed, vec![("owner@example.com", Role::Owner), ("editor@example.com", Role::Editor), ("viewer@example.com", Role::Viewer)]);
    assert_eq!(members[1].user.name, "Ed Editor");
    expect_status(outsider.api.get::<Vec<Member>>(&format!("/api/workspaces/{ws}/members")).await, StatusCode::NOT_FOUND);

    // Only owners change roles.
    expect_status(set_role(&editor, ws, &viewer, Role::Editor).await, StatusCode::FORBIDDEN);
    expect_status(set_role(&viewer, ws, &viewer, Role::Owner).await, StatusCode::FORBIDDEN);
    expect_status(set_role(&outsider, ws, &viewer, Role::Editor).await, StatusCode::NOT_FOUND);
    expect_status(set_role(&owner, ws, &outsider, Role::Editor).await, StatusCode::NOT_FOUND);
    assert_eq!(role_in(&server, ws, &viewer).await, Some(Role::Viewer));

    let mut viewer_live = server.live(&viewer).await;
    let mut editor_live = server.live(&editor).await;
    set_role(&owner, ws, &viewer, Role::Editor).await.unwrap();
    assert_eq!(role_in(&server, ws, &viewer).await, Some(Role::Editor));
    viewer_live.invalidated(Topic::Workspaces).await;
    editor_live.invalidated(Topic::Members { workspace: ws }).await;
    assert_eq!(workspaces(&viewer).await.iter().find(|w| w.id == ws).unwrap().role, Role::Editor);

    // Members leave on their own; only owners remove others.
    expect_status(remove(&editor, ws, &viewer).await, StatusCode::FORBIDDEN);
    expect_status(remove(&outsider, ws, &viewer).await, StatusCode::NOT_FOUND);
    remove(&viewer, ws, &viewer).await.unwrap();
    assert_eq!(role_in(&server, ws, &viewer).await, None);
    expect_status(viewer.api.get::<Vec<Member>>(&format!("/api/workspaces/{ws}/members")).await, StatusCode::NOT_FOUND);
    remove(&owner, ws, &editor).await.unwrap();
    assert_eq!(role_in(&server, ws, &editor).await, None);
    expect_status(remove(&owner, ws, &editor).await, StatusCode::NOT_FOUND);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_workspace_always_keeps_an_owner() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let member = server.signup("member@example.com").await;
    let ws = owner.ws;
    server.add_member(&owner, ws, &member, Role::Viewer).await;

    // The only owner can't step down, be removed or leave.
    let message = expect_status(set_role(&owner, ws, &owner, Role::Editor).await, StatusCode::BAD_REQUEST);
    assert_eq!(message, "A workspace must keep at least one owner");
    expect_status(remove(&owner, ws, &owner).await, StatusCode::BAD_REQUEST);
    assert_eq!(role_in(&server, ws, &owner).await, Some(Role::Owner));
    // Setting the same role is fine.
    set_role(&owner, ws, &owner, Role::Owner).await.unwrap();

    // With a second owner, the first may step down, and then leave.
    set_role(&owner, ws, &member, Role::Owner).await.unwrap();
    set_role(&owner, ws, &owner, Role::Viewer).await.unwrap();
    assert_eq!(role_in(&server, ws, &owner).await, Some(Role::Viewer));
    // Now the other one is the last owner.
    expect_status(remove(&member, ws, &member).await, StatusCode::BAD_REQUEST);
    expect_status(set_role(&member, ws, &member, Role::Editor).await, StatusCode::BAD_REQUEST);
    remove(&owner, ws, &owner).await.unwrap();
    assert_eq!(role_in(&server, ws, &owner).await, None);
    assert_eq!(role_in(&server, ws, &member).await, Some(Role::Owner));
}

#[tokio::test(flavor = "multi_thread")]
async fn owners_invite_by_link() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let editor = server.signup("editor@example.com").await;
    let outsider = server.signup("outsider@example.com").await;
    let ws = owner.ws;
    server.add_member(&owner, ws, &editor, Role::Editor).await;
    let _: Workspace = owner.api.patch(&format!("/api/workspaces/{ws}"), &UpdateWorkspace { name: Some("Preview Space".into()), icon: Some(Some("📘".into())) }).await.unwrap();

    // Only owners create and list invites.
    expect_status(invite(&editor, ws, Role::Viewer, None).await, StatusCode::FORBIDDEN);
    expect_status(invite(&outsider, ws, Role::Viewer, None).await, StatusCode::NOT_FOUND);
    expect_status(invite(&owner, ws, Role::Owner, None).await, StatusCode::BAD_REQUEST);
    expect_status(invite(&owner, ws, Role::Viewer, Some("not an email")).await, StatusCode::BAD_REQUEST);
    let inv = invite(&owner, ws, Role::Viewer, None).await.unwrap();
    assert_eq!((inv.role, inv.email.as_deref(), inv.accepted_at, inv.revoked_at), (Role::Viewer, None, None, None));
    assert!(inv.expires_at > inv.created_at + chrono::Duration::days(6));
    // (The editor joined through an earlier one.)
    let listed: Vec<Invite> = owner.api.get(&format!("/api/workspaces/{ws}/invites")).await.unwrap();
    assert_eq!(listed.len(), 2);
    assert!(listed.contains(&inv));
    expect_status(editor.api.get::<Vec<Invite>>(&format!("/api/workspaces/{ws}/invites")).await, StatusCode::FORBIDDEN);

    // Anyone with the link sees which workspace it is for, signed in or not.
    let seen = preview(&server, &inv.token).await.unwrap();
    assert_eq!((seen.workspace_name.as_str(), seen.workspace_icon.as_deref(), seen.role, seen.status), ("Preview Space", Some("📘"), Role::Viewer, InviteStatus::Ok));
    expect_status(preview(&server, "no-such-token").await, StatusCode::NOT_FOUND);

    // Accepting needs a session.
    expect_status(server.api().post::<Workspace>(&format!("/api/invites/{}/accept", inv.token), &()).await, StatusCode::UNAUTHORIZED);
    let mut owner_live = server.live(&owner).await;
    let joined = accept(&outsider, &inv.token).await.unwrap();
    assert_eq!((joined.id, joined.role), (ws, Role::Viewer));
    assert_eq!(role_in(&server, ws, &outsider).await, Some(Role::Viewer));
    owner_live.invalidated(Topic::Members { workspace: ws }).await;
    assert_eq!(preview(&server, &inv.token).await.unwrap().status, InviteStatus::Accepted);
    let listed: Vec<Invite> = owner.api.get(&format!("/api/workspaces/{ws}/invites")).await.unwrap();
    assert!(listed.iter().find(|i| i.id == inv.id).unwrap().accepted_at.is_some());

    // A link works once.
    let late = server.signup("late@example.com").await;
    let message = expect_status(accept(&late, &inv.token).await, StatusCode::BAD_REQUEST);
    assert!(message.contains("already used"), "{message}");
    expect_status(accept(&late, "no-such-token").await, StatusCode::NOT_FOUND);
    assert_eq!(role_in(&server, ws, &late).await, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn revoked_expired_and_email_locked_invites_are_refused() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let joiner = server.signup("joiner@example.com").await;
    let ws = owner.ws;

    let revoked = invite(&owner, ws, Role::Editor, None).await.unwrap();
    let joiner_ws = joiner.ws;
    // Revoking needs the owner of that workspace.
    expect_status(joiner.api.delete::<()>(&format!("/api/workspaces/{ws}/invites/{}", revoked.id)).await, StatusCode::NOT_FOUND);
    let _: () = owner.api.delete(&format!("/api/workspaces/{ws}/invites/{}", revoked.id)).await.unwrap();
    assert_eq!(preview(&server, &revoked.token).await.unwrap().status, InviteStatus::Revoked);
    assert!(expect_status(accept(&joiner, &revoked.token).await, StatusCode::BAD_REQUEST).contains("revoked"));

    let expired = invite(&owner, ws, Role::Editor, None).await.unwrap();
    server.sql("UPDATE workspace_invites SET expires_at = '2020-01-01T00:00:00.000Z' WHERE id = ?", [expired.id.to_string()]);
    assert_eq!(preview(&server, &expired.token).await.unwrap().status, InviteStatus::Expired);
    assert!(expect_status(accept(&joiner, &expired.token).await, StatusCode::BAD_REQUEST).contains("expired"));

    let locked = invite(&owner, ws, Role::Viewer, Some("someone-else@example.com")).await.unwrap();
    assert_eq!(locked.email.as_deref(), Some("someone-else@example.com"));
    let message = expect_status(accept(&joiner, &locked.token).await, StatusCode::FORBIDDEN);
    assert!(message.contains("someone-else@example.com"), "{message}");
    assert_eq!(preview(&server, &locked.token).await.unwrap().status, InviteStatus::Ok);
    assert_eq!(role_in(&server, ws, &joiner).await, None);
    assert_ne!(joiner_ws, ws);

    // The lock ignores case.
    let mixed = invite(&owner, ws, Role::Viewer, Some(" JOINER@Example.COM ")).await.unwrap();
    assert_eq!(mixed.email.as_deref(), Some("joiner@example.com"));
    accept(&joiner, &mixed.token).await.unwrap();
    assert_eq!(role_in(&server, ws, &joiner).await, Some(Role::Viewer));
}

#[tokio::test(flavor = "multi_thread")]
async fn accepting_an_invite_only_ever_upgrades() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let member = server.signup("member@example.com").await;
    let ws = owner.ws;
    server.add_member(&owner, ws, &member, Role::Viewer).await;

    let up = invite(&owner, ws, Role::Editor, None).await.unwrap();
    assert_eq!(accept(&member, &up.token).await.unwrap().role, Role::Editor);
    assert_eq!(role_in(&server, ws, &member).await, Some(Role::Editor));

    let down = invite(&owner, ws, Role::Viewer, None).await.unwrap();
    assert_eq!(accept(&member, &down.token).await.unwrap().role, Role::Editor);
    assert_eq!(role_in(&server, ws, &member).await, Some(Role::Editor));

    let own = invite(&owner, ws, Role::Viewer, None).await.unwrap();
    let ws_back = accept(&owner, &own.token).await.unwrap();
    assert_eq!((ws_back.id, ws_back.role), (ws, Role::Owner));
    assert_eq!(role_in(&server, ws, &owner).await, Some(Role::Owner));
    // The link is used up all the same.
    assert_eq!(preview(&server, &own.token).await.unwrap().status, InviteStatus::Accepted);
}

#[tokio::test(flavor = "multi_thread")]
async fn non_members_get_404_from_every_workspace_endpoint() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let outsider = server.signup("outsider@example.com").await;
    let ws = owner.ws;
    let api = &outsider.api;
    let nf = StatusCode::NOT_FOUND;

    expect_status(api.get::<PageTree>(&format!("/api/workspaces/{ws}/pages")).await, nf);
    expect_status(api.get::<Vec<PageLink>>(&format!("/api/workspaces/{ws}/links")).await, nf);
    expect_status(api.get::<Vec<Member>>(&format!("/api/workspaces/{ws}/members")).await, nf);
    expect_status(api.get::<Vec<Invite>>(&format!("/api/workspaces/{ws}/invites")).await, nf);
    expect_status(api.patch::<Workspace>(&format!("/api/workspaces/{ws}"), &UpdateWorkspace { name: Some("x".into()), icon: None }).await, nf);
    expect_status(api.delete::<()>(&format!("/api/workspaces/{ws}")).await, nf);
    expect_status(outsider.search(ws, "").await, nf);
    expect_status(outsider.search(ws, "getting").await, nf);
    let range = [("first_day", "2026-10-01"), ("last_day", "2026-10-31"), ("from", "2026-10-01T00:00:00Z"), ("to", "2026-11-01T00:00:00Z")];
    expect_status(api.get_query::<Vec<CalendarEvent>>(&format!("/api/workspaces/{ws}/events"), &range).await, nf);
    expect_status(api.get_query::<Vec<HealthEntry>>(&format!("/api/workspaces/{ws}/health"), &[("from", "2026-10-01"), ("to", "2026-10-31")]).await, nf);
    expect_status(api.get::<Vec<chrono::NaiveDate>>(&format!("/api/workspaces/{ws}/workout-days")).await, nf);
    expect_status(api.get::<Vec<Food>>(&format!("/api/workspaces/{ws}/foods")).await, nf);
    let date = OpenDailyNote { date: chrono::NaiveDate::from_ymd_opt(2026, 10, 9).unwrap() };
    expect_status(api.post::<DailyNote>(&format!("/api/workspaces/{ws}/daily-notes"), &date).await, nf);
    expect_status(api.download_query("/api/export", &[("scope", "workspace"), ("workspace", &ws.to_string())]).await, nf);
    expect_status(outsider.try_create_page(ws, None, "Sneaky").await, nf);
    // An unknown workspace looks the same.
    let unknown = Id::new_v4();
    expect_status(api.get::<PageTree>(&format!("/api/workspaces/{unknown}/pages")).await, nf);
    // Nothing leaked into the owner's workspace.
    let me: Me = outsider.api.get("/api/me").await.unwrap();
    assert_eq!(me.workspaces.len(), 1);
    let hits: Vec<SearchHit> = owner.search(ws, "Sneaky").await.unwrap();
    assert!(hits.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_a_workspace_deletes_its_content() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let team = owner.workspace("Team").await;
    let page = owner.create_page(team, None, "Secret plans").await.id;
    write_body(&server, &owner, page, &["the launch code is 1234"]).await;
    let count = |sql: &str| -> i64 { server.sql_value(sql, [page.to_string()]) };
    assert_eq!(count("SELECT count(*) FROM page_search WHERE page_id = ?"), 1);

    let _: () = owner.api.delete(&format!("/api/workspaces/{team}")).await.unwrap();
    for table in ["pages WHERE id", "page_docs WHERE page_id", "page_search WHERE page_id"] {
        assert_eq!(count(&format!("SELECT count(*) FROM {table} = ?")), 0, "{table}: the deleted workspace's text is still stored");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_invite_link_is_used_once_even_when_two_people_race_for_it() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let a = server.signup("a@example.com").await;
    let b = server.signup("b@example.com").await;
    let inv = invite(&owner, owner.ws, Role::Editor, None).await.unwrap();
    let (ra, rb) = tokio::join!(accept(&a, &inv.token), accept(&b, &inv.token));
    assert_eq!([ra.is_ok(), rb.is_ok()].iter().filter(|ok| **ok).count(), 1, "{ra:?} {rb:?}");
    let members: Vec<Member> = owner.api.get(&format!("/api/workspaces/{}/members", owner.ws)).await.unwrap();
    assert_eq!(members.len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn invite_changes_reach_every_owner() {
    let server = Server::start().await;
    let owner = server.signup("owner@example.com").await;
    let co_owner = server.signup("coowner@example.com").await;
    let ws = owner.ws;
    server.add_member(&owner, ws, &co_owner, Role::Owner).await;
    let mut live = server.live(&co_owner).await;
    let topic = Topic::Invites { workspace: ws };

    let inv = invite(&owner, ws, Role::Viewer, None).await.unwrap();
    live.invalidated(topic.clone()).await;
    let _: () = owner.api.delete(&format!("/api/workspaces/{ws}/invites/{}", inv.id)).await.unwrap();
    live.invalidated(topic).await;
    let listed: Vec<Invite> = co_owner.api.get(&format!("/api/workspaces/{ws}/invites")).await.unwrap();
    assert!(listed.iter().any(|i| i.id == inv.id && i.revoked_at.is_some()));
}
