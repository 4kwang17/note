//! The app's state and the actions that change it.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use note_core::api::{
    Access, CopyPage, CreatePage, Crumb, Id, Me, Member, MovePage, Page, PageDetail, PageTree, Role, ServerMsg, SetFavorite, ShareRole, Topic, UpdatePage, User, Workspace,
};
use note_core::tree::{PageGroups, group_pages};

use crate::editor::PageEditor;
use crate::net::{ApiErr, LiveStatus, Net};
use crate::prefs::{Prefs, ServerChoice};
use crate::theme::{self, Palette, ThemePref};
use crate::ui;

/// Where the main area is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Route {
    /// Nothing open yet (or the open page went away).
    Home,
    Page(Id),
    Calendar,
    Graph,
    Health,
    Gallery,
    Settings,
    /// A file of the computer, shown by the reader (`ui::files`).
    File(std::path::PathBuf),
}

pub enum Phase {
    /// Choosing a server, signing in or creating an account.
    Welcome(Box<ui::welcome::Welcome>),
    /// The vault's server is reading the vault (named here) before it answers.
    Opening(String),
    /// Signed in, loading the first data.
    Loading,
    Ready,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Error,
}

/// What a toast's button does.
pub type ToastAction = Box<dyn FnOnce(&mut State)>;

pub struct Toast {
    pub text: String,
    pub kind: ToastKind,
    pub at: Instant,
    /// A button (e.g. "Undo") and what it does.
    pub action: Option<(String, ToastAction)>,
}

/// The built-in server, when the app hosts one for others.
pub struct Local {
    pub running: Option<note_server::Running>,
    pub addr: std::net::SocketAddr,
}

pub struct State {
    pub net: Net,
    pub prefs: Prefs,
    pub palette: Palette,
    pub phase: Phase,
    pub local: Option<Local>,
    /// The server keeping the vault inside the app, when the notes are a vault.
    pub embedded: Option<std::sync::Arc<note_server::embedded::Embedded>>,
    pub me: Option<User>,
    pub workspaces: Vec<Workspace>,
    pub workspace: Option<Id>,
    pub tree: PageTree,
    pub pages: HashMap<Id, Page>,
    pub groups: PageGroups,
    pub members: Vec<Member>,
    pub tree_loaded: bool,
    /// The latest page-tree request, and whether its answer should open the start page.
    tree_request: (u64, bool),
    /// Counts workspace switches: a workspace list asked for before the latest switch may
    /// not have the workspace now open yet.
    switches: u64,
    pub route: Route,
    back: Vec<Route>,
    forward: Vec<Route>,
    pub live: LiveStatus,
    pub connection: Option<u64>,
    pub editor: Option<PageEditor>,
    pub detail: Option<PageDetail>,
    /// Bodies of pages open lately (oldest first), shown at once when they open again.
    page_cache: Vec<(Id, Vec<u8>)>,
    pub toasts: Vec<Toast>,
    pub ui: ui::UiState,
    /// Pending title saves: page → (title, when to send).
    title_saves: HashMap<Id, (String, Instant)>,
    /// Titles typed here that a refetched tree must not undo yet: page → (title, until).
    title_overlay: HashMap<Id, (String, Option<Instant>)>,
    /// Debounced refetches by topic.
    refetch: HashMap<Topic, Instant>,
    /// When the server last answered a ping (everything sent before it was applied).
    pong_at: Option<Instant>,
    /// API keys for asking AI (from the environment or `.env`).
    pub ai_keys: crate::ai::Keys,
    /// Files open in another program whose saves go back to their page.
    pub watched_files: HashSet<Id>,
    /// Held while a vault is open, so another Notes can't open it too (`vault_lock`).
    vault_lock: Option<std::fs::File>,
    /// A vault's Markdown file asked for before the vault's pages were known: it opens as its
    /// page once they are (shown by the reader meanwhile).
    pending_file: Option<std::path::PathBuf>,
    /// Files of the computer to add at the end of a page once it has opened (`copy_to_page`).
    copies: Vec<(Id, std::path::PathBuf)>,
    /// The computer's files: the sidebar's tree, and the file shown with `Route::File`.
    pub files: ui::files::Browser,
    /// The style whose fonts are set (`theme::install` sets the Notes ones).
    fonts: theme::Style,
    /// Reading aloud and dictation.
    pub voice: crate::voice::Voice,
    ai_client: reqwest::Client,
    /// Pages hosted on the Wi-Fi, each on its own port behind its own link (`ui::host`).
    pub hosting: HashMap<Id, note_server::hosted::Hosted>,
}

/// How many bodies of pages open lately are kept.
const PAGE_CACHE: usize = 32;

impl State {
    pub fn new(ctx: egui::Context, prefs: Prefs) -> State {
        let dark = Self::dark_for(&ctx, prefs.theme);
        let palette = Palette::new(dark, prefs.theme == ThemePref::Paper, prefs.accent, prefs.style);
        let files = ui::files::Browser::new(&prefs.files_expanded, prefs.files_hidden);
        State {
            net: Net::new(ctx),
            prefs,
            palette,
            phase: Phase::Loading,
            local: None,
            embedded: None,
            me: None,
            workspaces: Vec::new(),
            workspace: None,
            tree: PageTree::default(),
            pages: HashMap::new(),
            groups: PageGroups::default(),
            members: Vec::new(),
            tree_loaded: false,
            tree_request: (0, false),
            switches: 0,
            route: Route::Home,
            back: Vec::new(),
            forward: Vec::new(),
            live: LiveStatus::Offline,
            connection: None,
            editor: None,
            detail: None,
            page_cache: Vec::new(),
            toasts: Vec::new(),
            ui: ui::UiState::default(),
            title_saves: HashMap::new(),
            title_overlay: HashMap::new(),
            refetch: HashMap::new(),
            pong_at: None,
            ai_keys: crate::ai::Keys::load(),
            watched_files: HashSet::new(),
            vault_lock: None,
            files,
            pending_file: None,
            copies: Vec::new(),
            fonts: theme::Style::Notes,
            voice: crate::voice::Voice::default(),
            // Answers that think for a while take time; the default would cut them off.
            ai_client: reqwest::Client::builder().timeout(Duration::from_secs(300)).build().unwrap_or_default(),
            hosting: HashMap::new(),
        }
    }

    fn dark_for(ctx: &egui::Context, pref: ThemePref) -> bool {
        match pref {
            ThemePref::Light | ThemePref::Paper => false,
            ThemePref::Dark => true,
            ThemePref::System => ctx.system_theme().unwrap_or(egui::Theme::Light) == egui::Theme::Dark,
        }
    }

    pub fn ctx(&self) -> egui::Context {
        self.net.ctx().clone()
    }

    /// Re-derives the palette and egui visuals from the preferences and the OS theme.
    pub fn apply_theme(&mut self) {
        let ctx = self.ctx();
        let dark = Self::dark_for(&ctx, self.prefs.theme);
        self.palette = Palette::new(dark, self.prefs.theme == ThemePref::Paper, self.prefs.accent, self.prefs.style);
        if self.fonts != self.prefs.style {
            theme::set_fonts(&ctx, self.prefs.style);
            self.fonts = self.prefs.style;
        }
        // The palette decides light or dark, so both egui themes get its visuals.
        let visuals = theme::visuals(&self.palette);
        ctx.set_visuals_of(egui::Theme::Light, visuals.clone());
        ctx.set_visuals_of(egui::Theme::Dark, visuals);
        ctx.set_theme(if dark { egui::Theme::Dark } else { egui::Theme::Light });
        ctx.set_zoom_factor(self.prefs.zoom.clamp(0.6, 2.0));
    }

    // -----------------------------------------------------------------------
    // Messages
    // -----------------------------------------------------------------------

    pub fn toast(&mut self, text: impl Into<String>) {
        self.toasts.push(Toast { text: text.into(), kind: ToastKind::Info, at: Instant::now(), action: None });
    }

    pub fn error(&mut self, text: impl Into<String>) {
        self.toasts.push(Toast { text: text.into(), kind: ToastKind::Error, at: Instant::now(), action: None });
    }

    pub fn toast_with_action(&mut self, text: impl Into<String>, label: &str, action: impl FnOnce(&mut State) + 'static) {
        self.toasts.push(Toast { text: text.into(), kind: ToastKind::Info, at: Instant::now(), action: Some((label.into(), Box::new(action))) });
    }

