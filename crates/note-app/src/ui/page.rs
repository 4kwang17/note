//! A page: header, icon, title, the block editor and its backlinks.

use std::sync::Arc;

use egui::{Align, Align2, CornerRadius, Frame, Id as EguiId, Key, Layout, Margin, Modifiers, RichText, Role, ScrollArea, Sense, Stroke, TextEdit, Ui, WidgetInfo, pos2, vec2};
use egui_material_icons::icons::*;
use note_core::api::{Access, Asset, CreatePage, Crumb, ExportScope, Id, Page};
use note_core::doc::{BlockProps, BlockType, NewBlock, TextTarget};

use crate::app::{Route, State};
use crate::editor::view::COLUMN;
use crate::editor::find::{self, PageFind};
use crate::editor::{Cmd, CursorReq, EditorCtx, EditorEvent};
use crate::theme::{bold, font, mono};
use crate::ui::emoji::{IconPick, page_icon_popup};
use crate::ui::images::ImageState;
use crate::ui::widgets::{self, icon_button};

pub fn show(ui: &mut Ui, st: &mut State, id: Id) {
    let p = st.palette;
    header(ui, st, id);
    // A breadcrumb or menu in the header opened another page: it draws next frame, with the
    // editor just made for it.
    if st.route != Route::Page(id) {
        ui.ctx().request_repaint();
        return;
    }

    let page = st.page(id).cloned().or_else(|| st.detail.as_ref().filter(|d| d.page.id == id).map(|d| d.page.clone()));
    let Some(page) = page else {
        ui.add_space(80.0);
        ui.vertical_centered(|ui| {
            ui.spinner();
        });
        return;
    };
    let editable_page = page.access.can_edit() && page.is_live();
    let mut events = Vec::new();
    find_keys(ui, st, id);
    find_bar(ui, st, id);

    ScrollArea::vertical().id_salt(("page-scroll", id)).auto_shrink([false, false]).show(ui, |ui| {
        // Behind everything else: a drag from empty space selects blocks.
        if let Some(editor) = st.editor.as_mut().filter(|e| e.page_id == id && e.synced) {
            editor.marquee_ui(ui, ui.clip_rect(), &p);
        }
        // The sides hold the gutter (＋ and ⋮⋮) and give way in a narrow window (half a screen).
        let full = ui.available_width();
        let gutter = ((full - 200.0) / 4.0).clamp(12.0, 48.0);
        let column = COLUMN.min(full - 2.0 * gutter).max(200.0);
        let side = ((full - column) / 2.0).max(gutter);
        ui.horizontal(|ui| {
            ui.add_space(side);
            ui.vertical(|ui| {
                ui.set_width(column);
                ui.add_space(48.0);
                if !page.is_live() {
                    banner(ui, st, "This page is in the trash.", Some(("Restore", id)));
                } else if page.access == Access::View {
                    banner(ui, st, "You can view this page. Ask its owner for edit access.", None);
                }
                title_block(ui, st, &page, editable_page);
                ui.add_space(10.0);

                // The body.
                // Another page's editor stays for that page.
                let mut editor = match st.editor.take() {
                    Some(e) if e.page_id == id => e,
                    other => {
                        st.editor = other;
                        ui.spinner();
                        return;
                    }
                };
                let ready = st.ai_ready();
                editor.ai = crate::editor::AiFlags { available: ready, autocomplete: ready && st.prefs.ai.autocomplete, continue_writing: ready && st.prefs.ai.continue_writing };
                {
                    let mut cx = EditorCtx {
                        palette: &p,
                        pages: &st.pages,
                        images: &mut st.ui.images,
                        can_create_pages: page.access.can_edit(),
                        page_drag: st.ui.sidebar.drag.map(|d| (d, false)).or(st.ui.sidebar.dropped.map(|d| (d, true))),
                    };
                    events = editor.ui(ui, &mut cx);
                }
                editor.flush(&st.net);
                // `[[links]]` keep the title they were made with: refresh renamed ones.
                if st.ui.links_refreshed != Some(id) && editor.synced && editor.can_edit() {
                    st.ui.links_refreshed = Some(id);
                    refresh_link_titles(&mut editor, &st.pages);
                }
                // Where typing starts on a freshly opened page.
                if st.ui.autofocused != Some(id) && editor.synced {
                    st.ui.autofocused = Some(id);
                    if editable_page && page.title.is_empty() {
                        st.ui.focus_title.get_or_insert(id);
                    } else if editable_page
                        && let [only] = editor.rows.as_slice()
                        && only.block.kind == BlockType::Paragraph
                        && only.block.text.is_empty()
                    {
                        let first = only.block.id.clone();
                        editor.focus(&first, crate::editor::CursorReq::Start);
                    }
                }
                if editor.denied && page.access != Access::View {
                    ui.label(RichText::new("You no longer have access to this page.").color(p.danger));
                }
                st.editor = Some(editor);
                backlinks(ui, st, id);
                ui.add_space(160.0);
            });
        });
    });
    fetch_images(st);
    table_of_contents(ui, st, id);
    for e in events {
        handle_event(st, id, e);
    }
}

