use super::*;

fn file(path: &str, text: &str) -> ImportFile {
    ImportFile { path: path.into(), data: text.as_bytes().to_vec() }
}

fn planned(files: &[ImportFile]) -> ImportPlan {
    plan_import(files, &PlanOptions::default())
}

fn titles(plan: &ImportPlan) -> Vec<&str> {
    plan.pages.iter().map(|p| p.title.as_str()).collect()
}

fn page<'a>(plan: &'a ImportPlan, title: &str) -> (usize, &'a ImportedPage) {
    plan.pages.iter().enumerate().find(|(_, p)| p.title == title).unwrap_or_else(|| panic!("no page {title:?} in {:?}", titles(plan)))
}

fn page_links(blocks: &[NewBlock]) -> Vec<String> {
    let mut out = Vec::new();
    for b in blocks {
        out.extend(b.text.segments().filter_map(|s| s.marks.page.clone()));
        for row in &b.rows {
            for cell in row {
                out.extend(cell.segments().filter_map(|s| s.marks.page.clone()));
            }
        }
        out.extend(page_links(&b.children));
    }
    out
}

fn subpages(blocks: &[NewBlock]) -> Vec<String> {
    blocks.iter().filter(|b| b.kind == BlockType::Subpage).map(|b| b.props.page.clone()).collect()
}

fn r(i: usize) -> String {
    format!("{PAGE_REF}{i}")
}

#[test]
fn rebuilds_an_export_tree_with_titles_links_and_files() {
    let files = vec![
        file("Trip plan/Trip plan.md", "# ✈️ Trip plan\n\nSee [🧳 Packing list](Packing%20list.md) and ![map](../assets/11111111-2222-3333-4444-555555555555-map.png)\n\n[📄 Packing list](Packing%20list.md)\n\n## Sub-pages\n\n- [Budget](Budget.md)\n"),
        file("Trip plan/Packing list.md", "# 🧳 Packing list\n\n- [ ] passport\n\n[ticket.pdf](../assets/11111111-2222-3333-4444-666666666666-ticket.pdf)\n"),
        file("Trip plan/Budget.md", "# Budget\n"),
        file("Ideas.md", "# Ideas\n\nBack to [Trip plan](Trip%20plan/Trip%20plan.md)\n"),
        file("assets/11111111-2222-3333-4444-555555555555-map.png", "png"),
        file("assets/11111111-2222-3333-4444-666666666666-ticket.pdf", "pdf"),
    ];
    let plan = planned(&files);
    assert_eq!(plan.source, ImportSource::Notes);
    // Archive order among siblings.
    assert_eq!(titles(&plan), vec!["Trip plan", "Ideas", "Packing list", "Budget"]);
    let (_, trip) = page(&plan, "Trip plan");
    assert_eq!(trip.icon.as_deref(), Some("✈️"));
    assert_eq!(plan.pages[2].parent, Some(0));
    // The inline mention stays a link; the paragraph that is only a link is the sub-page
    // block; the listed sub-page gets one at the end; the list is gone.
    assert_eq!(page_links(&trip.blocks), vec![r(2)]);
    assert_eq!(subpages(&trip.blocks), vec![r(2), r(3)]);
    assert!(!trip.blocks.iter().any(|b| b.text.as_str().contains("Sub-pages")));
    assert_eq!(page_links(&plan.pages[1].blocks), vec![r(0)]);
    let image = trip.blocks.iter().find(|b| b.kind == BlockType::Image).expect("image");
    assert_eq!(image.props.asset, "import-asset:assets/11111111-2222-3333-4444-555555555555-map.png");
    let pdf = plan.pages[2].blocks.iter().find(|b| b.kind == BlockType::File).expect("file");
    assert_eq!(pdf.props.name, "ticket.pdf");
    assert_eq!(plan.assets.len(), 2);
    assert_eq!(asset_file_name(&plan.assets[0]), "map.png");
    assert!(plan.warnings.is_empty(), "{:?}", plan.warnings);
}

