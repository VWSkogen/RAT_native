//! The window: Programming, Settings and Support pages, as in the original.
mod editor;
mod worker;

use editor::Editor;
use eframe::egui::{self, Color32, RichText};
use ratnative::hid::{self, Event};
use ratnative::keys;
use ratnative::model::{Command, Kind, Mouse, Profile};
use ratnative::settings::{Dpi, Effect, Feature};
use ratnative::store::{self, Library, Preset};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};
use worker::{Job, MouseInfo, Msg, Pick};

const ACCENT: Color32 = Color32::from_rgb(200, 40, 45);
const WARN: Color32 = Color32::from_rgb(215, 130, 20);

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Programming,
    Settings,
    Lighting,
    Support,
}
#[derive(PartialEq, Clone, Copy)]
enum Group {
    Shortcuts,
    Keys,
    Mine,
    Profile,
    Favourites,
}

/// A question that must be answered before something is overwritten.
struct Confirm {
    text: String,
    action: Action,
}
enum Action {
    Send(Mouse, Job),
    DeleteProfile,
    DeleteCommand(String),
}

/// What is known about one of the supported mice.
#[derive(Default)]
struct Link {
    connected: bool,
    info: Option<MouseInfo>,
    asleep: bool,
    lift: u8,
    angle: i8,
    indicators: [u8; 2],
    levels: Levels,
}

/// The DPI level, 1 to 4, that each slot uses. Some mice only tell when the level changes, so for
/// them this is empty until a DPI button has been pressed.
#[derive(Default, Clone, Copy)]
struct Levels([Option<u8>; 4]);

impl Levels {
    fn seen(&mut self, slot: u8, level: u8) {
        if let Some(l) = self.0.get_mut(usize::from(slot).wrapping_sub(1)) {
            *l = Some(level);
        }
    }

    /// Writing a slot, or all of them, can change the level the mouse uses.
    fn forget(&mut self, job: &Job) {
        match job {
            Job::Apply(s, _) | Job::Clear(s) => {
                if let Some(l) = self.0.get_mut(usize::from(*s).wrapping_sub(1)) {
                    *l = None;
                }
            }
            Job::Reset | Job::Restore(_) => *self = Levels::default(),
            _ => {}
        }
    }

    /// Level number and DPI in use in the slot.
    fn current(&self, slot: u8, stored: &[[(u32, u32); 4]; 4]) -> Option<(u8, String)> {
        let i = usize::from(slot).wrapping_sub(1);
        let level = (*self.0.get(i)?)?;
        Some((level, dpi_text(*stored[i].get(usize::from(level).wrapping_sub(1))?)))
    }
}

/// The R.A.T. 6 is only known to tell which profile it uses.
fn reports_dpi(mouse: Mouse) -> bool {
    mouse != Mouse::Rat6
}
fn dpi_hint(mouse: Mouse) -> &'static str {
    if reports_dpi(mouse) {
        "The mouse only tells its DPI level when it changes. Press a DPI button on the mouse to see it here."
    } else {
        "This mouse does not tell the computer which DPI level it is using."
    }
}

pub fn dpi_text((x, y): (u32, u32)) -> String {
    if x == y { x.to_string() } else { format!("{x}x{y}") }
}

struct App {
    /// The mouse the window is showing. Profiles, buttons and settings follow it.
    mouse: Mouse,
    links: [Link; Mouse::ALL.len()],
    lib: Library,
    /// Profiles for the shown mouse.
    profiles: Vec<(PathBuf, String)>,
    path: PathBuf,
    profile: Profile,
    mine: Profile,
    presets: Vec<Preset>,
    favourites: Vec<String>,
    /// Set when there are changes that still have to reach the disk.
    dirty: Option<Instant>,
    tab: Tab,
    group: Group,
    button: usize,
    search: String,
    editor: Option<Editor>,
    confirm: Option<Confirm>,
    jobs: Sender<(Mouse, Job)>,
    msgs: Receiver<Msg>,
    msg_tx: Sender<Msg>,
    busy: Option<String>,
    status: (String, bool),
    calibrating: Option<Instant>,
    /// Pop-ups are on for this computer.
    popups: bool,
    #[cfg(feature = "screenshot")]
    shot: u32,
}

pub fn run() -> Result<(), String> {
    let lib = Library::open(store::data_dir())?;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_app_id("ratNative").with_title("Mad Catz R.A.T.").with_inner_size([1060.0, 700.0]).with_min_inner_size([820.0, 520.0]),
        ..Default::default()
    };
    eframe::run_native("ratNative", options, Box::new(|cc| Ok(Box::new(App::new(lib, cc)?)))).map_err(|e| format!("Could not open the window: {e}"))
}

impl App {
    fn new(lib: Library, cc: &eframe::CreationContext) -> Result<Self, String> {
        cc.egui_ctx.all_styles_mut(|s| {
            s.visuals.selection.bg_fill = ACCENT;
            s.visuals.selection.stroke.color = Color32::WHITE;
            let v = &mut s.visuals;
            v.widgets.noninteractive.fg_stroke.color = Color32::from_gray(if v.dark_mode { 215 } else { 40 });
            v.widgets.inactive.fg_stroke.color = Color32::from_gray(if v.dark_mode { 225 } else { 30 });
            s.spacing.item_spacing = egui::vec2(8.0, 6.0);
            s.spacing.button_padding = egui::vec2(8.0, 4.0);
        });
        let (jobs, msgs, msg_tx) = worker::start(cc.egui_ctx.clone());
        let mine_path = lib.dir.join("commands.pr0");
        let mine = if mine_path.exists() { store::load(&mine_path)? } else { Profile::new(Mouse::Dws, "My commands") };
        let mouse = hid::find_all().first().map_or(Mouse::Dws, |f| f.0);
        let mut app = Self {
            mouse,
            links: Default::default(),
            favourites: lib.favourites(),
            lib,
            profiles: vec![],
            path: PathBuf::new(),
            profile: Profile::new(mouse, "Default"),
            mine,
            presets: store::presets(),
            dirty: None,
            tab: Tab::Programming,
            group: Group::Shortcuts,
            button: 0,
            search: String::new(),
            editor: None,
            confirm: None,
            jobs,
            msgs,
            msg_tx,
            busy: None,
            status: (String::new(), false),
            calibrating: None,
            popups: crate::notify::enabled(),
            #[cfg(feature = "screenshot")]
            shot: 0,
        };
        app.open_first();
        if app.popups {
            // Not every desktop starts programs at login, and this one may have moved.
            std::thread::spawn(crate::notify::enable);
        }
        Ok(app)
    }