/// ⌘F opens find in the page (with the text selected, if any), ⌘G and ⇧⌘G (F3, ⇧F3) step
/// through what it found, Esc closes it and leaves the match it was on selected.
fn find_keys(ui: &mut Ui, st: &mut State, id: Id) {
    let Some(editor) = st.editor.as_mut().filter(|e| e.page_id == id && e.synced) else { return };
    let open = editor.find.is_some();
    // Esc closes a menu over the page first.
    let menu = editor.slash.is_some() || editor.picker.is_some() || editor.menu_for.is_some();
    // Most specific modifiers first (`consume_key` ignores an extra Shift).
    let (start, prev, next, close) = ui.input_mut(|i| {
        (
            i.consume_key(Modifiers::COMMAND, Key::F),
            open && (i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::G) || i.consume_key(Modifiers::SHIFT, Key::F3)),
            open && (i.consume_key(Modifiers::COMMAND, Key::G) || i.consume_key(Modifiers::NONE, Key::F3)),
            open && !menu && i.consume_key(Modifiers::NONE, Key::Escape),
        )
    });
    if start {
        let selected = editor.selected_text().filter(|t| !t.contains('\n') && t.chars().count() <= 120);
        let f = editor.find.get_or_insert_with(PageFind::default);
        if let Some(text) = selected {
            f.query = text;
        }
        f.focus_query = true;
        let texts = find::texts(&editor.rows, &editor.galleys);
        if let Some(f) = editor.find.as_mut() {
            f.sync(texts);
            f.look_from_caret(&editor.rows);
        }
    } else if prev || next {
        if let Some(f) = editor.find.as_mut() {
            f.step(if next { 1 } else { -1 });
        }
    } else if close {
        close_find(editor);
    }
    // A new query looks from where the caret was last.
    if let (Some(f), Some((target, a, b))) = (editor.find.as_mut(), &editor.caret) {
        f.from = Some((target.clone(), *a.min(b)));
    }
}

/// Closes find, selecting the match it was on (or putting the caret back where it was).
fn close_find(editor: &mut crate::editor::PageEditor) {
    let Some(f) = editor.find.take() else { return };
    editor.pending_focus = match (f.active().filter(|_| !f.query.is_empty()), &f.from) {
        (Some((target, r)), _) => Some((target.clone(), CursorReq::Range(r.start, r.end))),
        (None, Some((target, at))) => Some((target.clone(), CursorReq::At(*at))),
        _ => None,
    };
}

/// The find bar over the page while find is open: what to find, how many there are, match
/// case, previous and next, close.
fn find_bar(ui: &mut Ui, st: &mut State, id: Id) {
    let p = st.palette;
    let Some(editor) = st.editor.as_mut().filter(|e| e.page_id == id) else { return };
    let Some(f) = editor.find.as_mut() else { return };
    let (mut step, mut close, mut changed) = (0isize, false, false);
    Frame::new().fill(p.sidebar).inner_margin(Margin::symmetric(12, 6)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let width = (ui.available_width() - 190.0).clamp(120.0, 240.0);
            let query = ui.add(TextEdit::singleline(&mut f.query).id_salt("page-find-query").hint_text("Find in page…").desired_width(width));
            query.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, "Find in page"));
            if std::mem::take(&mut f.focus_query) {
                query.request_focus();
                // Typing replaces what was looked for before.
                let mut state = egui::text_edit::TextEditState::load(ui.ctx(), query.id).unwrap_or_default();
                state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(f.query.chars().count()))));
                state.store(ui.ctx(), query.id);
            }
            changed = query.changed();
            if query.has_focus() || query.lost_focus() {
                // A single line gives up the keyboard on Enter: it stays for the next Enter.
                let enter = ui.input_mut(|i| if i.consume_key(Modifiers::SHIFT, Key::Enter) { -1 } else if i.consume_key(Modifiers::NONE, Key::Enter) { 1 } else { 0 });
                if enter != 0 {
                    step = enter;
                    query.request_focus();
                }
            }
            let count = f.count();
            if !count.is_empty() {
                ui.label(RichText::new(count).size(12.0).color(p.muted));
            }
            if ui.add(egui::Button::new(RichText::new("Aa").font(mono(12.0))).selected(f.case_sensitive)).on_hover_text("Match case").clicked() {
                f.case_sensitive = !f.case_sensitive;
                changed = true;
            }
            let labeled = |resp: egui::Response, label: &str| {
                resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
                resp
            };
            if labeled(icon_button(ui, ICON_CHEVRON_LEFT, "Previous match  ⇧⌘G", &p), "Previous match").clicked() {
                step = -1;
            }
            if labeled(icon_button(ui, ICON_CHEVRON_RIGHT, "Next match  ⌘G", &p), "Next match").clicked() {
                step = 1;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if labeled(icon_button(ui, ICON_CLOSE, "Close find  Esc", &p), "Close find").clicked() {
                    close = true;
                }
            });
        });
    });
    let y = ui.min_rect().bottom();
    ui.painter().hline(ui.max_rect().x_range(), y, Stroke::new(1.0, p.border));
    if close {
        close_find(editor);
    } else if changed {
        let texts = find::texts(&editor.rows, &editor.galleys);
        if let Some(f) = editor.find.as_mut() {
            f.sync(texts);
            f.look_from_caret(&editor.rows);
        }
    } else if step != 0 {
        f.step(step);
    }
}

