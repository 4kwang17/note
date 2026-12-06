// Design notes for Notes: the colour switch, the sections, and "The vault, both ways", a small
// model of what the vault writer and reader do (crates/note-server/src/vault/).
"use strict";

const reduced = window.matchMedia("(prefers-reduced-motion: reduce)");

/* ---------- Colours: System, Light, Dark, Paper, as in Settings → Appearance ---------- */

const KEY = "notes-design-theme";
const darkQuery = window.matchMedia("(prefers-color-scheme: dark)");

function applyTheme() {
  const pref = localStorage.getItem(KEY) || "system";
  document.documentElement.dataset.theme = pref === "system" ? (darkQuery.matches ? "dark" : "light") : pref;
  document.querySelectorAll("[data-theme-pref]").forEach((b) => b.setAttribute("aria-pressed", String(b.dataset.themePref === pref)));
  renderAccents();
}

document.querySelectorAll("[data-theme-pref]").forEach((b) =>
  b.addEventListener("click", () => {
    localStorage.setItem(KEY, b.dataset.themePref);
    applyTheme();
  }),
);
darkQuery.addEventListener("change", applyTheme);

/* ---------- Palettes, from theme.rs ---------- */

const PALETTE = [
  ["bg", "#FFFFFF", "#191919", "#E9E8E6"],
  ["sidebar", "#F8F8F7", "#202020", "#E1E0DE"],
  ["card", "#FFFFFF", "#202020", "#F2F1EF"],
  ["text", "#282826", "#DEDEDC", "#1E1E1D"],
  ["muted", "#787774", "#9B9B9B", "#62615F"],
  ["faint", "#AAA9A6", "#626262", "#949391"],
  ["border", "#E9E9E7", "#2F2F2F", "#D3D2D0"],
  ["link", "#2370BE", "#529CCA", "#37414E"],
  ["code_bg", "#F2F1EE", "#282828", "#DEDDDB"],
  ["code_text", "#C94545", "#EB766C", "#1E1E1D"],
  ["danger", "#D44C47", "#EB5757", "#A8342E"],
];

const ACCENTS = [
  ["Neutral", "#262626", "#E6E6E6"],
  ["Indigo", "#4F39F6", "#8D99FF"],
  ["Blue", "#2563EB"],
  ["Violet", "#7C3AED"],
  ["Green", "#16A34A"],
  ["Rose", "#E11D48"],
  ["Orange", "#EA580C"],
];

const swatch = (hex) => `<span class="swatch"><span class="chip" style="background:${hex}"></span><span class="hex">${hex}</span></span>`;

document.getElementById("palette-rows").innerHTML = PALETTE.map(([field, ...hexes]) => `<tr><td><code>${field}</code></td>${hexes.map((h) => `<td>${swatch(h)}</td>`).join("")}</tr>`).join("");

function renderAccents() {
  const dark = document.documentElement.dataset.theme === "dark";
  document.getElementById("accents").innerHTML = ACCENTS.map(([name, light, darkHex]) => {
    const hex = dark && darkHex ? darkHex : light;
    return `<span class="swatch"><span class="chip" style="background:${hex}"></span>${name} <span class="hex">${hex}</span></span>`;
  }).join("");
}

/* ---------- Sections: the sidebar, the path at the top ---------- */

const sidebar = document.getElementById("sidebar");
const menu = document.getElementById("menu");
const here = document.getElementById("here");

function setSidebar(open) {
  document.body.classList.toggle("sidebar-open", open);
  menu.setAttribute("aria-expanded", String(open));
}
menu.addEventListener("click", (e) => {
  e.stopPropagation();
  setSidebar(!document.body.classList.contains("sidebar-open"));
});
sidebar.addEventListener("click", (e) => {
  if (e.target.closest("a")) setSidebar(false);
});
document.addEventListener("click", (e) => {
  if (document.body.classList.contains("sidebar-open") && !sidebar.contains(e.target)) setSidebar(false);
});
document.addEventListener("keydown", (e) => {
  if (e.key === "Escape") setSidebar(false);
});

const headings = [...document.querySelectorAll(".page h2, .page h3")];
const links = new Map([...sidebar.querySelectorAll("a[href^='#']")].map((a) => [a.getAttribute("href").slice(1), a]));
let ticking = false;