    fn link(&mut self) -> &mut Link {
        &mut self.links[self.mouse as usize]
    }
    fn info(&self) -> Option<&MouseInfo> {
        self.links[self.mouse as usize].info.as_ref()
    }

    /// Opens a profile of the shown mouse, creating one if there is none.
    fn open_first(&mut self) {
        self.reload_list();
        match self.profiles.first().map(|p| p.0.clone()) {
            Some(p) => self.open(p),
            None => self.add(Profile::new(self.mouse, "Default")),
        }
        // A named button beats the first one, which is the main button on the DWS.
        self.button = self.mouse.buttons().iter().position(|b| b.name == "Back").unwrap_or(0);
    }

    /// Shows another mouse. Does nothing if unsaved edits cannot be stored first.
    fn show_mouse(&mut self, mouse: Mouse) {
        if mouse == self.mouse || !self.save() {
            return;
        }
        self.mouse = mouse;
        // Open questions and the calibration window were about the other mouse.
        self.confirm = None;
        self.calibrating = None;
        if self.tab == Tab::Lighting && mouse.spec().effects.is_empty() {
            self.tab = Tab::Programming;
        }
        self.open_first();
    }

    fn fail(&mut self, e: String) {
        self.status = (e, true);
    }
    fn note(&mut self, s: impl Into<String>) {
        self.status = (s.into(), false);
    }

    fn reload_list(&mut self) {
        let mut bad = None;
        self.profiles = self.lib.profiles().into_iter().filter_map(|p| match store::load(&p) {
            Ok(x) => (x.mouse == self.mouse).then_some((p, x.name)),
            Err(e) => {
                bad = Some(e);
                None
            }
        }).collect();
        self.profiles.sort_by_key(|p| p.1.to_lowercase());
        if let Some(e) = bad {
            self.fail(format!("Skipped a profile that could not be read. {e}"));
        }
    }
    fn open(&mut self, path: PathBuf) {
        if !self.save() {
            return; // Do not lose edits that could not be saved.
        }
        match store::load(&path) {
            Ok(p) => (self.path, self.profile) = (path, p),
            Err(e) => self.fail(e),
        }
    }
    fn add(&mut self, p: Profile) {
        let path = self.lib.new_path(&p.name);
        match store::save(&path, &p) {
            Ok(()) => {
                self.open(path);
                self.reload_list();
            }
            Err(e) => self.fail(e),
        }
    }
    fn save(&mut self) -> bool {
        if self.dirty.is_none() {
            return true;
        }
        let r = store::save(&self.path, &self.profile).and_then(|()| store::save(&self.lib.dir.join("commands.pr0"), &self.mine));
        match r {
            Ok(()) => {
                self.dirty = None;
                if let Some(e) = self.profiles.iter_mut().find(|p| p.0 == self.path) {
                    e.1 = self.profile.name.clone();
                }
                true
            }
            Err(e) => {
                self.dirty = Some(Instant::now());
                self.fail(format!("Could not save: {e}"));
                false
            }
        }
    }
    fn changed(&mut self) {
        self.dirty = Some(Instant::now());
    }

    fn send(&mut self, job: Job) {
        self.send_to(self.mouse, job);
    }
    fn send_to(&mut self, mouse: Mouse, job: Job) {
        self.busy = Some("Working".into());
        self.note("");
        self.links[mouse as usize].levels.forget(&job);
        let _ = self.jobs.send((mouse, job));
    }
    fn ready(&self) -> bool {
        self.busy.is_none() && self.info().is_some() && !self.links[self.mouse as usize].asleep && self.calibrating.is_none()
    }
    fn ask(&mut self, text: impl Into<String>, action: Action) {
        self.confirm = Some(Confirm { text: text.into(), action });
    }

    fn pick(&self, kind: Pick, ctx: &egui::Context) {
        let name = match kind {
            Pick::Export => self.path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
            _ => format!("rat-{}-backup.txt", match self.mouse { Mouse::Dws => "dws", Mouse::Rat6 => "6", Mouse::Rat6Plus => "6plus", Mouse::Rat8 => "8plus" }),
        };
        worker::pick(self.mouse, kind, name, self.msg_tx.clone(), ctx.clone());
    }
    fn picked(&mut self, mouse: Mouse, kind: Pick, path: PathBuf) {
        match kind {
            Pick::Import => match store::load(&path) {
                Ok(p) if p.mouse == self.mouse => self.add(p),
                Ok(p) => {
                    // Keep it out of sight until its own mouse is shown.
                    let name = p.mouse.spec().name;
                    match store::save(&self.lib.new_path(&p.name), &p) {
                        Ok(()) => self.note(format!("Imported \"{}\". It is for the {name} and is listed when that mouse is shown.", p.name)),
                        Err(e) => self.fail(e),
                    }
                }
                Err(e) => self.fail(e),
            },
            Pick::Export if mouse != self.mouse => self.fail("Nothing was exported, because another mouse is shown now.".into()),
            Pick::Export => {
                let path = if path.extension().is_some() { path } else { path.with_extension("pr0") };
                match store::save(&path, &self.profile) {
                    Ok(()) => self.note(format!("Exported to {}", path.display())),
                    Err(e) => self.fail(e),
                }
            }
            Pick::Backup => self.send_to(mouse, Job::Backup(path)),
            Pick::Restore => match store::load_backup(&path) {
                Ok(b) if b.mouse != self.mouse => self.fail(format!("This backup is from a {}, not a {}", b.mouse.spec().name, self.mouse.spec().name)),
                Ok(b) => {
                    let text = match b.mouse {
                        Mouse::Rat6 => "Overwrite all four profiles on the mouse with this backup? DPI and precision aim go back to their usual buttons in profiles that were made with another program.",
                        _ => "Overwrite all four profiles on the mouse with this backup? Macros are not part of a backup.",
                    };
                    self.ask(text, Action::Send(b.mouse, Job::Restore(b)))
                }
                Err(e) => self.fail(e),
            },
        }
    }