/// Notion-style table of contents: a rail of dashes at the page's top left (one per
/// heading) that opens into a clickable list on hover.
fn table_of_contents(ui: &mut Ui, st: &mut State, id: Id) {
    let p = st.palette;
    let Some(editor) = st.editor.as_ref().filter(|e| e.page_id == id) else { return };
    let headings: Vec<(String, u8, String)> = editor
        .rows
        .iter()
        .filter(|r| r.block.kind == BlockType::Heading && !r.block.text.as_str().trim().is_empty())
        .map(|r| (r.block.id.clone(), r.block.props.level, r.block.text.as_str().replace('\n', " ")))
        .collect();
    let area = ui.max_rect();
    // Only beside the text, never over it (like the original, hidden on narrow windows).
    if headings.len() < 2 || area.width() < 880.0 {
        return;
    }
    let min_level = headings.iter().map(|h| h.1).min().unwrap_or(1);
    let top = area.top() + crate::ui::widgets::TOP_BAR + 16.0;
    let rail = egui::Rect::from_min_size(egui::pos2(area.left() + 14.0, top), vec2(28.0, headings.len() as f32 * 9.0 + 8.0));
    let open_id = EguiId::unique(("toc-open", id));
    ui.interact(rail, EguiId::unique(("toc-rail", id)), Sense::hover()).widget_info(|| egui::WidgetInfo::labeled(egui::Role::Unknown, true, "Table of contents"));
    let was_open = ui.ctx().data(|d| d.get_temp::<egui::Rect>(open_id));
    // Not `rect_contains_pointer`: that is false over the list's own layer, which would
    // close it as soon as the pointer moved onto it. Still nothing through other popups.
    let toc_area = EguiId::unique(("toc", id));
    let pointer = ui.ctx().pointer_hover_pos();
    let on_top = pointer.and_then(|pos| ui.ctx().layer_id_at(pos)).is_some_and(|l| l == ui.layer_id() || l.id == toc_area);
    let over = |r: egui::Rect| on_top && pointer.is_some_and(|pos| r.contains(pos));
    let hovering = over(rail) || was_open.is_some_and(|r| over(r.expand(6.0)));
    if !hovering {
        ui.ctx().data_mut(|d| d.remove::<egui::Rect>(open_id));
        for (k, (_, level, _)) in headings.iter().enumerate() {
            let w = match level.saturating_sub(min_level) {
                0 => 16.0,
                1 => 11.0,
                _ => 7.0,
            };
            let y = rail.top() + 6.0 + k as f32 * 9.0;
            ui.painter().line_segment([egui::pos2(rail.left(), y), egui::pos2(rail.left() + w, y)], egui::Stroke::new(2.0, p.faint));
        }
        return;
    }
    let mut jump = None;
    let shown = egui::Area::new(toc_area).order(egui::Order::Foreground).fixed_pos(rail.left_top() - vec2(4.0, 6.0)).show(ui.ctx(), |ui| {
        egui::Frame::popup(ui.style()).inner_margin(Margin::symmetric(6, 6)).show(ui, |ui| {
            ui.set_max_width(260.0);
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.spacing_mut().button_padding = vec2(6.0, 4.0);
            for (block, level, text) in &headings {
                let indent = level.saturating_sub(min_level) as f32 * 12.0;
                ui.horizontal(|ui| {
                    ui.add_space(indent);
                    let label = RichText::new(crate::editor::view::truncate(text, 36)).font(font(13.0)).color(p.muted);
                    if ui.add(egui::Button::new(label).frame_when_inactive(false)).clicked() {
                        jump = Some(block.clone());
                    }
                });
            }
        });
    });
    ui.ctx().data_mut(|d| d.insert_temp(open_id, shown.response.rect));
    if let Some(block) = jump
        && let Some(ed) = st.editor.as_mut()
    {
        ed.scroll_to = Some(block);
    }
}

/// Rewrites page-link runs whose text no longer matches the target page's title.
fn refresh_link_titles(editor: &mut crate::editor::PageEditor, pages: &std::collections::HashMap<Id, Page>) {
    let mut cmds = Vec::new();
    for row in &editor.rows {
        let mut texts: Vec<(TextTarget, &note_core::rich::RichText)> = vec![(TextTarget::block(&row.block.id), &row.block.text)];
        for (r, cells) in row.block.rows.iter().enumerate() {
            for (c, cell) in cells.iter().enumerate() {
                texts.push((TextTarget::cell(&row.block.id, r, c), cell));
            }
        }
        for (target, text) in texts {
            // Last first, so earlier offsets stay valid.
            let stale: Vec<_> = text
                .segments()
                .filter_map(|seg| {
                    let page = pages.get(&seg.marks.page.as_deref()?.parse::<Id>().ok()?)?;
                    let title = page.display_title();
                    (seg.text != title).then(|| (seg.chars.clone(), note_core::rich::RichText::styled(title, seg.marks.clone())))
                })
                .collect();
            for (range, with) in stale.into_iter().rev() {
                cmds.push(Cmd::Replace { target: target.clone(), range, with, caret: None });
            }
        }
    }
    if !cmds.is_empty() {
        editor.cmds.extend(cmds);
        editor.apply_cmds();
    }
}

fn banner(ui: &mut Ui, st: &mut State, text: &str, action: Option<(&str, Id)>) {
    let p = st.palette;
    egui::Frame::new().fill(p.hover).corner_radius(CornerRadius::same(6)).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new(text).color(p.muted));
            if let Some((label, id)) = action
                && ui.button(label).clicked()
            {
                st.restore_page(id);
            }
        });
    });
    ui.add_space(12.0);
}

