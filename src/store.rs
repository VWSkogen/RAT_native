//! Profiles on disk, the preset library and backups.
use crate::model::{Action, Command, Mouse, Profile, Protocol, RAT8_DATA_LEN, RAT8_NAME_LEN, SLOT_LEN};
use crate::{keys, pr0, rat6};
use crate::settings::Settings;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|p| p.is_absolute());
    data_dir_in(&base.unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share")))
}

/// The program's folder in `base`. It was called ratdws up to version 1.1.0; such a folder is taken over.
pub fn data_dir_in(base: &Path) -> PathBuf {
    let (new, old) = (base.join("ratNative"), base.join("ratdws"));
    if !new.exists() && old.is_dir() && fs::rename(&old, &new).is_err() {
        return old;
    }
    new
}

/// Replaces a file in one step, so a crash cannot leave half of it.
fn write_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let mut f = fs::File::create(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    fs::rename(&tmp, path)
}

pub fn load(path: &Path) -> Result<Profile, String> {
    let err = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    let root = pr0::parse(&pr0::decode_text(&fs::read(path).map_err(|e| err(&e))?)).map_err(|e| err(&e))?;
    let mouse = Profile::mouse_of(&root);
    let xml = path.with_extension("xml");
    let settings = match fs::read(&xml) {
        Ok(b) => Settings::from_xml(&pr0::decode_text(&b), mouse).map_err(|e| format!("{}: {e}", xml.display()))?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => Settings::new(mouse),
        Err(e) => return Err(format!("{}: {e}", xml.display())),
    };
    Profile::from_node(root, mouse, settings).map_err(|e| err(&e))
}

pub fn save(path: &Path, p: &Profile) -> Result<(), String> {
    let run = || {
        if let Some(d) = path.parent() {
            fs::create_dir_all(d)?;
        }
        write_file(&path.with_extension("xml"), &pr0::encode_text(&p.settings.to_xml(p.mouse)))?;
        write_file(path, &pr0::encode_text(&pr0::write(&p.to_node())))
    };
    run().map_err(|e| format!("{}: {e}", path.display()))
}

pub struct Library {
    pub dir: PathBuf,
}

impl Library {
    pub fn open(dir: PathBuf) -> Result<Self, String> {
        fs::create_dir_all(dir.join("profiles")).map_err(|e| format!("{}: {e}", dir.display()))?;
        Ok(Self { dir })
    }

    pub fn profiles(&self) -> Vec<PathBuf> {
        let mut v: Vec<_> = fs::read_dir(self.dir.join("profiles"))
            .into_iter().flatten().flatten().map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pr0")))
            .collect();
        v.sort();
        v
    }

    /// A path for a new profile that does not collide with an existing one.
    pub fn new_path(&self, name: &str) -> PathBuf {
        let safe: String = name.chars().map(|c| if c.is_alphanumeric() || " -_.".contains(c) { c } else { '_' }).take(60).collect();
        let safe = safe.trim().trim_start_matches('.');
        let safe = if safe.is_empty() { "Profile" } else { safe };
        (1..)
            .map(|i| if i == 1 { format!("{safe}.pr0") } else { format!("{safe} ({i}).pr0") })
            .map(|f| self.dir.join("profiles").join(f))
            .find(|p| !p.exists())
            .unwrap()
    }

    pub fn delete(&self, path: &Path) -> Result<(), String> {
        fs::remove_file(path).map_err(|e| format!("{}: {e}", path.display()))?;
        match fs::remove_file(path.with_extension("xml")) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        }
    }

    pub fn favourites(&self) -> Vec<String> {
        fs::read_to_string(self.dir.join("favourites.txt")).unwrap_or_default().lines().map(Into::into).collect()
    }
    pub fn save_favourites(&self, f: &[String]) -> Result<(), String> {
        write_file(&self.dir.join("favourites.txt"), f.join("\n").as_bytes()).map_err(|e| e.to_string())
    }
}

pub struct Preset {
    pub group: &'static str,
    pub description: &'static str,
    pub command: Command,
}

/// The built-in commands, from data/commands.tsv: number, group, name, description and what the command does.
/// The number makes the id by which profiles and favourites know a command, so it must never change or be reused.
pub fn presets() -> Vec<Preset> {
    include_str!("../data/commands.tsv").lines().map(|line| {
        let f: Vec<&'static str> = line.split('\t').collect();
        let &[number, group, name, description, steps] = f.as_slice() else { panic!("commands.tsv: {line}") };
        let number: u32 = number.parse().expect("a command number");
        let mut c = steps_of(steps).unwrap_or_else(|| panic!("commands.tsv: {line}"));
        c.id = format!("52415444-5753-4000-8000-{number:012X}");
        c.name = name.into();
        Preset { group, description: if description.is_empty() { name } else { description }, command: c }
    }).collect()
}
pub fn preset(name: &str) -> Option<Command> {
    presets().into_iter().map(|p| p.command).find(|c| c.name == name)
}