    fn receive(&mut self) {
        while let Ok(m) = self.msgs.try_recv() {
            match m {
                Msg::Connected(m, c) => {
                    self.links[m as usize] = Link { connected: c, ..Default::default() };
                    if c {
                        self.send_to(m, Job::Refresh);
                    } else if m == self.mouse {
                        self.calibrating = None;
                        self.confirm = None;
                    }
                    // Follow whichever mouse is there, but do not leave one that is in use.
                    if !self.links[self.mouse as usize].connected {
                        if let Some(o) = Mouse::ALL.into_iter().find(|o| self.links[*o as usize].connected) {
                            self.show_mouse(o);
                        }
                    }
                }
                Msg::Progress(s) => self.busy = Some(s),
                Msg::Info(m, i) => {
                    let Link { connected, mut levels, .. } = self.links[m as usize];
                    for (seen, stored) in levels.0.iter_mut().zip(i.level) {
                        *seen = stored.or(*seen);
                    }
                    self.links[m as usize] = Link { connected, levels, asleep: false, lift: i.lift, angle: i.angle.unwrap_or(0), indicators: i.indicators.unwrap_or_default(), info: Some(i) };
                }
                Msg::Done(r) => {
                    self.busy = None;
                    self.popups = crate::notify::enabled();
                    match r {
                        Ok(s) if s.is_empty() => {}
                        Ok(s) => self.note(s),
                        Err(e) => {
                            self.calibrating = None;
                            self.fail(e);
                        }
                    }
                }
                Msg::Picked(m, k, p) => self.picked(m, k, p),
                Msg::Event(from, e) => match e {
                    Event::ProfileSwitched(s) => {
                        if let Some(m) = &mut self.links[from as usize].info {
                            m.active = s;
                        }
                    }
                    Event::MouseAsleep => self.links[from as usize].asleep = true,
                    Event::MouseAwake => {
                        self.links[from as usize].asleep = false;
                        self.send_to(from, Job::Refresh);
                    }
                    Event::DpiLevel { level, .. } => {
                        let link = &mut self.links[from as usize];
                        if let Some(m) = &link.info {
                            link.levels.seen(m.active, level);
                        }
                    }
                    _ if from != self.mouse => {}
                    Event::CalibrationSucceeded if self.calibrating.take().is_some() => self.send(Job::Lift(1)),
                    Event::CalibrationFailed if self.calibrating.take().is_some() => self.fail("Calibration failed. Try again, moving the mouse at a constant speed.".into()),
                    _ => {}
                },
            }
        }
    }

    fn header(&mut self, ui: &mut egui::Ui) {
        let mut fits = true;
        let (mut text, mut color, mut retry) = Default::default();
        ui.horizontal(|ui| {
            // With one mouse plugged in there is nothing to choose.
            if self.links.iter().filter(|l| l.connected).count() == 1 {
                ui.label(RichText::new(self.mouse.spec().name).size(20.0).strong().color(ACCENT));
            } else {
                let mut pick = self.mouse;
                ui.add_enabled_ui(self.busy.is_none() && self.calibrating.is_none(), |ui| {
                    for m in Mouse::ALL {
                        ui.selectable_value(&mut pick, m, RichText::new(m.spec().name).size(17.0).strong());
                    }
                });
                self.show_mouse(pick);
            }
            ui.add_space(16.0);
            for (t, n) in [(Tab::Programming, "Programming"), (Tab::Settings, "Settings"), (Tab::Lighting, "Lighting"), (Tab::Support, "Support")] {
                if t != Tab::Lighting || !self.mouse.spec().effects.is_empty() {
                    ui.selectable_value(&mut self.tab, t, RichText::new(n).size(15.0));
                }
            }
            (text, color) = self.mouse_status(ui);
            let link = &self.links[self.mouse as usize];
            retry = link.connected && link.info.is_none() && self.busy.is_none();
            // With several mice in a small window there is no room left on this line.
            let font = egui::TextStyle::Body.resolve(ui.style());
            let width = ui.painter().layout_no_wrap(text.clone(), font, color).size().x + if retry { 100.0 } else { 8.0 };
            fits = ui.available_width() >= width;
            if fits {
                self.status_text(ui, &text, color, retry);
            }
        });
        if !fits {
            ui.horizontal(|ui| self.status_text(ui, &text, color, retry));
        }
    }

