//! Names for USB HID usages.
use crate::model::{Action, Source};

/// (usage, name) for the keyboard page, limited to what the mouse can send.
#[rustfmt::skip]
pub const KEYS: &[(u16, &str)] = &[
    (4,"A"),(5,"B"),(6,"C"),(7,"D"),(8,"E"),(9,"F"),(10,"G"),(11,"H"),(12,"I"),(13,"J"),(14,"K"),(15,"L"),(16,"M"),
    (17,"N"),(18,"O"),(19,"P"),(20,"Q"),(21,"R"),(22,"S"),(23,"T"),(24,"U"),(25,"V"),(26,"W"),(27,"X"),(28,"Y"),(29,"Z"),
    (30,"1"),(31,"2"),(32,"3"),(33,"4"),(34,"5"),(35,"6"),(36,"7"),(37,"8"),(38,"9"),(39,"0"),
    (40,"Enter"),(41,"Esc"),(42,"Backspace"),(43,"Tab"),(44,"Space"),(45,"-"),(46,"="),(47,"["),(48,"]"),(49,"\\"),
    (50,"Non-US #"),(51,";"),(52,"'"),(53,"`"),(54,","),(55,"."),(56,"/"),(57,"Caps Lock"),
    (58,"F1"),(59,"F2"),(60,"F3"),(61,"F4"),(62,"F5"),(63,"F6"),(64,"F7"),(65,"F8"),(66,"F9"),(67,"F10"),(68,"F11"),(69,"F12"),
    (70,"Print Screen"),(71,"Scroll Lock"),(72,"Pause"),(73,"Insert"),(74,"Home"),(75,"Page Up"),(76,"Delete"),(77,"End"),(78,"Page Down"),
    (79,"Right"),(80,"Left"),(81,"Down"),(82,"Up"),(83,"Num Lock"),(84,"Num /"),(85,"Num *"),(86,"Num -"),(87,"Num +"),(88,"Num Enter"),
    (89,"Num 1"),(90,"Num 2"),(91,"Num 3"),(92,"Num 4"),(93,"Num 5"),(94,"Num 6"),(95,"Num 7"),(96,"Num 8"),(97,"Num 9"),(98,"Num 0"),(99,"Num ."),
    (100,"Non-US \\"),(101,"Menu"),(102,"Power"),(103,"Num ="),(104,"F13"),(105,"F14"),(106,"F15"),(107,"F16"),(108,"F17"),(109,"F18"),(110,"F19"),
    (224,"Left Ctrl"),(225,"Left Shift"),(226,"Left Alt"),(227,"Left Super"),(228,"Right Ctrl"),(229,"Right Shift"),(230,"Right Alt"),(231,"Right Super"),
];
pub const MEDIA: &[(u16, &str)] = &[
    (205, "Play/Pause"), (181, "Next track"), (182, "Previous track"), (183, "Stop"), (233, "Volume up"), (234, "Volume down"), (226, "Mute"),
    (547, "Browser home"), (548, "Browser back"), (549, "Browser forward"), (394, "Mail"), (402, "Calculator"),
];
pub const MOUSE: [&str; 5] = ["Left click", "Right click", "Middle click", "Mouse back", "Mouse forward"];

pub fn name(a: &Action) -> String {
    let find = |t: &[(u16, &str)]| t.iter().find(|(u, _)| *u == a.usage).map(|(_, n)| n.to_string());
    match a.source {
        Source::Keyboard => find(KEYS).unwrap_or_else(|| format!("Key {}", a.usage)),
        Source::Consumer => find(MEDIA).unwrap_or_else(|| format!("Media 0x{:X}", a.usage)),
        Source::Mouse if a.page == 9 => MOUSE.get((a.usage as usize).wrapping_sub(1)).map_or_else(|| format!("Mouse button {}", a.usage), |s| s.to_string()),
        Source::Mouse if a.usage == 56 => if a.value == 1 { "Scroll up" } else { "Scroll down" }.into(),
        Source::Mouse => format!("Mouse {}", a.usage),
    }
}

/// True for actions that have separate "down" and "up" halves.
pub fn has_release(a: &Action) -> bool {
    a.source == Source::Keyboard || (a.source == Source::Mouse && a.page == 9)
}

pub fn describe(a: &Action) -> String {
    let n = name(a);
    if has_release(a) { format!("{n} {}", if a.value == 1 { "down" } else { "up" }) } else { n }
}