fn header(ui: &mut Ui, st: &mut State, id: Id) {
    let p = st.palette;
    widgets::top_bar(ui, st, |ui, st| {
        // Breadcrumbs: visible ancestors, then the page.
        // Until the page's details arrive, its ancestors in the tree (no flicker on opening).
        let mut crumbs: Vec<Crumb> = match st.detail.as_ref().filter(|d| d.page.id == id) {
            // Titles and icons as they are now (an ancestor renamed since the details came).
            Some(d) => d.ancestors.iter().map(|c| st.page(c.id).map_or_else(|| c.clone(), |p| Crumb { id: c.id, title: p.title.clone(), icon: p.icon.clone() })).collect(),
            None => st.ancestors(id),
        };
        if let Some(page) = st.page(id) {
            crumbs.push(Crumb { id, title: page.title.clone(), icon: page.icon.clone() });
        }
        // The path gets what the buttons on the right leave (as wide as they were last frame:
        // a share button and people here make them wider), and never draws under them.
        let right_id = EguiId::unique(("page-header-right", id));
        let avail = widgets::left_room(ui, right_id);
        ui.allocate_ui_with_layout(vec2(avail, 28.0), Layout::left_to_right(Align::Center), |ui| {
            ui.set_clip_rect(ui.max_rect().intersect(ui.clip_rect()));
            ui.spacing_mut().item_spacing.x = 0.0;
            let n = crumbs.len();
            // Long paths collapse their middle, and a narrow window shows only the page.
            let shown: Vec<(usize, Crumb)> = if avail < 220.0 {
                crumbs.iter().cloned().enumerate().skip(n.saturating_sub(1)).collect()
            } else if n > 4 {
                crumbs.iter().cloned().enumerate().filter(|(i, _)| *i == 0 || *i >= n - 2).collect()
            } else {
                crumbs.iter().cloned().enumerate().collect()
            };
            // Each name gets a share of the room, shortened to fit it.
            let share = (avail - (shown.len() as f32 - 1.0) * 24.0) / shown.len().max(1) as f32 - 12.0;
            for (k, (i, c)) in shown.iter().enumerate() {
                if k > 0 {
                    let gap = if n > 4 && k == 1 { "  /  …  /  " } else { "  /  " };
                    ui.label(RichText::new(gap).color(p.faint));
                }
                let last = *i == n - 1;
                let mut text = crate::editor::view::icon_text(c.icon.as_deref(), 14.0).text().to_owned();
                let has_emoji = c.icon.as_deref().is_some_and(|i| !i.starts_with("ms:"));
                text = if has_emoji { format!("{text} ") } else { String::new() };
                let title = if c.title.is_empty() { "Untitled".to_owned() } else { crate::editor::view::truncate(&c.title, 28) };
                let title = fit(ui, &text, &title, share);
                let label = RichText::new(format!("{text}{title}")).font(font(13.5)).color(if last { p.text } else { p.muted });
                if ui.add(egui::Button::new(label).frame_when_inactive(false)).clicked() && !last {
                    st.open_page(c.id);
                }
            }
        });
        let right = ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            // ⋯ menu.
            let more = icon_button(ui, ICON_MORE_HORIZ, "More", &p);
            let ask = icon_button(ui, ICON_AUTO_AWESOME, "Ask AI  ⌘J", &p);
            if ask.clicked() {
                crate::ui::ask::toggle(st);
            }
            let editable = st.access(id).is_some_and(note_core::api::Access::can_edit);
            crate::ui::voice::top_buttons(ui, st, id, editable);
            egui::Popup::menu(&more).width(220.0).show(|ui| {
                // A guest's page is someone else's, on their computer: read and edited only.
                let guest = st.is_guest();
                if !guest && ui.button("Export as Markdown").clicked() {
                    export(st, Some(id), ExportScope::Page);
                    ui.close();
                }
                if !guest && ui.button("Export with sub-pages").clicked() {
                    export(st, Some(id), ExportScope::Tree);
                    ui.close();
                }
                if !guest && st.access(id).is_some_and(note_core::api::Access::can_edit) && ui.button("Import into this page…").clicked() {
                    crate::ui::import::open(st, Some(id));
                    ui.close();
                }
                if st.can_host(id) && ui.button(if st.hosting.contains_key(&id) { "Hosted on Wi-Fi…" } else { "Host on Wi-Fi…" }).clicked() {
                    st.ui.host = Some(crate::ui::host::HostDialog::new(st, id));
                    ui.close();
                }
                if !st.is_guest() && ui.button("Copy page link").clicked() {
                    ui.ctx().copy_text(format!("{}/shared/{id}", st.net.api.base()));
                    st.toast("Link copied");
                    ui.close();
                }
                let me_email = st.me.as_ref().map(|m| m.email.clone()).unwrap_or_default();
                if note_core::tree::can_trash_page(id, &st.tree, &me_email) {
                    ui.separator();
                    if ui.button(RichText::new("Move to trash").color(p.danger)).clicked() {
                        st.trash_page(id);
                        ui.close();
                    }
                }
            });
            // Favorite.
            let fav = st.is_favorite(id);
            let star = if fav { ICON_STAR.filled_or_self() } else { ICON_STAR };
            let (rect, resp) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
            if resp.hovered() {
                ui.painter().rect_filled(rect, CornerRadius::same(6), p.hover);
            }
            let color = if fav { egui::Color32::from_rgb(234, 179, 8) } else { p.muted };
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, if fav { "★" } else { star.codepoint }, if fav { font(18.0) } else { egui::FontId::new(19.0, star.font_family()) }, color);
            if resp.on_hover_text(if fav { "Remove from favorites" } else { "Add to favorites" }).clicked() {
                st.set_favorite(id, !fav);
            }
            // Share (a vault is one person's; a guest's page is someone else's).
            if !st.is_vault() && !st.is_guest() && ui.button(RichText::new("Share").font(font(13.5))).clicked() {
                st.ui.share = Some(crate::ui::share::ShareDialog::new(st, id));
            }
            crate::ui::host::badge(ui, st, id);
            widgets::connection_dot(ui, st);
            // Who else is here.
            if let Some(ed) = &st.editor {
                let mut people: Vec<(String, egui::Color32)> = Vec::new();
                for r in ed.remotes.values() {
                    if !people.iter().any(|(n, _)| *n == r.presence.name) {
                        people.push((r.presence.name.clone(), p.person(r.presence.color)));
                    }
                }
                for (name, color) in people.iter().take(5) {
                    widgets::avatar(ui, name, *color, 24.0).on_hover_text(name);
                }
            }
        });
        widgets::measured_right(ui, right_id, right.response.rect.width());
    });
}

