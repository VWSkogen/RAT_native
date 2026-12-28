//! The command and macro editor.
use eframe::egui::{self, Event, Key, RichText};
use ratnative::keys::{self, KEYS, MEDIA, MOUSE};
use ratnative::model::{Action, Command, Kind, Mouse, MAX_ACTIONS};
use std::time::Instant;

pub enum Outcome {
    Open,
    Save,
    Cancel,
}

struct Recording {
    block: usize,
    last: Option<Instant>,
    down: Vec<u16>,
}

pub struct Editor {
    pub command: Command,
    pub is_new: bool,
    advanced: bool,
    delays: bool,
    recording: Option<Recording>,
    add: Option<Action>,
}

const BLOCKS: [(&str, &str); 3] = [("Press", "Runs when the button goes down"), ("While held", "Repeats while the button is held"), ("Release", "Runs when the button is let go")];

fn block(c: &mut Command, i: usize) -> &mut Vec<Action> {
    match i { 0 => &mut c.press, 1 => &mut c.repeat, _ => &mut c.release }
}

impl Editor {
    pub fn new(command: Command, is_new: bool) -> Self {
        let advanced = command.playback || !command.repeat.is_empty() || !command.release.is_empty() || command.press.iter().any(|a| a.time != 0);
        Self { command, is_new, advanced, delays: false, recording: None, add: None }
    }

    fn record(&mut self, usage: u16, down: bool) {
        let delays = self.delays && self.advanced;
        let Some(r) = &mut self.recording else { return };
        if down == r.down.contains(&usage) {
            return; // key repeat, or the release of a key pressed before recording
        }
        if down { r.down.push(usage) } else { r.down.retain(|u| *u != usage) }
        let time = match r.last {
            Some(t) if delays => t.elapsed().as_millis().min(60_000) as u16,
            _ => 0,
        };
        r.last = Some(Instant::now());
        let list = block(&mut self.command, r.block);
        if list.len() < MAX_ACTIONS {
            list.push(Action::key(usage, down, time));
        }
    }

    fn stop(&mut self) {
        if let Some(r) = self.recording.take() {
            for u in r.down.into_iter().rev() {
                block(&mut self.command, r.block).push(Action::key(u, false, 0));
            }
        }
    }

    /// Takes keyboard input before the window sees it, so Tab, Enter or Ctrl+C can be recorded.
    pub fn capture(&mut self, raw: &mut egui::RawInput) {
        if self.recording.is_none() {
            return;
        }
        if !raw.focused {
            return self.stop();
        }
        let m = raw.modifiers;
        for (u, down) in [(224, m.ctrl), (225, m.shift), (226, m.alt)] {
            if down {
                self.record(u, true);
            }
        }
        for e in std::mem::take(&mut raw.events) {
            match e {
                Event::Key { key, physical_key, pressed, .. } => {
                    if let Some(u) = usage(physical_key.unwrap_or(key)) {
                        self.record(u, pressed);
                    }
                }
                // The toolkit turns these shortcuts into clipboard events and hides the key press.
                Event::Copy => self.record(6, true),
                Event::Cut => self.record(27, true),
                Event::Paste(_) => self.record(25, true),
                Event::Text(_) | Event::Ime(_) => {}
                other => raw.events.push(other),
            }
        }
        for (u, down) in [(224, m.ctrl), (225, m.shift), (226, m.alt)] {
            if !down {
                self.record(u, false);
            }
        }
        raw.modifiers = Default::default();
    }