#[test]
fn reads_an_exports_calendar_health_and_daily_notes() {
    let files = vec![
        file("Daily notes/Daily notes.md", "# 📅 Daily notes\n\n[📄 2026-10-09](2026-10-09.md)\n"),
        file("Daily notes/2026-10-09.md", "# 2026-10-09\n\nA good day\n"),
        file("Launch.md", "# 🚀 Launch\n"),
        file("Calendar.md", "# Calendar\n\n## October 2026\n\n- 2026-10-09T09:00Z – 2026-10-09T10:00Z · **Plan** — [🚀 Launch](Launch.md)\n- 2026-10-10 (all day) · **Rest**\n"),
        file("Health/Sleep.md", "# Sleep\n\n| Date | Member | Bedtime | Wake | Duration | Quality | Note |\n| --- | --- | --- | --- | --- | --- | --- |\n| 2026-10-09 | Ann | 22:00Z | 06:00Z | 8h | 4/5 |  |\n| 2026-10-09 | Bob | 23:00Z | 06:00Z | 7h |  |  |\n"),
        file("Health/Diet.md", "# Diet\n\nNo entries.\n"),
        file("Health/Workouts.md", "# Workouts\n\n| Date | Member | Activity | Duration | Distance (km) | Pace (min/km) | Intensity | Calories | Note |\n| --- | --- | --- | --- | --- | --- | --- | --- | --- |\n| 2026-10-10 | Ann | Run | 40:00 | 8 | 5:00 | high | 350 |  |\n| 2026-10-11 | Ann | Run | soon |  |  | high |  |  |\n"),
    ];
    let plan = planned(&files);
    assert_eq!(titles(&plan), vec!["Daily notes", "Launch", "2026-10-09"]);
    assert!(plan.pages[0].daily_root);
    assert_eq!(plan.pages[2].daily_date, NaiveDate::from_ymd_opt(2026, 10, 9));
    assert_eq!(plan.events.len(), 2);
    let plan_event = plan.events.iter().find(|e| e.input.title == "Plan").unwrap();
    assert_eq!(plan_event.page, Some(1));
    assert_eq!(plan.health_members(), vec![("Ann".to_owned(), 2), ("Bob".to_owned(), 1)]);
    assert_eq!(plan.warnings, vec!["1 health log row couldn't be read and was left out"]);
}

