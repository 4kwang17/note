//! Emoji and icon pickers (page icons, callouts, workspaces).

use egui::{PopupCloseBehavior, Response, ScrollArea, TextEdit, Ui, vec2};

use crate::ui::icons;

/// Common emoji with search words, by group.
pub static EMOJI: &[(&str, &str)] = &[
    // Smileys
    ("😀", "grin smile happy"), ("😃", "smile happy"), ("😄", "smile laugh"), ("😁", "grin beam"), ("😆", "laugh"), ("😅", "sweat smile"),
    ("🤣", "rofl laugh"), ("😂", "joy tears laugh"), ("🙂", "slight smile"), ("😉", "wink"), ("😊", "blush smile"), ("😇", "angel halo"),
    ("🥰", "love hearts"), ("😍", "heart eyes love"), ("🤩", "star struck"), ("😘", "kiss"), ("😋", "yum tasty"), ("😎", "cool sunglasses"),
    ("🤓", "nerd"), ("🧐", "monocle think"), ("🤔", "thinking"), ("🤨", "raised eyebrow"), ("😐", "neutral"), ("😴", "sleep zzz"),
    ("😪", "sleepy"), ("😮", "surprised wow"), ("😲", "astonished"), ("🥳", "party celebrate"), ("😢", "cry sad"), ("😭", "sob cry"),
    ("😤", "triumph huff"), ("😡", "angry mad"), ("🤯", "mind blown"), ("😱", "scream fear"), ("🥶", "cold freezing"), ("🥵", "hot"),
    ("🤗", "hug"), ("🤫", "shush quiet"), ("🙄", "eye roll"), ("😬", "grimace"), ("🤒", "sick thermometer"), ("🤧", "sneeze"),
    // People
    ("👋", "wave hello hi"), ("👍", "thumbs up like yes"), ("👎", "thumbs down"), ("👏", "clap"), ("🙌", "raise hands hooray"), ("🙏", "pray thanks please"),
    ("💪", "muscle strong flex"), ("✌️", "victory peace"), ("🤞", "fingers crossed luck"), ("👀", "eyes look"), ("🧠", "brain think"), ("❤️", "heart love red"),
    ("🧡", "orange heart"), ("💛", "yellow heart"), ("💚", "green heart"), ("💙", "blue heart"), ("💜", "purple heart"), ("🖤", "black heart"),
    ("💔", "broken heart"), ("👶", "baby"), ("🧑", "person"), ("👩", "woman"), ("👨", "man"), ("👪", "family"),
    ("🧑‍💻", "technologist coder developer"), ("🧑‍🍳", "cook chef"), ("🧑‍🎓", "student graduate"), ("🧑‍🏫", "teacher"), ("🏃", "run running"), ("🚶", "walk"),
    ("🧘", "yoga meditate"), ("🏋️", "weight lifting gym"), ("🚴", "bike cycling"), ("🏊", "swim"),
    // Nature
    ("🐶", "dog puppy"), ("🐱", "cat kitten"), ("🐭", "mouse"), ("🐰", "rabbit bunny"), ("🦊", "fox"), ("🐻", "bear"),
    ("🐼", "panda"), ("🐨", "koala"), ("🐯", "tiger"), ("🦁", "lion"), ("🐮", "cow"), ("🐷", "pig"),
    ("🐸", "frog"), ("🐵", "monkey"), ("🐔", "chicken"), ("🐧", "penguin"), ("🐦", "bird"), ("🦄", "unicorn"),
    ("🐝", "bee"), ("🦋", "butterfly"), ("🐢", "turtle"), ("🐙", "octopus"), ("🐳", "whale"), ("🐬", "dolphin"),
    ("🌵", "cactus"), ("🌲", "tree evergreen"), ("🌳", "tree"), ("🌴", "palm tree"), ("🌱", "seedling sprout plant"), ("🌿", "herb leaf"),
    ("🍀", "clover luck"), ("🍁", "maple leaf autumn"), ("🌸", "cherry blossom flower"), ("🌻", "sunflower"), ("🌹", "rose flower"), ("🌷", "tulip"),
    ("🌞", "sun"), ("🌙", "moon night"), ("⭐", "star"), ("🌟", "glowing star"), ("✨", "sparkles"), ("⚡", "lightning zap"),
    ("🔥", "fire hot"), ("🌈", "rainbow"), ("☀️", "sunny"), ("⛅", "cloud sun"), ("🌧️", "rain"), ("❄️", "snow"),
    ("🌊", "wave ocean sea"), ("🌍", "earth world globe"),
    // Food
    ("🍎", "apple"), ("🍊", "orange tangerine"), ("🍋", "lemon"), ("🍌", "banana"), ("🍉", "watermelon"), ("🍇", "grapes"),
    ("🍓", "strawberry"), ("🍑", "peach"), ("🥑", "avocado"), ("🥦", "broccoli"), ("🥕", "carrot"), ("🌽", "corn"),
    ("🍞", "bread"), ("🥐", "croissant"), ("🧀", "cheese"), ("🥚", "egg"), ("🍳", "cooking fried egg"), ("🥓", "bacon"),
    ("🍔", "burger hamburger"), ("🍕", "pizza"), ("🌭", "hot dog"), ("🌮", "taco"), ("🍜", "ramen noodles"), ("🍝", "pasta spaghetti"),
    ("🍣", "sushi"), ("🍱", "bento"), ("🍚", "rice"), ("🍛", "curry"), ("🍲", "stew pot"), ("🥗", "salad"),
    ("🍗", "chicken leg"), ("🍖", "meat"), ("🍰", "cake"), ("🎂", "birthday cake"), ("🍪", "cookie"), ("🍩", "donut"),
    ("🍫", "chocolate"), ("🍦", "ice cream"), ("☕", "coffee"), ("🍵", "tea"), ("🧋", "bubble tea"), ("🍺", "beer"),
    ("🍷", "wine"), ("🥛", "milk"), ("💧", "water drop"),
    // Activities
    ("⚽", "soccer football"), ("🏀", "basketball"), ("🏈", "american football"), ("⚾", "baseball"), ("🎾", "tennis"), ("🏐", "volleyball"),
    ("🏓", "ping pong"), ("🏸", "badminton"), ("⛳", "golf"), ("🎯", "target goal bullseye"), ("🎮", "game controller"), ("🎲", "dice game"),
    ("🧩", "puzzle"), ("🎨", "art palette paint"), ("🎬", "movie film"), ("🎤", "microphone sing"), ("🎧", "headphones music"), ("🎵", "music note"),
    ("🎸", "guitar"), ("🎹", "piano"), ("🏆", "trophy win"), ("🥇", "gold medal first"), ("🏅", "medal"), ("🎉", "party popper tada"),
    ("🎁", "gift present"), ("🎈", "balloon"),
    // Travel & places
    ("🏠", "home house"), ("🏡", "house garden"), ("🏢", "office building"), ("🏫", "school"), ("🏥", "hospital"), ("🏖️", "beach vacation"),
    ("⛰️", "mountain"), ("🏕️", "camping"), ("🗺️", "map"), ("🧭", "compass"), ("✈️", "airplane travel flight"), ("🚗", "car"),
    ("🚌", "bus"), ("🚆", "train"), ("🚲", "bicycle"), ("🚀", "rocket launch"), ("🛸", "ufo"), ("⛵", "sailboat"),
    ("🗼", "tower"), ("🗽", "statue liberty"),
    // Objects
    ("📄", "page document"), ("📝", "memo note write"), ("📒", "notebook ledger"), ("📓", "notebook"), ("📔", "notebook decorative"), ("📕", "book red"),
    ("📗", "book green"), ("📘", "book blue"), ("📙", "book orange"), ("📚", "books library"), ("📖", "open book read"), ("🔖", "bookmark"),
    ("📌", "pin pushpin"), ("📎", "paperclip attach"), ("✏️", "pencil"), ("🖊️", "pen"), ("🖍️", "crayon"), ("📐", "ruler triangle"),
    ("📅", "calendar date"), ("📆", "calendar tear off"), ("🗓️", "calendar spiral"), ("⏰", "alarm clock"), ("⌛", "hourglass"), ("⏱️", "stopwatch timer"),
    ("💡", "idea light bulb"), ("🔦", "flashlight"), ("🔑", "key"), ("🔒", "lock private"), ("🔓", "unlock"), ("🔔", "bell notification"),
    ("📣", "megaphone announce"), ("💬", "speech chat"), ("💭", "thought bubble"), ("📧", "email mail"), ("📬", "mailbox"), ("📦", "package box"),
    ("💻", "laptop computer"), ("🖥️", "desktop computer"), ("📱", "phone mobile"), ("⌨️", "keyboard"), ("🖱️", "mouse computer"), ("💾", "save disk"),
    ("📷", "camera photo"), ("🎥", "video camera"), ("📺", "tv television"), ("🔋", "battery"), ("🔌", "plug"), ("🛠️", "tools"),
    ("🔧", "wrench"), ("🔨", "hammer"), ("⚙️", "gear settings"), ("🧪", "test tube experiment"), ("🔬", "microscope science"), ("🔭", "telescope"),
    ("💊", "pill medicine"), ("🩺", "stethoscope health"), ("💰", "money bag"), ("💳", "credit card"), ("💵", "dollar cash"), ("📈", "chart up growth"),
    ("📉", "chart down"), ("📊", "bar chart stats"), ("🗂️", "dividers folders"), ("📁", "folder"), ("📂", "open folder"), ("🗃️", "card box archive"),
    ("🗑️", "trash bin"), ("🛒", "shopping cart"), ("🛏️", "bed sleep"), ("🛋️", "couch"), ("🚿", "shower"), ("🧹", "broom clean"),
    ("🧺", "basket laundry"), ("🧳", "luggage travel"), ("🎒", "backpack school"), ("👕", "shirt clothes"), ("👟", "shoe sneaker"), ("💍", "ring"),
    // Symbols
    ("✅", "check done yes"), ("☑️", "checkbox"), ("✔️", "check mark"), ("❌", "cross no wrong"), ("❗", "exclamation important"), ("❓", "question"),
    ("⚠️", "warning caution"), ("🚫", "prohibited no"), ("⛔", "no entry"), ("💯", "hundred perfect"), ("🔴", "red circle"), ("🟠", "orange circle"),
    ("🟡", "yellow circle"), ("🟢", "green circle"), ("🔵", "blue circle"), ("🟣", "purple circle"), ("⚫", "black circle"), ("⚪", "white circle"),
    ("🔶", "orange diamond"), ("🔷", "blue diamond"), ("➕", "plus add"), ("➖", "minus"), ("➡️", "right arrow"), ("⬅️", "left arrow"),
    ("⬆️", "up arrow"), ("⬇️", "down arrow"), ("🔁", "repeat"), ("🔄", "refresh sync"), ("♻️", "recycle"), ("🏁", "finish flag"),
    ("🚩", "flag red"), ("🏳️", "white flag"), ("🇰🇷", "korea flag"), ("🇦🇺", "australia flag"), ("🇺🇸", "usa flag"), ("🇯🇵", "japan flag"),
];