    /// Shows a failed request, or signs out when the session ended.
    pub fn fail(&mut self, e: ApiErr) {
        if e.status == 401 && self.me.is_some() {
            self.on_session_expired();
        } else {
            self.error(e.message);
        }
    }

    // -----------------------------------------------------------------------
    // Start-up and sessions
    // -----------------------------------------------------------------------

    /// Picks up where the last run ended.
    pub fn boot(&mut self) {
        self.apply_theme();
        match self.prefs.server.clone() {
            ServerChoice::Unset => self.phase = Phase::Welcome(Box::new(ui::welcome::Welcome::start())),
            ServerChoice::Local => match self.start_local() {
                Ok(()) => self.resume(),
                Err(e) => {
                    self.phase = Phase::Welcome(Box::new(ui::welcome::Welcome::start()));
                    self.error(format!("Couldn't start the built-in server: {e}"));
                }
            },
            ServerChoice::Remote { url } | ServerChoice::Guest { url, .. } => {
                self.net.api.set_base(&url);
                self.resume();
            }
            ServerChoice::Vault { path } => {
                let opened = if std::path::Path::new(&path).is_dir() { self.open_vault(path.clone().into()) } else { Err(anyhow::anyhow!("The folder {path} was moved or deleted.")) };
                if let Err(e) = opened {
                    // Open in another window, it's still the one to open next time.
                    if !e.is::<VaultInUse>() {
                        self.prefs.server = ServerChoice::Unset;
                    }
                    self.phase = Phase::Welcome(Box::new(ui::welcome::Welcome::start()));
                    self.error(format!("Couldn't open the vault: {e}"));
                }
            }
        }
    }

    /// On a first run (nothing chosen, no vault opened before), opens the default vault,
    /// `NOTE/` in the Notes folder, instead of showing the start screen.
    pub fn open_default_vault(&mut self) {
        if self.prefs.server != ServerChoice::Unset || !self.prefs.recent_vaults.is_empty() {
            return;
        }
        if let Err(e) = self.open_vault(crate::open_with::vault_dir()) {
            self.error(format!("Couldn't open the vault: {e}"));
        }
    }

    /// Opens a file or folder of this computer (from the command line, "Open a file…" or a file
    /// manager): a file in the main view, a folder unfolded in the sidebar's Files, a vault's
    /// folder as the vault. A file that isn't there unfolds its folder, when that is there.
    pub fn open_path(&mut self, path: std::path::PathBuf) {
        let path = std::path::absolute(&path).unwrap_or(path);
        if path.is_dir() && path.join(note_core::vault::META_DIR).is_dir() {
            if self.vault_path().as_deref() == Some(path.as_path()) {
                return;
            }
            if let Err(e) = self.open_vault(path) {
                self.error(format!("Couldn't open the vault: {e}"));
            }
            return;
        }
        if !path.exists() {
            if let Some(dir) = path.parent().filter(|d| d.is_dir()) {
                self.show_in_files(dir);
            }
            self.error(format!("Couldn't open {}: it isn't there.", path.display()));
            return;
        }
        self.show_in_files(&path);
        if !path.is_dir() {
            self.open_file(path);
        }
    }

    /// Unfolds the sidebar's Files down to `path` and scrolls to it, the sidebar shown in full.
    fn show_in_files(&mut self, path: &std::path::Path) {
        self.files.reveal(path);
        self.prefs.files_expanded = self.files.expanded.clone();
        self.prefs.collapsed_sections.remove("Files");
        self.prefs.sidebar_open = true;
        self.prefs.sidebar_icons = false;
        self.prefs.save();
    }

    /// Shows a file of the computer: a vault's Markdown file as its page, any other in the
    /// reader.
    pub fn open_file(&mut self, path: std::path::PathBuf) {
        let rel = self.vault_path().and_then(|vault| path.strip_prefix(&vault).ok().map(|r| r.to_string_lossy().replace('\\', "/")));
        let Some(rel) = rel.filter(|r| crate::reader::Kind::of(r) == crate::reader::Kind::Markdown) else {
            self.navigate(Route::File(path));
            return;
        };
        if self.embedded.is_none() || !self.tree_loaded {
            self.navigate(Route::File(path.clone()));
            self.pending_file = Some(path);
            return;
        }
        let api = self.net.api.clone();
        let url = format!("/api/vault/page?path={}", ui::search::encode_query(&rel));
        self.net.spawn(async move { api.get::<Option<Id>>(&url).await }, move |st, res| match res {
            Ok(Some(id)) if st.pages.contains_key(&id) => st.open_page(id),
            // Not a page's file (or not read yet): read as it is.
            _ => st.navigate(Route::File(path)),
        });
    }

    /// Copies files of the computer into `page`, after the block `after` or at its end: notes,
    /// tables, calendars and folders through the Import dialog (as when dropped from a file
    /// manager), the others as picture and file blocks. A page that isn't open opens first.
    pub fn copy_to_page(&mut self, page: Id, paths: Vec<std::path::PathBuf>, after: Option<String>) {
        if !self.access(page).is_some_and(|a| a.can_edit()) {
            self.toast("You can't add files to that page");
            return;
        }
        let (import, files): (Vec<_>, Vec<_>) = paths.into_iter().partition(|p| ui::import::importable(p));
        if !import.is_empty() {
            ui::import::open_with(self, Some(page), import);
        }
        if files.is_empty() {
            return;
        }
        let open = self.route == Route::Page(page) && self.editor.as_ref().is_some_and(|e| e.page_id == page && e.synced);
        if open {
            let after = after.or_else(|| self.editor.as_ref().and_then(|e| e.rows.last().map(|r| r.block.id.clone())));
            let files = self.read_files(files);
            ui::page::add_files(self, page, after, files);
        } else {
            self.open_page(page);
            self.copies.extend(files.into_iter().map(|f| (page, f)));
        }
    }

    /// Copies a file of the computer into a new top-level page named after it (a note, table,
    /// calendar or folder through the Import dialog instead).
    pub fn copy_to_new_page(&mut self, path: std::path::PathBuf) {
        if ui::import::importable(&path) {
            ui::import::open_with(self, None, vec![path]);
            return;
        }
        let Some(ws) = self.workspace.filter(|_| self.can_edit_workspace()) else { return };
        let id = Id::new_v4();
        let title = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let req = CreatePage { id: Some(id), workspace_id: ws, parent_id: None, title, add_block: false, ..Default::default() };
        let api = self.net.api.clone();
        self.net.spawn_in_order(async move { api.post::<_, Page>("/api/pages", &req).await }, move |st, res| match res {
            Ok(page) => {
                st.pages.insert(page.id, page);
                st.regroup();
                st.open_page(id);
                st.copies.push((id, path));
            }
            Err(e) => st.fail(e),
        });
    }