#[test]
fn reads_a_notion_export() {
    let id = |n: u8| format!("{:032x}", n as u128 + 0xabc0);
    let (home, tasks, t1, t2, sub) = (id(1), id(2), id(3), id(4), id(5));
    let files = vec![
        file(
            &format!("Export-1/Home {home}.md"),
            &format!(
                "# Home\n\nWelcome. See [Notes](Home%20{home}/Notes%20{sub}.md) and [the task](https://www.notion.so/Task-one-{t1}?pvs=21).\n\n<aside>\n💡 Remember\n\n</aside>\n\n[Tasks](Home%20{home}/Tasks%20{tasks}.csv)\n\n[Notes](Home%20{home}/Notes%20{sub}.md)\n\n![Untitled](Home%20{home}/Untitled.png)\n"
            ),
        ),
        file(&format!("Export-1/Home {home}/Untitled.png"), "png"),
        file(&format!("Export-1/Home {home}/Notes {sub}.md"), "# Notes\n\nPlain page\n"),
        file(&format!("Export-1/Home {home}/Tasks {tasks}.csv"), "Name,Status\nTask one,Done\n"),
        file(&format!("Export-1/Home {home}/Tasks {tasks}_all.csv"), &format!("\u{feff}Name,Status,Blocked by\nTask one,Done,\nTask two,Todo,Task one (Task%20one%20{t1}.md)\n")),
        file(&format!("Export-1/Home {home}/Tasks {tasks}/Task one {t1}.md"), "# Task one\n\nStatus: Done\nBlocked by: \n\nDo the thing\n"),
        file(&format!("Export-1/Home {home}/Tasks {tasks}/Task two {t2}.md"), "# Task two\n\nStatus: Todo\n"),
    ];
    let plan = planned(&files);
    assert_eq!(plan.source, ImportSource::Notion);
    assert_eq!(titles(&plan), vec!["Home", "Notes", "Tasks", "Task one", "Task two"]);
    let (_, home_page) = page(&plan, "Home");
    assert_eq!(home_page.parent, None);
    // Links by path and by notion.so id; the database and the sub-page as sub-page blocks.
    assert_eq!(page_links(&home_page.blocks), vec![r(1), r(3)]);
    assert_eq!(subpages(&home_page.blocks), vec![r(2), r(1)]);
    let callout = home_page.blocks.iter().find(|b| b.kind == BlockType::Callout).expect("callout");
    assert_eq!((callout.props.emoji.as_str(), callout.text.as_str()), ("💡", "Remember"));
    assert!(home_page.blocks.iter().any(|b| b.kind == BlockType::Image && b.props.asset.ends_with("Untitled.png")));
    // The database: a spreadsheet file (every row of the _all CSV, links as names), then its
    // rows as sub-pages.
    let (_, db) = page(&plan, "Tasks");
    assert_eq!(db.parent, Some(0));
    let sheet = &db.blocks[0];
    assert_eq!((sheet.kind, sheet.props.name.as_str(), sheet.props.asset.as_str()), (BlockType::File, "Tasks.xlsx", "import-asset:inline/database-3/Tasks.xlsx"));
    assert!(plan.assets.contains(&"inline/database-3/Tasks.xlsx".to_owned()));
    let cells = xlsx_cells(plan.file(&files, "inline/database-3/Tasks.xlsx").expect("the workbook"));
    assert_eq!(cells, vec!["Name", "Status", "Blocked by", "Task one", "Done", "Task two", "Todo", "Task one"]);
    assert_eq!(subpages(&db.blocks), vec![r(3), r(4)]);
    assert_eq!(db.blocks.len(), 3);
    // Rows: properties as a table, then the body.
    let (_, row) = page(&plan, "Task one");
    assert_eq!(row.parent, Some(2));
    assert_eq!(row.blocks[0].kind, BlockType::Table);
    assert_eq!(row.blocks[0].rows[0][1].as_str(), "Done");
    assert_eq!(row.blocks[1].text.as_str(), "Do the thing");
}

/// The text of a workbook's cells, in order.
fn xlsx_cells(book: &[u8]) -> Vec<String> {
    use std::io::Read;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(book)).unwrap();
    let mut sheet = String::new();
    zip.by_name("xl/worksheets/sheet1.xml").unwrap().read_to_string(&mut sheet).unwrap();
    sheet
        .split("<c ")
        .skip(1)
        .map(|c| {
            let inner = c.split_once("</c>").map_or(c, |(a, _)| a);
            let value = inner.split_once("<v>").or_else(|| inner.split_once("preserve\">")).map_or("", |(_, v)| v);
            value.split('<').next().unwrap_or_default().replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&amp;", "&")
        })
        .collect()
}

#[test]
fn a_big_notion_database_keeps_every_row() {
    let id = |n: u8| format!("{:032x}", n as u128 + 0xdb00);
    let rows: String = (0..1500).map(|i| format!("Row {i},{i}\n")).collect();
    let files = vec![
        file(&format!("Export/Home {}.md", id(1)), &format!("# Home\n\n[Big](Home%20{}/Big%20{}.csv)\n", id(1), id(2))),
        file(&format!("Export/Home {}/Big {}.csv", id(1), id(2)), &format!("Name,Count\n{rows}")),
    ];
    let plan = planned(&files);
    assert!(plan.warnings.iter().all(|w| !w.contains("rows")), "{:?}", plan.warnings);
    let (_, db) = page(&plan, "Big");
    let cells = xlsx_cells(plan.file(&files, &db.blocks[0].props.asset["import-asset:".len()..]).unwrap());
    assert_eq!(cells.len(), 2 + 1500 * 2);
    assert_eq!(cells[cells.len() - 2..], ["Row 1499", "1499"]);
}