    /// What the shown mouse is doing.
    fn mouse_status(&self, ui: &egui::Ui) -> (String, Color32) {
        let link = &self.links[self.mouse as usize];
        match (&link.info, link.connected) {
            (_, false) => (if self.mouse.spec().wireless { "Dongle not found" } else { "Mouse not found" }.to_string(), WARN),
            (_, true) if link.asleep => ("Mouse is asleep or switched off".into(), WARN),
            (Some(m), _) => (
                match link.levels.current(m.active, &m.dpi) {
                    Some((level, dpi)) => format!("Profile {}, {dpi} DPI (level {level})", m.active),
                    None if reports_dpi(self.mouse) => format!("Profile {}, DPI not known yet", m.active),
                    None => format!("Profile {} active", m.active),
                },
                ui.visuals().strong_text_color(),
            ),
            (None, _) if self.busy.is_some() => ("Reading mouse".into(), ui.visuals().text_color()),
            (None, _) => ("Mouse not answering".into(), WARN),
        }
    }

    fn status_text(&mut self, ui: &mut egui::Ui, text: &str, color: Color32, retry: bool) {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if retry && ui.button("Try again").clicked() {
                self.send(Job::Refresh);
            }
            let label = ui.colored_label(color, text);
            let link = &self.links[self.mouse as usize];
            if !link.asleep && link.info.as_ref().is_some_and(|m| link.levels.current(m.active, &m.dpi).is_none()) {
                label.on_hover_text(dpi_hint(self.mouse));
            }
        });
    }

    /// The profile and DPI level the mouse is using, which need not be the profile that is open.
    fn in_use(&self, ui: &mut egui::Ui) {
        let Some(m) = self.info() else { return };
        ui.heading("In use on the mouse");
        let i = usize::from(m.active).clamp(1, 4) - 1;
        let current = self.links[self.mouse as usize].levels.current(m.active, &m.dpi);
        ui.horizontal(|ui| {
            let name = &m.names[i];
            ui.label(format!("Profile {}: {}", m.active, if name.is_empty() { "(no name)" } else { name }));
            ui.add_space(12.0);
            ui.label("DPI levels");
            for (l, d) in m.dpi[i].iter().enumerate() {
                let on = current.as_ref().is_some_and(|c| usize::from(c.0) == l + 1);
                let text = RichText::new(format!(" {} ", dpi_text(*d)));
                ui.label(if on { text.strong().color(egui::Color32::WHITE).background_color(ui.visuals().selection.bg_fill) } else { text });
            }
        });
        match current {
            Some((level, dpi)) => ui.weak(format!("Now at level {level}, {dpi} DPI.")),
            None => ui.weak(dpi_hint(self.mouse)),
        };
        ui.add_space(12.0);
    }

    fn sidebar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.heading("Profiles");
        let mut open = None;
        egui::ScrollArea::vertical().max_height((ui.available_height() - 150.0).max(80.0)).show(ui, |ui| {
            ui.with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| {
                for (p, n) in &self.profiles {
                    let current = *p == self.path;
                    let name = if current { &self.profile.name } else { n };
                    if ui.selectable_label(current, if name.is_empty() { "(no name)" } else { name }).clicked() && !current {
                        open = Some(p.clone());
                    }
                }
            });
        });
        if let Some(p) = open {
            self.open(p);
        }
        ui.separator();
        ui.horizontal(|ui| {
            if ui.button("New").clicked() {
                self.add(Profile::new(self.mouse, "New profile"));
            }
            if ui.button("Duplicate").clicked() && self.save() {
                let mut p = self.profile.clone();
                p.name = format!("{} copy", p.name);
                self.add(p);
            }
        });
        ui.horizontal(|ui| {
            if ui.button("Import").on_hover_text("Open a .pr0 file from the Windows software").clicked() {
                self.pick(Pick::Import, ctx);
            }
            if ui.button("Export").clicked() {
                self.pick(Pick::Export, ctx);
            }
        });
        if ui.button("Delete").clicked() {
            self.ask(format!("Delete the profile \"{}\" from this computer?", self.profile.name), Action::DeleteProfile);
        }
    }

    fn slots(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new("Mouse memory").strong());
        let ready = self.ready();
        ui.columns(4, |cols| {
            for (i, ui) in cols.iter_mut().enumerate() {
                let slot = i as u8 + 1;
                let active = self.info().is_some_and(|m| m.active == slot);
                let name = self.info().map_or("", |m| m.names[i].as_str());
                let hidden = self.info().is_some_and(|m| m.hidden[i]);
                let title = RichText::new(format!("{slot}  {}", if name.is_empty() { "(no name)" } else { name }));
                ui.group(|ui| {
                    ui.set_min_width(ui.available_width());
                    let label = ui.add_enabled(ready, egui::Button::new(if active { title.strong() } else { title }).selected(active).truncate());
                    if label.on_hover_text(if active { "Active profile" } else { "Make this profile active" }).clicked() && !active {
                        self.send(Job::Select(slot));
                    }
                    ui.horizontal(|ui| {
                        ui.add_enabled_ui(ready, |ui| {
                            if ui.button(RichText::new("Apply").strong()).on_hover_text("Send the open profile to this slot").clicked() {
                                let job = Job::Apply(slot, Box::new(self.profile.clone()));
                                if hidden {
                                    self.ask(crate::HIDDEN, Action::Send(self.mouse, job));
                                } else if self.profile.loses_left_click() {
                                    self.ask("With this profile the left button will no longer click. Apply it anyway?", Action::Send(self.mouse, job));
                                } else {
                                    self.send(job);
                                }
                            }
                            if ui.button("Clear").on_hover_text("Reset this slot to default").clicked() {
                                let text = if hidden { crate::HIDDEN.into() } else { format!("Reset profile {slot} on the mouse to its default buttons and settings?") };
                                self.ask(text, Action::Send(self.mouse, Job::Clear(slot)));
                            }
                        });
                    });
                });
            }
        });
        ui.horizontal(|ui| {
            if let Some(b) = &self.busy {
                ui.spinner();
                ui.label(b);
            } else if self.status.1 {
                ui.colored_label(ui.visuals().error_fg_color, &self.status.0);
            } else {
                ui.label(&self.status.0);
            }
        });
    }

    fn programming(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Profile name");
            if ui.add(egui::TextEdit::singleline(&mut self.profile.name).char_limit(self.mouse.spec().max_name).desired_width(240.0)).changed() {
                self.changed();
            }
        });
        ui.separator();
        let height = ui.available_height();
        ui.columns(2, |c| {
            c[0].push_id("buttons", |ui| self.button_list(ui, height));
            c[1].push_id("library", |ui| self.library(ui, height));
        });
    }

    fn button_list(&mut self, ui: &mut egui::Ui, height: f32) {
        ui.label(RichText::new("1. Choose a button").strong());
        let mut remove = None;
        let width = ui.available_width() - 40.0;
        egui::ScrollArea::vertical().max_height(height - 30.0).show(ui, |ui| {
            egui::Grid::new("grid").num_columns(3).striped(true).min_col_width(60.0).max_col_width(width / 2.2).show(ui, |ui| {
                for (i, b) in self.mouse.buttons().iter().enumerate() {
                    if ui.selectable_label(self.button == i, b.name).clicked() {
                        self.button = i;
                    }
                    let feature = Feature::ALL.into_iter().find(|f| self.profile.settings.feature(*f) == Some(i));
                    if let Some(c) = self.profile.command_for(i) {
                        ui.add(egui::Label::new(RichText::new(&c.name).color(ACCENT).strong()).truncate()).on_hover_text(summary(c, self.mouse));
                        if ui.small_button("Remove").clicked() {
                            remove = Some(i);
                        }
                    } else {
                        ui.weak(feature.map_or("Default", Feature::label));
                        ui.label("");
                    }
                    ui.end_row();
                }
            });
        });
        if let Some(i) = remove {
            self.profile.assignments[i] = None;
            self.changed();
        }
    }

    fn library(&mut self, ui: &mut egui::Ui, height: f32) {
        ui.label(RichText::new(format!("2. Click a command for \"{}\"", self.mouse.buttons()[self.button].name)).strong());
        ui.horizontal_wrapped(|ui| {
            for (g, n) in [(Group::Shortcuts, "Shortcuts"), (Group::Keys, "Keys"), (Group::Mine, "My commands"), (Group::Profile, "In this profile"), (Group::Favourites, "Favourites")] {
                ui.selectable_value(&mut self.group, g, n);
            }
        });
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("Search").desired_width(180.0));
            if ui.button("New command").clicked() {
                self.editor = Some(Editor::new(Profile::new_command("", vec![]), true));
            }
        });
        let needle = self.search.to_lowercase();
        let presets = |g: &str| -> Vec<(Command, String)> {
            self.presets.iter().filter(|p| g.is_empty() || p.group == g).map(|p| (p.command.clone(), p.description.to_string())).collect()
        };
        let own = |p: &Profile| -> Vec<(Command, String)> { p.commands.iter().map(|c| (c.clone(), summary(c, self.mouse))).collect() };
        let mut list = match self.group {
            Group::Shortcuts => presets("Shortcuts"),
            Group::Keys => presets("Keys"),
            Group::Mine => own(&self.mine),
            Group::Profile => own(&self.profile),
            Group::Favourites => {
                let mut v = presets("");
                v.extend(own(&self.mine));
                v.retain(|c| self.favourites.contains(&c.0.id));
                v
            }
        };
        list.retain(|(c, d)| needle.is_empty() || c.name.to_lowercase().contains(&needle) || d.to_lowercase().contains(&needle));
        if list.is_empty() {
            ui.weak(match self.group {
                _ if !needle.is_empty() => "No command matches your search.",
                Group::Mine => "Commands you create appear here.",
                Group::Profile => "No commands assigned in this profile yet.",
                _ => "Use the star next to a command to add it here.",
            });
        }
        let editable = matches!(self.group, Group::Mine | Group::Profile);
        egui::ScrollArea::vertical().max_height((height - 100.0).max(60.0)).auto_shrink(false).show(ui, |ui| {
            for (c, description) in list {
                ui.horizontal(|ui| {
                    let star = self.favourites.contains(&c.id);
                    if self.group != Group::Profile && ui.selectable_label(star, if star { "★" } else { "☆" }).on_hover_text("Favourite").clicked() {
                        if star { self.favourites.retain(|f| *f != c.id) } else { self.favourites.push(c.id.clone()) }
                        if let Err(e) = self.lib.save_favourites(&self.favourites) {
                            self.fail(e);
                        }
                    }
                    if editable && ui.small_button("Delete").clicked() {
                        self.ask(format!("Delete the command \"{}\"?", c.name), Action::DeleteCommand(c.id.clone()));
                    }
                    if ui.small_button("Edit").on_hover_text(if editable { "Change this command" } else { "Make your own version" }).clicked() {
                        let mut copy = c.clone();
                        if !editable {
                            copy.id = ratnative::model::new_guid();
                        }
                        self.editor = Some(Editor::new(copy, !editable));
                    }
                    if ui.add(egui::Button::new(&c.name).truncate()).on_hover_text(&description).clicked() {
                        self.profile.assign_command(self.button, c);
                        self.changed();
                    }
                });
            }
        });
    }

    fn settings(&mut self, ui: &mut egui::Ui) {
        let before = self.profile.settings.clone();
        let spec = self.mouse.spec();
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            self.in_use(ui);
            ui.heading("The open profile");
            ui.weak("Sent to the mouse when you press Apply on a slot below.");
            egui::Grid::new("dpi").num_columns(2).spacing([16.0, 8.0]).show(ui, |ui| {
                let s = &mut self.profile.settings;
                for (i, d) in s.dpi.iter_mut().enumerate() {
                    dpi_row(ui, &format!("DPI level {}", i + 1), d, self.mouse, spec.dpi_max);
                }
                dpi_row(ui, "Precision aim DPI", &mut s.precision, self.mouse, spec.precision_max);
                ui.label("Polling rate");
                ui.horizontal(|ui| {
                    for r in spec.poll_rates {
                        let b = ui.selectable_value(&mut s.poll_rate, *r, format!("{r} Hz"));
                        if *r == 2000 {
                            b.on_hover_text("The Windows software offers this too, but sends the mouse no value for it. It may not work.");
                        }
                    }
                });
                ui.end_row();
                ui.label("Angle snapping");
                ui.checkbox(&mut s.angle_snap, "Straighten movement");
                ui.end_row();
                for f in Feature::ALL {
                    ui.label(format!("{} button", f.label()));
                    let now = self.profile.settings.feature(f);
                    let mut pick = now;
                    egui::ComboBox::from_id_salt(f.label()).width(200.0).selected_text(now.map_or("None", |i| spec.buttons[i].name)).show_ui(ui, |ui| {
                        ui.selectable_value(&mut pick, None, "None");
                        for (i, b) in spec.buttons.iter().enumerate() {
                            ui.selectable_value(&mut pick, Some(i), b.name);
                        }
                    });
                    if pick != now {
                        self.profile.assign_feature(f, pick);
                    }
                    ui.end_row();
                }
            });
            ui.add_space(12.0);
            ui.heading("Whole mouse");
            ui.weak("Shared by all four profiles. Changes are sent straight away.");
            let ready = self.ready();
            egui::Grid::new("common").num_columns(2).spacing([16.0, 8.0]).show(ui, |ui| {
                ui.label("Lift height");
                ui.add_enabled_ui(ready, |ui| {
                    ui.horizontal(|ui| {
                        for &(v, n) in spec.lift {
                            if ui.selectable_label(self.link().lift == v, n).clicked() && self.link().lift != v {
                                self.send(Job::Lift(v));
                            }
                        }
                        if spec.calibration && ui.button("Calibrate").clicked() {
                            self.calibrating = Some(Instant::now());
                            self.send(Job::Calibrate);
                        }
                    });
                });
                ui.end_row();
                if spec.angle {
                    ui.label("Sensor angle");
                    ui.add_enabled_ui(ready, |ui| {
                        ui.horizontal(|ui| {
                            ui.add(egui::Slider::new(&mut self.link().angle, -30..=30).suffix("°"));
                            let angle = self.link().angle;
                            if ui.add_enabled(self.info().and_then(|m| m.angle) != Some(angle), egui::Button::new("Set")).clicked() {
                                self.send(Job::Angle(angle));
                            }
                        });
                    });
                    ui.end_row();
                }
                if spec.indicators {
                    ui.label("Light brightness");
                    ui.add_enabled_ui(ready, |ui| {
                        ui.horizontal(|ui| {
                            let [dpi, profile] = &mut self.link().indicators;
                            ui.add(egui::Slider::new(dpi, 0..=255).text("DPI"));
                            ui.add(egui::Slider::new(profile, 0..=255).text("Profile"));
                            let now = self.link().indicators;
                            if ui.add_enabled(self.info().and_then(|m| m.indicators) != Some(now), egui::Button::new("Set")).clicked() {
                                self.send(Job::Indicators(now));
                            }
                        });
                    });
                    ui.end_row();
                }
            });
            ui.add_space(12.0);
            ui.heading("This computer");
            let mut on = self.popups;
            ui.add_enabled_ui(self.busy.is_none(), |ui| ui.checkbox(&mut on, "Show a pop-up when the profile or DPI changes"));
            ui.weak("Also when this window is closed. A small part of ratNative then starts at login. It listens to the mouse, and reads the name and DPI when you change profile.");
            if on != self.popups {
                self.popups = on;
                self.busy = Some("Working".into());
                self.note("");
                let (tx, ctx) = (self.msg_tx.clone(), ui.ctx().clone());
                std::thread::spawn(move || {
                    let r = if on { crate::notify::enable() } else { crate::notify::disable() };
                    let _ = tx.send(Msg::Done(r.map(|()| if on { "Pop-ups are on" } else { "Pop-ups are off" }.into())));
                    ctx.request_repaint();
                });
            }
        });
        if self.profile.settings != before {
            self.changed();
        }
    }

    fn lighting(&mut self, ui: &mut egui::Ui) {
        let before = self.profile.settings.lighting.clone();
        let l = &mut self.profile.settings.lighting;
        ui.heading("Lighting");
        ui.weak("Part of this profile. Sent to the mouse when you press Apply on a slot below.");
        egui::Grid::new("light").num_columns(2).spacing([16.0, 10.0]).show(ui, |ui| {
            ui.label("Effect");
            ui.horizontal(|ui| {
                for e in self.mouse.spec().effects {
                    ui.selectable_value(&mut l.effect, *e, e.label());
                }
            });
            ui.end_row();
            // As in the original, only the settings that the chosen effect uses are shown.
            if l.effect != Effect::Rainbow {
                for (z, name) in l.zones.iter_mut().zip(self.mouse.spec().zones) {
                    ui.label(format!("{name} colour"));
                    ui.horizontal(|ui| {
                        ui.color_edit_button_srgb(z);
                        for (v, n) in z.iter_mut().zip(["Red ", "Green ", "Blue "]) {
                            ui.add(egui::DragValue::new(v).prefix(n));
                        }
                    });
                    ui.end_row();
                }
            }
            if l.effect != Effect::Steady {
                ui.label("Time per round");
                let mut seconds = l.speed / 1000;
                if ui.add(egui::Slider::new(&mut seconds, 1..=60).suffix(" s")).changed() {
                    l.speed = seconds * 1000;
                }
                ui.end_row();
            }
            if l.effect == Effect::Rainbow {
                ui.label("Brightness");
                ui.add(egui::Slider::new(&mut l.brightness, 0..=255));
                ui.end_row();
            }
        });
        if *l != before {
            self.changed();
        }
    }

    fn support(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.heading("Firmware");
        match self.info() {
            Some(m) => {
                let text = |mouse: u16, dongle: Option<u8>| format!("mouse {}{}", self.mouse.firmware_name(mouse), dongle.map_or(String::new(), |d| format!(", dongle {d}")));
                let (mouse, dongle) = self.mouse.spec().firmware;
                ui.label(format!("Installed: {}", text(m.mouse_fw, m.dongle_fw)));
                if m.mouse_fw < mouse || m.dongle_fw < dongle {
                    ui.label(format!("The Windows software ships newer firmware ({}). Updating needs its Windows tool; this program does not flash firmware.", text(mouse, dongle)));
                }
            }
            None => {
                ui.label("Connect the mouse to see its firmware.");
            }
        }
        ui.add_space(12.0);
        ui.heading("Backup");
        ui.label(match self.mouse {
            Mouse::Rat6 => "Saves settings, button assignments and macros from all four slots.",
            _ => "Saves settings and button assignments from all four slots. Macro contents are not included.",
        });
        let ready = self.ready();
        ui.horizontal(|ui| {
            if ui.add_enabled(ready, egui::Button::new("Save backup")).clicked() {
                self.pick(Pick::Backup, ctx);
            }
            if ui.add_enabled(ready, egui::Button::new("Restore backup")).clicked() {
                self.pick(Pick::Restore, ctx);
            }
        });
        ui.add_space(12.0);
        ui.heading("Reset");
        ui.label("Clears all four slots and the settings of the whole mouse. Profiles on this computer are kept.");
        if ui.add_enabled(ready, egui::Button::new("Reset mouse")).clicked() {
            self.ask("Reset all four profiles on the mouse to their defaults?", Action::Send(self.mouse, Job::Reset));
        }
        ui.add_space(12.0);
        ui.heading("About");
        ui.label(format!("ratNative {}. Unofficial: not made or supported by Mad Catz.", env!("CARGO_PKG_VERSION")));
        ui.label("Written by Claude Opus, an AI model by Anthropic, after analysing the Windows software with REA.");
        ui.label("Directed and tested on real mice by VWSkogen. MIT licence.");
        ui.label(format!("Profiles are stored in {}", self.lib.dir.join("profiles").display()));
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        if let Some(c) = &self.confirm {
            let mut answer = None;
            let m = egui::Modal::new("confirm".into()).show(ctx, |ui| {
                ui.set_max_width(380.0);
                ui.label(&c.text);
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Continue").clicked() {
                        answer = Some(true);
                    }
                    if ui.button("Cancel").clicked() {
                        answer = Some(false);
                    }
                });
            });
            if m.should_close() {
                answer = Some(false);
            }
            if let Some(yes) = answer {
                let c = self.confirm.take().unwrap();
                if yes {
                    self.confirmed(c.action);
                }
            }
        }
        if let Some(t) = self.calibrating {
            egui::Modal::new("calibrating".into()).show(ctx, |ui| {
                ui.set_max_width(380.0);
                ui.heading("Calibrating");
                ui.label("Move the mouse at a constant speed over its surface until this closes.");
                ui.spinner();
            });
            ctx.request_repaint_after(Duration::from_millis(500));
            if t.elapsed() > Duration::from_secs(60) {
                self.calibrating = None;
                self.fail("The mouse did not report a calibration result.".into());
            }
        }
        if let Some(e) = &mut self.editor {
            match e.show(ctx, self.mouse) {
                editor::Outcome::Open => {}
                editor::Outcome::Cancel => self.editor = None,
                editor::Outcome::Save => {
                    let e = self.editor.take().unwrap();
                    let mut c = e.command;
                    // An edited preset becomes a command of its own, so assigning the preset again cannot undo the edit.
                    if self.presets.iter().any(|p| p.command.id == c.id) {
                        let old = std::mem::replace(&mut c.id, ratnative::model::new_guid());
                        self.profile.commands.iter_mut().filter(|o| o.id == old).for_each(|o| o.id = c.id.clone());
                        self.profile.assignments.iter_mut().flatten().filter(|a| **a == old).for_each(|a| *a = c.id.clone());
                    }
                    if let Some(o) = self.profile.commands.iter_mut().find(|o| o.id == c.id) {
                        *o = c.clone();
                    }
                    match self.mine.commands.iter_mut().find(|o| o.id == c.id) {
                        Some(o) => *o = c,
                        None if e.is_new => {
                            self.mine.commands.push(c);
                            self.group = Group::Mine;
                        }
                        None => {}
                    }
                    self.changed();
                }
            }
        }
    }

    fn confirmed(&mut self, a: Action) {
        match a {
            Action::Send(m, j) => self.send_to(m, j),
            Action::DeleteCommand(id) => {
                if self.group == Group::Mine {
                    self.mine.delete_command(&id);
                } else {
                    self.profile.delete_command(&id);
                }
                self.changed();
            }
            Action::DeleteProfile => {
                if !self.save() {
                    return; // "My commands" may have unsaved edits.
                }
                if let Err(e) = self.lib.delete(&self.path) {
                    return self.fail(e);
                }
                self.open_first();
            }
        }
    }
}