    /// The contents of `paths`, named: those over the upload limit are left out with a word.
    fn read_files(&mut self, paths: Vec<std::path::PathBuf>) -> Vec<(String, Vec<u8>)> {
        let mut out = Vec::new();
        for path in paths {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "file".into());
            if std::fs::metadata(&path).is_ok_and(|m| m.len() > note_core::api::MAX_UPLOAD_BYTES) {
                self.error(format!("{name} is larger than 10 MB"));
                continue;
            }
            match std::fs::read(&path) {
                Ok(data) if !data.is_empty() => out.push((name, data)),
                Ok(_) => self.error(format!("{name} is empty")),
                Err(e) => self.error(format!("Couldn't read {name}: {}", crate::reader::io_message(&e))),
            }
        }
        out
    }

    /// Adds files waiting for their page once it has opened; forgets them when another page
    /// opened instead.
    fn add_copies(&mut self) {
        let open = match self.route {
            Route::Page(id) => Some(id),
            _ => None,
        };
        self.copies.retain(|(page, _)| Some(*page) == open);
        let Some(ed) = self.editor.as_ref().filter(|e| e.synced && Some(e.page_id) == open) else { return };
        if self.copies.is_empty() {
            return;
        }
        let (page, after) = (ed.page_id, ed.rows.last().map(|r| r.block.id.clone()));
        let files: Vec<std::path::PathBuf> = std::mem::take(&mut self.copies).into_iter().map(|(_, f)| f).collect();
        let files = self.read_files(files);
        ui::page::add_files(self, page, after, files);
    }

    /// Whether the notes are a vault (a folder of Markdown files) on this computer.
    pub fn is_vault(&self) -> bool {
        matches!(self.prefs.server, ServerChoice::Vault { .. })
    }

    /// The vault's folder, when the notes are one.
    pub fn vault_path(&self) -> Option<std::path::PathBuf> {
        match &self.prefs.server {
            ServerChoice::Vault { path } => Some(path.into()),
            _ => None,
        }
    }

    /// The pictures and videos the Gallery shows: the vault's `.gallery` folder, so each vault
    /// has its own. Only a vault has one.
    pub fn gallery_dir(&self) -> Option<std::path::PathBuf> {
        self.vault_path().map(|v| v.join(note_core::vault::GALLERY_DIR))
    }

    /// Opens a folder as the vault (making it if needed): starts the server keeping it inside
    /// the app (no port, no network), and signs in as its owner. Leaves the notes open before. A vault opened
    /// before answers from its cache at once and is read behind it; a new one is read in full first, so the
    /// server starts in the background behind "Opening…".
    pub fn open_vault(&mut self, path: std::path::PathBuf) -> anyhow::Result<()> {
        self.open_vault_then(path, |_| {})
    }

    /// [`State::open_vault`], then `then` once the vault's server answers.
    fn open_vault_then(&mut self, path: std::path::PathBuf, then: impl FnOnce(&mut State) + Send + 'static) -> anyhow::Result<()> {
        if self.me.is_some() {
            self.settle();
            self.clear_session();
        }
        self.stop_local();
        std::fs::create_dir_all(&path)?;
        self.vault_lock = Some(vault_lock(&crate::prefs::vault_cache_dir(&path))?);
        let mut config = note_server::Config::for_vault(&path, crate::prefs::vault_cache_dir(&path));
        config.user_name = owner_name();
        config.time_zone = iana_time_zone::get_timezone().ok();
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Notes".into());
        self.phase = Phase::Opening(name);
        self.net.spawn(note_server::embedded::start(config), move |st, res| {
            if let Err(e) = res.and_then(|running| st.vault_opened(path, running)) {
                st.prefs.server = ServerChoice::Unset;
                st.phase = Phase::Welcome(Box::new(ui::welcome::Welcome::start()));
                st.error(format!("Couldn't open the vault: {e}"));
                return;
            }
            then(st);
        });
        Ok(())
    }

    /// Signs in as the owner of the vault whose server just started.
    fn vault_opened(&mut self, path: std::path::PathBuf, server: note_server::embedded::Embedded) -> anyhow::Result<()> {
        let token = note_server::vault::local_token(&server.state).map_err(|e| anyhow::anyhow!(e.message))?;
        let server = std::sync::Arc::new(server);
        self.net.api.set_embedded(server.clone());
        self.embedded = Some(server);
        self.net.api.set_token(Some(token));
        let path = path.to_string_lossy().into_owned();
        crate::prefs::remember_vault(&mut self.prefs, &path);
        self.prefs.server = ServerChoice::Vault { path };
        self.prefs.save();
        self.phase = Phase::Loading;
        let api = self.net.api.clone();
        self.net.spawn(async move { api.get::<Me>("/api/me").await }, |st, res| match res {
            Ok(me) => st.signed_in(me),
            Err(e) => {
                st.phase = Phase::Welcome(Box::new(ui::welcome::Welcome::start()));
                st.error(format!("Couldn't open the vault: {}", e.message));
            }
        });
        Ok(())
    }

    /// Moves the current workspace into a new vault at `dir`: exports it, opens the vault,
    /// and imports the export there (with the caller's own health logs).
    pub fn move_to_vault(&mut self, dir: std::path::PathBuf) {
        let Some(ws) = self.workspace else { return };
        let has_notes = std::fs::read_dir(&dir).map(|mut d| d.any(|e| e.is_ok_and(|e| !e.file_name().to_string_lossy().starts_with('.')))).unwrap_or(false);
        if has_notes {
            self.error("Choose an empty folder for the vault.");
            return;
        }
        let me = self.me.as_ref().map(|u| u.name.clone()).filter(|n| !n.trim().is_empty());
        let api = self.net.api.clone();
        self.toast("Moving your notes into the vault…");
        self.net.spawn(async move { api.download(&format!("/api/export?scope=workspace&workspace={ws}")).await }, move |st, res| {
            let bytes = match res {
                Ok((bytes, _)) => bytes,
                Err(e) => return st.fail(e),
            };
            let opened = st.open_vault_then(dir, move |st| {
                let api = st.net.api.clone();
                let options = note_core::api::ImportOptions { time_zone: iana_time_zone::get_timezone().ok(), health_member: me, ..Default::default() };
                st.net.spawn(
                    async move {
                        let me: Me = api.get("/api/me").await?;
                        let ws = me.workspaces.first().map(|w| w.id).unwrap_or_default();
                        // The new vault's welcome page: the moved notes come instead.
                        let tree: PageTree = api.get(&format!("/api/workspaces/{ws}/pages")).await?;
                        if let [only] = tree.pages.as_slice() {
                            api.post::<_, ()>(&format!("/api/pages/{}/trash", only.id), &()).await?;
                            api.delete::<()>(&format!("/api/pages/{}", only.id)).await?;
                        }
                        api.import(ws, vec![("Workspace.zip".into(), bytes)], &options).await
                    },
                    |st, res| match res {
                        Ok(r) => st.toast(format!("Moved {} {} into the vault", r.pages, if r.pages == 1 { "page" } else { "pages" })),
                        Err(e) => st.fail(e),
                    },
                );
            });
            if let Err(e) = opened {
                st.error(format!("Couldn't open the vault: {e}"));
            }
        });
    }

    /// Closes the vault (or leaves the built-in server), back to the start screen.
    pub fn close_vault(&mut self) {
        self.settle();
        self.clear_session();
        self.stop_local();
        self.prefs.server = ServerChoice::Unset;
        self.prefs.save();
        self.phase = Phase::Welcome(Box::new(ui::welcome::Welcome::start()));
    }

    /// Stops the built-in server, which writes what it has left.
    fn stop_local(&mut self) {
        self.stop_all_hosting();
        if let Some(mut local) = self.local.take()
            && let Some(running) = local.running.take()
        {
            self.net.rt.block_on(running.stop());
        }
        if let Some(server) = self.embedded.take() {
            self.net.disconnect_live();
            self.net.rt.block_on(server.stop());
        }
        self.vault_lock = None;
    }

    /// With a saved token, signs straight in; otherwise shows the sign-in form (a guest whose
    /// page isn't hosted any more goes back to their vault).
    fn resume(&mut self) {
        if self.is_guest() {
            let Some(token) = self.prefs.token.clone() else { return self.leave_hosted(None) };
            self.net.api.set_token(Some(token));
            self.phase = Phase::Loading;
            let api = self.net.api.clone();
            self.net.spawn(async move { api.get::<Me>("/api/me").await }, |st, res| match res {
                Ok(me) => st.signed_in(me),
                Err(_) => {
                    let title = st.guest_title();
                    st.leave_hosted(Some(format!("\u{201c}{title}\u{201d} isn't hosted any more.")));
                }
            });
            return;
        }
        match self.prefs.token.clone() {
            Some(token) => {
                self.net.api.set_token(Some(token));
                self.phase = Phase::Loading;
                let api = self.net.api.clone();
                self.net.spawn(async move { api.get::<Me>("/api/me").await }, |st, res| match res {
                    Ok(me) => st.signed_in(me),
                    Err(e) if e.status == 0 => {
                        st.phase = Phase::Welcome(Box::new(ui::welcome::Welcome::sign_in(st.prefs.email.clone().unwrap_or_default())));
                        st.error(format!("{} — check that the server is running.", e.message));
                    }
                    Err(_) => {
                        st.prefs.token = None;
                        st.prefs.save();
                        st.phase = Phase::Welcome(Box::new(ui::welcome::Welcome::sign_in(st.prefs.email.clone().unwrap_or_default())));
                    }
                });
            }
            None => self.phase = Phase::Welcome(Box::new(ui::welcome::Welcome::sign_in(self.prefs.email.clone().unwrap_or_default()))),
        }
    }

    /// Starts the built-in server (once) and points the client at it.
    pub fn start_local(&mut self) -> anyhow::Result<()> {
        if let Some(local) = &self.local {
            self.net.api.set_base(&format!("http://{}", local.addr));
            return Ok(());
        }
        let mut config = note_server::Config::new(crate::prefs::local_data_dir());
        let ip = if self.prefs.local_network { [0, 0, 0, 0] } else { [127, 0, 0, 1] };
        // Reachable from the network: only people with an invite may create accounts.
        config.open_signup = !self.prefs.local_network;
        config.bind = std::net::SocketAddr::from((ip, self.prefs.local_port));
        let rt = self.net.rt.clone();
        // The preferred port may be taken (e.g. another copy of the app): fall back to any.
        let running = match rt.block_on(note_server::start(config.clone())) {
            Ok(r) => r,
            Err(_) => {
                config.bind.set_port(0);
                rt.block_on(note_server::start(config))?
            }
        };
        let addr = running.addr;
        let connect = if addr.ip().is_unspecified() { std::net::SocketAddr::from(([127, 0, 0, 1], addr.port())) } else { addr };
        self.net.api.set_base(&format!("http://{connect}"));
        self.local = Some(Local { running: Some(running), addr });
        Ok(())
    }

    /// After signing in or creating an account.
    pub fn signed_in(&mut self, me: Me) {
        // A guest's address is made up for the hosted page: the sign-in form keeps the user's own.
        if !self.is_guest() {
            self.prefs.email = Some(me.user.email.clone());
        }
        self.prefs.token = self.net.api.token();
        self.prefs.save();
        self.me = Some(me.user);
        self.workspaces = me.workspaces;
        self.phase = Phase::Ready;
        self.net.connect_live();
        let ws = self
            .prefs
            .last_workspace
            .filter(|id| self.workspaces.iter().any(|w| w.id == *id))
            .or_else(|| self.workspaces.first().map(|w| w.id));
        if let Some(ws) = ws {
            self.switch_workspace(ws);
        }
    }

    pub fn sign_out(&mut self) {
        let api = self.net.api.clone();
        self.net.spawn(async move { api.post::<_, ()>("/api/auth/logout", &()).await }, |_, _| {});
        self.clear_session();
        self.phase = Phase::Welcome(Box::new(ui::welcome::Welcome::sign_in(self.prefs.email.clone().unwrap_or_default())));
    }

    fn clear_session(&mut self) {
        self.stop_all_hosting();
        self.close_editor();
        self.net.disconnect_live();
        self.net.api.set_token(None);
        self.prefs.token = None;
        self.prefs.save();
        self.me = None;
        self.workspaces.clear();
        self.workspace = None;
        self.tree = PageTree::default();
        self.pages.clear();
        self.groups = PageGroups::default();
        self.tree_loaded = false;
        self.route = Route::Home;
        self.back.clear();
        self.forward.clear();
        self.ui = ui::UiState::default();
        self.page_cache.clear();
    }

    pub fn on_session_expired(&mut self) {
        if self.me.is_none() {
            return;
        }
        if self.is_guest() {
            let title = self.guest_title();
            self.leave_hosted(Some(format!("\u{201c}{title}\u{201d} isn't hosted any more.")));
            return;
        }
        self.clear_session();
        self.phase = Phase::Welcome(Box::new(ui::welcome::Welcome::sign_in(self.prefs.email.clone().unwrap_or_default())));
        self.error("Your session ended. Please sign in again.");
    }

    /// Leaves the current server (to pick another).
    pub fn change_server(&mut self) {
        self.clear_session();
        self.prefs.server = ServerChoice::Unset;
        self.prefs.save();
        self.phase = Phase::Welcome(Box::new(ui::welcome::Welcome::start()));
    }

    // -----------------------------------------------------------------------
    // Workspaces and the page tree
    // -----------------------------------------------------------------------

    pub fn current_workspace(&self) -> Option<&Workspace> {
        self.workspaces.iter().find(|w| Some(w.id) == self.workspace)
    }

    pub fn role(&self) -> Option<Role> {
        self.current_workspace().map(|w| w.role)
    }

    pub fn can_edit_workspace(&self) -> bool {
        self.role().is_some_and(Role::can_edit)
    }

    pub fn switch_workspace(&mut self, id: Id) {
        if self.workspace == Some(id) && self.tree_loaded {
            return;
        }
        self.close_editor();
        self.switches += 1;
        self.workspace = Some(id);
        if !self.is_guest() {
            self.prefs.last_workspace = Some(id);
            self.prefs.save();
        }
        self.tree = PageTree::default();
        self.pages.clear();
        self.groups = PageGroups::default();
        self.members.clear();
        self.tree_loaded = false;
        // A file of the computer isn't the workspace's: it stays shown.
        if !matches!(self.route, Route::File(_)) {
            self.route = Route::Home;
        }
        self.back.clear();
        self.forward.clear();
        self.ui.on_workspace_change();
        self.load_tree(true);
        self.load_members();
    }

    /// Forgets the open workspace (deleted, left, or we were removed) when there's no other
    /// to switch to: its pages leave the sidebar and an open page closes.
    pub fn clear_workspace(&mut self) {
        self.close_editor();
        self.workspace = None;
        self.tree = PageTree::default();
        self.pages.clear();
        self.groups = PageGroups::default();
        self.members.clear();
        // Nothing to wait for.
        self.tree_loaded = true;
        if matches!(self.route, Route::Page(_)) {
            self.route = Route::Home;
        }
        self.back.clear();
        self.forward.clear();
        self.ui.on_workspace_change();
    }

    pub fn load_workspaces(&mut self) {
        // A guest has the one page, for as long as it's hosted.
        if self.is_guest() {
            return;
        }
        let api = self.net.api.clone();
        let switches = self.switches;
        self.net.spawn(async move { api.get::<Vec<Workspace>>("/api/workspaces").await }, move |st, res| match res {
            // Asked for before a switch (perhaps to a workspace just made): ask again.
            Ok(_) if st.switches != switches => st.load_workspaces(),
            Ok(list) => {
                st.workspaces = list;
                if let Some(ws) = st.workspace
                    && !st.workspaces.iter().any(|w| w.id == ws)
                {
                    // Removed from this workspace.
                    match st.workspaces.first().map(|w| w.id) {
                        Some(first) => st.switch_workspace(first),
                        None => st.clear_workspace(),
                    }
                }
            }
            Err(e) => st.fail(e),
        });
    }

    pub fn load_tree(&mut self, open_first: bool) {
        let Some(ws) = self.workspace else { return };
        // Only the answer to the latest request counts (an older one can arrive last and
        // would undo newer changes); opening the start page carries over to it.
        self.tree_request.0 += 1;
        self.tree_request.1 |= open_first;
        let request = self.tree_request.0;
        let api = self.net.api.clone();
        self.net.spawn(async move { api.get::<PageTree>(&format!("/api/workspaces/{ws}/pages")).await }, move |st, res| {
            if st.workspace != Some(ws) || st.tree_request.0 != request {
                return;
            }
            match res {
                Ok(tree) => {
                    let open_first = std::mem::take(&mut st.tree_request.1);
                    st.set_tree(tree);
                    if let Some(path) = st.pending_file.take() {
                        st.open_file(path);
                    } else if open_first {
                        st.open_start_page();
                    } else if let Route::Page(id) = st.route
                        && !st.pages.contains_key(&id)
                    {
                        // The open page is gone (unshared or deleted).
                        st.route = Route::Home;
                        st.close_editor();
                    }
                }
                // Deleted, or we were removed: the workspace list says where to go.
                Err(e) if matches!(e.status, 403 | 404) => st.load_workspaces(),
                Err(e) => st.fail(e),
            }
        });
    }

    pub fn load_members(&mut self) {
        let Some(ws) = self.workspace else { return };
        let api = self.net.api.clone();
        self.net.spawn(async move { api.get::<Vec<Member>>(&format!("/api/workspaces/{ws}/members")).await }, move |st, res| {
            if st.workspace == Some(ws)
                && let Ok(m) = res
            {
                st.members = m;
            }
        });
    }

    pub fn set_tree(&mut self, tree: PageTree) {
        self.pages = tree.pages.iter().map(|p| (p.id, p.clone())).collect();
        // A snapshot taken before our title reached the server mustn't undo it.
        let now = Instant::now();
        self.title_overlay.retain(|_, (_, until)| until.is_none_or(|u| u > now));
        for (id, (title, _)) in &self.title_overlay {
            if let Some(p) = self.pages.get_mut(id) {
                p.title = title.clone();
            }
        }
        self.tree = tree;
        self.tree_loaded = true;
        self.regroup();
    }

    /// Recomputes the sidebar sections after a change to `tree`.
    pub fn regroup(&mut self) {
        self.tree.pages = {
            let mut v: Vec<Page> = self.pages.values().cloned().collect();
            v.sort_by(note_core::tree::compare_pages);
            v
        };
        if let (Some(ws), Some(me)) = (self.workspace, &self.me) {
            self.groups = group_pages(&self.tree, ws, &me.email);
        }
    }

    /// Opens the last page of this workspace, else the first one.
    fn open_start_page(&mut self) {
        // The tree comes in the background: wherever the user went meanwhile, they stay.
        if self.route != Route::Home {
            return;
        }
        let Some(ws) = self.workspace else { return };
        let last = self.prefs.last_page.get(&ws).copied().filter(|id| self.pages.get(id).is_some_and(Page::is_live));
        let first = || {
            self.groups.private_roots.first().or(self.groups.public_roots.first()).map(|n| n.page.id).or_else(|| self.groups.shared_with_me.first().map(|s| s.node.page.id))
        };
        match last.or_else(first) {
            Some(id) => self.open_page(id),
            None => {
                if self.can_edit_workspace() {
                    self.create_page(None, true);
                }
            }
        }
    }

    pub fn page(&self, id: Id) -> Option<&Page> {
        self.pages.get(&id)
    }

    pub fn page_title(&self, id: Id) -> String {
        self.pages.get(&id).map(|p| p.display_title().to_owned()).unwrap_or_else(|| "Untitled".into())
    }

    /// The page's ancestors in the tree, root first (as far as the tree shows them).
    pub fn ancestors(&self, id: Id) -> Vec<Crumb> {
        let mut out = Vec::new();
        let mut cur = self.pages.get(&id).and_then(|p| p.parent_id);
        while let Some(page) = cur.and_then(|c| self.pages.get(&c)) {
            if out.len() > 1000 {
                break;
            }
            out.push(Crumb { id: page.id, title: page.title.clone(), icon: page.icon.clone() });
            cur = page.parent_id;
        }
        out.reverse();
        out
    }

    // -----------------------------------------------------------------------
    // Navigation
    // -----------------------------------------------------------------------

    pub fn navigate(&mut self, route: Route) {
        if self.route == route {
            return;
        }
        let old = std::mem::replace(&mut self.route, route.clone());
        self.back.push(old);
        self.forward.clear();
        self.enter(route);
    }

    pub fn go_back(&mut self) {
        if let Some(r) = self.back.pop() {
            let cur = std::mem::replace(&mut self.route, r.clone());
            self.forward.push(cur);
            self.enter(r);
        }
    }

    pub fn go_forward(&mut self) {
        if let Some(r) = self.forward.pop() {
            let cur = std::mem::replace(&mut self.route, r.clone());
            self.back.push(cur);
            self.enter(r);
        }
    }

    pub fn can_go_back(&self) -> bool {
        !self.back.is_empty()
    }

    pub fn can_go_forward(&self) -> bool {
        !self.forward.is_empty()
    }

    fn enter(&mut self, route: Route) {
        match &route {
            Route::Page(id) => self.load_page(*id),
            _ => self.close_editor(),
        }
        match &route {
            Route::File(path) => self.files.show(path.clone(), &self.net.ctx, self.net.poster()),
            _ => self.files.close(),
        }
        self.ui.on_route_change(&route);
    }

    pub fn open_page(&mut self, id: Id) {
        self.navigate(Route::Page(id));
        if self.route == Route::Page(id) && self.editor.as_ref().is_none_or(|e| e.page_id != id) {
            self.load_page(id);
        }
    }

    fn load_page(&mut self, id: Id) {
        if self.editor.as_ref().is_some_and(|e| e.page_id == id) {
            return;
        }
        self.close_editor();
        if let Some(ws) = self.workspace {
            self.prefs.last_page.insert(ws, id);
            self.prefs.save();
        }
        let access = self.pages.get(&id).map(|p| p.access);
        let mut editor = PageEditor::new(id, access);
        if let Some((_, state)) = self.page_cache.iter().find(|(p, _)| *p == id) {
            editor.show_cached(state);
        }
        if self.live == LiveStatus::Connected {
            editor.subscribe(&self.net);
        }
        self.editor = Some(editor);
        self.detail = None;
        let api = self.net.api.clone();
        self.net.spawn(async move { api.get::<PageDetail>(&format!("/api/pages/{id}")).await }, move |st, res| match res {
            Ok(d) => {
                if st.route == Route::Page(id) {
                    // A page from another workspace (e.g. a link): show it anyway.
                    st.pages.entry(id).or_insert_with(|| d.page.clone());
                    if let Some(ed) = &mut st.editor
                        && ed.page_id == id
                    {
                        ed.set_access(d.page.access);
                    }
                    st.detail = Some(d);
                }
            }
            Err(e) => {
                if st.route == Route::Page(id) {
                    if e.status == 404 {
                        st.close_editor();
                        st.route = Route::Home;
                        st.error("You don't have access to this page");
                    } else {
                        st.fail(e);
                    }
                }
            }
        });
    }

    fn close_editor(&mut self) {
        if let Some(mut ed) = self.editor.take() {
            ed.flush(&self.net);
            ed.unsubscribe(&self.net);
            if ed.synced && !ed.denied {
                self.page_cache.retain(|(p, _)| *p != ed.page_id);
                self.page_cache.push((ed.page_id, ed.cached_state()));
                if self.page_cache.len() > PAGE_CACHE {
                    self.page_cache.remove(0);
                }
            }
        }
        self.flush_title_saves(true);
        self.detail = None;
    }

    // -----------------------------------------------------------------------
    // Page actions
    // -----------------------------------------------------------------------

    /// Creates a page (at the top level or under `parent`) and opens it.
    pub fn create_page(&mut self, parent: Option<Id>, open: bool) {
        let Some(ws) = self.workspace else { return };
        let id = Id::new_v4();
        let req = CreatePage { id: Some(id), workspace_id: ws, parent_id: parent, add_block: parent.is_some(), ..Default::default() };
        let api = self.net.api.clone();
        if let Some(p) = parent {
            self.prefs.expanded.insert(p);
        }
        self.net.spawn_in_order(async move { api.post::<_, Page>("/api/pages", &req).await }, move |st, res| match res {
            Ok(page) => {
                st.pages.insert(page.id, page);
                st.regroup();
                if open {
                    st.open_page(id);
                    st.ui.focus_title = Some(id);
                }
            }
            Err(e) => st.fail(e),
        });
    }

    /// Creates a sub-page from the editor (`/page`): the editor already placed its block.
    pub fn create_subpage_from_editor(&mut self, parent: Id, id: Id) {
        let Some(ws) = self.pages.get(&parent).map(|p| p.workspace_id).or(self.workspace) else { return };
        let req = CreatePage { id: Some(id), workspace_id: ws, parent_id: Some(parent), add_block: false, ..Default::default() };
        let api = self.net.api.clone();
        self.prefs.expanded.insert(parent);
        self.net.spawn_in_order(async move { api.post::<_, Page>("/api/pages", &req).await }, move |st, res| match res {
            Ok(page) => {
                st.pages.insert(page.id, page);
                st.regroup();
                st.open_page(id);
                st.ui.focus_title = Some(id);
            }
            Err(e) => st.fail(e),
        });
    }

    /// Debounced title save (last write wins).
    pub fn set_title(&mut self, id: Id, title: String) {
        if let Some(p) = self.pages.get_mut(&id) {
            p.title = title.clone();
        }
        if let Some(d) = &mut self.detail
            && d.page.id == id
        {
            d.page.title = title.clone();
        }
        self.title_overlay.insert(id, (title.clone(), None));
        self.title_saves.insert(id, (title, Instant::now() + Duration::from_millis(500)));
        self.regroup_soon();
    }

    fn regroup_soon(&mut self) {
        self.ui.regroup_at = Some(Instant::now() + Duration::from_millis(150));
    }

    fn flush_title_saves(&mut self, all: bool) {
        let now = Instant::now();
        let due: Vec<Id> = self.title_saves.iter().filter(|(_, (_, at))| all || *at <= now).map(|(id, _)| *id).collect();
        for id in due {
            if let Some((title, _)) = self.title_saves.remove(&id) {
                let api = self.net.api.clone();
                let body = UpdatePage { title: Some(title), icon: None };
                self.net.spawn_in_order(async move { api.patch::<_, Page>(&format!("/api/pages/{id}"), &body).await }, move |st, res| {
                    // Saved: let fresh trees take over shortly (once our notice has gone out).
                    if let Some((_, until)) = st.title_overlay.get_mut(&id)
                        && !st.title_saves.contains_key(&id)
                    {
                        *until = Some(Instant::now() + Duration::from_secs(2));
                    }
                    if let Err(e) = res {
                        st.fail(e);
                    }
                });
            }
        }
    }

    pub fn set_icon(&mut self, id: Id, icon: Option<String>) {
        if let Some(p) = self.pages.get_mut(&id) {
            p.icon = icon.clone();
        }
        if let Some(d) = &mut self.detail
            && d.page.id == id
        {
            d.page.icon = icon.clone();
        }
        self.regroup();
        let api = self.net.api.clone();
        let body = UpdatePage { title: None, icon: Some(icon) };
        self.net.spawn_in_order(async move { api.patch::<_, Page>(&format!("/api/pages/{id}"), &body).await }, |st, res| {
            if let Err(e) = res {
                st.fail(e);
                st.load_tree(false);
            }
        });
    }

    /// Moves a page optimistically; rolls back if the server refuses.
    pub fn move_page(&mut self, id: Id, parent: Option<Id>, position: String) {
        let Some(old) = self.pages.get(&id).cloned() else { return };
        if let Some(p) = self.pages.get_mut(&id) {
            p.parent_id = parent;
            p.position = position.clone();
        }
        if let Some(parent) = parent {
            self.prefs.expanded.insert(parent);
        }
        self.regroup();
        let api = self.net.api.clone();
        let body = MovePage { parent_id: parent, position };
        self.net.spawn_in_order(async move { api.post::<_, Page>(&format!("/api/pages/{id}/move"), &body).await }, move |st, res| {
            if let Err(e) = res {
                st.pages.insert(id, old);
                st.regroup();
                st.fail(e);
            }
        });
    }

    pub fn trash_page(&mut self, id: Id) {
        let now = chrono::Utc::now();
        let subtree: Vec<Id> = std::iter::once(id).chain(note_core::tree::descendant_ids(&self.tree.pages, id)).collect();
        for pid in &subtree {
            if let Some(p) = self.pages.get_mut(pid)
                && p.deleted_at.is_none()
            {
                p.deleted_at = Some(now);
            }
            // Nothing in the trash stays on the Wi-Fi.
            self.stop_hosting(*pid);
        }
        self.regroup();
        if self.route == Route::Page(id) || matches!(self.route, Route::Page(open) if subtree.contains(&open)) {
            self.close_editor();
            self.route = Route::Home;
            self.open_start_page();
        }
        let title = self.page_title(id);
        let api = self.net.api.clone();
        self.net.spawn_in_order(async move { api.post::<_, ()>(&format!("/api/pages/{id}/trash"), &()).await }, move |st, res| match res {
            Ok(()) => st.toast_with_action(format!("Moved \u{201c}{title}\u{201d} to the trash"), "Undo", move |st| st.restore_page(id)),
            Err(e) => {
                st.fail(e);
                st.load_tree(false);
            }
        });
    }

    pub fn restore_page(&mut self, id: Id) {
        self.restore_page_with(id, false);
    }

    // -----------------------------------------------------------------------
    // AI
    // -----------------------------------------------------------------------

    /// Reads the API keys again (after `.env` changed).
    pub fn reload_ai_keys(&mut self) {
        self.ai_keys = crate::ai::Keys::load();
    }

    /// Whether the chosen provider has a key.
    pub fn ai_ready(&self) -> bool {
        self.ai_keys.has(self.prefs.ai.provider)
    }

    /// Asks the chosen provider; what the request used goes on the usage meter.
    #[allow(clippy::too_many_arguments)]
    pub fn ai_request(
        &mut self,
        tier: crate::ai::Tier,
        system: String,
        turns: Vec<crate::ai::Turn>,
        max_tokens: u32,
        effort: &'static str,
        cache: bool,
        then: impl FnOnce(&mut State, Result<crate::ai::Reply, String>) + Send + 'static,
    ) {
        let req = crate::ai::Request { provider: self.prefs.ai.provider, model: self.prefs.ai.model(tier), tier, system, turns, max_tokens, effort, cache };
        let (keys, client) = (self.ai_keys.clone(), self.ai_client.clone());
        self.net.spawn(
            async move {
                let res = crate::ai::send(&client, &keys, &req).await;
                (req.model, res)
            },
            move |st, (model, res)| {
                if let Ok(reply) = &res {
                    let usage = crate::ai::usage_of(reply, &model, &crate::ai::today());
                    let used = if reply.model.is_empty() { model } else { reply.model.clone() };
                    st.prefs.ai.record(&crate::ai::this_month(), &used, &usage);
                    st.prefs.save();
                }
                then(st, res);
            },
        );
    }

    /// Fetches the editor's suggestion `id` on `page`.
    pub fn suggest(&mut self, page: Id, id: u64, ask: crate::ai::Ask) {
        let completion = matches!(ask, crate::ai::Ask::Complete { .. });
        let (tier, system, prompt, max_tokens) = crate::ai::suggestion_prompt(&ask);
        self.ai_request(tier, system, vec![crate::ai::Turn::user(prompt)], max_tokens, "low", false, move |st, res| {
            use crate::editor::SuggestionState;
            let state = match res {
                // A completion keeps the space it starts with.
                Ok(r) => {
                    let text = if completion { r.text.trim_start_matches(['\n', '\r']).trim_end().to_owned() } else { r.text.trim().to_owned() };
                    if text.trim().is_empty() { SuggestionState::Failed("No suggestion this time.".into()) } else { SuggestionState::Ready(text) }
                }
                Err(e) => SuggestionState::Failed(e),
            };
            if let Some(ed) = st.editor.as_mut().filter(|e| e.page_id == page) {
                ed.suggestion_answered(id, state);
            }
        });
    }

    /// Makes the copies pasted or duplicated sub-page blocks show, under `parent`.
    pub fn copy_pages(&mut self, parent: Id, copies: Vec<(Id, Id)>) {
        for (page, copy) in copies {
            let api = self.net.api.clone();
            let req = CopyPage { id: copy, parent_id: Some(parent) };
            self.prefs.expanded.insert(parent);
            self.net.spawn_in_order(async move { api.post::<_, Page>(&format!("/api/pages/{page}/copy"), &req).await }, move |st, res| match res {
                Ok(page) => {
                    st.pages.insert(page.id, page);
                    st.regroup();
                }
                Err(e) => st.fail(e),
            });
        }
    }

    /// Undo and redo in `parent`'s body brought back or took away the blocks of these
    /// sub-pages: they come back from the trash or go to it with them. Pages elsewhere that
    /// a block only showed are left as they are.
    pub fn follow_history(&mut self, parent: Id, pages: Vec<(Id, bool)>) {
        for (id, back) in pages {
            let Some(page) = self.pages.get(&id).filter(|p| p.parent_id == Some(parent)) else { continue };
            match (back, page.deleted_at.is_some()) {
                (true, true) => {
                    if let Some(p) = self.pages.get_mut(&id) {
                        p.deleted_at = None;
                    }
                    self.regroup();
                    self.restore_page_with(id, true);
                }
                (false, false) => self.trash_page(id),
                _ => {}
            }
        }
    }

    /// `keep_parent_body`: the parent's body has the page's block already.
    fn restore_page_with(&mut self, id: Id, keep_parent_body: bool) {
        let api = self.net.api.clone();
        let opts = note_core::api::RestorePage { keep_parent_body };
        self.net.spawn_in_order(async move { api.post::<_, Page>(&format!("/api/pages/{id}/restore"), &opts).await }, |st, res| match res {
            Ok(_) => st.load_tree(false),
            Err(e) => st.fail(e),
        });
    }

    pub fn delete_forever(&mut self, id: Id) {
        let api = self.net.api.clone();
        self.net.spawn_in_order(async move { api.delete::<()>(&format!("/api/pages/{id}")).await }, |st, res| match res {
            Ok(()) => st.load_tree(false),
            Err(e) => st.fail(e),
        });
    }

    /// Deletes the pages of the trash (each with its sub-pages and files) for good. One that
    /// fails doesn't stop the rest; one already gone (from another device) isn't an error.
    pub fn empty_trash(&mut self, ids: Vec<Id>) {
        let api = self.net.api.clone();
        let fut = async move {
            let mut first_err = None;
            for id in ids {
                if let Err(e) = api.delete::<()>(&format!("/api/pages/{id}")).await
                    && e.status != 404
                {
                    first_err.get_or_insert(e);
                }
            }
            first_err
        };
        self.net.spawn_in_order(fut, |st, err| {
            st.load_tree(false);
            if let Some(e) = err {
                st.fail(e);
            }
        });
    }

    pub fn is_favorite(&self, id: Id) -> bool {
        self.tree.favorites.contains(&id)
    }

    pub fn set_favorite(&mut self, id: Id, favorite: bool) {
        if favorite {
            if !self.tree.favorites.contains(&id) {
                self.tree.favorites.push(id);
            }
        } else {
            self.tree.favorites.retain(|f| *f != id);
        }
        let api = self.net.api.clone();
        self.net.spawn(async move { api.put::<_, ()>(&format!("/api/pages/{id}/favorite"), &SetFavorite { favorite }).await }, move |st, res| {
            if let Err(e) = res {
                st.fail(e);
                st.load_tree(false);
            }
        });
    }

    /// Opens (creating once) the daily note for a date.
    pub fn open_daily_note(&mut self, date: chrono::NaiveDate) {
        let Some(ws) = self.workspace else { return };
        let api = self.net.api.clone();
        let body = note_core::api::OpenDailyNote { date };
        self.net.spawn(
            async move { api.post::<_, note_core::api::DailyNote>(&format!("/api/workspaces/{ws}/daily-notes"), &body).await },
            |st, res| match res {
                Ok(note) => {
                    if note.created {
                        st.load_tree(false);
                    }
                    st.open_page(note.page_id);
                }
                Err(e) => st.fail(e),
            },
        );
    }

    // -----------------------------------------------------------------------
    // Live channel
    // -----------------------------------------------------------------------

    pub fn on_live_status(&mut self, status: LiveStatus) {
        let was = self.live;
        self.live = status;
        if status == LiveStatus::Connected && was != LiveStatus::Connected {
            if let Some(ed) = &mut self.editor {
                ed.subscribe(&self.net);
            }
            // Catch up on anything missed while offline.
            if was == LiveStatus::Offline && self.tree_loaded {
                self.load_tree(false);
                self.ui.invalidate_all();
            }
        }
    }

    pub fn on_server(&mut self, msg: ServerMsg) {
        match msg {
            ServerMsg::Hello { connection, .. } => self.connection = Some(connection),
            ServerMsg::Synced { page, update, sv, access } => {
                if let Some(ed) = &mut self.editor
                    && ed.page_id == page
                {
                    ed.on_synced(&self.net, &update.0, &sv.0, access);
                }
            }
            ServerMsg::Update { page, update } => {
                if let Some(ed) = &mut self.editor
                    && ed.page_id == page
                {
                    ed.on_remote_update(&update.0);
                }
            }
            ServerMsg::Presence { page, connection, presence } => {
                if let Some(ed) = &mut self.editor
                    && ed.page_id == page
                {
                    ed.on_presence(connection, presence);
                }
            }
            ServerMsg::Denied { page, reason } => {
                self.page_cache.retain(|(p, _)| *p != page);
                if let Some(ed) = &mut self.editor
                    && ed.page_id == page
                {
                    ed.on_denied();
                    self.error(reason);
                    self.load_tree(false);
                }
            }
            ServerMsg::AccessChanged { page, access } => {
                if let Some(p) = self.pages.get_mut(&page) {
                    p.access = access;
                }
                if let Some(ed) = &mut self.editor
                    && ed.page_id == page
                {
                    ed.set_access(access);
                }
            }
            ServerMsg::Invalidate(topic) => {
                // Bursts (e.g. typing a title) collapse into one refetch.
                self.refetch.insert(topic, Instant::now() + Duration::from_millis(250));
            }
            ServerMsg::Pong => self.pong_at = Some(Instant::now()),
        }
    }

    fn run_refetch(&mut self, topic: Topic) {
        let ws = self.workspace;
        match topic {
            Topic::Workspaces => self.load_workspaces(),
            Topic::Pages { workspace } if Some(workspace) == ws => self.load_tree(false),
            Topic::Pages { .. } | Topic::Shares => self.load_tree(false),
            Topic::Favorites => self.load_tree(false),
            Topic::Members { workspace } if Some(workspace) == ws => {
                self.load_members();
                self.ui.invalidate(&topic);
            }
            Topic::Profile => {
                self.load_members();
                let api = self.net.api.clone();
                self.net.spawn(async move { api.get::<Me>("/api/me").await }, |st, res| {
                    if let Ok(me) = res {
                        st.me = Some(me.user);
                    }
                });
            }
            other => self.ui.invalidate(&other),
        }
    }

    /// Per-frame housekeeping (debounced saves and refetches, toasts).
    pub fn tick(&mut self) {
        self.add_copies();
        let now = Instant::now();
        let due: Vec<Topic> = self.refetch.iter().filter(|(_, at)| **at <= now).map(|(t, _)| t.clone()).collect();
        for topic in due {
            self.refetch.remove(&topic);
            self.run_refetch(topic);
        }
        self.flush_title_saves(false);
        if let Some(at) = self.ui.regroup_at
            && at <= now
        {
            self.ui.regroup_at = None;
            self.regroup();
        }
        crate::voice::tick(self);
        self.toasts.retain(|t| t.at.elapsed() < Duration::from_secs(if t.action.is_some() { 8 } else { 5 }));
        if !self.refetch.is_empty() || !self.title_saves.is_empty() || !self.toasts.is_empty() || self.ui.regroup_at.is_some() {
            self.ctx().request_repaint_after(Duration::from_millis(100));
        }
    }

    // -----------------------------------------------------------------------
    // Hosting pages on the Wi-Fi, and joining one as a guest
    // -----------------------------------------------------------------------

    /// The server in this app whose pages can be hosted: a vault's, or the one hosted for others.
    fn server_state(&self) -> Option<note_server::AppState> {
        self.embedded.as_ref().map(|e| e.state.clone()).or_else(|| self.local.as_ref()?.running.as_ref().map(|r| r.state.clone()))
    }

    /// Whether this Notes can host `page`: it keeps the notes itself, and the page is the user's.
    pub fn can_host(&self, page: Id) -> bool {
        self.server_state().is_some() && self.access(page) == Some(Access::Full) && self.pages.get(&page).is_some_and(|p| p.is_live())
    }

    /// Hosts a page on the Wi-Fi (all of this computer's networks), on a port of its own (the first
    /// free one of `HOST_PORTS`, else any); people joining from Notes get `role`.
    pub fn start_hosting(&mut self, page: Id, role: ShareRole) {
        if self.hosting.contains_key(&page) {
            return;
        }
        let (Some(state), Some(me)) = (self.server_state(), self.me.as_ref().map(|u| u.id)) else { return };
        let port = HOST_PORTS.into_iter().find(|&port| std::net::TcpListener::bind(("0.0.0.0", port)).is_ok()).unwrap_or(0);
        let bind = std::net::SocketAddr::from(([0, 0, 0, 0], port));
        match self.net.rt.block_on(note_server::hosted::start(state, page, me, role, bind)) {
            Ok(hosted) => {
                if let Some(speech) = crate::voice::for_hosting(self) {
                    hosted.read_aloud(speech);
                }
                self.hosting.insert(page, hosted);
            }
            Err(e) => self.error(format!("Couldn't host the page: {e}")),
        }
    }

    /// Lets people who joined from Notes view or edit from now on.
    pub fn set_hosting_role(&mut self, page: Id, role: ShareRole) {
        let Some(hosted) = self.hosting.get(&page) else { return };
        if let Err(e) = self.net.rt.block_on(hosted.set_role(role)) {
            self.error(e.message);
        }
    }

    /// Stops hosting a page: its link opens nothing any more, and its guests leave.
    pub fn stop_hosting(&mut self, page: Id) {
        if let Some(hosted) = self.hosting.remove(&page) {
            self.net.rt.block_on(hosted.stop());
        }
    }

    fn stop_all_hosting(&mut self) {
        for page in self.hosting.keys().copied().collect::<Vec<_>>() {
            self.stop_hosting(page);
        }
    }

    /// Whether the notes are a page someone hosts, joined as a guest.
    pub fn is_guest(&self) -> bool {
        matches!(self.prefs.server, ServerChoice::Guest { .. })
    }

    /// The hosted page's title, when joined as a guest: as it is now, or as it was on joining.
    pub fn guest_title(&self) -> String {
        if let Some(root) = self.groups.shared_with_me.first() {
            return if root.node.page.title.trim().is_empty() { "Untitled".into() } else { root.node.page.title.clone() };
        }
        match &self.prefs.server {
            ServerChoice::Guest { title, .. } if !title.trim().is_empty() => title.clone(),
            _ => "The page".into(),
        }
    }

    /// Leaves a hosted page: back to the vault open before (or the start screen), with `why`.
    pub fn leave_hosted(&mut self, why: Option<String>) {
        let back = match &self.prefs.server {
            ServerChoice::Guest { back, .. } => back.clone(),
            _ => None,
        };
        if self.me.is_some() {
            let api = self.net.api.clone();
            let _ = self.net.rt.block_on(async move { tokio::time::timeout(Duration::from_secs(1), api.post::<_, ()>("/api/auth/logout", &())).await });
        }
        self.clear_session();
        self.prefs.server = ServerChoice::Unset;
        self.prefs.save();
        self.phase = Phase::Welcome(Box::new(ui::welcome::Welcome::start()));
        if let Some(why) = why {
            self.error(why);
        }
        if let Some(path) = back.filter(|p| std::path::Path::new(p).is_dir())
            && let Err(e) = self.open_vault(path.into())
        {
            self.error(format!("Couldn't open the vault: {e}"));
        }
    }

    /// Who hosts the page, when joined as a guest.
    pub fn guest_host(&self) -> String {
        match &self.prefs.server {
            ServerChoice::Guest { host, .. } if !host.trim().is_empty() => host.clone(),
            _ => "Someone".into(),
        }
    }

    /// Joined a hosted page from the start screen: signed in as its guest at `url`.
    pub fn joined_hosted(&mut self, url: String, title: String, host: String, me: Me) {
        let back = self.prefs.recent_vaults.first().cloned();
        self.prefs.server = ServerChoice::Guest { url, title, host, back };
        self.signed_in(me);
    }

    /// The caller's access to a page (`None` when unknown).
    pub fn access(&self, id: Id) -> Option<Access> {
        self.pages.get(&id).map(|p| p.access)
    }

    /// Saves everything before the app quits: titles, the open page's last changes (the
    /// server answers a ping only after applying what came before it), then the server.
    pub fn shutdown(&mut self) {
        crate::instance::forget();
        self.settle();
        self.prefs.save();
        self.voice.stop_reading();
        self.voice.stop_server();
        // People in a hosted page are let go first, and their Notes gets a moment to hear it
        // (it reconnects within a second): they go back to their own notes instead of waiting.
        let guests = self.hosting.values().any(|h| !h.guests().is_empty());
        self.stop_all_hosting();
        if guests {
            self.net.rt.block_on(tokio::time::sleep(Duration::from_millis(1500)));
        }
        self.stop_local();
    }

    /// Sends what is still waiting: titles, and the open page's last changes.
    fn settle(&mut self) {
        for (id, (title, _)) in std::mem::take(&mut self.title_saves) {
            let api = self.net.api.clone();
            let body = UpdatePage { title: Some(title), icon: None };
            let _ = self.net.rt.block_on(async move {
                tokio::time::timeout(Duration::from_secs(2), api.patch::<_, Page>(&format!("/api/pages/{id}"), &body)).await
            });
        }
        self.close_editor();
        if self.live == LiveStatus::Connected {
            let asked = Instant::now();
            self.net.send(note_core::api::ClientMsg::Ping);
            while asked.elapsed() < Duration::from_secs(1) && self.pong_at.is_none_or(|t| t < asked) {
                for job in self.net.drain() {
                    job(self);
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }
}

/// The name on a vault owner's health logs: the account's user name, capitalised.
pub(crate) fn owner_name() -> String {
    let user = std::env::var("USER").or_else(|_| std::env::var("USERNAME")).unwrap_or_default();
    let mut chars = user.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_else(|| "Me".into())
}

/// A vault another Notes (another window, or another copy of the app) has open.
#[derive(Debug)]
pub struct VaultInUse;

impl std::fmt::Display for VaultInUse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("it's open in another Notes window. Use that one, or close it first.")
    }
}