/// `title`, shortened with … until it fits `width` after `lead` (nothing when not even a
/// letter does), in the breadcrumbs' font.
fn fit(ui: &Ui, lead: &str, title: &str, width: f32) -> String {
    let wide = |s: &str| ui.fonts_mut(|f| f.layout_no_wrap(format!("{lead}{s}"), font(13.5), egui::Color32::WHITE).size().x);
    if wide(title) <= width {
        return title.to_owned();
    }
    let chars: Vec<char> = title.chars().collect();
    (1..chars.len()).rev().map(|n| format!("{}…", chars[..n].iter().collect::<String>().trim_end())).find(|s| wide(s) <= width).unwrap_or_default()
}

fn title_block(ui: &mut Ui, st: &mut State, page: &Page, editable: bool) {
    let p = st.palette;
    let id = page.id;
    // Icon: big when set; "Add icon" on hover when not.
    let icon_id = EguiId::unique(("page-icon-btn", id));
    if page.icon.is_some() {
        let resp = ui.add(egui::Button::new(crate::editor::view::icon_text(page.icon.as_deref(), 54.0)).frame_when_inactive(false).sense(if editable { Sense::click() } else { Sense::hover() }));
        if editable && let Some(pick) = page_icon_popup(&resp, true) {
            match pick {
                IconPick::Set(i) => st.set_icon(id, Some(i)),
                IconPick::Remove => st.set_icon(id, None),
            }
        }
        ui.add_space(6.0);
    } else if editable {
        // "Add icon", shown while the pointer is over the page's heading (like Notion).
        let header_id = EguiId::unique(("page-header-rect", id));
        let header: Option<egui::Rect> = ui.ctx().data(|d| d.get_temp(header_id));
        let (rect, resp) = ui.allocate_exact_size(vec2(96.0, 26.0), Sense::click());
        let near = resp.hovered() || header.is_some_and(|h| ui.rect_contains_pointer(h.union(rect)));
        let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&resp));
        let color = if resp.hovered() { p.muted } else if near || open { p.faint } else { egui::Color32::TRANSPARENT };
        if resp.hovered() {
            ui.painter().rect_filled(rect, CornerRadius::same(5), p.hover);
        }
        ui.painter().text(pos2(rect.left() + 14.0, rect.center().y), Align2::CENTER_CENTER, ICON_ADD_REACTION.codepoint, egui::FontId::new(16.0, ICON_ADD_REACTION.font_family()), color);
        ui.painter().text(pos2(rect.left() + 26.0, rect.center().y), Align2::LEFT_CENTER, "Add icon", font(13.0), color);
        let _ = icon_id;
        if let Some(pick) = page_icon_popup(&resp, false)
            && let IconPick::Set(i) = pick
        {
            st.set_icon(id, Some(i));
        }
    }

    // Title.
    let title_top = ui.cursor().top();
    let title_id = EguiId::unique(("page-title", id));
    let mut title = page.title.clone();
    let te = TextEdit::multiline(&mut title)
        .id(title_id)
        .font(bold(38.0))
        .frame(egui::Frame::NONE)
        .margin(Margin::ZERO)
        .desired_width(f32::INFINITY)
        .desired_rows(1)
        .hint_text(RichText::new("Untitled").font(bold(38.0)).color(p.faint))
        .interactive(editable)
        .return_key(None);
    // Read aloud from the top, the title is said first (an utterance of no block): shaded behind.
    let shade = ui.painter().add(egui::Shape::Noop);
    let out = te.show(ui);
    if let Some((_, Some(range))) = st.editor.as_ref().filter(|e| e.page_id == id).and_then(|e| e.reading.clone()).filter(|(block, _)| block.is_empty()) {
        let rects = crate::editor::view::range_rects(&out.galley, out.galley_pos, range);
        ui.painter().set(shade, egui::Shape::Vec(rects.iter().map(|r| egui::Shape::rect_filled(r.expand2(vec2(2.0, 1.0)), CornerRadius::same(3), p.selection)).collect()));
    }
    let resp = out.response.response;
    let header = egui::Rect::from_min_max(egui::pos2(resp.rect.left(), title_top - 40.0), resp.rect.right_bottom());
    ui.ctx().data_mut(|d| d.insert_temp(EguiId::unique(("page-header-rect", id)), header));
    if st.ui.focus_title == Some(id) && editable {
        st.ui.focus_title = None;
        resp.request_focus();
        // The caret at the end, as if typing on from the title.
        let mut state = egui::text_edit::TextEditState::load(ui.ctx(), title_id).unwrap_or_default();
        state.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(title.chars().count()))));
        state.store(ui.ctx(), title_id);
    }
    if resp.changed() {
        let clean = title.replace('\n', " ");
        st.set_title(id, clean);
    }
    // Enter splits the title as it would a heading: what follows the caret starts the body.
    if resp.has_focus() && editable && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Enter)) {
        let chars: Vec<char> = title.chars().collect();
        let [a, b] = egui::text_edit::TextEditState::load(ui.ctx(), title_id).and_then(|s| s.cursor.char_range()).map_or([chars.len(); 2], |r| r.sorted_cursors().map(|c| c.index.0.min(chars.len())));
        let (before, after): (String, String) = (chars[..a].iter().collect(), chars[b..].iter().collect());
        if (a, b) != (chars.len(), chars.len()) {
            st.set_title(id, before);
        }
        if let Some(ed) = &mut st.editor {
            ed.cmds.push(crate::editor::Cmd::FromTitle { text: after.replace('\n', " ") });
        }
        resp.surrender_focus();
    }
    // ↓ moves into the body.
    if resp.has_focus() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::ArrowDown)) {
        if let Some(ed) = &mut st.editor
            && let Some(first) = ed.rows.iter().find(|r| r.block.kind.has_text()).map(|r| r.block.id.clone())
        {
            ed.focus(&first, crate::editor::CursorReq::Start);
        }
        resp.surrender_focus();
    }
}

