//! Desktop pop-ups that tell which profile or DPI was just chosen on the mouse.
//!
//! `run` is a small background process that listens, and reads a profile's name and DPI when that profile is chosen.
//! It never changes anything on a mouse. It holds a name on the session bus, so that there is one of it and the window
//! can find and stop it. `enable` makes it start at login.
use ratnative::device::SlotInfo;
use ratnative::hid::{self, Event};
use ratnative::model::Mouse;
use std::collections::HashMap;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::channel;
use std::time::Duration;
use zbus::blocking::{fdo::DBusProxy, Connection, Proxy};
use zbus::fdo::RequestNameFlags;
use zbus::zvariant::Value;

const NAME: &str = "io.github.VWSkogen.ratNative.Notify";
type Res<T> = Result<T, String>;

/// Title and text for an event, or `None` if it is not worth a pop-up.
fn message(mouse: Mouse, e: Event) -> Option<(String, String)> {
    let name = mouse.spec().name;
    match e {
        Event::ProfileSwitched(p) => Some((format!("Profile {p}"), name.into())),
        Event::DpiLevel { level, dpi: Some(d) } => Some((format!("{d} DPI"), format!("Level {level}, {name}"))),
        Event::DpiLevel { level, dpi: None } => Some((format!("DPI level {level}"), name.into())),
        _ => None,
    }
}

/// The fuller text for a profile, once it has been read from the mouse. The level is only known on some mice.
fn profile_message(mouse: Mouse, slot: u8, i: &SlotInfo) -> (String, String) {
    let title = if i.name.is_empty() { format!("Profile {slot}") } else { format!("Profile {slot}: {}", i.name) };
    let dpi = i.level.and_then(|l| Some((l, i.dpi.get(usize::from(l).checked_sub(1)?)?)));
    let name = mouse.spec().name;
    (title, dpi.map_or(name.into(), |(l, d)| format!("{} DPI (level {l}), {name}", crate::gui::dpi_text(*d))))
}

fn read_profile(mouse: Mouse, slot: u8) -> Res<SlotInfo> {
    crate::open(mouse, &crate::locate(mouse)?)?.exclusive(|d| d.slot_info(slot)).map_err(|e| e.to_string())
}

fn bus() -> Res<Connection> {
    Connection::session().map_err(|e| format!("Could not reach the desktop: {e}"))
}

fn service(bus: &Connection) -> Res<Proxy<'static>> {
    let p = Proxy::new(bus, "org.freedesktop.Notifications", "/org/freedesktop/Notifications", "org.freedesktop.Notifications");
    let p = p.map_err(|e| e.to_string())?;
    p.call::<_, _, (String, String, String, String)>("GetServerInformation", &())
        .map_err(|e| format!("This desktop does not show notifications. A small desktop may need a program such as mako or dunst for it. ({e})"))?;
    Ok(p)
}

/// Shows a pop-up in place of number `old`, or a new one if that is 0 or gone. Returns its number.
fn show(p: &Proxy, old: u32, title: &str, text: &str) -> zbus::Result<u32> {
    // Transient: these are of no use in a list of missed notifications.
    let hints = HashMap::from([("transient", Value::from(true))]);
    p.call("Notify", &("ratNative", old, "input-mouse", title, text, [""; 0].as_slice(), hints, 2000i32))
}

enum News {
    Event(Mouse, Event),
    Read(Mouse, u8, SlotInfo),
}

/// After quick presses only the last one matters. What was read along with a press was asked for before it.
fn latest(news: impl Iterator<Item = News>) -> Option<News> {
    news.reduce(|old, new| if matches!((&old, &new), (News::Event(..), News::Read(..))) { old } else { new })
}