/// Emoji matching a search (all of them for an empty query).
pub fn search(query: &str) -> Vec<&'static str> {
    let q = query.trim().to_lowercase();
    EMOJI.iter().filter(|(e, words)| q.is_empty() || words.contains(&q) || *e == q).map(|(e, _)| *e).collect()
}

fn emoji_grid(ui: &mut Ui, query: &str, cols: usize) -> Option<String> {
    let mut picked = None;
    ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
        egui::Grid::new("emoji-grid").spacing(vec2(2.0, 2.0)).show(ui, |ui| {
            for (k, e) in search(query).into_iter().enumerate() {
                if ui.add(egui::Button::new(egui::RichText::new(e).size(20.0)).frame_when_inactive(false).min_size(vec2(32.0, 32.0))).clicked() {
                    picked = Some(e.to_owned());
                }
                if (k + 1) % cols == 0 {
                    ui.end_row();
                }
            }
        });
    });
    picked
}

/// An emoji picker below `button` (opens on click). Returns the chosen emoji.
pub fn picker_popup(button: &Response) -> Option<String> {
    let id = button.id.with("emoji-query");
    let mut picked = None;
    egui::Popup::menu(button).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        ui.set_width(300.0);
        let mut q: String = ui.data_mut(|d| d.get_temp(id).unwrap_or_default());
        ui.add(TextEdit::singleline(&mut q).hint_text("Search emoji").desired_width(f32::INFINITY).margin(crate::ui::widgets::FIELD_MARGIN));
        picked = emoji_grid(ui, &q, 8);
        ui.data_mut(|d| d.insert_temp(id, q));
        if picked.is_some() {
            ui.close();
        }
    });
    picked
}

