//! Writing the cache back to the vault: pages to their files (moved when renamed or moved,
//! to `.trash/` when trashed), their sidecars, the calendar, the health logs, foods and
//! the workspace's own settings.

use std::collections::{HashMap, HashSet};

use note_core::api::Id;
use note_core::doc::Block;
use note_core::doc::markdown::blocks_to_markdown;
use note_core::export::{CALENDAR_FILE, ExportPage, resolve_links};
use note_core::vault::{self as layout, DataMeta, PageMeta, SavedBlock, TreePage, VaultMeta, file_of, hash, is_folder_only};

use super::files;
use super::{Dirty, PageRow, Synced, Vault, load_rows, page_blocks, save_json};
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
}

impl Context {
    pub async fn load(st: &AppState, vault: &Vault, s: &Synced) -> ApiResult<Context> {
        let ws = vault.workspace();
        let (rows, assets) = st
            .db
            .run(move |c| {
                let rows = load_rows(c, ws)?;
                let mut stmt = c.prepare("SELECT id, path FROM assets WHERE workspace_id = ?")?;
                let assets: HashMap<String, String> = stmt.query_map([id_str(ws)], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?.collect::<Result<_, _>>()?;
                Ok((rows, assets))
            })
            .await?;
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

pub(super) async fn write(st: &AppState, vault: &Vault, s: &mut Synced, dirty: Dirty, all: bool) -> anyhow::Result<()> {
    let ws = vault.workspace();
    let root = vault.root.clone();
    let ctx = Context::load(st, vault, s).await?;
    let refs = ctx.refs();

    // Pages whose file moves, and the pages linking to them (their links change).
    let moved: HashSet<Id> = ctx.rows.keys().filter(|id| s.pages.get(id).is_some_and(|m| m.trashed || file_in(m).is_some_and(|f| Some(&f) != ctx.files.get(id)) || (!m.has_file && m.base != ctx.places[*id].0))).copied().collect();
    let mut render: HashSet<Id> = dirty.pages.iter().copied().filter(|id| ctx.rows.contains_key(id)).collect();
    render.extend(&moved);
    render.extend(ctx.rows.keys().filter(|id| !s.pages.contains_key(id)));
    if all {
        render.extend(ctx.rows.keys());
    } else if !moved.is_empty() {
        let moved_list: Vec<String> = moved.iter().map(|id| id_str(*id)).collect();
        let linking: Vec<Id> = st
            .db
            .run(move |c| {
                let mut stmt = c.prepare(&format!("SELECT DISTINCT source_id FROM page_links WHERE target_id IN ({})", db::placeholders(moved_list.len())))?;
                let ids = stmt.query_map(rusqlite::params_from_iter(moved_list.iter()), |r| db::get_id(r, "source_id"))?.collect::<Result<_, _>>()?;
                Ok(ids)
            })
            .await?;
        render.extend(linking.into_iter().filter(|id| ctx.rows.contains_key(id)));
        render.extend(moved.iter().filter_map(|id| ctx.rows[id].parent));
    }

    let mut left_dirs: HashSet<String> = HashSet::new();
    let mut wrote_pages = false;
    // Parents first, so a page's folder exists before its sub-pages move into it.
    let mut order: Vec<&PageRow> = ctx.rows.values().collect();
    order.sort_by_key(|r| ctx.places[&r.id].0.matches('/').count());
    for row in order {
        let id = row.id;
        let (base, inside) = ctx.places[&id].clone();
        let file = ctx.files[&id].clone();
        let before = s.pages.get(&id).cloned();
        let mut m = before.clone().unwrap_or_else(|| PageMeta { id, ..Default::default() });
        if render.contains(&id) {
            let blocks = page_blocks(st, id).await;
            let md = render_page(&ctx, &refs, &blocks, &file);
            let h = hash(md.as_bytes());
            let old = before.as_ref().and_then(file_in);
            if before.as_ref().is_some_and(|m| !m.has_file) && is_folder_only(&blocks) {
                // A folder that came without a note: nothing to write until its page has text.
                m.has_file = false;
            } else if old.as_deref() != Some(file.as_str()) || h != m.rendered_hash {
                let moved_as_is = h == m.rendered_hash && old.as_ref().is_some_and(|o| files::rename(&root, o, &file).unwrap_or(false));
                if !moved_as_is {
                    let seen = files::write(&root, &file, md.as_bytes())?;
                    s.seen.insert(file.clone(), seen);
                    m.file_hash = h.clone();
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
                m.has_file = true;
                wrote_pages = true;
            }
            m.rendered_hash = h;
            m.blocks = blocks.iter().map(SavedBlock::from).collect();
        }
        m.base = base;
        m.inside = inside && m.has_file;
        m.title = row.title.clone();
        m.icon = row.icon.clone();
        m.position = row.position.clone();
        m.parent = None;
        m.trashed = false;
        m.daily_root = row.daily_root;
        m.daily_date = row.daily_date;
        if before.as_ref() != Some(&m) {
            let path = layout::page_meta_path(id);
            s.seen.insert(path.clone(), save_json(&root, &path, &m)?);
            s.pages.insert(id, m);
        }
    }

    // To the trash: the file goes to `.trash/`.
    for row in ctx.trashed.values() {
        let Some(m) = s.pages.get_mut(&row.id).filter(|m| !m.trashed) else { continue };
        if let Some(old) = file_in(m) {
            let to = files::free_path(&root, &format!("{}/{}", layout::TRASH_DIR, name_of(&old)));
            if files::rename(&root, &old, &to)? {
                s.seen.remove(&old);
                left_dirs.insert(files::dir_of(&old).to_owned());
                m.base = to.trim_end_matches(".md").to_owned();
                m.inside = false;
            } else {
                m.has_file = false;
            }
        }
        m.trashed = true;
        m.parent = row.parent;
        let path = layout::page_meta_path(row.id);
        s.seen.insert(path.clone(), save_json(&root, &path, &*m)?);
        wrote_pages = true;
    }
    // Deleted for good: the file and sidecar go.
    let gone: Vec<Id> = s.pages.keys().filter(|id| !ctx.rows.contains_key(id) && !ctx.trashed.contains_key(id)).copied().collect();
    for id in gone {
        if let Some(m) = s.pages.remove(&id) {
            if let Some(old) = file_in(&m) {
                files::remove(&root, &old)?;
                s.seen.remove(&old);
                left_dirs.insert(files::dir_of(&old).to_owned());
            }
            let path = layout::page_meta_path(id);
            files::remove(&root, &path)?;
            s.seen.remove(&path);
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