pub fn run() -> Res<()> {
    let bus = bus()?;
    let names = DBusProxy::new(&bus).map_err(|e| e.to_string())?;
    let lost = names.receive_name_lost().map_err(|e| e.to_string())?;
    // A newer one takes over from an older one.
    bus.request_name_with_flags(NAME, RequestNameFlags::AllowReplacement | RequestNameFlags::ReplaceExisting | RequestNameFlags::DoNotQueue)
        .map_err(|e| e.to_string())?;
    std::thread::spawn(move || {
        for l in lost {
            if l.args().is_ok_and(|a| a.name() == NAME) {
                break;
            }
        }
        // Replaced, stopped by the window, or the desktop session has ended.
        std::process::exit(0);
    });
    let service = service(&bus)?;

    let (tx, rx) = channel();
    for mouse in Mouse::ALL {
        let tx = tx.clone();
        std::thread::spawn(move || loop {
            if let Some(p) = hid::find(mouse) {
                // Returns when the mouse or dongle is unplugged.
                let _ = hid::read_events(&p, mouse, |e| {
                    if let Some(e) = e.filter(|e| message(mouse, *e).is_some()) {
                        let _ = tx.send(News::Event(mouse, e));
                    }
                    true
                });
            }
            std::thread::sleep(Duration::from_secs(3));
        });
    }
    // Reading takes a second or so over the radio. It has a thread of its own, so that every press shows at once.
    let (read, wanted) = channel::<(Mouse, u8)>();
    std::thread::spawn(move || {
        while let Ok(first) = wanted.recv() {
            let (mouse, slot) = wanted.try_iter().last().unwrap_or(first);
            if let Ok(i) = read_profile(mouse, slot) {
                let _ = tx.send(News::Read(mouse, slot, i));
            }
        }
    });

    let mut id = 0;
    // The service may be restarting when this fails. The next press tries again.
    let mut pop_up = |(title, text): (String, String)| id = show(&service, id, &title, &text).unwrap_or(0);
    // The profile on the screen, while its name and DPI are still missing.
    let mut waiting = None;
    while let Ok(first) = rx.recv() {
        match latest(std::iter::once(first).chain(rx.try_iter())) {
            Some(News::Event(mouse, event)) => {
                waiting = None;
                if let Some(m) = message(mouse, event) {
                    pop_up(m);
                }
                if let Event::ProfileSwitched(slot) = event {
                    waiting = Some((mouse, slot));
                    let _ = read.send((mouse, slot));
                }
            }
            Some(News::Read(mouse, slot, i)) if waiting == Some((mouse, slot)) => {
                waiting = None;
                pop_up(profile_message(mouse, slot, &i));
            }
            _ => {}
        }
    }
    Ok(())
}

fn autostart_file() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute());
    base.unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config")).join("autostart/ratNative-notify.desktop")
}

/// The program to start. Inside an AppImage the running file is in a temporary folder.
fn program() -> Res<PathBuf> {
    match std::env::var_os("APPIMAGE").map(PathBuf::from) {
        Some(p) if p.is_absolute() => Ok(p),
        _ => std::env::current_exe().map_err(|e| e.to_string()),
    }
}

/// The path is quoted as the Desktop Entry Specification asks: first for `Exec`, then as a string.
fn desktop_entry(program: &Path) -> Res<String> {
    let path = program.to_str().filter(|p| !p.contains(['\n', '\r'])).ok_or("The folder of this program has a name that cannot be used for starting it at login.")?;
    let mut quoted = String::new();
    for c in path.chars() {
        match c {
            '"' | '`' | '$' | '\\' => quoted.extend(['\\', c]),
            '%' => quoted.push_str("%%"),
            c => quoted.push(c),
        }
    }
    let exec = quoted.replace('\\', "\\\\");
    Ok(format!(
        "[Desktop Entry]\nType=Application\nName=ratNative pop-ups\nComment=Shows the profile and DPI when they change on a Mad Catz R.A.T. mouse\n\
         Exec=\"{exec}\" notify\nIcon=input-mouse\nTerminal=false\n"
    ))
}

/// Desktops switch an entry off by adding a line to it.
fn is_on(entry: &str) -> bool {
    !entry.lines().any(|l| matches!(l.replace(' ', "").as_str(), "Hidden=true" | "X-GNOME-Autostart-enabled=false"))
}

pub fn enabled() -> bool {
    std::fs::read_to_string(autostart_file()).is_ok_and(|s| is_on(&s))
}

fn running(bus: &Connection) -> Res<bool> {
    let names = DBusProxy::new(bus).map_err(|e| e.to_string())?;
    names.name_has_owner(NAME.try_into().unwrap()).map_err(|e| e.to_string())
}

/// Starts the pop-ups now and at every login. Also brings the entry up to date if the program has moved.
pub fn enable() -> Res<()> {
    let (bus, program, file) = (bus()?, program()?, autostart_file());
    service(&bus)?;
    let entry = desktop_entry(&program)?;
    if std::fs::read_to_string(&file).ok().as_ref() != Some(&entry) {
        let failed = |e| format!("{}: {e}", file.display());
        std::fs::create_dir_all(file.parent().unwrap()).map_err(failed)?;
        std::fs::write(&file, entry).map_err(failed)?;
    }
    if running(&bus)? {
        return Ok(());
    }
    // In a group of its own, so that it outlives the window and a terminal's Ctrl+C.
    let mut child = Command::new(&program).arg("notify").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0).spawn();
    let child = child.as_mut().map_err(|e| format!("{}: {e}", program.display()))?;
    for _ in 0..50 {
        std::thread::sleep(Duration::from_millis(100));
        if running(&bus)? {
            return Ok(());
        }
        if child.try_wait().is_ok_and(|s| s.is_some()) {
            break;
        }
    }
    Err("The pop-ups did not start. Run \"ratNative notify\" in a terminal to see why.".into())
}

