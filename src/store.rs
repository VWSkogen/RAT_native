//! Profiles on disk, the preset library and backups.
use crate::model::{Action, Command, Mouse, Profile, Source, RAT8_DATA_LEN, RAT8_NAME_LEN, SLOT_LEN};
use crate::pr0;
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

/// The original's built-in command library.
pub fn presets() -> Vec<Preset> {
    include_str!("../data/presets.tsv").lines().enumerate().filter_map(|(n, line)| {
        let mut f = line.split('\t');
        let (group, name, description, playback, actions) = (f.next()?, f.next()?, f.next()?, f.next()?, f.next()?);
        // Stable ids, so assigning the same preset twice does not duplicate it in a profile.
        let mut c = Command { id: format!("52415444-5753-4000-8000-{:012X}", n + 1), name: name.into(), playback: playback == "1", ..Default::default() };
        for a in actions.split(',').filter(|a| !a.is_empty()) {
            let p: Vec<&str> = a.split(':').collect();
            let source = match *p.get(1)? { "k" => Source::Keyboard, "m" => Source::Mouse, _ => Source::Consumer };
            let num = |i: usize| p.get(i)?.parse::<u16>().ok();
            let a = Action { source, page: num(2)?, usage: num(3)?, value: num(4)? as u8, time: num(5)? };
            match p[0] { "0" => &mut c.press, "1" => &mut c.repeat, _ => &mut c.release }.push(a);
        }
        Some(Preset { group, description, command: c })
    }).collect()
}

/// The contents of the four slots of one mouse. Macros are not part of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Backup {
    pub mouse: Mouse,
    pub slots: Vec<Vec<u8>>,
}
impl Mouse {
    /// Bytes per slot in a backup. For the 6+ and 8+ the name block follows the settings.
    pub fn backup_len(self) -> usize {
        match self { Mouse::Dws => SLOT_LEN, Mouse::Rat6 | Mouse::Rat8 => RAT8_DATA_LEN + RAT8_NAME_LEN }
    }
}

pub fn backup_text(b: &Backup) -> String {
    let mut o = format!("# {} mouse memory backup, one line per profile slot\n", b.mouse.spec().name);
    for s in &b.slots {
        o.extend(s.iter().map(|b| format!("{b:02x}")));
        o.push('\n');
    }
    o
}
pub fn parse_backup(text: &str) -> Result<Backup, String> {
    let bad = || "This is not a mouse backup file".to_string();
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).collect();
    let fits = |m: &Mouse| lines.len() == 4 && lines.iter().all(|l| l.is_ascii() && l.len() == m.backup_len() * 2);
    // The first line names the mouse. Without it the slot size has to do, but the 6+ and 8+ have the same.
    let named = Mouse::ALL.into_iter().find(|m| text.lines().any(|l| l.starts_with(&format!("# {} mouse memory backup", m.spec().name))));
    let mouse = match named {
        Some(m) => Some(m).filter(fits).ok_or_else(bad)?,
        None => {
            let mut all = Mouse::ALL.into_iter().filter(fits);
            let first = all.next().ok_or_else(bad)?;
            if all.next().is_some() {
                return Err("This backup does not say which mouse it is from: its first line is missing".into());
            }
            first
        }
    };
    let slots = lines.iter().map(|l| {
        (0..l.len()).step_by(2).map(|i| u8::from_str_radix(&l[i..i + 2], 16).map_err(|_| bad())).collect()
    }).collect::<Result<_, _>>()?;
    Ok(Backup { mouse, slots })
}
pub fn save_backup(path: &Path, b: &Backup) -> Result<(), String> {
    write_file(path, backup_text(b).as_bytes()).map_err(|e| format!("{}: {e}", path.display()))
}
pub fn load_backup(path: &Path) -> Result<Backup, String> {
    parse_backup(&fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?)
}
