//! Background threads, so slow radio traffic never freezes the window.
use eframe::egui;
use ratnative::hid::{self, Event};
use ratnative::model::{Mouse, Profile};
use ratnative::{device, store};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;

pub enum Job {
    Refresh,
    Select(u8),
    Apply(u8, Box<Profile>),
    Clear(u8),
    Reset,
    Lift(u8),
    Angle(i8),
    Indicators([u8; 2]),
    Calibrate,
    Backup(PathBuf),
    Restore(store::Backup),
}
#[derive(Clone, Copy)]
pub enum Pick {
    Import,
    Export,
    Backup,
    Restore,
}
pub struct MouseInfo {
    pub dongle_fw: Option<u8>,
    pub mouse_fw: u16,
    pub active: u8,
    pub names: [String; 4],
    /// X and Y of the four DPI levels in each slot.
    pub dpi: [[(u32, u32); 4]; 4],
    /// The level in use in each slot, if the mouse stores it.
    pub level: [Option<u8>; 4],
    pub lift: u8,
    pub angle: Option<i8>,
    pub indicators: Option<[u8; 2]>,
    /// Slots that lose something for good when overwritten, see `Device::has_hidden_buttons`.
    pub hidden: [bool; 4],
}
pub enum Msg {
    Connected(Mouse, bool),
    Info(Mouse, MouseInfo),
    Progress(String),
    Done(Result<String, String>),
    Event(Mouse, Event),
    /// The mouse is the one that was shown when the file dialog opened.
    Picked(Mouse, Pick, PathBuf),
}

type Device = device::Device<hid::Hidraw>;

fn info(d: &mut Device) -> device::Result<MouseInfo> {
    let (dongle_fw, mouse_fw) = (d.dongle_firmware()?, d.mouse_firmware()?);
    d.enter_ap_mode()?;
    let active = d.selected_slot()?;
    let mut names: [String; 4] = Default::default();
    let (mut dpi, mut level) = ([[(0, 0); 4]; 4], [None; 4]);
    let (mut lift, mut angle) = (0, None);
    for i in 0..4 {
        let slot = d.slot_info(i as u8 + 1)?;
        if i as u8 + 1 == active {
            (lift, angle) = (slot.lift, slot.angle);
        }
        (names[i], dpi[i], level[i]) = (slot.name, slot.dpi, slot.level);
    }
    let mut hidden = [false; 4];
    for (i, h) in hidden.iter_mut().enumerate() {
        *h = d.has_hidden_buttons(i as u8 + 1)?;
    }
    Ok(MouseInfo { dongle_fw, mouse_fw, active, names, dpi, level, lift, angle, indicators: d.indicators()?, hidden })
}

fn perform(mouse: Mouse, job: Job, say: &dyn Fn(Msg)) -> Result<String, String> {
    let mut dev = crate::open(mouse, &crate::locate(mouse)?)?;
    let calibrating = matches!(job, Job::Calibrate);
    let mut progress = |s: &str| say(Msg::Progress(s.into()));
    let result = dev.exclusive(|d| {
        Ok(match job {
            Job::Refresh => {
                progress("Reading mouse");
                String::new()
            }
            Job::Select(s) => {
                d.activate(s)?;
                format!("Profile {s} is active")
            }
            Job::Apply(s, p) => {
                d.apply(s, &p, &mut progress)?;
                format!("Applied \"{}\" to profile {s}", p.name)
            }
            Job::Clear(s) => {
                progress("Clearing");
                d.clear(s)?;
                d.reload()?;
                format!("Profile {s} cleared")
            }
            Job::Reset => {
                d.factory_reset(&mut progress)?;
                "Mouse reset".into()
            }
            Job::Lift(v) => {
                progress("Setting lift height");
                d.set_lift_height(v)?;
                "Lift height set".into()
            }
            Job::Angle(v) => {
                progress("Setting sensor angle");
                d.set_angle(v)?;
                "Sensor angle set".into()
            }
            Job::Indicators(v) => {
                progress("Setting brightness");
                d.set_indicators(v)?;
                "Brightness set".into()
            }
            Job::Calibrate => {
                d.start_calibration()?;
                String::new()
            }
            Job::Backup(path) => {
                let b = d.backup(&mut progress)?;
                store::save_backup(&path, &b).map_err(device::Error::Io)?;
                format!("Saved {}", path.display())
            }
            Job::Restore(b) => {
                d.restore(&b, &mut progress)?;
                "Backup restored".into()
            }
        })
    });
    // The mouse is busy with the surface now; leave it alone until it reports a result.
    if !calibrating {
        match dev.exclusive(info) {
            Ok(i) => say(Msg::Info(mouse, i)),
            Err(e) if result.is_ok() => return Err(e.to_string()),
            Err(_) => {}
        }
    }
    result.map_err(|e| e.to_string())
}

pub fn start(ctx: egui::Context) -> (Sender<(Mouse, Job)>, Receiver<Msg>, Sender<Msg>) {
    let (job_tx, job_rx) = channel::<(Mouse, Job)>();
    let (tx, rx) = channel();
    let sender = |tx: Sender<Msg>, ctx: egui::Context| {
        move |m: Msg| {
            let _ = tx.send(m);
            ctx.request_repaint();
        }
    };
    let say = sender(tx.clone(), ctx.clone());
    std::thread::spawn(move || {
        for (mouse, job) in job_rx {
            let r = perform(mouse, job, &say);
            say(Msg::Done(r));
        }
    });
    for mouse in Mouse::ALL {
        let say = sender(tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let mut connected = false;
            loop {
                let path = hid::find(mouse);
                if connected != path.is_some() {
                    connected = path.is_some();
                    say(Msg::Connected(mouse, connected));
                }
                if let Some(p) = path {
                    // Returns when the mouse or dongle is unplugged.
                    let _ = hid::read_events(&p, mouse, |e| {
                        if let Some(e) = e {
                            say(Msg::Event(mouse, e));
                        }
                        true
                    });
                }
                std::thread::sleep(Duration::from_secs(1));
            }
        });
    }
    (job_tx, rx, tx)
}

pub fn pick(mouse: Mouse, kind: Pick, name: String, tx: Sender<Msg>, ctx: egui::Context) {
    std::thread::spawn(move || {
        let d = rfd::FileDialog::new();
        let profile = |d: rfd::FileDialog| d.add_filter("R.A.T. profile", &["pr0", "PR0"]);
        let path = match kind {
            Pick::Import => profile(d).pick_file(),
            Pick::Export => profile(d).set_file_name(name).save_file(),
            Pick::Backup => d.set_file_name(name).save_file(),
            Pick::Restore => d.pick_file(),
        };
        if let Some(p) = path {
            let _ = tx.send(Msg::Picked(mouse, kind, p));
            ctx.request_repaint();
        }
    });
}
