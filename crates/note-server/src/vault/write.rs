//! Writing the cache back to the vault: pages to their files (moved when renamed or moved;
//! to `.trash/` with their folders when trashed, to `.deleted/` when deleted from there:
//! Notes never deletes a note), uploads to their pages' folders, the sidecars, the calendar,
//! the health logs, foods and the workspace's own settings.

use std::collections::{HashMap, HashSet};

use note_core::api::Id;
use note_core::doc::Block;
use note_core::doc::markdown::blocks_to_markdown;
use note_core::export::{CALENDAR_FILE, ExportPage, resolve_links};
use note_core::vault::{self as layout, DataMeta, PageMeta, SavedBlock, TreePage, VaultMeta, file_of, hash};

use super::files;
use super::{Dirty, PageRow, Synced, Vault, load_rows, save_json};
use crate::AppState;
use crate::db::{self, id_str};
use crate::error::ApiResult;

/// The workspace as the files show it.
pub(super) struct Context {
    /// Live pages.
    pub rows: HashMap<Id, PageRow>,
    pub trashed: HashMap<Id, PageRow>,
    /// Where each live page goes: base path and whether its file is inside its folder.
    pub places: HashMap<Id, (String, bool)>,
    /// Each live page's file.
    pub files: HashMap<Id, String>,
    pub export_pages: Vec<ExportPage>,
    /// Upload id → its file.
    pub assets: HashMap<String, String>,
    /// Upload id → the page it was uploaded to.
    pub asset_pages: HashMap<String, Id>,
}

impl Context {
    pub async fn load(st: &AppState, vault: &Vault, s: &Synced) -> ApiResult<Context> {
        let ws = vault.workspace();
        let (rows, uploads) = st
            .db
            .run(move |c| {
                let rows = load_rows(c, ws)?;
                let mut stmt = c.prepare("SELECT id, path, page_id FROM assets WHERE workspace_id = ?")?;
                let uploads: Vec<(String, String, Option<Id>)> = stmt.query_map([id_str(ws)], |r| Ok((r.get(0)?, r.get(1)?, db::get_opt_id(r, "page_id")?)))?.collect::<Result<_, _>>()?;
                Ok((rows, uploads))
            })
            .await?;
        let asset_pages = uploads.iter().filter_map(|(id, _, page)| page.map(|p| (id.clone(), p))).collect();
        let assets = uploads.into_iter().map(|(id, path, _)| (id, path)).collect();
        let (live, trashed): (Vec<PageRow>, Vec<PageRow>) = rows.into_iter().partition(|r| !r.deleted);
        let known = |id: &Id| s.pages.get(id).filter(|m| !m.trashed && !m.base.is_empty());
        let tree: Vec<TreePage> = live.iter().map(|r| TreePage { id: r.id, parent: r.parent, title: &r.title, position: &r.position, base: known(&r.id).map(|m| m.base.as_str()) }).collect();
        let bases = layout::layout(&tree);
        let places: HashMap<Id, (String, bool)> = bases
            .into_iter()
            .map(|(id, base)| {
                // A file inside its folder stays there while the page does.
                let inside = known(&id).is_some_and(|m| m.inside && m.base == base);
                (id, (base, inside))
            })
            .collect();
        let files = places.iter().map(|(id, (base, inside))| (*id, file_of(base, *inside))).collect();
        let export_pages = live.iter().map(|r| ExportPage { id: r.id, parent_id: r.parent, title: r.title.clone(), icon: r.icon.clone(), position: r.position.clone() }).collect();
        Ok(Context {
            rows: live.into_iter().map(|r| (r.id, r)).collect(),
            trashed: trashed.into_iter().map(|r| (r.id, r)).collect(),
            places,
            files,
            export_pages,
            assets,
            asset_pages,
        })
    }

    pub fn refs(&self) -> HashMap<Id, &ExportPage> {
        self.export_pages.iter().map(|p| (p.id, p)).collect()
    }
}

/// A page's Markdown for its file at `file`.
pub(super) fn render_page(ctx: &Context, refs: &HashMap<Id, &ExportPage>, blocks: &[Block], file: &str) -> String {
    resolve_links(&blocks_to_markdown(blocks), file, &ctx.files, &ctx.assets, refs)
}