fn backlinks(ui: &mut Ui, st: &mut State, id: Id) {
    let p = st.palette;
    if !st.ui.backlinks.contains_key(&id) {
        if st.ui.backlinks_loading != Some(id) {
            st.ui.backlinks_loading = Some(id);
            let api = st.net.api.clone();
            st.net.spawn(async move { api.get::<Vec<Crumb>>(&format!("/api/pages/{id}/backlinks")).await }, move |st, res| {
                st.ui.backlinks_loading = None;
                if let Ok(list) = res {
                    st.ui.backlinks.insert(id, list);
                }
            });
        }
        return;
    }
    let list = st.ui.backlinks.get(&id).cloned().unwrap_or_default();
    if list.is_empty() {
        return;
    }
    ui.add_space(36.0);
    ui.separator();
    ui.add_space(6.0);
    ui.label(RichText::new(format!("Linked from {}", list.len())).size(12.5).color(p.muted));
    for c in list {
        let label = format!("{}{}", note_core::icons::emoji_prefix(c.icon.as_deref()), if c.title.is_empty() { "Untitled" } else { &c.title });
        if ui.add(egui::Button::new(RichText::new(label).color(p.text)).frame_when_inactive(false)).clicked() {
            st.open_page(c.id);
        }
    }
}

/// Downloads images the editor asked for.
fn fetch_images(st: &mut State) {
    for asset in st.ui.images.take_wanted() {
        let api = st.net.api.clone();
        let a = asset.clone();
        st.net.spawn(async move { api.download(&format!("/api/assets/{a}")).await }, move |st, res| match res {
            Ok((bytes, _)) => st.ui.images.set(&asset, ImageState::Ready(Arc::from(bytes))),
            Err(_) => st.ui.images.set(&asset, ImageState::Failed),
        });
    }
}

fn mime_of(name: &str) -> &'static str {
    let lower = name.to_lowercase();
    if lower.ends_with(".png") {
        "image/png"
    } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        "image/jpeg"
    } else if lower.ends_with(".gif") {
        "image/gif"
    } else if lower.ends_with(".webp") {
        "image/webp"
    } else {
        "application/octet-stream"
    }
}

fn is_image(name: &str) -> bool {
    mime_of(name).starts_with("image/")
}

/// Uploads a file to the page, then runs `then` with the stored asset.
fn upload(st: &mut State, page: Id, name: String, data: Vec<u8>, then: impl FnOnce(&mut State, Asset, Arc<[u8]>) + Send + 'static) {
    if data.len() as u64 > note_core::api::MAX_UPLOAD_BYTES {
        return st.error(format!("{name} is larger than 10 MB"));
    }
    let api = st.net.api.clone();
    let bytes: Arc<[u8]> = Arc::from(data.clone());
    st.toast(format!("Uploading {name}…"));
    st.net.spawn(async move { api.upload::<Asset>(&format!("/api/pages/{page}/assets"), &name, mime_of(&name), data).await }, move |st, res| match res {
        Ok(asset) => then(st, asset, bytes),
        Err(e) => st.fail(e),
    });
}