impl std::error::Error for VaultInUse {}

/// Locks a vault's cache folder for this Notes while the vault is open: two servers on one
/// vault would each write its files over the other's changes. The system lets the lock go
/// when Notes ends, however it ends. Where files can't be locked, no lock is kept.
fn vault_lock(cache: &std::path::Path) -> anyhow::Result<std::fs::File> {
    std::fs::create_dir_all(cache)?;
    let file = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(cache.join("open.lock"))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(std::fs::TryLockError::WouldBlock) => Err(VaultInUse.into()),
        Err(std::fs::TryLockError::Error(e)) => {
            tracing::warn!("couldn't lock the vault's cache: {e}");
            Ok(file)
        }
    }
}

/// The eframe application.
/// The smallest the window gets, in the screen's own (logical) pixels whatever the zoom:
/// small enough to fill half of a laptop screen, which window managers only tile a window
/// into when it fits.
/// The ports hosted pages listen on, so one firewall rule lets them all through (a random port
/// each time couldn't be allowed; with ufw on, phones got "The request timed out").
pub const HOST_PORTS: std::ops::RangeInclusive<u16> = 47360..=47379;

pub const MIN_WINDOW: egui::Vec2 = egui::vec2(480.0, 360.0);

pub struct NotesApp {
    pub state: State,
    /// The zoom the window's smallest size was last set for.
    min_size_zoom: f32,
    #[cfg(target_os = "linux")]
    drops: Option<crate::wayland_drop::Drops>,
}