function whereAmI() {
  ticking = false;
  let h2 = null;
  let h3 = null;
  for (const h of headings) {
    if (h.getBoundingClientRect().top > 110) break;
    if (h.tagName === "H2") {
      h2 = h;
      h3 = null;
    } else h3 = h;
  }
  const title = (h) => h.textContent.trim();
  here.textContent = h2 ? title(h2) + (h3 ? " / " + title(h3) : "") : "The vault, both ways";
  const target = (h3 && links.has(h3.id) && h3) || (h2 && links.has(h2.id) && h2) || null;
  links.forEach((a, id) => a.setAttribute("aria-current", String(target ? id === target.id : id === "top")));
}
window.addEventListener("scroll", () => {
  if (!ticking) {
    ticking = true;
    requestAnimationFrame(whereAmI);
  }
}, { passive: true });

/* ---------- The vault, both ways ----------
   One page, Hotel, with a sub-page, Day 1, and maybe a picture; and one page, Other.
   Hotel is "live", in the "trash" or "deleted" from it; Other is "live" or "gone" (its file
   deleted in the file manager, so its page is in the Trash without a file). */

const start = () => ({ title: "Hotel", hotel: "live", pic: false, other: "live", trashUsed: false, deletedUsed: false });
let s = start();

function notesRows() {
  const pages = [];
  const hotel = (depth, cls) => {
    const rows = [{ key: "n:hotel", name: s.title, icon: "page", depth, cls }];
    rows.push({ key: "n:day1", name: "Day 1", icon: "page", depth: depth + 1, cls });
    return rows;
  };
  if (s.hotel === "live") pages.push([s.title, hotel(0)]);
  if (s.other === "live") pages.push(["Other", [{ key: "n:other", name: "Other", icon: "page", depth: 0 }]]);
  pages.sort((a, b) => a[0].localeCompare(b[0]));
  const rows = [{ key: "n:label", label: true, name: "Notes" }, ...pages.flatMap((p) => p[1])];
  const trashed = [];
  if (s.hotel === "trash") trashed.push([s.title, hotel(1, "trashed")]);
  if (s.other === "gone") trashed.push(["Other", [{ key: "n:other", name: "Other", icon: "page", depth: 1, cls: "trashed", note: "its file is gone" }]]);
  trashed.sort((a, b) => a[0].localeCompare(b[0]));
  rows.push({ key: "n:trash", name: "Trash", icon: "trash", depth: 0, note: trashed.length ? "" : "empty" });
  rows.push(...trashed.flatMap((p) => p[1]));
  return rows;
}

function fileRows() {
  const hotel = (depth) => {
    const rows = [
      { key: "f:hotel.md", name: `${s.title}.md`, icon: "page", depth },
      { key: "f:hotel/", name: `${s.title}/`, icon: "folder", depth },
      { key: "f:day1.md", name: "Day 1.md", icon: "page", depth: depth + 1 },
    ];
    if (s.pic) rows.push({ key: "f:pic", name: "pic.png", icon: "image", depth: depth + 1 });
    return rows;
  };
  const pages = [];
  if (s.hotel === "live") pages.push([s.title, hotel(0)]);
  if (s.other === "live") pages.push(["Other", [{ key: "f:other.md", name: "Other.md", icon: "page", depth: 0 }]]);
  pages.sort((a, b) => a[0].localeCompare(b[0]));
  const rows = pages.flatMap((p) => p[1]);
  if (s.deletedUsed) {
    rows.push({ key: "f:.deleted", name: ".deleted/", icon: "folder", depth: 0, cls: "dot", note: "only you empty it" });
    if (s.hotel === "deleted") rows.push(...hotel(1));
  }
  rows.push({ key: "f:.notes", name: ".notes/", icon: "gear", depth: 0, cls: "dot", note: "blocks, ids, order" });
  if (s.trashUsed) {
    rows.push({ key: "f:.trash", name: ".trash/", icon: "folder", depth: 0, cls: "dot", note: s.hotel === "trash" ? "" : "empty" });
    if (s.hotel === "trash") rows.push(...hotel(1));
  }
  return rows;
}