    pub fn show(&mut self, ctx: &egui::Context, mouse: Mouse) -> Outcome {
        let mut out = Outcome::Open;
        let cut_short = self.advanced && self.command.is_cut_short(mouse);
        let height = (ctx.screen_rect().height() - if cut_short { 310.0 } else { 260.0 }).max(140.0);
        egui::Modal::new("editor".into()).show(ctx, |ui| {
            ui.set_width((ctx.screen_rect().width() - 80.0).min(860.0));
            ui.heading(if self.is_new { "New command" } else { "Edit command" });
            ui.horizontal(|ui| {
                ui.label("Name");
                ui.add_enabled(self.recording.is_none(), egui::TextEdit::singleline(&mut self.command.name).char_limit(60));
                ui.checkbox(&mut self.advanced, "Advanced").on_hover_text("Delays, and separate actions for hold and release");
                if self.advanced {
                    ui.checkbox(&mut self.delays, "Record delays");
                    ui.checkbox(&mut self.command.playback, "Loop").on_hover_text("Repeat the press actions while the button is held");
                }
            });
            self.picker(ui);
            ui.separator();
            let shown = if self.advanced { 3 } else { 1 };
            ui.columns(shown, |cols| {
                for (i, ui) in cols.iter_mut().enumerate() {
                    ui.push_id(i, |ui| self.block(ui, i, height));
                }
            });
            ui.separator();
            if cut_short {
                let name = mouse.spec().name;
                let probably = if mouse == Mouse::Rat8 { "" } else { "probably " };
                ui.label(RichText::new(format!("The {name} {probably}skips the While held and Release steps of this command. To repeat the Press steps while the button is held, use Loop.")).color(super::WARN));
            }
            ui.horizontal(|ui| {
                let empty = self.command.press.is_empty();
                let named = !self.command.name.trim().is_empty();
                let save = ui.add_enabled(!empty && named, egui::Button::new(RichText::new("Save").strong()));
                if save.on_disabled_hover_text("Give the command a name and at least one press action").clicked() {
                    self.stop();
                    if !self.advanced {
                        self.command.playback = false;
                        self.command.repeat.clear();
                        self.command.release.clear();
                        self.command.press.iter_mut().for_each(|a| a.time = 0);
                    }
                    out = Outcome::Save;
                }
                if ui.button("Cancel").clicked() {
                    out = Outcome::Cancel;
                }
                if self.command.kind(Mouse::Dws) == Some(Kind::Keys) {
                    ui.weak("Sent as one key combination, held while the button is held.");
                }
                if self.command.kind(mouse) == Some(Kind::Button) {
                    ui.weak("Works as an ordinary mouse button, held while the button is held.");
                }
            });
        });
        out
    }

    /// Adds actions that cannot be recorded: mouse buttons, media keys, right-hand modifiers and so on.
    fn picker(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Add");
            let text = self.add.as_ref().map_or("Choose a key or action".into(), keys::name);
            egui::ComboBox::from_id_salt("add").width(200.0).height(320.0).selected_text(text).show_ui(ui, |ui| {
                let mouse = (1..=5).map(|i| (Action::mouse(i, true, 0), MOUSE[i as usize - 1])).chain([(Action::wheel(true, 0), "Scroll up"), (Action::wheel(false, 0), "Scroll down")]);
                let media = MEDIA.iter().map(|(u, n)| (Action::media(*u), *n));
                let keys = KEYS.iter().map(|(u, n)| (Action::key(*u, true, 0), *n));
                for (title, list) in [("Mouse", mouse.collect::<Vec<_>>()), ("Media", media.collect()), ("Keyboard", keys.collect())] {
                    ui.weak(title);
                    for (a, n) in list {
                        ui.selectable_value(&mut self.add, Some(a), n);
                    }
                }
            });
            ui.weak("then press Add in a list below");
        });
    }

    fn block(&mut self, ui: &mut egui::Ui, i: usize, height: f32) {
        ui.label(RichText::new(BLOCKS[i].0).strong()).on_hover_text(BLOCKS[i].1);
        let recording = self.recording.as_ref().is_some_and(|r| r.block == i);
        ui.horizontal(|ui| {
            if recording {
                if ui.button(RichText::new("Stop").color(super::ACCENT).strong()).clicked() {
                    self.stop();
                }
            } else if ui.button("Record").on_hover_text("Then type the keys").clicked() {
                self.stop();
                self.recording = Some(Recording { block: i, last: None, down: vec![] });
            }
            if let Some(a) = self.add.clone() {
                let list = block(&mut self.command, i);
                if ui.add_enabled(list.len() + 1 < MAX_ACTIONS, egui::Button::new("Add")).clicked() {
                    let up = keys::has_release(&a).then(|| Action { value: 0, ..a.clone() });
                    list.push(a);
                    list.extend(up);
                }
            }
            if ui.button("Clear").clicked() {
                self.recording = None;
                block(&mut self.command, i).clear();
            }
        });
        if recording {
            ui.weak("Recording. Type the keys now.");
        }
        let (advanced, mut remove, mut swap) = (self.advanced, None, None);
        let list = block(&mut self.command, i);
        let n = list.len();
        egui::ScrollArea::vertical().max_height(height - 60.0).auto_shrink([false, true]).show_rows(ui, ui.spacing().interact_size.y, n, |ui, rows| {
            for k in rows {
                ui.horizontal(|ui| {
                    if ui.small_button("×").on_hover_text("Remove").clicked() {
                        remove = Some(k);
                    }
                    if ui.add_enabled(k > 0, egui::Button::new("⬆").small()).on_hover_text("Move up").clicked() {
                        swap = Some(k);
                    }
                    if advanced {
                        ui.add(egui::DragValue::new(&mut list[k].time).suffix(" ms").range(0..=60_000)).on_hover_text("Delay before this action");
                    }
                    ui.label(keys::describe(&list[k]));
                });
            }
        });
        if let Some(k) = swap {
            list.swap(k, k - 1);
        }
        if let Some(k) = remove {
            list.remove(k);
        }
    }
}

