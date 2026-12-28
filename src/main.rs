mod gui;
mod notify;

use ratnative::device::Device;
use ratnative::hid::{self, Event, Hidraw};
use ratnative::model::Mouse;
use ratnative::settings::Feature;
use ratnative::{keys, model, store};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

const HELP: &str = "\
ratNative - configure a Mad Catz R.A.T. DWS, 6, 6+ or 8+ mouse on Linux

Run without arguments to open the window. Commands:

  ratNative info                     firmware versions, active profile, slot names, sensor settings
  ratNative select SLOT              make profile slot 1-4 active
  ratNative check FILE.pr0           show what a profile file contains; does not touch the mouse
  ratNative apply FILE.pr0 SLOT      send a profile to a slot and make it active
  ratNative clear SLOT               reset one slot to default buttons and settings
  ratNative factory-reset            reset all four slots
  ratNative lift 0|1|2|3             lift height: 0 dynamic, 1 calibrated, 2 = 2 mm, 3 = 3 mm
                                     R.A.T. 6: 1 to 10, in steps of 0.3 mm
  ratNative angle DEGREES            sensor angle, -30 to 30 (not on the R.A.T. 6)
  ratNative lights DPI PROFILE       brightness of the DPI and profile lights, 0 to 255 (R.A.T. 6)
  ratNative calibrate                calibrate the sensor to your surface (not on the R.A.T. 6)
  ratNative backup FILE              save all four slots from the mouse
  ratNative restore FILE             write a backup to the mouse (macros are only included for the R.A.T. 6)
  ratNative presets                  list the built-in commands
  ratNative watch                    print profile, DPI and sleep events until Ctrl+C
  ratNative notify                   show a desktop pop-up when the profile or DPI changes, until Ctrl+C

Options:
  --yes                do not ask before overwriting or clearing anything
  --mouse dws|6|6+|8+  which mouse to use, when more than one is plugged in
  --device PATH        use this hidraw node instead of searching

A profile or backup only works with the kind of mouse it was made for.
";

/// See `Device::has_hidden_buttons`.
pub const HIDDEN: &str = "The profile in this slot was made with another program. Which buttons it uses for DPI and precision aim \
cannot be read from the mouse, so a backup can only bring those back on their usual buttons. Overwrite it?";

/// Set when output could not be written, for example because the disk is full.
static LOST_OUTPUT: AtomicBool = AtomicBool::new(false);

/// Prints a line. If nobody reads the output any more, as with `ratNative info | head -1`, the text is dropped and the
/// command carries on: println! would panic, perhaps halfway through writing to the mouse. Returns false in that case.
fn print_line(to: &mut dyn Write, text: std::fmt::Arguments) -> bool {
    match writeln!(to, "{text}") {
        Ok(()) => true,
        Err(e) => {
            if e.kind() != std::io::ErrorKind::BrokenPipe && !LOST_OUTPUT.swap(true, Relaxed) {
                let _ = writeln!(std::io::stderr(), "Could not write the output: {e}");
            }
            false
        }
    }
}
/// To the standard output.
macro_rules! out {
    ($($t:tt)*) => { print_line(&mut std::io::stdout(), format_args!($($t)*)) };
}
/// To the standard error output.
macro_rules! note {
    ($($t:tt)*) => { { print_line(&mut std::io::stderr(), format_args!($($t)*)); } };
}

type Res<T> = Result<T, Box<dyn std::error::Error>>;

pub fn locate(mouse: Mouse) -> Result<PathBuf, String> {
    hid::find(mouse).ok_or_else(|| format!("{} not found. Plug {} into a USB port.", mouse.spec().name, if mouse.spec().wireless { "its dongle" } else { "it" }))
}