/// The names on the health logs: the owner's.
pub(super) async fn member_names(st: &AppState, vault: &Vault) -> ApiResult<HashMap<Id, String>> {
    let user = vault.user();
    let name: String = st.db.run(move |c| Ok(c.query_row("SELECT name FROM users WHERE id = ?", [id_str(user)], |r| r.get(0))?)).await?;
    Ok(HashMap::from([(user, name)]))
}

fn name_of(path: &str) -> &str {
    path.rfind('/').map_or(path, |i| &path[i + 1..])
}

/// The file a page's sidecar says it has, if any.
fn file_in(meta: &PageMeta) -> Option<String> {
    (meta.has_file && !meta.base.is_empty()).then(|| file_of(&meta.base, meta.inside))
}

/// Whether `path` is inside the vault's folder `dir`.
fn in_dir(path: &str, dir: &str) -> bool {
    path.strip_prefix(dir).is_some_and(|rest| rest.starts_with('/'))
}

/// `path` with the folder (or base) `from` at its start replaced by `to`.
fn rebased(path: &str, from: &str, to: &str) -> Option<String> {
    let rest = path.strip_prefix(from)?;
    (rest.is_empty() || rest.starts_with('/') || rest == ".md").then(|| format!("{to}{rest}"))
}

/// Moves a page's file and its folder (its sub-pages, its uploads, whatever else is in it)
/// from where its sidecar has it to `to`, a base whose file and folder are free; the
/// sidecars, the files seen and the uploads under it follow. Returns whether the file was
/// there to move.
async fn move_tree(st: &AppState, vault: &Vault, s: &mut Synced, ctx: &mut Context, id: Id, to: &str, resave: &mut HashSet<Id>) -> anyhow::Result<bool> {
    let (ws, root) = (vault.workspace(), vault.root.as_path());
    let m = &s.pages[&id];
    let (from, inside, has_file) = (m.base.clone(), m.inside, m.has_file);
    let mut had_file = false;
    if has_file && !inside {
        had_file = files::rename(root, &file_of(&from, false), &file_of(to, false))?;
    }
    files::rename(root, &from, to)?;
    if has_file && inside {
        // `Name/Name.md` keeps its name inside the folder that now has another.
        let (was, now) = (format!("{to}/{}.md", name_of(&from)), file_of(to, true));
        had_file = files::abs(root, &was).exists() && (was == now || files::rename(root, &was, &now)?);
    }
    for meta in s.pages.values_mut() {
        if let Some(base) = rebased(&meta.base, &from, to) {
            meta.base = base;
            resave.insert(meta.id);
        }
    }
    // What is now where it was seen; files in `.trash/` and `.deleted/` aren't read, so
    // aren't seen either.
    s.seen.retain(|k, _| rebased(k, &from, to).is_none());
    if !note_core::import::archive::is_ignored(to) {
        if let Ok(meta) = std::fs::metadata(files::abs(root, &file_of(to, false))) {
            s.seen.insert(file_of(to, false), files::Seen::of(&meta));
        }
        let folder = files::abs(root, to);
        if folder.is_dir() {
            s.seen.extend(files::walk(&folder)?.into_iter().map(|(rel, seen)| (format!("{to}/{rel}"), seen)));
        }
    }
    let mut uploads: Vec<(String, String)> = Vec::new();
    for (asset, path) in ctx.assets.iter_mut() {
        if in_dir(path, &from)
            && let Some(new) = rebased(path, &from, to)
        {
            *path = new.clone();
            uploads.push((asset.clone(), new));
        }
    }
    if !uploads.is_empty() {
        st.db
            .write(move |tx| {
                for (asset, path) in &uploads {
                    tx.execute("UPDATE assets SET path = ? WHERE id = ? AND workspace_id = ?", rusqlite::params![path, asset, id_str(ws)])?;
                }
                Ok(())
            })
            .await?;
    }
    Ok(had_file)
}

/// Whether any of `blocks` shows the upload `asset`.
fn shows(blocks: &[SavedBlock], asset: &str) -> bool {
    blocks.iter().any(|b| b.props.asset == asset || shows(&b.children, asset))
}