/// What the page icon picker returned.
pub enum IconPick {
    Set(String),
    Remove,
}

/// Page icon picker: emoji or Material Symbols (`ms:name`), plus "Remove".
pub fn page_icon_popup(button: &Response, has_icon: bool) -> Option<IconPick> {
    let tab_id = button.id.with("icon-tab");
    let q_id = button.id.with("icon-query");
    let mut out = None;
    egui::Popup::menu(button).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        ui.set_width(330.0);
        let mut symbols: bool = ui.data_mut(|d| d.get_temp(tab_id).unwrap_or(false));
        let mut q: String = ui.data_mut(|d| d.get_temp(q_id).unwrap_or_default());
        ui.horizontal(|ui| {
            if ui.selectable_label(!symbols, "Emoji").clicked() {
                symbols = false;
            }
            if ui.selectable_label(symbols, "Icons").clicked() {
                symbols = true;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if has_icon && ui.small_button("Remove").clicked() {
                    out = Some(IconPick::Remove);
                }
                if ui.small_button("Random").clicked() {
                    let n = (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(7) as usize) % EMOJI.len();
                    out = Some(IconPick::Set(EMOJI[n].0.to_owned()));
                }
            });
        });
        let hint = if symbols { format!("Search {} icons", icons::SYMBOLS.len()) } else { "Search emoji".to_owned() };
        ui.add(TextEdit::singleline(&mut q).hint_text(hint).desired_width(f32::INFINITY).margin(crate::ui::widgets::FIELD_MARGIN));
        if symbols {
            ScrollArea::vertical().max_height(280.0).show(ui, |ui| {
                egui::Grid::new("symbol-grid").spacing(vec2(2.0, 2.0)).show(ui, |ui| {
                    // A few hundred at a time keeps the popup quick.
                    for (k, (name, glyph)) in icons::search(&q).into_iter().take(400).enumerate() {
                        let text = egui::RichText::new(glyph).family(egui_material_icons::icons::ICON_DESCRIPTION.font_family()).size(22.0);
                        if ui.add(egui::Button::new(text).frame_when_inactive(false).min_size(vec2(34.0, 34.0))).on_hover_text(name.replace('_', " ")).clicked() {
                            out = Some(IconPick::Set(format!("ms:{name}")));
                        }
                        if (k + 1) % 8 == 0 {
                            ui.end_row();
                        }
                    }
                });
            });
        } else if let Some(e) = emoji_grid(ui, &q, 8) {
            out = Some(IconPick::Set(e));
        }
        ui.data_mut(|d| {
            d.insert_temp(tab_id, symbols);
            d.insert_temp(q_id, q);
        });
        if out.is_some() {
            ui.close();
        }
    });
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn emoji_search() {
        assert!(super::search("heart").len() > 3);
        assert!(super::search("pizza").contains(&"🍕"));
        assert_eq!(super::search("").len(), super::EMOJI.len());
    }

    /// No picker emoji is drawn as the "missing glyph" box with the app's fonts.
    #[test]
    fn every_emoji_draws() {
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::theme::fonts());
        ctx.run_ui(Default::default(), |_| {}).textures_delta.clear();
        let font = egui::FontId::proportional(20.0);
        let glyphs = |s: &str| {
            let galley = ctx.fonts_mut(|f| f.layout_no_wrap(s.to_owned(), font.clone(), egui::Color32::WHITE));
            galley.rows[0].row.glyphs.iter().map(|g| g.uv_rect).collect::<Vec<_>>()
        };
        // A code point no font has: drawn as the box.
        let missing = glyphs("\u{10FFFD}")[0];
        let boxes: Vec<&str> = super::EMOJI.iter().map(|(e, _)| *e).filter(|e| glyphs(e).contains(&missing)).collect();
        assert!(boxes.is_empty(), "drawn as boxes: {boxes:?}");
        // Joined sequences become one glyph, and the emoji-style selector takes no room.
        assert_eq!(glyphs("🧑\u{200D}💻").iter().filter(|r| !r.is_nothing()).count(), 1);
        let width = |s: &str| ctx.fonts_mut(|f| f.layout_no_wrap(s.to_owned(), font.clone(), egui::Color32::WHITE)).size().x;
        assert_eq!(width("❤\u{FE0F}"), width("❤"));
    }
}