/// The mouse to use when a command does not imply one.
fn choose(wanted: Option<Mouse>) -> Result<(Mouse, PathBuf), String> {
    if let Some(m) = wanted {
        return Ok((m, locate(m)?));
    }
    let mut all = hid::find_all();
    match all.len() {
        0 => Err("No supported mouse found. Plug in a R.A.T. DWS dongle, or a R.A.T. 6, 6+ or 8+.".into()),
        1 => Ok(all.remove(0)),
        _ => Err(format!("More than one mouse is plugged in. Add --mouse with one of these: {}.", all.iter().map(|m| m.0.spec().id).collect::<Vec<_>>().join(", "))),
    }
}

pub fn open(mouse: Mouse, path: &Path) -> Result<Device<Hidraw>, String> {
    Hidraw::open(path).map(|io| Device::new(io, mouse)).map_err(|e| match e.kind() {
        std::io::ErrorKind::PermissionDenied => format!("No permission to use {}. Install the udev rule (see README) and plug the mouse or dongle in again.", path.display()),
        _ => format!("{}: {e}", path.display()),
    })
}

fn confirm(question: &str, yes: bool) -> Res<()> {
    if yes {
        return Ok(());
    }
    let _ = write!(std::io::stderr(), "{question} [y/N] ");
    let mut s = String::new();
    std::io::stdin().read_line(&mut s)?;
    if s.trim().eq_ignore_ascii_case("y") { Ok(()) } else { Err("Cancelled".into()) }
}

/// Starts calibration and waits for the mouse to report the result.
pub fn calibrate(path: &Path, dev: &mut Device<Hidraw>) -> Result<(), String> {
    let (tx, rx) = std::sync::mpsc::channel();
    let (p, mouse) = (path.to_owned(), dev.mouse);
    std::thread::spawn(move || {
        let end = Instant::now() + Duration::from_secs(60);
        let _ = hid::read_events(&p, mouse, |e| match e {
            Some(Event::CalibrationSucceeded) => tx.send(true).is_err(),
            Some(Event::CalibrationFailed) => tx.send(false).is_err(),
            _ => Instant::now() < end,
        });
    });
    std::thread::sleep(Duration::from_millis(50)); // let the listener open the device first
    dev.exclusive(|d| d.start_calibration()).map_err(|e| e.to_string())?;
    match rx.recv_timeout(Duration::from_secs(60)) {
        Ok(true) => dev.exclusive(|d| d.set_lift_height(1)).map_err(|e| e.to_string()),
        Ok(false) => Err("Calibration failed. Try again, moving the mouse at a constant speed.".into()),
        Err(_) => Err("The mouse did not report a calibration result.".into()),
    }
}

fn check(path: &Path) -> Res<()> {
    let p = store::load(path)?;
    out!("Profile: {}\nMade for: {}", p.name, p.mouse.spec().name);
    let s = &p.settings;
    for (i, d) in s.dpi.iter().enumerate() {
        out!("DPI level {}: {} x {}", i + 1, d.x, d.y);
    }
    out!("Precision aim: {} x {}", s.precision.x, s.precision.y);
    out!("Polling rate: {} Hz, angle snapping {}", s.poll_rate, if s.angle_snap { "on" } else { "off" });
    for (i, b) in p.mouse.buttons().iter().enumerate() {
        let feature = Feature::ALL.into_iter().find(|f| s.feature(*f) == Some(i));
        match (p.command_for(i), feature) {
            (Some(c), _) => { out!("{:<20} {} ({})", b.name, c.name, match c.kind(p.mouse) {
                Some(model::Kind::Macro) => "macro",
                Some(model::Kind::Button) => "mouse button",
                Some(_) => "keys",
                None => "empty, ignored",
            }); }
            (None, Some(f)) => { out!("{:<20} {}", b.name, f.label()); }
            _ => {}
        }
    }
    if !p.mouse.spec().effects.is_empty() {
        let l = &s.lighting;
        let zones = l.zones.map(|[r, g, b]| format!("#{r:02x}{g:02x}{b:02x}"));
        out!("Lighting: {}, {} s, brightness {}, zones {}", l.effect.label(), l.speed as f32 / 1000.0, l.brightness, zones.join(" "));
    }
    if p.loses_left_click() {
        out!("Warning: the left button will no longer click.");
    }
    Ok(())
}