fn usage(k: Key) -> Option<u16> {
    use Key::*;
    let (a, z, f1, n1) = (A as u16, Z as u16, F1 as u16, Num1 as u16);
    let c = k as u16;
    Some(match k {
        Num0 => 39,
        Enter => 40, Escape => 41, Backspace => 42, Tab => 43, Space => 44,
        Minus => 45, Equals | Plus => 46, OpenBracket | OpenCurlyBracket => 47, CloseBracket | CloseCurlyBracket => 48,
        Backslash | Pipe => 49, Semicolon | Colon => 51, Quote => 52, Backtick => 53, Comma => 54, Period => 55, Slash | Questionmark => 56,
        Insert => 73, Home => 74, PageUp => 75, Delete => 76, End => 77, PageDown => 78,
        ArrowRight => 79, ArrowLeft => 80, ArrowDown => 81, ArrowUp => 82,
        _ if (a..=z).contains(&c) => 4 + c - a,
        _ if (n1..n1 + 9).contains(&c) => 30 + c - n1,
        _ if (f1..f1 + 12).contains(&c) => 58 + c - f1,
        _ if (f1 + 12..f1 + 19).contains(&c) => 104 + c - f1 - 12,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(key: Key, pressed: bool) -> Event {
        Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers: Default::default() }
    }

    #[test]
    fn records_shortcuts_the_toolkit_hides() {
        let mut e = Editor::new(Command::default(), true);
        e.recording = Some(Recording { block: 0, last: None, down: vec![] });
        let mut send = |ctrl, events| {
            let mut raw = egui::RawInput { modifiers: egui::Modifiers { ctrl, ..Default::default() }, events, ..Default::default() };
            e.capture(&mut raw);
            assert!(raw.events.is_empty());
        };
        send(false, vec![key(Key::Enter, false)]); // released from before recording: ignored
        send(true, vec![Event::Copy]);
        send(true, vec![key(Key::C, false)]);
        send(false, vec![]);
        send(false, vec![key(Key::F13, true), key(Key::F13, true)]);
        e.stop();
        let got: Vec<_> = e.command.press.iter().map(|a| (a.usage, a.value)).collect();
        assert_eq!(got, [(224, 1), (6, 1), (6, 0), (224, 0), (104, 1), (104, 0)]);
    }

    #[test]
    fn key_codes() {
        for (k, name) in [(Key::A, "A"), (Key::Z, "Z"), (Key::Num1, "1"), (Key::Num9, "9"), (Key::Num0, "0"), (Key::F1, "F1"), (Key::F12, "F12"), (Key::F19, "F19"), (Key::ArrowUp, "Up"), (Key::Slash, "/")] {
            assert_eq!(keys::name(&Action::key(usage(k).unwrap(), true, 0)), name);
        }
    }
}