/// Reads "Ctrl + C", "Ctrl + wheel up", "button 1" or "media Mute", with the names from `keys`.
fn steps_of(text: &str) -> Option<Command> {
    let wheel = |s: &str| match s { "wheel up" => Some(true), "wheel down" => Some(false), _ => None };
    let mut c = Command::default();
    if let Some(n) = text.strip_prefix("button ") {
        let n = n.parse().ok()?;
        (c.press, c.repeat, c.release) = (vec![Action::mouse(n, true, 0)], vec![Action::mouse(n, true, 0)], vec![Action::mouse(n, false, 0)]);
    } else if let Some(n) = text.strip_prefix("media ") {
        c.press = vec![Action::media(keys::MEDIA.iter().find(|m| m.1 == n)?.0)];
    } else if let Some(up) = wheel(text) {
        c.press = vec![Action::wheel(up, 0)];
        c.repeat = c.press.clone();
    } else {
        let mut held = vec![];
        for part in text.split(" + ") {
            if let Some(up) = wheel(part) {
                c.press.push(Action::wheel(up, 0));
                continue;
            }
            let name = match part { "Ctrl" => "Left Ctrl", "Shift" => "Left Shift", "Alt" => "Left Alt", "Super" => "Left Super", other => other };
            let key = keys::KEYS.iter().find(|k| k.1 == name)?.0;
            c.press.push(Action::key(key, true, 0));
            held.push(key);
        }
        // A single key is held for as long as the button is.
        if c.press.len() > 1 {
            c.press.extend(held.iter().rev().map(|k| Action::key(*k, false, 0)));
        }
    }
    Some(c)
}

/// The contents of the four slots of one mouse. Macros are only part of it for the R.A.T. 6.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Backup {
    pub mouse: Mouse,
    pub slots: Vec<Vec<u8>>,
    /// R.A.T. 6: settings of the whole mouse. The others have those in every slot.
    pub common: Vec<u8>,
}
impl Backup {
    /// True if there are four slots that fit the mouse.
    pub fn is_complete(&self) -> bool {
        let fits = |s: &Vec<u8>| match self.mouse.protocol() {
            Protocol::Memory => s.len() == SLOT_LEN,
            // The name block follows the settings.
            Protocol::Block => s.len() == RAT8_DATA_LEN + RAT8_NAME_LEN,
            Protocol::Commands => rat6::Slot::from_bytes(s).is_some(),
        };
        let common = if self.mouse.protocol() == Protocol::Commands { 3 } else { 0 };
        self.slots.len() == 4 && self.slots.iter().all(fits) && self.common.len() == common
    }
}

pub fn backup_text(b: &Backup) -> String {
    let mut o = format!("# {} mouse memory backup, one line per profile slot\n", b.mouse.spec().name);
    let hex = |b: &[u8]| b.iter().map(|b| format!("{b:02x}")).collect::<String>();
    for s in &b.slots {
        o += &format!("{}\n", hex(s));
    }
    if !b.common.is_empty() {
        o += &format!("common {}\n", hex(&b.common));
    }
    o
}
pub fn parse_backup(text: &str) -> Result<Backup, String> {
    let bad = || "This is not a mouse backup file".to_string();
    let hex = |l: &str| -> Result<Vec<u8>, String> {
        if !l.is_ascii() || l.len() % 2 != 0 {
            return Err(bad());
        }
        (0..l.len()).step_by(2).map(|i| u8::from_str_radix(&l[i..i + 2], 16).map_err(|_| bad())).collect()
    };
    let (mut slots, mut common) = (vec![], vec![]);
    for l in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        match l.strip_prefix("common ") {
            Some(c) => common = hex(c)?,
            None => slots.push(hex(l)?),
        }
    }
    let backup = |mouse| Backup { mouse, slots: slots.clone(), common: common.clone() };
    // The first line names the mouse. Without it the contents have to do, but the 6+ and 8+ look the same.
    let named = Mouse::ALL.into_iter().find(|m| text.lines().any(|l| l.starts_with(&format!("# {} mouse memory backup", m.spec().name))));
    if let Some(m) = named {
        return Some(backup(m)).filter(Backup::is_complete).ok_or_else(bad);
    }
    let mut all = Mouse::ALL.into_iter().map(backup).filter(Backup::is_complete);
    let first = all.next().ok_or_else(bad)?;
    if all.next().is_some() {
        return Err("This backup does not say which mouse it is from: its first line is missing".into());
    }
    Ok(first)
}
pub fn save_backup(path: &Path, b: &Backup) -> Result<(), String> {
    write_file(path, backup_text(b).as_bytes()).map_err(|e| format!("{}: {e}", path.display()))
}
pub fn load_backup(path: &Path) -> Result<Backup, String> {
    parse_backup(&fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?)
}
