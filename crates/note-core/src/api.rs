//! Types exchanged between the app and the server (JSON over HTTP and the WebSocket).

use std::collections::HashMap;

use base64::Engine as _;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use uuid::Uuid;

pub type Id = Uuid;

/// Binary data (Yjs updates, state vectors) as base64 in JSON.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bytes(pub Vec<u8>);

impl Serialize for Bytes {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&base64::engine::general_purpose::STANDARD.encode(&self.0))
    }
}

impl<'de> Deserialize<'de> for Bytes {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        base64::engine::general_purpose::STANDARD.decode(s).map(Bytes).map_err(serde::de::Error::custom)
    }
}

/// Error body of every failed request.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ApiError {
    pub error: String,
}

// ---------------------------------------------------------------------------
// Accounts
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct User {
    pub id: Id,
    pub email: String,
    pub name: String,
    /// Asset id of the profile picture.
    pub avatar: Option<Id>,
}

impl User {
    /// The name to show: the profile name, else the part of the email before `@`.
    pub fn display_name(&self) -> &str {
        if self.name.trim().is_empty() { self.email.split('@').next().unwrap_or(&self.email) } else { &self.name }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SignupRequest {
    pub email: String,
    pub password: String,
    pub name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LoginRequest {
    pub email: String,
    pub password: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AuthResponse {
    pub token: String,
    pub user: User,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Me {
    pub user: User,
    pub workspaces: Vec<Workspace>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct UpdateProfile {
    pub name: Option<String>,
    /// `Some(None)` removes the picture.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "double_option")]
    pub avatar: Option<Option<Id>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChangePassword {
    pub current: String,
    pub new: String,
}

/// Server facts the app shows before signing in.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ServerInfo {
    pub name: String,
    pub version: String,
    /// Whether anyone may create an account (otherwise only allowlisted emails).
    pub open_signup: bool,
    pub has_users: bool,
}

// ---------------------------------------------------------------------------
// A page hosted on the local network
// ---------------------------------------------------------------------------

/// A page someone hosts on their Wi-Fi, as its link's key shows it (`GET /api/hosted?key=`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HostedInfo {
    pub title: String,
    pub icon: Option<String>,
    /// Who hosts it.
    pub host: String,
    /// Whether people joining from Notes may edit it (in a browser it's only read).
    pub can_edit: bool,
}

/// Joining a hosted page from Notes, under a name (`POST /api/hosted/join`).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JoinHosted {
    pub key: String,
    pub name: String,
}

// ---------------------------------------------------------------------------
// Workspaces
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Owner,
    Editor,
    Viewer,
}

impl Role {
    pub fn can_edit(self) -> bool {
        matches!(self, Role::Owner | Role::Editor)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Role::Owner => "owner",
            Role::Editor => "editor",
            Role::Viewer => "viewer",
        }
    }

    pub fn parse(s: &str) -> Option<Role> {
        match s {
            "owner" => Some(Role::Owner),
            "editor" => Some(Role::Editor),
            "viewer" => Some(Role::Viewer),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Role::Owner => "Owner",
            Role::Editor => "Editor",
            Role::Viewer => "Viewer",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Workspace {
    pub id: Id,
    pub name: String,
    pub icon: Option<String>,
    /// The caller's role.
    pub role: Role,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CreateWorkspace {
    pub name: String,
    pub icon: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct UpdateWorkspace {
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "double_option")]
    pub icon: Option<Option<String>>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Member {
    pub user: User,
    pub role: Role,
    pub joined_at: DateTime<Utc>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UpdateMember {
    pub role: Role,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Invite {
    pub id: Id,
    pub token: String,
    pub role: Role,
    /// Only this email may accept.
    pub email: Option<String>,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub accepted_at: Option<DateTime<Utc>>,
    pub revoked_at: Option<DateTime<Utc>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CreateInvite {
    pub role: Role,
    pub email: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InviteStatus {
    Ok,
    Revoked,
    Accepted,
    Expired,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InvitePreview {
    pub workspace_name: String,
    pub workspace_icon: Option<String>,
    pub role: Role,
    pub status: InviteStatus,
}

// ---------------------------------------------------------------------------
// Pages
// ---------------------------------------------------------------------------

/// The caller's access to a page (spec: page sharing §2.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    /// Created the page or an ancestor (or owns the workspace of a creator-less page).
    Full,
    /// Shared with the caller as an editor.
    Edit,
    /// Shared with the caller as a viewer.
    View,
}

impl Access {
    pub fn can_edit(self) -> bool {
        matches!(self, Access::Full | Access::Edit)
    }

    pub fn owns(self) -> bool {
        self == Access::Full
    }
}

/// A page as the sidebar sees it (no body).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Page {
    pub id: Id,
    pub workspace_id: Id,
    pub parent_id: Option<Id>,
    pub title: String,
    /// An emoji, or a Material Symbol as `ms:name`.
    pub icon: Option<String>,
    pub position: String,
    /// `None` when the creator's account is gone (the workspace owners own the page).
    pub created_by: Option<Id>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub deleted_at: Option<DateTime<Utc>>,
    /// The caller's access.
    pub access: Access,
}

impl Page {
    pub fn display_title(&self) -> &str {
        if self.title.is_empty() { "Untitled" } else { &self.title }
    }

    pub fn is_live(&self) -> bool {
        self.deleted_at.is_none()
    }
}

/// One `page_shares` row.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub struct PageShare {
    pub page_id: Id,
    pub email: String,
    pub role: ShareRole,
    pub created_by: Option<Id>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ShareRole {
    Editor,
    Viewer,
}

impl ShareRole {
    pub fn as_str(self) -> &'static str {
        match self {
            ShareRole::Editor => "editor",
            ShareRole::Viewer => "viewer",
        }
    }

    pub fn parse(s: &str) -> Option<ShareRole> {
        match s {
            "editor" => Some(ShareRole::Editor),
            "viewer" => Some(ShareRole::Viewer),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ShareRole::Editor => "Can edit",
            ShareRole::Viewer => "Can view",
        }
    }
}

/// Everything the sidebar needs for one workspace (GET /api/workspaces/{id}/pages).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct PageTree {
    /// The workspace's pages the caller can see (trashed ones included), plus every page
    /// shared with the caller from any workspace.
    pub pages: Vec<Page>,
    /// Shares on these pages that concern the caller: those for the caller's email and
    /// those on pages the caller owns.
    pub shares: Vec<PageShare>,
    /// The caller's favorites, in the order they were added.
    pub favorites: Vec<Id>,
    /// Names of the people who shared pages with the caller.
    pub sharer_names: HashMap<Id, String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CreatePage {
    /// Client-chosen id (so the editor can reference the page before the reply).
    pub id: Option<Id>,
    pub workspace_id: Id,
    pub parent_id: Option<Id>,
    #[serde(default)]
    pub title: String,
    pub icon: Option<String>,
    /// Sort key; defaults to the end of the siblings.
    pub position: Option<String>,
    /// Append a sub-page block to the parent's body (sidebar creation). The editor's
    /// `/page` command inserts its own block and passes `false`.
    #[serde(default)]
    pub add_block: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct UpdatePage {
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "double_option")]
    pub icon: Option<Option<String>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MovePage {
    pub parent_id: Option<Id>,
    pub position: String,
}

/// Copies a page with its sub-pages and files (a pasted or duplicated sub-page block).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CopyPage {
    /// The copy's id: the block already pasted shows it.
    pub id: Id,
    pub parent_id: Option<Id>,
}

/// How to bring a page back from the trash (the body may be `null`: the defaults).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RestorePage {
    /// The parent's body shows the page already (an undo brought its block back): leave it.
    #[serde(default)]
    pub keep_parent_body: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Crumb {
    pub id: Id,
    pub title: String,
    pub icon: Option<String>,
}

/// GET /api/pages/{id}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PageDetail {
    pub page: Page,
    /// Visible ancestors, root first.
    pub ancestors: Vec<Crumb>,
    /// The caller's role in the page's workspace, if a member.
    pub workspace_role: Option<Role>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SetFavorite {
    pub favorite: bool,
}

// ---------------------------------------------------------------------------
// Sharing
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SharePage {
    pub email: String,
    pub role: ShareRole,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ShareEntry {
    pub email: String,
    pub role: ShareRole,
    /// The person's name when they have an account the caller may see.
    pub name: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct InheritedShare {
    pub page_id: Id,
    pub page_title: String,
    pub email: String,
    pub role: ShareRole,
}

/// GET /api/pages/{id}/shares
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ShareList {
    pub owner: Option<User>,
    pub direct: Vec<ShareEntry>,
    /// Shares on ancestors, which also reach this page.
    pub inherited: Vec<InheritedShare>,
    /// Whether the caller owns the page (and may change sharing).
    pub can_manage: bool,
}

/// At most this many people per page.
pub const MAX_SHARES_PER_PAGE: usize = 50;

// ---------------------------------------------------------------------------
// Search, links, files
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct SnippetPart {
    pub text: String,
    pub hit: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct SearchHit {
    pub id: Id,
    pub workspace_id: Id,
    pub title: String,
    pub icon: Option<String>,
    pub snippet: Vec<SnippetPart>,
}

/// A `[[link]]` from one page to another.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub struct PageLink {
    pub source: Id,
    pub target: Id,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Asset {
    pub id: Id,
    pub page_id: Option<Id>,
    pub file_name: String,
    pub mime: String,
    pub size: u64,
}

/// Largest upload.
pub const MAX_UPLOAD_BYTES: u64 = 10 * 1024 * 1024;

/// Whether a file is a video, by its name.
pub fn is_video_name(name: &str) -> bool {
    const VIDEO: [&str; 11] = ["mp4", "m4v", "mov", "webm", "mkv", "avi", "wmv", "mpg", "mpeg", "3gp", "ogv"];
    name.rsplit_once('.').is_some_and(|(_, ext)| VIDEO.contains(&ext.to_lowercase().as_str()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExportScope {
    /// One page (`.md`, or a `.zip` when it has files).
    Page,
    /// A page and its sub-pages (`.zip`).
    Tree,
    /// A whole workspace (`.zip`).
    Workspace,
}

/// Settings of an import (`POST /api/workspaces/{id}/import`, the multipart field
/// `options` as JSON next to the `file` fields).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ImportOptions {
    /// Put the pages inside this page instead of at the top of the workspace.
    #[serde(default)]
    pub parent: Option<Id>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ImportResult {
    pub pages: usize,
    pub files: usize,
    /// The first imported top-level page.
    pub first: Option<Id>,
    /// What was left out, in words.
    #[serde(default)]
    pub warnings: Vec<String>,
}

// ---------------------------------------------------------------------------
// Live channel (WebSocket at /api/ws)
// ---------------------------------------------------------------------------

/// What changed, so the app refetches it.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(tag = "topic", rename_all = "snake_case")]
pub enum Topic {
    Workspaces,
    Pages { workspace: Id },
    /// Shares of pages for the caller's email or on pages the caller owns.
    Shares,
    Favorites,
    Members { workspace: Id },
    Invites { workspace: Id },
    Links { workspace: Id },
    Profile,
}

/// Where someone's cursor is.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Cursor {
    pub block: String,
    pub cell: Option<(usize, usize)>,
    /// Char offsets of the selection (equal for a caret).
    pub anchor: usize,
    pub head: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Presence {
    pub user: Id,
    pub name: String,
    pub color: [u8; 3],
    pub cursor: Option<Cursor>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ClientMsg {
    /// Start syncing a page body; `sv` is the local state vector.
    Subscribe { page: Id, sv: Bytes },
    Unsubscribe { page: Id },
    /// A local change (Yjs update, v1 encoding).
    Update { page: Id, update: Bytes },
    Presence { page: Id, cursor: Option<Cursor> },
    Ping,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ServerMsg {
    Hello { user: Id, connection: u64 },
    /// Reply to `Subscribe`: what the client is missing, and the server's state vector so
    /// the client can send what the server is missing.
    Synced { page: Id, update: Bytes, sv: Bytes, access: Access },
    Update { page: Id, update: Bytes },
    /// Someone's presence on a page (`None` when they left).
    Presence { page: Id, connection: u64, presence: Option<Presence> },
    /// No (more) access to the page; the subscription ended.
    Denied { page: Id, reason: String },
    /// The page's access changed (e.g. view → edit) while subscribed.
    AccessChanged { page: Id, access: Access },
    Invalidate(Topic),
    Pong,
}

/// `Option<Option<T>>` where a missing field is `None` and `null` is `Some(None)`.
pub mod double_option {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<T: Serialize, S: Serializer>(v: &Option<Option<T>>, s: S) -> Result<S::Ok, S::Error> {
        match v {
            Some(inner) => inner.serialize(s),
            None => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, T: Deserialize<'de>, D: Deserializer<'de>>(d: D) -> Result<Option<Option<T>>, D::Error> {
        Option::<T>::deserialize(d).map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn double_option_distinguishes_null_and_missing() {
        let u: UpdatePage = serde_json::from_str(r#"{"icon": null}"#).unwrap();
        assert_eq!(u.icon, Some(None));
        let u: UpdatePage = serde_json::from_str(r#"{"title": "x"}"#).unwrap();
        assert_eq!(u.icon, None);
        assert_eq!(serde_json::to_string(&UpdatePage { title: None, icon: None }).unwrap(), r#"{"title":null}"#);
    }

    #[test]
    fn messages_round_trip() {
        let m = ClientMsg::Update { page: Uuid::nil(), update: Bytes(vec![1, 2, 3]) };
        let s = serde_json::to_string(&m).unwrap();
        assert!(s.contains("\"t\":\"update\""));
        assert!(matches!(serde_json::from_str::<ClientMsg>(&s).unwrap(), ClientMsg::Update { update, .. } if update.0 == vec![1, 2, 3]));
        let inv = ServerMsg::Invalidate(Topic::Pages { workspace: Uuid::nil() });
        let s = serde_json::to_string(&inv).unwrap();
        assert!(matches!(serde_json::from_str::<ServerMsg>(&s).unwrap(), ServerMsg::Invalidate(Topic::Pages { .. })));
    }
}