function previewHTML() {
  if (s.hotel === "deleted") {
    return `<p class="empty">${s.title} was deleted from the Trash. Its files are in <code>.deleted/</code>, and Notes won't remove them.</p>`;
  }
  const banner = s.hotel === "trash" ? `<p class="banner">This page is in the Trash.</p>` : "";
  const picture = s.pic ? `<div class="block" data-key="p:pic"><div><div class="picture" role="img" aria-label="pic.png"></div><span class="muted" style="font-size:12.5px">pic.png</span></div></div>` : "";
  return `${banner}<p class="preview-title" data-key="p:title">${s.title}</p><div class="block"><svg class="glyph"><use href="#i-page"/></svg><u>Day 1</u></div>${picture}`;
}

const esc = (t) => t.replace(/&/g, "&amp;").replace(/</g, "&lt;");

function rowHTML(r) {
  if (r.label) return `<li class="row label" data-key="${r.key}">${esc(r.name)}</li>`;
  const note = r.note ? `<span class="note">${esc(r.note)}</span>` : "";
  return `<li class="row ${r.cls || ""}" data-key="${r.key}" style="padding-left:${8 + r.depth * 20}px"><svg class="glyph" aria-hidden="true"><use href="#i-${r.icon}"/></svg><span class="name">${esc(r.name)}</span>${note}</li>`;
}

const notesList = document.getElementById("notes-rows");
const filesList = document.getElementById("file-rows");
const preview = document.getElementById("preview");
const status = document.getElementById("status");

// Where each keyed row was, by its glyph (so a change of depth counts as a move).
function measure(list) {
  const base = list.getBoundingClientRect();
  const out = new Map();
  list.querySelectorAll("[data-key]").forEach((el) => {
    const r = el.getBoundingClientRect();
    const g = (el.querySelector(".glyph") || el).getBoundingClientRect();
    out.set(el.dataset.key, { x: g.left - base.left, y: r.top - base.top, h: r.height, html: el.outerHTML, name: (el.querySelector(".name") || el).textContent });
  });
  return out;
}

function flash(el) {
  el.classList.add("flash");
  setTimeout(() => el.classList.remove("flash"), 2400);
}

function update(list, html, touched, first) {
  const before = measure(list);
  list.innerHTML = html;
  if (first) return;
  const after = measure(list);
  const motion = !reduced.matches;
  list.querySelectorAll("[data-key]").forEach((el) => {
    const key = el.dataset.key;
    const b = before.get(key);
    const a = after.get(key);
    if (touched.has(key)) flash(el);
    if (!b) {
      if (motion) el.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 320, easing: "ease-out" });
      return;
    }
    const dx = b.x - a.x;
    const dy = b.y - a.y;
    if (motion && (Math.abs(dx) > 0.5 || Math.abs(dy) > 0.5)) {
      el.animate([{ transform: `translate(${dx}px, ${dy}px)` }, { transform: "none" }], { duration: 480, easing: "cubic-bezier(.2,.7,.2,1)" });
    }
  });
  // Rows that went away fade out where they were.
  before.forEach((b, key) => {
    if (after.has(key) || !touched.has(key)) return;
    const holder = document.createElement("ul");
    holder.innerHTML = b.html;
    const ghost = holder.firstElementChild;
    if (!ghost || !ghost.classList.contains("row")) return;
    ghost.removeAttribute("data-key");
    ghost.classList.add("ghost", "flash");
    ghost.style.top = `${b.y}px`;
    ghost.setAttribute("aria-hidden", "true");
    list.appendChild(ghost);
    if (motion) ghost.animate([{ opacity: 1 }, { opacity: 0 }], { duration: 900, easing: "ease-in" }).onfinish = () => ghost.remove();
    else setTimeout(() => ghost.remove(), 900);
  });
}

function render(touched = new Set(), first = false) {
  update(notesList, notesRows().map(rowHTML).join(""), touched, first);
  update(filesList, fileRows().map(rowHTML).join(""), touched, first);
  preview.innerHTML = previewHTML();
  if (!first) preview.querySelectorAll("[data-key]").forEach((el) => touched.has(el.dataset.key) && flash(el));
  buttons();
}