fn summary(c: &Command, mouse: Mouse) -> String {
    let v: Vec<_> = c.press.iter().filter(|a| a.value != 0).take(8).map(keys::name).collect();
    let kind = if c.kind(mouse) == Some(Kind::Macro) { "Macro: " } else { "" };
    format!("{kind}{}{}", v.join(" + "), if c.press.len() > 16 { " ..." } else { "" })
}

fn dpi_row(ui: &mut egui::Ui, label: &str, d: &mut Dpi, mouse: Mouse, max: u16) {
    ui.label(label);
    ui.horizontal(|ui| {
        ui.spacing_mut().slider_width = 170.0;
        let (min, step) = (mouse.spec().dpi_min, mouse.spec().dpi_step);
        let slider = |v| egui::Slider::new(v, min..=max).step_by(step.into());
        if d.linked {
            ui.add(slider(&mut d.x));
            d.y = d.x;
        } else {
            ui.add(slider(&mut d.x).text("X"));
            ui.add(slider(&mut d.y).text("Y"));
        }
        ui.checkbox(&mut d.linked, "Same X and Y");
    });
    ui.end_row();
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, _: &egui::Context, raw: &mut egui::RawInput) {
        if let Some(e) = &mut self.editor {
            e.capture(raw);
        }
    }

    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.receive();
        if ctx.input(|i| i.viewport().close_requested()) && self.busy.is_some() && self.info().is_some() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.busy = Some("Finishing work on the mouse. Close the window again when it is done".into());
        }
        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            ui.add_space(4.0);
            self.header(ui);
            ui.add_space(4.0);
        });
        egui::TopBottomPanel::bottom("slots").show(ctx, |ui| {
            ui.add_space(4.0);
            self.slots(ui);
            ui.add_space(4.0);
        });
        egui::SidePanel::left("profiles").default_width(190.0).show(ctx, |ui| self.sidebar(ui, ctx));
        egui::CentralPanel::default().show(ctx, |ui| match self.tab {
            Tab::Programming => self.programming(ui),
            Tab::Settings => self.settings(ui),
            Tab::Lighting => self.lighting(ui),
            Tab::Support => self.support(ui, ctx),
        });
        self.dialogs(ctx);
        if let Some(t) = self.dirty {
            if t.elapsed() > Duration::from_millis(600) {
                self.save();
            } else {
                ctx.request_repaint_after(Duration::from_millis(650));
            }
        }
        #[cfg(feature = "screenshot")]
        self.screenshots(ctx);
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.save();
    }
}