impl NotesApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        Self::open(cc, None)
    }

    /// Starts the notes, and on a file or folder of this computer when given one (from the
    /// command line, as a file manager's "Open with" does; see [`State::open_path`]).
    pub fn open(cc: &eframe::CreationContext<'_>, path: Option<std::path::PathBuf>) -> Self {
        theme::install(&cc.egui_ctx);
        let mut state = State::new(cc.egui_ctx.clone(), Prefs::load());
        state.boot();
        if let Some(path) = path {
            state.open_path(path);
        }
        NotesApp {
            state,
            min_size_zoom: 0.0,
            #[cfg(target_os = "linux")]
            drops: crate::wayland_drop::Drops::start(cc),
        }
    }
}

impl eframe::App for NotesApp {
    fn logic(&mut self, _ctx: &egui::Context, _frame: &mut eframe::Frame) {
        for job in self.state.net.drain() {
            job(&mut self.state);
        }
        self.state.tick();
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // egui scales a window's smallest size by the zoom (130% made 640 wide 832, more than
        // half a 1536-wide screen, so it wouldn't tile): set it again for each zoom.
        let zoom = ui.ctx().zoom_factor();
        if self.min_size_zoom != zoom {
            self.min_size_zoom = zoom;
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::MinInnerSize(MIN_WINDOW / zoom));
        }
        ui::show(ui, &mut self.state);
    }

    #[cfg(target_os = "linux")]
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        if let Some(drops) = &self.drops {
            drops.fill(ctx, raw_input);
        }
    }

    fn on_exit(&mut self) {
        #[cfg(target_os = "linux")]
        if let Some(drops) = &mut self.drops {
            drops.stop();
        }
        self.state.shutdown();
    }
}