pub fn disable() -> Res<()> {
    let file = autostart_file();
    match std::fs::remove_file(&file) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(format!("{}: {e}", file.display())),
        _ => {}
    }
    let bus = bus()?;
    if running(&bus)? {
        // It stops when it loses its name.
        bus.request_name_with_flags(NAME, RequestNameFlags::ReplaceExisting | RequestNameFlags::DoNotQueue).map_err(|e| format!("The pop-ups could not be stopped: {e}"))?;
        let _ = bus.release_name(NAME);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pop_ups_tell_what_the_mouse_said() {
        let m = |mouse, e| message(mouse, e).map(|(a, b)| format!("{a} | {b}"));
        assert_eq!(m(Mouse::Dws, Event::ProfileSwitched(2)).unwrap(), "Profile 2 | R.A.T. DWS");
        assert_eq!(m(Mouse::Dws, Event::DpiLevel { level: 3, dpi: Some(6400) }).unwrap(), "6400 DPI | Level 3, R.A.T. DWS");
        assert_eq!(m(Mouse::Rat6Plus, Event::DpiLevel { level: 3, dpi: None }).unwrap(), "DPI level 3 | R.A.T. 6+");
        assert_eq!(m(Mouse::Dws, Event::MouseAsleep), None);
    }

    #[test]
    fn a_profile_pop_up_has_what_is_known() {
        let mut i = SlotInfo { name: "Default".into(), dpi: [(800, 800), (1600, 1600), (400, 450), (16000, 16000)], level: Some(2), lift: 2, angle: None };
        let text = |mouse, i: &SlotInfo| { let (a, b) = profile_message(mouse, 1, i); format!("{a} | {b}") };
        assert_eq!(text(Mouse::Dws, &i), "Profile 1: Default | 1600 DPI (level 2), R.A.T. DWS");
        (i.name, i.level) = (String::new(), Some(3));
        assert_eq!(text(Mouse::Dws, &i), "Profile 1 | 400x450 DPI (level 3), R.A.T. DWS");
        for unknown in [None, Some(0), Some(5)] {
            i.level = unknown;
            assert_eq!(text(Mouse::Rat8, &i), "Profile 1 | R.A.T. 8+");
        }
    }

    #[test]
    fn a_press_is_not_lost_when_a_reading_arrives() {
        let read = || News::Read(Mouse::Dws, 1, SlotInfo { name: String::new(), dpi: [(800, 800); 4], level: None, lift: 2, angle: None });
        let press = |p| News::Event(Mouse::Dws, Event::ProfileSwitched(p));
        for news in [vec![press(1), press(2), read()], vec![read(), press(2)], vec![press(1), read(), press(2)]] {
            assert!(matches!(latest(news.into_iter()), Some(News::Event(_, Event::ProfileSwitched(2)))));
        }
        assert!(matches!(latest([read()].into_iter()), Some(News::Read(..))));
    }

    #[test]
    fn the_program_path_is_quoted_for_the_login_entry() {
        let exec = |p: &str| desktop_entry(Path::new(p)).unwrap().lines().find_map(|l| l.strip_prefix("Exec=").map(String::from)).unwrap();
        assert_eq!(exec("/usr/bin/ratNative"), r#""/usr/bin/ratNative" notify"#);
        assert_eq!(exec("/my apps/100%/r"), r#""/my apps/100%%/r" notify"#);
        assert_eq!(exec(r#"/a$b"c\d"#), r#""/a\\$b\\"c\\\\d" notify"#);
        assert!(desktop_entry(Path::new("/a\nExec=x")).is_err());
    }

    #[test]
    fn a_login_entry_can_be_switched_off_by_the_desktop() {
        let e = desktop_entry(Path::new("/r")).unwrap();
        assert!(is_on(&e) && !is_on(&format!("{e}Hidden=true\n")) && !is_on(&format!("{e}X-GNOME-Autostart-enabled=false\n")));
    }
}