/// Development aid: saves a picture of each page to $RATNATIVE_SHOTS, then quits.
#[cfg(feature = "screenshot")]
impl App {
    fn screenshots(&mut self, ctx: &egui::Context) {
        ctx.request_repaint_after(Duration::from_millis(50));
        if let (0, Ok(id)) = (self.shot, std::env::var("RATNATIVE_SHOW")) {
            if let Some(m) = Mouse::ALL.into_iter().find(|m| m.spec().id == id) {
                self.show_mouse(m);
            }
        }
        if self.shot == 0 && self.info().is_none() && std::env::var_os("RATNATIVE_SHOW").is_none() && ctx.input(|i| i.time) < 15.0 {
            return;
        }
        let page = self.shot / 20;
        match page {
            0 => self.tab = Tab::Programming,
            1 => self.tab = Tab::Settings,
            2 => self.tab = Tab::Support,
            3 if !self.mouse.spec().effects.is_empty() => self.tab = Tab::Lighting,
            _ => {
                if self.editor.is_none() {
                    let mut c = ratnative::store::preset("Copy").unwrap();
                    c.press[1].time = 120;
                    c.release = c.press[..1].to_vec();
                    self.editor = Some(Editor::new(c, true));
                }
            }
        }
        if self.shot % 20 == 10 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
        }
        let image = ctx.input(|i| i.events.iter().find_map(|e| if let egui::Event::Screenshot { image, .. } = e { Some(image.clone()) } else { None }));
        if let (Some(i), Some(dir)) = (image, std::env::var_os("RATNATIVE_SHOTS")) {
            let mut o = format!("P6 {} {} 255\n", i.size[0], i.size[1]).into_bytes();
            o.extend(i.pixels.iter().flat_map(|p| [p.r(), p.g(), p.b()]));
            let _ = std::fs::write(PathBuf::from(dir).join(format!("page{page}.ppm")), o);
        }
        self.shot += 1;
        if self.shot > 98 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STORED: [[(u32, u32); 4]; 4] = [[(800, 800), (1600, 1600), (3200, 3000), (16000, 16000)]; 4];

    #[test]
    fn dpi_level_is_kept_for_each_slot() {
        let mut l = Levels::default();
        assert_eq!(l.current(1, &STORED), None);
        l.seen(1, 2);
        l.seen(2, 3);
        assert_eq!(l.current(1, &STORED), Some((2, "1600".into())));
        assert_eq!(l.current(2, &STORED), Some((3, "3200x3000".into())));
        assert_eq!(l.current(3, &STORED), None);
        for wrong in [0, 5, 255] {
            l.seen(1, wrong);
            assert_eq!(l.current(1, &STORED), None);
            l.seen(wrong, 1);
            assert_eq!(l.current(wrong, &STORED), None);
        }
    }

    #[test]
    fn writing_a_slot_forgets_its_level() {
        let mut l = Levels::default();
        (1..=4).for_each(|s| l.seen(s, 1));
        l.forget(&Job::Select(1));
        l.forget(&Job::Clear(2));
        l.forget(&Job::Apply(3, Box::new(Profile::new(Mouse::Dws, "x"))));
        assert_eq!([1, 2, 3, 4].map(|s| l.current(s, &STORED).is_some()), [true, false, false, true]);
        l.forget(&Job::Reset);
        assert_eq!(l.current(1, &STORED), None);
    }
}