const HOTEL_FILES = ["f:hotel.md", "f:hotel/", "f:day1.md", "f:pic"];

const ACTIONS = {
  attach: {
    label: () => `Attach a picture to ${s.title}`,
    can: () => s.hotel === "live" && !s.pic,
    run() {
      s.pic = true;
      return [["f:pic", "p:pic"], `The picture became a block on ${s.title}, and its file went into <code>${s.title}/</code>, the page's own folder, under its own name.`, "vault::upload_path"];
    },
  },
  rename: {
    label: () => `Rename ${s.title} to ${s.title === "Hotel" ? "Trip" : "Hotel"}`,
    can: () => s.hotel === "live",
    run() {
      s.title = s.title === "Hotel" ? "Trip" : "Hotel";
      return [[...HOTEL_FILES, "n:hotel", "p:title"], `Renaming the page renamed its file and moved its whole folder, with the sub-page${s.pic ? " and the picture" : ""} inside.`, "write::move_tree"];
    },
  },
  trash: {
    label: () => `Move ${s.title} to Trash`,
    can: () => s.hotel === "live",
    run() {
      s.hotel = "trash";
      s.trashUsed = true;
      return [[...HOTEL_FILES, "f:.trash", "n:hotel", "n:day1"], `${s.title} went to the Trash, and its file went to <code>.trash/</code> together with its folder.`, "write.rs: trash moves run before any page is written"];
    },
  },
  restore: {
    label: () => `Restore ${s.title}`,
    can: () => s.hotel === "trash",
    run() {
      s.hotel = "live";
      return [[...HOTEL_FILES, "n:hotel", "n:day1"], `${s.title} is back, and its file and folder are back where they were.`, "write.rs: the restore pass, with write::move_tree"];
    },
  },
  delete: {
    label: () => `Delete ${s.title} from Trash`,
    can: () => s.hotel === "trash",
    run() {
      s.hotel = "deleted";
      s.deletedUsed = true;
      return [[...HOTEL_FILES, "f:.deleted", "n:hotel", "n:day1"], `Deleted from the Trash: the file and folder moved on to <code>.deleted/</code>. Notes never removes them; empty <code>.deleted/</code> yourself when you're sure.`, "write.rs: pages gone from the cache go to note_core::vault::DELETED_DIR"];
    },
  },
  other: {
    label: () => (s.other === "live" ? "Delete Other.md" : "Put Other.md back"),
    can: () => true,
    run() {
      if (s.other === "live") {
        s.other = "gone";
        return [["f:other.md", "n:other"], `<code>Other.md</code> was deleted outside Notes, so its page went to the Trash, with no file. Its blocks are still in the cache and in <code>.notes/</code>.`, "ingest.rs: has_file: false"];
      }
      s.other = "live";
      return [["f:other.md", "n:other"], `<code>Other.md</code> is back, and so is the same page, with its id and links, not a copy.`, "ingest.rs: put_back"];
    },
  },
  reset: {
    label: () => "Start over",
    can: () => true,
    run() {
      s = start();
      return [[], "Back to the start.", ""];
    },
  },
};

function buttons() {
  document.querySelectorAll("[data-act]").forEach((b) => {
    const act = ACTIONS[b.dataset.act];
    b.textContent = act.label();
    b.disabled = !act.can();
  });
}

function say(text, code) {
  status.innerHTML = text + (code ? `<span class="where-code">${code.replace(/(\w+(::\w+)+|\w+\.rs)/g, "<code>$1</code>")}</span>` : "");
}

document.querySelectorAll("[data-act]").forEach((b) =>
  b.addEventListener("click", () => {
    const act = ACTIONS[b.dataset.act];
    if (!act.can()) return;
    const [touched, text, code] = act.run();
    render(new Set(touched));
    say(text, code);
    // Keep the keyboard on a button that still does something.
    if (b.disabled) (document.querySelector("[data-act]:not(:disabled)") || b).focus();
  }),
);

window.addEventListener("load", whereAmI);
window.addEventListener("hashchange", () => requestAnimationFrame(whereAmI));

render(new Set(), true);
say("Pick an action. Notes writes each change to the folder within about a second; here it happens at once.", "");
applyTheme();
whereAmI();