/// Uploads `files` (name, contents) to the open `page` and adds them as picture or file blocks
/// after the block `after` (none: at the top).
pub(crate) fn add_files(st: &mut State, page: Id, after: Option<String>, files: Vec<(String, Vec<u8>)>) {
    for (name, data) in files {
        let after = after.clone();
        upload(st, page, name, data, move |st, asset, bytes| {
            let image = is_image(&asset.file_name) && asset.mime.starts_with("image/");
            if image {
                st.ui.images.set(&asset.id.to_string(), ImageState::Ready(bytes));
            }
            if let Some(ed) = &mut st.editor
                && ed.page_id == page
            {
                let props = BlockProps { asset: asset.id.to_string(), name: asset.file_name.clone(), ..Default::default() };
                let block = NewBlock::new(if image { BlockType::Image } else { BlockType::File }).with_props(props);
                ed.cmds.push(Cmd::InsertAfter { after, blocks: vec![block], focus: false });
                ed.apply_cmds();
            }
        });
    }
}

fn handle_event(st: &mut State, page: Id, e: EditorEvent) {
    match e {
        EditorEvent::OpenPage(id) => st.open_page(id),
        EditorEvent::CreateSubpage(id) => st.create_subpage_from_editor(page, id),
        EditorEvent::CreateLinkedPage { id, title } => {
            let parent = st.page(page).and_then(|p| p.parent_id);
            let Some(ws) = st.page(page).map(|p| p.workspace_id).or(st.workspace) else { return };
            let req = CreatePage { id: Some(id), workspace_id: ws, parent_id: parent, title, add_block: parent.is_some(), ..Default::default() };
            let api = st.net.api.clone();
            st.net.spawn(async move { api.post::<_, Page>("/api/pages", &req).await }, |st, res| match res {
                Ok(p) => {
                    st.pages.insert(p.id, p);
                    st.regroup();
                }
                Err(e) => st.fail(e),
            });
        }
        EditorEvent::TrashPage(id) => st.trash_page(id),
        EditorEvent::HistoryPages(pages) => st.follow_history(page, pages),
        EditorEvent::CopyPages(copies) => st.copy_pages(page, copies),
        EditorEvent::Suggest { id, ask } => st.suggest(page, id, ask),
        EditorEvent::FocusTitle => st.ui.focus_title = Some(page),
        EditorEvent::AskAbout(text) => crate::ui::ask::ask_about(st, &text),
        EditorEvent::Toast(text) => st.toast(text),
        EditorEvent::PickFile { block, image } => {
            let mut dialog = rfd::FileDialog::new();
            if image {
                dialog = dialog.add_filter("Images", &["png", "jpg", "jpeg", "gif", "webp"]);
            }
            let Some(path) = dialog.pick_file() else { return };
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "file".into());
            let data = match std::fs::read(&path) {
                Ok(d) => d,
                Err(e) => return st.error(format!("Couldn't read the file: {e}")),
            };
            upload(st, page, name, data, move |st, asset, bytes| {
                st.ui.images.set(&asset.id.to_string(), ImageState::Ready(bytes));
                if let Some(ed) = &mut st.editor
                    && ed.page_id == page
                {
                    ed.cmds.push(Cmd::SetStr { id: block.clone(), prop: "asset", value: asset.id.to_string() });
                    ed.cmds.push(Cmd::SetStr { id: block, prop: "name", value: asset.file_name });
                    ed.apply_cmds();
                }
            });
        }
        EditorEvent::UploadFiles { after, files } => add_files(st, page, after, files),
        EditorEvent::SaveAsset { asset, name } => {
            let suggested = if name.is_empty() { "file".to_owned() } else { name };
            let Some(path) = rfd::FileDialog::new().set_file_name(&suggested).save_file() else { return };
            let api = st.net.api.clone();
            st.net.spawn(async move { api.download(&format!("/api/assets/{asset}")).await }, move |st, res| match res {
                Ok((bytes, _)) => match std::fs::write(&path, bytes) {
                    Ok(()) => st.toast(format!("Saved {}", path.display())),
                    Err(e) => st.error(format!("Couldn't save: {e}")),
                },
                Err(e) => st.fail(e),
            });
        }
        EditorEvent::DropPage { page: moved, to } => drop_page(st, page, moved, to),
        EditorEvent::OpenAsset { asset, name, editable } => {
            if let Ok(id) = asset.parse() {
                st.open_attached(id, name, editable);
            }
        }
        EditorEvent::OpenUrl(url) => {
            if let Err(e) = webbrowser::open(&url) {
                st.error(format!("Couldn't open the link: {e}"));
            }
        }
    }
    let _ = Route::Home;
}

/// A page from the sidebar let go on this page's body: it becomes a sub-page, its block where
/// it was dropped (a sub-page already here only has its block moved).
fn drop_page(st: &mut State, page: Id, moved: Id, to: note_core::doc::Placement) {
    use note_core::doc::Placement;
    st.ui.sidebar.dropped = None;
    if st.pages.get(&moved).is_some_and(|p| p.parent_id == Some(page)) {
        if let Some(editor) = st.editor.as_mut()
            && let Some(block) = editor.subpage_block(moved)
            && !matches!(&to, Placement::Before(b) | Placement::After(b) if *b == block)
        {
            editor.cmds.push(crate::editor::Cmd::Move { ids: vec![block], to });
        }
        return;
    }
    let me_email = st.me.as_ref().map(|m| m.email.clone()).unwrap_or_default();
    let ws = st.workspace.unwrap_or_default();
    let target = note_core::tree::compute_drop(&st.tree.pages, moved, page, note_core::tree::DropPlacement::Inside)
        .filter(|(parent, _)| note_core::tree::can_drop_on_parent(moved, *parent, &st.tree, &me_email, ws, st.can_edit_workspace()));
    let Some((parent, position)) = target else {
        st.toast(if moved == page || st.ancestors(page).iter().any(|c| c.id == moved) { "A page can't go inside itself" } else { "You can't move that page here" });
        return;
    };
    if let Some(editor) = st.editor.as_mut() {
        editor.pending_place = Some((moved, to));
    }
    crate::ui::sidebar::move_pages(st, vec![moved], parent, position);
}