fn run(mut args: Vec<String>) -> Res<()> {
    let yes = args.iter().position(|a| a == "--yes").map(|i| args.remove(i)).is_some();
    let device = match args.iter().position(|a| a == "--device") {
        Some(i) if i + 1 < args.len() => {
            args.remove(i);
            Some(PathBuf::from(args.remove(i)))
        }
        Some(_) => return Err("--device needs a path".into()),
        None => None,
    };
    let wanted = match args.iter().position(|a| a == "--mouse") {
        Some(i) => {
            args.remove(i);
            let id = if i < args.len() { args.remove(i) } else { String::new() };
            Some(Mouse::ALL.into_iter().find(|m| id.eq_ignore_ascii_case(m.spec().id)).ok_or("--mouse must be dws, 6, 6+ or 8+")?)
        }
        None => None,
    };
    let arg = |i: usize| args.get(i).map(String::as_str).ok_or_else(|| format!("Missing argument. See: ratNative help\n{}", args.join(" ")));
    let slot = |i: usize| -> Res<u8> {
        let n: u8 = arg(i)?.parse().map_err(|_| "The slot must be 1, 2, 3 or 4")?;
        ratnative::device::check_slot(n)?;
        Ok(n)
    };
    // `implied` is the mouse that a profile or backup was made for.
    let connect = |implied: Option<Mouse>| -> Result<(PathBuf, Device<Hidraw>), String> {
        if let (Some(w), Some(i)) = (wanted, implied) {
            if w != i {
                return Err(format!("This file is for a {}, not a {}", i.spec().name, w.spec().name));
            }
        }
        let (m, p) = match &device {
            Some(p) => (hid::identify(p).ok_or_else(|| format!("{} is not the configuration interface of a supported mouse", p.display()))?, p.clone()),
            None => choose(wanted.or(implied))?,
        };
        let d = open(m, &p)?;
        Ok((p, d))
    };
    let dongle = || connect(None);
    let say = |s: &str| note!("{s}...");
    match arg(0)? {
        "help" | "--help" | "-h" => { out!("{}", HELP.trim_end()); }
        "--version" => { out!("ratNative {}", env!("CARGO_PKG_VERSION")); }
        "check" => check(Path::new(arg(1)?))?,
        "presets" => {
            for p in store::presets() {
                let keys: Vec<_> = p.command.press.iter().map(keys::describe).collect();
                out!("{:<10} {:<32} {}", p.group, p.command.name, keys.join(", "));
            }
        }
        "info" => {
            let (path, mut d) = dongle()?;
            d.exclusive(|d| {
                out!("Mouse:           {}", d.mouse.spec().name);
                out!("Device:          {}", path.display());
                if let Some(v) = d.dongle_firmware()? {
                    out!("Dongle firmware: {v}");
                }
                out!("Mouse firmware:  {}", d.mouse.firmware_name(d.mouse_firmware()?));
                out!("Active profile:  {}", d.selected_slot()?);
                for s in 1..=4 {
                    let i = d.slot_info(s)?;
                    let dpi = i.dpi.map(|(x, y)| if x == y { x.to_string() } else { format!("{x}x{y}") });
                    let angle = i.angle.map_or(String::new(), |a| format!(", angle {a}"));
                    out!("Slot {s}: {:<29} DPI {}, lift {}{angle}", i.name, dpi.join("/"), d.mouse.lift_name(i.lift).to_lowercase());
                }
                if let Some([dpi, profile]) = d.indicators()? {
                    out!("Light brightness: DPI {dpi}, profile {profile}");
                }
                Ok(())
            })?;
        }
        "select" => {
            let s = slot(1)?;
            dongle()?.1.exclusive(|d| d.activate(s))?;
            out!("Profile {s} is active");
        }
        "apply" => {
            let (p, s) = (store::load(Path::new(arg(1)?))?, slot(2)?);
            if p.loses_left_click() {
                confirm("This profile stops the left button from clicking. Continue?", yes)?;
            }
            let mut d = connect(Some(p.mouse))?.1;
            if d.exclusive(|d| d.has_hidden_buttons(s))? {
                confirm(HIDDEN, yes)?;
            }
            d.exclusive(|d| d.apply(s, &p, say))?;
            out!("Applied \"{}\" to slot {s}", p.name);
        }
        "clear" => {
            let s = slot(1)?;
            confirm(&format!("Reset profile slot {s} on the mouse?"), yes)?;
            let mut d = dongle()?.1;
            if d.exclusive(|d| d.has_hidden_buttons(s))? {
                confirm(HIDDEN, yes)?;
            }
            d.exclusive(|d| { d.clear(s)?; d.reload() })?;
            out!("Slot {s} cleared");
        }
        "factory-reset" => {
            confirm("Reset all four profiles on the mouse?", yes)?;
            dongle()?.1.exclusive(|d| d.factory_reset(say))?;
            out!("Mouse reset");
        }
        "lift" => {
            let v = arg(1)?.parse().map_err(|_| "The lift height must be a number. See: ratNative help")?;
            dongle()?.1.exclusive(|d| d.set_lift_height(v))?;
        }
        "angle" => {
            let v = arg(1)?.parse().map_err(|_| "Angle must be between -30 and 30")?;
            dongle()?.1.exclusive(|d| d.set_angle(v))?;
        }
        "lights" => {
            let level = |i: usize| -> Res<u8> { Ok(arg(i)?.parse().map_err(|_| "Brightness must be 0 to 255")?) };
            let levels = [level(1)?, level(2)?];
            dongle()?.1.exclusive(|d| d.set_indicators(levels))?;
        }
        "calibrate" => {
            let (path, mut d) = dongle()?;
            if !d.mouse.spec().calibration {
                return Err(format!("The {} has no calibration", d.mouse.spec().name).into());
            }
            out!("Move the mouse at a constant speed over the surface until this finishes.");
            calibrate(&path, &mut d)?;
            out!("Calibration succeeded");
        }
        "backup" => {
            let file = PathBuf::from(arg(1)?);
            if file.exists() {
                confirm(&format!("{} exists. Overwrite it?", file.display()), yes)?;
            }
            store::save_backup(&file, &dongle()?.1.exclusive(|d| d.backup(say))?)?;
            out!("Saved {}", file.display());
        }
        "restore" => {
            let b = store::load_backup(Path::new(arg(1)?))?;
            confirm("Overwrite all four profiles on the mouse with this backup?", yes)?;
            connect(Some(b.mouse))?.1.exclusive(|d| d.restore(&b, say))?;
            out!("Backup restored");
        }
        "watch" => {
            let (path, d) = dongle()?;
            hid::read_events(&path, d.mouse, |e| {
                e.is_none_or(|e| out!("{e:?}"))
            })?
        }
        "notify" => notify::run()?,
        other => return Err(format!("Unknown command: {other}. See: ratNative help").into()),
    }
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let r = if args.is_empty() { gui::run().map_err(Into::into) } else { run(args) };
    if let Err(e) = r {
        note!("{e}");
        std::process::exit(1);
    }
    if LOST_OUTPUT.load(Relaxed) {
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_real_write_errors_count_as_lost_output() {
        struct Failing(std::io::ErrorKind);
        impl Write for Failing {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(self.0.into())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        assert!(print_line(&mut vec![], format_args!("x")));
        assert!(!print_line(&mut Failing(std::io::ErrorKind::BrokenPipe), format_args!("x")) && !LOST_OUTPUT.load(Relaxed));
        assert!(!print_line(&mut Failing(std::io::ErrorKind::StorageFull), format_args!("x")) && LOST_OUTPUT.load(Relaxed));
    }
}