#[test]
fn reads_an_obsidian_vault() {
    let files = vec![
        file("Vault/.obsidian/app.json", "{}"),
        file("Vault/Inbox.md", "---\ntags: [idea, draft]\nicon: 🌱\n---\n# A different heading\n\nLinks to [[Projects/Rocket|the rocket]] and [[Missing note]].\n![[sketch.png]]\n![[spec.pdf]]\n> [!tip] Remember\n> this\n"),
        file("Vault/Projects/Rocket.md", "Fuel ==first==. Back to [[Inbox]] %%secret%%\n"),
        file("Vault/attachments/sketch.png", "png"),
        file("Vault/attachments/spec.pdf", "pdf"),
        file("Vault/attachments/unused.zip", "zip"),
    ];
    let plan = planned(&files);
    assert_eq!(plan.source, ImportSource::Obsidian);
    // The vault folder and the Projects folder become pages.
    assert_eq!(titles(&plan), vec!["Vault", "Inbox", "Projects", "Rocket"]);
    let (inbox_i, inbox) = page(&plan, "Inbox");
    assert_eq!(inbox.icon.as_deref(), Some("🌱"));
    assert_eq!(inbox.blocks[0].kind, BlockType::Table, "front matter as properties");
    assert_eq!(inbox.blocks[1].kind, BlockType::Heading, "the heading stays");
    let (rocket_i, rocket) = page(&plan, "Rocket");
    assert_eq!(rocket.parent, Some(page(&plan, "Projects").0));
    assert_eq!(page_links(&inbox.blocks), vec![r(rocket_i)]);
    assert_eq!(page_links(&rocket.blocks), vec![r(inbox_i)]);
    let missing = inbox.blocks.iter().find(|b| b.text.as_str().contains("Missing note")).unwrap();
    assert!(missing.text.segments().all(|s| s.marks.link.is_none()), "unresolved wikilinks are text");
    assert!(inbox.blocks.iter().any(|b| b.kind == BlockType::Image && b.props.asset.ends_with("sketch.png")));
    assert!(inbox.blocks.iter().any(|b| b.kind == BlockType::File && b.props.name == "spec.pdf"));
    assert!(inbox.blocks.iter().any(|b| b.kind == BlockType::Callout && b.props.emoji == "💡"));
    assert!(rocket.blocks[0].text.segments().any(|s| s.text == "first" && s.marks.highlight.is_some()));
    assert!(!rocket.blocks[0].text.as_str().contains("secret"));
    assert_eq!(plan.warnings, vec!["1 file no page uses was left out: unused.zip"]);
    // Folders hold their pages as sub-page blocks.
    assert_eq!(subpages(&plan.pages[0].blocks).len(), 2);
}

#[test]
fn single_files_of_every_kind() {
    let plan = planned(&[file("notes.md", "Just text\n")]);
    assert_eq!(titles(&plan), vec!["notes"]);
    assert_eq!(plan.pages[0].blocks[0].text.as_str(), "Just text");

    let plan = planned(&[file("Shopping.txt", "milk\neggs\n\n\nbread\r\n")]);
    assert_eq!(plan.source, ImportSource::Text);
    let texts: Vec<&str> = plan.pages[0].blocks.iter().map(|b| b.text.as_str()).collect();
    assert_eq!(texts, vec!["milk\neggs", "bread"]);

    let (euc, _, _) = encoding_rs::EUC_KR.encode("이름,수량\n사과,3\n");
    let plan = planned(&[ImportFile { path: "장보기.csv".into(), data: euc.into_owned() }]);
    assert_eq!(plan.source, ImportSource::Spreadsheet);
    assert_eq!(plan.pages[0].title, "장보기");
    assert_eq!(plan.pages[0].blocks[0].rows[1][0].as_str(), "사과");
    assert!(plan.pages[0].blocks[0].props.header);

    let plan = planned(&[file("a.md", "# A\n\n[[b]]\n"), file("b.md", "# B\n")]);
    assert_eq!(titles(&plan), vec!["A", "B"]);
    assert_eq!(page_links(&plan.pages[0].blocks), vec![r(1)]);
}