/// Exports a page (or the workspace) and asks where to save it.
pub fn export(st: &mut State, page: Option<Id>, scope: ExportScope) {
    let query = match (scope, page, st.workspace) {
        (ExportScope::Workspace, _, Some(ws)) => format!("/api/export?scope=workspace&workspace={ws}"),
        (s, Some(p), _) => format!("/api/export?scope={}&page={p}", if s == ExportScope::Tree { "tree" } else { "page" }),
        _ => return,
    };
    let api = st.net.api.clone();
    st.toast("Preparing the export…");
    st.net.spawn(async move { api.download(&query).await }, move |st, res| match res {
        Ok((bytes, name)) => {
            let name = name.unwrap_or_else(|| "export.zip".into());
            // One page is always its Markdown file, even when the server zipped it with its uploads.
            let zipped_page = scope == ExportScope::Page && bytes.starts_with(b"PK");
            let name = if zipped_page { format!("{}.md", name.trim_end_matches(".zip")) } else { name };
            if let Some(path) = rfd::FileDialog::new().set_file_name(&name).save_file() {
                let saved = if zipped_page { save_page_files(&bytes, &path) } else { std::fs::write(&path, bytes).map(|()| None).map_err(|e| e.to_string()) };
                match saved {
                    Ok(None) => st.toast(format!("Exported to {}", path.display())),
                    Ok(Some(problems)) => st.error(format!("Exported to {}, but: {problems}", path.display())),
                    Err(e) => st.error(format!("Couldn't save: {e}")),
                }
            }
        }
        Err(e) => st.fail(e),
    });
    let _ = pos2(0.0, 0.0);
}

/// Saves a page's export zip as `md_path` with its uploads in `assets/` beside it, where the
/// page's links point. Returns what the export reported as left out.
fn save_page_files(zip: &[u8], md_path: &std::path::Path) -> Result<Option<String>, String> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(zip)).map_err(|e| e.to_string())?;
    let mut problems = None;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        let Some(rel) = entry.enclosed_name() else { continue };
        if rel == std::path::Path::new(note_core::export::ERRORS_FILE) {
            problems = Some(std::io::read_to_string(&mut entry).map_err(|e| e.to_string())?.trim().to_owned());
            continue;
        }
        let path = if rel.starts_with("assets") {
            md_path.parent().unwrap_or(std::path::Path::new("")).join(rel)
        } else {
            md_path.to_owned()
        };
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut out = std::fs::File::create(&path).map_err(|e| e.to_string())?;
        std::io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
    }
    Ok(problems)
}

trait FilledOrSelf {
    fn filled_or_self(self) -> Self;
}

impl FilledOrSelf for egui_material_icons::MaterialIcon {
    fn filled_or_self(self) -> Self {
        self
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use super::*;

    fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (path, data) in files {
            out.start_file(*path, zip::write::SimpleFileOptions::default()).unwrap();
            out.write_all(data).unwrap();
        }
        out.finish().unwrap().into_inner()
    }

    #[test]
    fn a_zipped_page_is_saved_as_its_markdown_with_assets_beside_it() {
        let dir = tempfile::tempdir().unwrap();
        let md = dir.path().join("Renamed.md");
        let zip = zip_of(&[("Photos.md", b"![a](assets/1-pic.png)"), ("assets/1-pic.png", b"png")]);
        assert_eq!(save_page_files(&zip, &md).unwrap(), None);
        assert_eq!(std::fs::read(&md).unwrap(), b"![a](assets/1-pic.png)");
        assert_eq!(std::fs::read(dir.path().join("assets/1-pic.png")).unwrap(), b"png");
        assert!(!dir.path().join("Photos.md").exists());
    }

    #[test]
    fn what_a_page_export_left_out_is_reported_not_saved() {
        let dir = tempfile::tempdir().unwrap();
        let md = dir.path().join("Photos.md");
        let zip = zip_of(&[("Photos.md", b"text"), (note_core::export::ERRORS_FILE, b"Asset 1 on page \"Photos\": not found\n")]);
        assert_eq!(save_page_files(&zip, &md).unwrap().as_deref(), Some("Asset 1 on page \"Photos\": not found"));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_page_zip_cannot_write_outside_the_chosen_folder() {
        let dir = tempfile::tempdir().unwrap();
        let inner = dir.path().join("inner");
        std::fs::create_dir_all(&inner).unwrap();
        let zip = zip_of(&[("Photos.md", b"text"), ("../evil.txt", b"x")]);
        save_page_files(&zip, &inner.join("Photos.md")).unwrap();
        assert!(!dir.path().join("evil.txt").exists());
    }
}