/// A stored upload's name without the id Notes put before it (`{id}-photo.png`).
fn upload_name(path: &str) -> &str {
    let name = name_of(path);
    match name.get(..36).filter(|_| name.as_bytes().get(36) == Some(&b'-')).and_then(|id| id.parse::<Id>().ok()) {
        Some(_) if name.len() > 37 => &name[37..],
        _ => name,
    }
}

pub(super) async fn write(st: &AppState, vault: &Vault, s: &mut Synced, dirty: Dirty, all: bool) -> anyhow::Result<()> {
    let ws = vault.workspace();
    let root = vault.root.clone();
    let mut ctx = Context::load(st, vault, s).await?;

    // Pages whose file moves, and the pages linking to them (their links change).
    let moved: HashSet<Id> = ctx.rows.keys().filter(|id| s.pages.get(id).is_some_and(|m| m.trashed || file_in(m).is_some_and(|f| Some(&f) != ctx.files.get(id)) || (!m.has_file && m.base != ctx.places[*id].0))).copied().collect();
    let mut render: HashSet<Id> = dirty.pages.iter().copied().filter(|id| ctx.rows.contains_key(id)).collect();
    render.extend(&moved);
    // New pages, and folders still without a note: every page has its file.
    render.extend(ctx.rows.keys().filter(|id| s.pages.get(id).is_none_or(|m| !m.has_file)));
    if all {
        render.extend(ctx.rows.keys());
    } else if !moved.is_empty() {
        let moved_list: Vec<String> = moved.iter().map(|id| id_str(*id)).collect();
        let linking: Vec<Id> = st
            .db
            .run(move |c| {
                // In parts: a folder moved can hold more pages than SQLite takes as parameters.
                let mut ids = Vec::new();
                for chunk in moved_list.chunks(500) {
                    let mut stmt = c.prepare_cached(&format!("SELECT DISTINCT source_id FROM page_links WHERE target_id IN ({})", db::placeholders(chunk.len())))?;
                    for id in stmt.query_map(rusqlite::params_from_iter(chunk.iter()), |r| db::get_id(r, "source_id"))? {
                        ids.push(id?);
                    }
                }
                Ok(ids)
            })
            .await?;
        render.extend(linking.into_iter().filter(|id| ctx.rows.contains_key(id)));
        render.extend(moved.iter().filter_map(|id| ctx.rows[id].parent));
    }

    let mut left_dirs: HashSet<String> = HashSet::new();
    let mut resave: HashSet<Id> = HashSet::new();
    let mut wrote_pages = false;

    // To the trash first, so a page taking a trashed one's place never writes over its file:
    // the file and its folder go to `.trash/` together (sub-pages trashed with it inside).
    let mut trashing: Vec<Id> = ctx.trashed.keys().filter(|id| s.pages.get(id).is_some_and(|m| !m.trashed && !m.base.is_empty())).copied().collect();
    trashing.sort_by_key(|id| s.pages[id].base.matches('/').count());
    for id in trashing {
        let from = s.pages[&id].base.clone();
        if in_dir(&from, layout::TRASH_DIR) {
            continue; // with its parent's folder
        }
        let to = files::free_base(&root, &format!("{}/{}", layout::TRASH_DIR, name_of(&from)));
        if !move_tree(st, vault, s, &mut ctx, id, &to, &mut resave).await? {
            s.pages.get_mut(&id).expect("page").has_file = false;
        }
        left_dirs.insert(files::dir_of(&from).to_owned());
    }
    for row in ctx.trashed.values() {
        let Some(m) = s.pages.get_mut(&row.id).filter(|m| !m.trashed) else { continue };
        if !in_dir(&m.base, layout::TRASH_DIR) {
            m.has_file = false;
        }
        m.trashed = true;
        m.parent = row.parent;
        resave.insert(row.id);
        wrote_pages = true;
    }

    // Back from the trash: the file and its folder together, where the page goes now (when
    // that place is free; otherwise the page's file moves on its own below).
    let mut back: Vec<Id> = ctx.rows.keys().filter(|id| s.pages.get(id).is_some_and(|m| m.trashed && in_dir(&m.base, layout::TRASH_DIR))).copied().collect();
    back.sort_by_key(|id| ctx.places[id].0.matches('/').count());
    for id in back {
        let from = s.pages[&id].base.clone();
        let to = ctx.places[&id].0.clone();
        if !in_dir(&from, layout::TRASH_DIR) || files::abs(&root, &format!("{to}.md")).exists() || files::abs(&root, &to).exists() {
            continue;
        }
        if !move_tree(st, vault, s, &mut ctx, id, &to, &mut resave).await? {
            // Deleted from `.trash/` in another app: written again from the page.
            s.pages.get_mut(&id).expect("page").has_file = false;
        }
        left_dirs.insert(files::dir_of(&from).to_owned());
    }

    // Moved or renamed: the folder goes along (sub-pages, pictures, whatever else is in it),
    // when the new place is free; otherwise each page's file moves on its own below.
    let mut moving: Vec<Id> = ctx.rows.keys().filter(|id| s.pages.get(id).is_some_and(|m| !m.trashed && !m.base.is_empty() && m.base != ctx.places[*id].0)).copied().collect();
    moving.sort_by_key(|id| ctx.places[id].0.matches('/').count());
    for id in moving {
        let from = s.pages[&id].base.clone();
        let to = ctx.places[&id].0.clone();
        if from == to || !files::abs(&root, &from).is_dir() || files::abs(&root, &to).exists() || files::abs(&root, &format!("{to}.md")).exists() {
            continue;
        }
        move_tree(st, vault, s, &mut ctx, id, &to, &mut resave).await?;
        left_dirs.insert(files::dir_of(&from).to_owned());
    }

    // Uploads to their page's folder (`Title/` beside `Title.md`): new ones from `assets/`,
    // and the ones in the folder the page had before it moved. Notes linking to them change.
    let mut placed: Vec<(String, String)> = Vec::new();
    let mut uploads: Vec<(&String, &Id)> = ctx.asset_pages.iter().collect();
    uploads.sort();
    for (asset, page) in uploads {
        let (Some((base, _)), Some(path)) = (ctx.places.get(page), ctx.assets.get(asset)) else { continue };
        let dir = files::dir_of(path);
        let before = s.pages.get(page).map(|m| m.base.as_str());
        if dir == base || !(dir == layout::ASSETS_DIR || before == Some(dir)) || path.to_lowercase().ends_with(".md") {
            continue;
        }
        let name = if dir == layout::ASSETS_DIR { upload_name(path) } else { name_of(path) };
        let to = files::free_path(&root, &format!("{base}/{name}"));
        if files::rename(&root, path, &to)? {
            s.seen.remove(path);
            if let Ok(meta) = std::fs::metadata(files::abs(&root, &to)) {
                s.seen.insert(to.clone(), files::Seen::of(&meta));
            }
            left_dirs.insert(dir.to_owned());
            placed.push((asset.clone(), to));
        }
    }
    if !placed.is_empty() {
        for (asset, to) in &placed {
            ctx.assets.insert(asset.clone(), to.clone());
            render.extend(ctx.asset_pages.get(asset));
            render.extend(s.pages.values().filter(|m| ctx.rows.contains_key(&m.id) && shows(&m.blocks, asset)).map(|m| m.id));
        }
        st.db
            .write(move |tx| {
                for (asset, path) in &placed {
                    tx.execute("UPDATE assets SET path = ? WHERE id = ? AND workspace_id = ?", rusqlite::params![path, asset, id_str(ws)])?;
                }
                Ok(())
            })
            .await?;
    }

    // The pages to render, as Markdown: their states read from the cache in one go, then
    // decoded and rendered on every core.
    let ids: Vec<Id> = ctx.rows.keys().filter(|id| render.contains(id)).copied().collect();
    let mut read = st.docs.read_states(st, ids.clone()).await?;
    let states: Vec<(Id, Option<Vec<u8>>, String)> = ids.into_iter().map(|id| (id, read.remove(&id).flatten(), ctx.files[&id].clone())).collect();
    let links = (ctx.files.clone(), ctx.assets.clone(), ctx.export_pages.clone());
    let mut rendered: HashMap<Id, (Vec<Block>, String)> = tokio::task::spawn_blocking(move || {
        use rayon::prelude::*;
        use yrs::Transact;
        let (files, assets, pages) = links;
        let refs: HashMap<Id, &ExportPage> = pages.iter().map(|p| (p.id, p)).collect();
        states
            .into_par_iter()
            .map(|(id, state, file)| {
                let doc = crate::docs::doc_from_state(state.as_deref());
                let blocks = note_core::doc::BlockDoc::new(&doc).read(&doc.transact()).blocks;
                let md = resolve_links(&blocks_to_markdown(&blocks), &file, &files, &assets, &refs);
                (id, (blocks, md))
            })
            .collect()
    })
    .await?;
    // Parents first, so a page's folder exists before its sub-pages move into it.
    let mut order: Vec<&PageRow> = ctx.rows.values().collect();
    order.sort_by_key(|r| ctx.places[&r.id].0.matches('/').count());
    for row in order {
        let id = row.id;
        let (base, inside) = ctx.places[&id].clone();
        let file = ctx.files[&id].clone();
        // Taken out and changed in place: a sidecar holds the page's blocks, too big to copy
        // for every page at every write just to see whether anything changed.
        let known = s.pages.remove(&id);
        let mut changed = known.is_none();
        let mut m = known.unwrap_or_else(|| PageMeta { id, ..Default::default() });
        macro_rules! set {
            ($field:ident, $value:expr) => {{
                let value = $value;
                if m.$field != value {
                    m.$field = value;
                    changed = true;
                }
            }};
        }
        if let Some((blocks, md)) = rendered.remove(&id) {
            let h = hash(md.as_bytes());
            let old = file_in(&m);
            if old.as_deref() != Some(file.as_str()) || h != m.rendered_hash {
                let moved_as_is = h == m.rendered_hash && old.as_ref().is_some_and(|o| files::rename(&root, o, &file).unwrap_or(false));
                if !moved_as_is {
                    let seen = files::write(&root, &file, md.as_bytes())?;
                    s.seen.insert(file.clone(), seen);
                    set!(file_hash, h.clone());
                    if let Some(o) = old.as_ref().filter(|o| **o != file) {
                        files::remove(&root, o)?;
                    }
                } else if let Ok(meta) = std::fs::metadata(files::abs(&root, &file)) {
                    s.seen.insert(file.clone(), files::Seen::of(&meta));
                }
                if let Some(o) = old.filter(|o| *o != file) {
                    s.seen.remove(&o);
                    left_dirs.insert(files::dir_of(&o).to_owned());
                }
                set!(has_file, true);
                wrote_pages = true;
            }
            set!(rendered_hash, h);
            let saved: Vec<SavedBlock> = blocks.iter().map(SavedBlock::from).collect();
            set!(blocks, saved);
        }
        set!(base, base);
        set!(inside, inside && m.has_file);
        if m.title != row.title {
            m.title = row.title.clone();
            changed = true;
        }
        set!(icon, row.icon.clone());
        if m.position != row.position {
            m.position = row.position.clone();
            changed = true;
        }
        set!(parent, None);
        set!(trashed, false);
        set!(daily_root, row.daily_root);
        set!(daily_date, row.daily_date);
        if changed {
            let path = layout::page_meta_path(id);
            s.seen.insert(path.clone(), save_json(&root, &path, &m)?);
            resave.remove(&id);
        }
        s.pages.insert(id, m);
    }

    // Deleted for good: the file and its folder go from `.trash/` to `.deleted/`, the sidecar
    // goes. Trashed and deleted between two writes, the same from where the page was (its
    // file alone if its folder holds a live page).
    let mut gone: Vec<Id> = s.pages.keys().filter(|id| !ctx.rows.contains_key(id) && !ctx.trashed.contains_key(id)).copied().collect();
    gone.sort_by_key(|id| s.pages[id].base.matches('/').count());
    for id in gone {
        let base = s.pages[&id].base.clone();
        let trashed = base.strip_prefix(&format!("{}/", layout::TRASH_DIR));
        if !base.is_empty() && !in_dir(&base, layout::DELETED_DIR) && (trashed.is_some() || s.pages[&id].has_file) {
            let to = files::free_base(&root, &format!("{}/{}", layout::DELETED_DIR, trashed.unwrap_or(&base)));
            let holds_live = s.pages.values().any(|m| ctx.rows.contains_key(&m.id) && in_dir(&m.base, &base));
            if !holds_live {
                move_tree(st, vault, s, &mut ctx, id, &to, &mut resave).await?;
            } else if let Some(old) = file_in(&s.pages[&id])
                && files::rename(&root, &old, &file_of(&to, false))?
            {
                s.seen.remove(&old);
            }
            left_dirs.insert(files::dir_of(&base).to_owned());
        }
        s.pages.remove(&id);
        resave.remove(&id);
        let path = layout::page_meta_path(id);
        files::remove(&root, &path)?;
        s.seen.remove(&path);
    }
    // Sidecars of pages whose folder moved with another's.
    for id in resave {
        if let Some(m) = s.pages.get(&id) {
            let path = layout::page_meta_path(id);
            s.seen.insert(path.clone(), save_json(&root, &path, m)?);
        }
    }
    for dir in left_dirs {
        // A folder some other page still needs (or that holds other files) stays.
        files::prune(&root, &dir);
    }

    // The calendar's links follow the pages.
    if all || dirty.calendar || wrote_pages || dirty.tree {
        let events = st.db.run(move |c| crate::calendar::all_events(c, ws)).await?;
        let md = note_core::export::calendar_markdown(&events, &ctx.files, &ctx.export_pages);
        let h = hash(md.as_bytes());
        let exists = files::abs(&root, CALENDAR_FILE).exists();
        let mut meta = s.calendar.clone();
        if h != meta.rendered_hash && (exists || !events.is_empty()) {
            let seen = files::write(&root, CALENDAR_FILE, md.as_bytes())?;
            s.seen.insert(CALENDAR_FILE.into(), seen);
            meta.file_hash = super::ingest::data_hash_of(&root, &[CALENDAR_FILE]);
        }
        meta.rendered_hash = h;
        meta.items = events;
        if meta != s.calendar {
            s.seen.insert(layout::CALENDAR_META.into(), save_json(&root, layout::CALENDAR_META, &meta)?);
            s.calendar = meta;
        }
    }
    if all || dirty.health {
        let entries = st.db.run(move |c| crate::health::all_entries(c, ws)).await?;
        let names = member_names(st, vault).await?;
        let out = note_core::export::health_markdown(&entries, &names);
        let rendered: String = out.iter().map(|(_, md)| md.as_str()).collect();
        let h = hash(rendered.as_bytes());
        let exists = out.iter().any(|(path, _)| files::abs(&root, path).exists());
        let mut meta = s.health.clone();
        if h != meta.rendered_hash && (exists || !entries.is_empty()) {
            for (path, md) in &out {
                let seen = files::write(&root, path, md.as_bytes())?;
                s.seen.insert(path.clone(), seen);
            }
            let paths: Vec<&str> = super::ingest::HEALTH_FILES.iter().map(|(_, p)| *p).collect();
            meta.file_hash = super::ingest::data_hash_of(&root, &paths);
        }
        meta.rendered_hash = h;
        meta.items = entries;
        if meta != s.health {
            s.seen.insert(layout::HEALTH_META.into(), save_json(&root, layout::HEALTH_META, &meta)?);
            s.health = meta;
        }
    }
    if all || dirty.foods {
        let foods = st.db.run(move |c| crate::health::all_foods(c, ws)).await?;
        if foods != s.foods.items {
            s.foods = DataMeta { items: foods, ..Default::default() };
            s.seen.insert(layout::FOODS_META.into(), save_json(&root, layout::FOODS_META, &s.foods)?);
        }
    }
    if all || dirty.meta || dirty.tree {
        let user = vault.user();
        let meta = st
            .db
            .run(move |c| {
                let (name, icon): (String, Option<String>) = c.query_row("SELECT name, icon FROM workspaces WHERE id = ?", [id_str(ws)], |r| Ok((r.get(0)?, r.get(1)?)))?;
                let mut stmt = c.prepare("SELECT f.page_id FROM favorites f JOIN pages p ON p.id = f.page_id WHERE f.user_id = ? ORDER BY f.created_at, f.rowid")?;
                let favorites = stmt.query_map([id_str(user)], |r| db::get_id(r, "page_id"))?.collect::<Result<_, _>>()?;
                Ok(VaultMeta { name, icon, favorites })
            })
            .await?;
        if meta != s.meta {
            s.seen.insert(layout::VAULT_META.into(), save_json(&root, layout::VAULT_META, &meta)?);
            s.meta = meta;
        }
    }
    Ok(())
}