#[test]
fn inline_images_become_files() {
    let plan = planned(&[file("p.md", "![dot](data:image/png;base64,iVBORw0KGgo=)\n")]);
    assert_eq!(plan.inline_files.len(), 1);
    assert_eq!(plan.pages[0].blocks[0].props.asset, "import-asset:inline/image-1.png");
    assert_eq!(plan.file(&[], "inline/image-1.png"), Some(&b"\x89PNG\r\n\x1a\n"[..]));
}

#[test]
fn nests_a_newer_notion_export_whose_folders_have_no_ids() {
    let id = |n: u8| format!("{:032x}", n as u128 + 0xabc0);
    let (week, course, lecture, deep) = (id(1), id(2), id(3), id(4));
    let files = vec![
        file(&format!("Week 10 {week}.md"), "# Week 10
"),
        file(&format!("Week 10/OS {course}.md"), "# OS
"),
        file(&format!("Week 10/OS/C {lecture}.md"), "# C
"),
        file(&format!("Week 10/OS/C/C Syntax {deep}.md"), "# C Syntax
"),
        file("Week 10/OS/C/image.png", "png"),
    ];
    let plan = planned(&files);
    assert_eq!(plan.source, ImportSource::Notion);
    let parent = |title: &str| page(&plan, title).1.parent.map(|p| plan.pages[p].title.clone());
    assert_eq!(parent("Week 10"), None);
    assert_eq!(parent("OS").as_deref(), Some("Week 10"));
    assert_eq!(parent("C").as_deref(), Some("OS"));
    assert_eq!(parent("C Syntax").as_deref(), Some("C"));
}

#[test]
fn reads_shortened_notion_folders_cut_links_and_equations() {
    let (first, second, notes, lecture) = ("184c0000000000000000000000005893", "196c00000000000000000000000afd73", "235c0000000000000000000000000001", "3d6c0000000000000000000000000002");
    let body = "Bagging, $a_1=2,\\ \\ a_3=2\\ \\$ : yes\n\n![image.png](Boosting%20(AdaBoost/image.png)\n\n$$\n\nP(E)=\\frac{1}{2}\\\\\n- x\n\n$$\n";
    let files = vec![
        file(&format!("Dashboard {first}.md"), "# Dashboard\n"),
        file("Dashboard/Old 0000000000000000000000000000000a.md", "# Old\n"),
        file(&format!("Dashboard {second}.md"), "# Dashboard\n"),
        // Two pages named alike: the folder of the second has its id shortened.
        file(&format!("Dashboard 196c-fd73/Notes {notes}.md"), "# Notes\n"),
        // A long name cut short, `(` and all.
        file(&format!("Dashboard 196c-fd73/Notes/Boosting (AdaBoost {lecture}.md"), &format!("# Boosting\n\n{body}")),
        file("Dashboard 196c-fd73/Notes/Boosting (AdaBoost/image.png", "png"),
    ];
    let plan = planned(&files);
    let parent = |i: usize| plan.pages[i].parent.map(|p| plan.pages[p].path.clone());
    let (notes_i, _) = page(&plan, "Notes");
    assert_eq!(parent(notes_i).as_deref(), Some(format!("Dashboard {second}.md").as_str()));
    assert_eq!(parent(page(&plan, "Old").0).as_deref(), Some(format!("Dashboard {first}.md").as_str()));
    let (lecture_i, boosting) = page(&plan, "Boosting");
    assert_eq!(parent(lecture_i).as_deref(), Some(plan.pages[notes_i].path.as_str()));
    assert!(plan.warnings.is_empty(), "{:?}", plan.warnings);
    let image = boosting.blocks.iter().find(|b| b.kind == BlockType::Image).expect("the image");
    assert_eq!(image.props.asset, format!("{ASSET_REF}Dashboard 196c-fd73/Notes/Boosting (AdaBoost/image.png"));
    // Notion's trailing TeX spaces don't keep an equation from closing.
    let math: Vec<_> = boosting.blocks[0].text.segments().filter(|s| s.marks.math).map(|s| s.text.to_owned()).collect();
    assert_eq!(math, [r"a_1=2,\ \ a_3=2"]);
    // A display equation with blank lines in it, and a line that looks like a list item.
    let eq = boosting.blocks.iter().find(|b| b.kind == BlockType::Equation).expect("the equation");
    assert_eq!(eq.text.as_str(), "P(E)=\\frac{1}{2}\\\\ - x");
}

#[test]
fn paths_and_names() {
    assert_eq!(resolve("a/b/c.md", "../d%20e.md").as_deref(), Some("a/d e.md"));
    assert_eq!(resolve("a.md", "../x.md"), None);
    assert_eq!(resolve("a.md", "https://x/y.md"), None);
    assert_eq!(strip_notion_id("Tasks 0123456789abcdef0123456789abcdef_all"), "Tasks");
    assert_eq!(strip_notion_id("Plain name"), "Plain name");
    assert_eq!(split_icon("🧑‍💻 Work"), (Some("🧑‍💻".into()), "Work".into()));
    assert_eq!(split_icon("🇰🇷 Seoul"), (Some("🇰🇷".into()), "Seoul".into()));
    assert_eq!(split_icon("Plain"), (None, "Plain".into()));
}

#[test]
fn reads_html_pages_and_notion_html_exports() {
    let home = "11112222333344445555666677778888";
    let child = "99990000aaaabbbbccccddddeeeeffff";
    let page_html = |title: &str, icon: &str, body: &str| {
        format!("<html><head><title>{title}</title></head><body><article class=\"page sans\"><header><div class=\"page-header-icon\"><span class=\"icon\">{icon}</span></div><h1 class=\"page-title\">{title}</h1></header><div class=\"page-body\">{body}</div></article></body></html>")
    };
    let files = vec![
        file(
            &format!("Home {home}.html"),
            &page_html("Home", "🏠", &format!("<p>Hello <strong>there</strong></p><figure class=\"link-to-page\"><a href=\"Home%20{home}/Child%20{child}.html\"><span class=\"icon\">📄</span>Child</a></figure><figure class=\"image\"><a href=\"Home%20{home}/pic.png\"><img src=\"Home%20{home}/pic.png\"/></a></figure>")),
        ),
        file(&format!("Home {home}/Child {child}.html"), &page_html("Child", "🌿", &format!("<p>Back <a href=\"../Home%20{home}.html\">home</a></p>"))),
        file(&format!("Home {home}/pic.png"), "png"),
    ];
    let plan = planned(&files);
    assert_eq!(plan.source, ImportSource::Notion);
    assert_eq!(titles(&plan), vec!["Home", "Child"]);
    assert_eq!(plan.pages[0].icon.as_deref(), Some("🏠"));
    assert_eq!(subpages(&plan.pages[0].blocks), vec![r(1)]);
    assert!(plan.pages[0].blocks.iter().any(|b| b.kind == BlockType::Image && b.props.asset.ends_with("pic.png")));
    assert_eq!(page_links(&plan.pages[1].blocks), vec![r(0)]);

    let plan = planned(&[file("Saved article.html", "<html><head><title>Saved</title></head><body><nav>menu</nav><main><h1>Saved</h1><p>Body text</p></main></body></html>")]);
    assert_eq!(plan.source, ImportSource::Html);
    assert_eq!(titles(&plan), vec!["Saved"]);
    assert_eq!(plan.pages[0].blocks.iter().map(|b| b.text.as_str()).collect::<Vec<_>>(), vec!["Body text"]);
}
