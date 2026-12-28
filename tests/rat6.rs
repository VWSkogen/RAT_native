//! The protocol of the R.A.T. 6 against a simulated mouse, which answers the way a real one does,
//! including the leftovers of earlier answers behind the bytes that count.
use ratnative::device::{Device, Error};
use ratnative::hid::{parse_event, Event, Transport};
use ratnative::model::*;
use ratnative::rat6::{Slot, MAX_ACTIONS};
use ratnative::settings::{Dpi, Effect, Feature};
use ratnative::store;
use std::collections::{HashMap, VecDeque};
use std::io;

#[derive(Clone, PartialEq, Debug)]
struct Memory {
    name: Vec<u8>,
    id: Vec<u8>,
    time: Vec<u8>,
    buttons: [u8; 11],
    latched: [u8; 11],
    /// 1 DPI cycle, 2 up, 3 down, 4 precision aim. The mouse has no way to read this.
    features: [u8; 11],
    command_names: HashMap<u8, Vec<u8>>,
    command_ids: HashMap<u8, Vec<u8>>,
    flags: HashMap<(u8, u8), u8>,
    actions: HashMap<(u8, u8, u8), Vec<u8>>,
    settings: HashMap<u8, Vec<u8>>,
}
impl Memory {
    fn cleared() -> Self {
        Memory { name: vec![0; 58], id: vec![0; 16], time: vec![0; 8], buttons: [0; 11], latched: [0; 11], features: [0; 11], command_names: HashMap::new(), command_ids: HashMap::new(), flags: HashMap::new(), actions: HashMap::new(), settings: HashMap::new() }
    }
    /// As read from the untouched slots of a real mouse.
    fn factory(slot: usize) -> Self {
        let mut m = Self::cleared();
        (m.features[6], m.features[5], m.features[4]) = (3, 2, 4);
        let colour = [[255, 0, 0], [255, 0, 0], [0, 0, 255], [255, 0, 255]][slot];
        let effect = if slot == 0 { vec![1, 0x0F, 0xA0, 0] } else { vec![0; 4] };
        let dpi = [16u8, 32, 64, 164].iter().flat_map(|d| [0, *d, 0, *d, 1]).collect();
        m.settings = [(0x17, vec![0]), (0x19, colour.repeat(3)), (0x1B, vec![1]), (0xFE, effect), (0x16, vec![3, 0xE8]), (0x0F, vec![0, 8, 0, 8]), (0x12, dpi)].into();
        m
    }
    /// A made-up profile with one command, stored the way the Windows program does it.
    fn windows() -> Self {
        let mut m = Self::factory(0);
        m.name = utf16("Office");
        m.id = vec![0x11; 16];
        m.time = vec![1, 2, 3, 4, 5, 6, 7, 8];
        m.buttons = [0xFF; 11];
        m.buttons[4] = 0;
        m.features = [0, 0, 0, 1, 0, 2, 3, 0, 0, 0, 0];
        m.command_names.insert(0, utf16("Quick save"));
        m.command_ids.insert(0, vec![0x22; 16]);
        m.flags = [((0, 0), 1), ((0, 1), 1), ((0, 2), 1)].into();
        m.actions.insert((0, 0, 0), vec![1, 0, 7, 0, 0x3F, 1, 0, 0]);
        m.actions.insert((0, 2, 0), vec![1, 0, 7, 0, 0x3F, 0, 0, 0]);
        m
    }
}
fn utf16(s: &str) -> Vec<u8> {
    let mut b: Vec<u8> = s.encode_utf16().flat_map(u16::to_le_bytes).collect();
    b.resize(58, 0);
    b
}

struct Sim {
    slots: Vec<Memory>,
    /// What survives unplugging.
    saved: Vec<Memory>,
    open: Option<(usize, bool)>,
    selected: u8,
    common: HashMap<u8, Vec<u8>>,
    answers: VecDeque<Vec<u8>>,
    last: Vec<u8>,
    writes: usize,
    /// Lose this many button assignments.
    lose: usize,
    /// Withhold this many answers.
    mute: usize,
    gone: bool,
}

fn sim() -> Device<Sim> {
    let mut slots: Vec<Memory> = (0..4).map(Memory::factory).collect();
    slots[0] = Memory::windows();
    let common = [(0xEF, vec![5]), (0x0C, vec![255, 255]), (0x15, vec![1, 0x17]), (0x1C, vec![0x90, 255, 255].repeat(3)), (4, vec![3])].into();
    Device::new(Sim { saved: slots.clone(), slots, open: None, selected: 0, common, answers: VecDeque::new(), last: vec![0xEE; 64], writes: 0, lose: 0, mute: 0, gone: false }, Mouse::Rat6)
}

impl Sim {
    fn answer(&mut self, question: &[u8], data: &[u8]) {
        if self.mute > 0 {
            self.mute -= 1;
            return;
        }
        let a = [&[0xFF, 1, 3], question, data].concat();
        self.last[..a.len()].copy_from_slice(&a);
        self.answers.push_back(vec![0xFF, 0x0A, 1]); // something unrelated, such as a DPI change
        self.answers.push_back(self.last.clone());
    }
    fn profile(&mut self, op: u8, a: &[u8]) {
        if op == 0 {
            assert!(self.open.is_none(), "opened twice");
            assert!(a[0] < 4 && a[1] <= 1);
            self.open = Some((a[0] as usize, a[1] == 0));
            return;
        }
        let (slot, write) = self.open.expect("no slot is open");
        if op == 20 {
            self.open = None;
            return;
        }
        let m = &mut self.slots[slot];
        let get = |r: Option<&Vec<u8>>, n: usize| r.cloned().unwrap_or(vec![0; n]);
        if let Some((question, data)) = match op {
            2 => Some((3, get(m.actions.get(&(a[0], a[1], a[2])), 8))),
            5 => Some((1, get(m.command_ids.get(&a[0]), 16))),
            7 => Some((1, get(m.command_names.get(&a[0]), 58))),
            10 => Some((0, m.time.clone())),
            12 => Some((0, m.id.clone())),
            14 => Some((0, m.name.clone())),
            16 => Some((1, vec![m.buttons[a[0] as usize]])),
            19 => Some((1, vec![m.latched[a[0] as usize]])),
            22 => Some((2, vec![m.flags.get(&(a[0], a[1])).copied().unwrap_or(0)])),
            _ => None,
        } {
            return self.answer(&[&[op], &a[..question]].concat(), &data);
        }
        assert!(write, "written while open for reading");
        self.writes += 1;
        match op {
            1 => {
                assert!(a[1] < 3 && (a[2] as usize) < MAX_ACTIONS);
                m.actions.insert((a[0], a[1], a[2]), a[3..11].to_vec());
            }
            4 => drop(m.command_ids.insert(a[0], a[1..17].to_vec())),
            6 => drop(m.command_names.insert(a[0], a[1..59].to_vec())),
            9 => m.time = a[..8].to_vec(),
            11 => m.id = a[..16].to_vec(),
            13 => m.name = a[..58].to_vec(),
            15 if self.lose > 0 => self.lose -= 1,
            15 => m.buttons[a[0] as usize] = a[1],
            17 => *m = Memory { settings: m.settings.clone(), features: m.features, ..Memory::cleared() },
            18 => m.latched[a[0] as usize] = a[1],
            21 => drop(m.flags.insert((a[0], a[1]), a[2])),
            _ => panic!("unexpected operation {op}"),
        }
    }
}

impl Transport for Sim {
    fn sleep(&mut self, _: u64) {}
    fn set_feature(&mut self, r: &[u8]) -> io::Result<()> {
        if self.gone {
            return Err(io::Error::other("gone"));
        }
        assert!(r.len() <= 64, "larger than the report");
        let mut full = r.to_vec();
        full.resize(80, 0);
        let slot = self.open.map_or(self.selected as usize, |o| o.0);
        match [full[0], full[1]] {
            [1, 1] => {
                assert!(self.open.is_none(), "saved while a slot was open");
                self.saved = self.slots.clone();
            }
            [1, 3] => self.profile(full[2], &full[3..]),
            [1, 6] => {
                assert!(full[2] == 1 && full[4] == 0 && full[5] <= 4 && self.open.unwrap().1);
                self.slots[slot].features[full[3] as usize] = full[5];
            }
            // In particular 01 04, which starts a firmware update.
            [1, x] => panic!("unexpected command {x}"),
            [0x0D, s] => self.selected = s,
            [id @ (0x0C | 0xEF | 0x1C | 4), _] => drop(self.common.insert(id, r[1..].to_vec())),
            [id, _] => {
                assert!(self.open.is_some_and(|o| o.1), "setting {id} without an open slot");
                assert_eq!(r.len() - 1, self.slots[slot].settings[&id].len());
                self.slots[slot].settings.insert(id, r[1..].to_vec());
            }
        }
        Ok(())
    }
    fn get_feature(&mut self, id: u8) -> io::Result<Vec<u8>> {
        if self.gone {
            return Err(io::Error::other("gone"));
        }
        let slot = self.open.map_or(self.selected as usize, |o| o.0);
        let data = match id {
            0x0D => vec![self.selected],
            _ => self.common.get(&id).or(self.slots[slot].settings.get(&id)).unwrap_or_else(|| panic!("unexpected report {id}")).clone(),
        };
        let mut r = [&[id], &data[..]].concat();
        r.resize(r.len().max(24), 0xEE);
        Ok(r)
    }
    fn read_input(&mut self, _: i32) -> io::Result<Option<Vec<u8>>> {
        Ok(self.answers.pop_front())
    }
}

fn command(name: &str, press: Vec<Action>, repeat: Vec<Action>, release: Vec<Action>) -> Command {
    Command { id: new_guid(), name: name.into(), playback: false, press, repeat, release, extra: vec![] }
}

#[test]
fn reading_changes_nothing_and_is_repeatable() {
    let mut d = sim();
    let before = d.io.slots.clone();
    let a = d.backup(|_| {}).unwrap();
    assert_eq!(a, d.backup(|_| {}).unwrap());
    assert!(a.is_complete());
    assert_eq!(a.common, [5, 255, 255]);
    let i = d.slot_info(1).unwrap();
    assert_eq!((i.name.as_str(), i.dpi[3], i.lift, i.angle), ("Office", (8200, 8200), 5, None));
    assert_eq!((d.mouse_firmware().unwrap(), d.dongle_firmware().unwrap(), d.selected_slot().unwrap()), (0x0117, None, 1));
    assert_eq!(Mouse::Rat6.firmware_name(0x0117), "1.17");
    assert_eq!((d.io.slots, d.io.open, d.io.writes), (before, None, 0));
}

#[test]
fn untouched_slots_read_as_factory_slots() {
    let mut d = sim();
    let b = d.backup(|_| {}).unwrap();
    for s in 2..=4 {
        assert_eq!(b.slots[s as usize - 1], Slot::factory(s).to_bytes(), "slot {s}");
    }
}

#[test]
fn applying_writes_everything_to_one_slot() {
    let mut d = sim();
    let before = d.io.slots.clone();
    let mut p = Profile::new(Mouse::Rat6, "Tést");
    let mut c = command("Copy", vec![Action::key(224, true, 0), Action::key(6, true, 300)], vec![], vec![]);
    p.assign_command(2, c.clone());
    c.id = new_guid();
    c.playback = true;
    p.assign_command(4, c); // replaces precision aim
    p.assign_feature(Feature::DpiCycle, Some(3));
    p.settings.dpi[0] = Dpi { x: 400, y: 450, linked: false };
    p.settings.angle_snap = true;
    let l = &mut p.settings.lighting;
    (l.effect, l.brightness, l.speed, l.zones) = (Effect::Rainbow, 77, 5000, [[1, 2, 3], [4, 5, 6], [7, 8, 9]]);
    d.apply(4, &p, |_| {}).unwrap();

    let m = &d.io.slots[3];
    assert_eq!(m.name, utf16("Tést"));
    assert_eq!(m.buttons, [255, 255, 0, 255, 1, 255, 255, 255, 255, 255, 255]);
    assert_eq!(m.features, [0, 0, 0, 1, 0, 2, 3, 0, 0, 0, 0]);
    let press = [vec![1, 0, 7, 0, 224, 1, 0, 0], vec![1, 0, 7, 0, 6, 1, 1, 44]];
    let release = [vec![1, 0, 7, 0, 6, 0, 0, 0], vec![1, 0, 7, 0, 224, 0, 0, 0]];
    let block = |c, kind| (0..16).map_while(|i| m.actions.get(&(c, kind, i)).cloned()).collect::<Vec<_>>();
    // Keys that the command leaves pressed are let go of when the button is, in reverse order.
    assert_eq!((block(0, 0), block(0, 1), block(0, 2)), (press.to_vec(), vec![], release.to_vec()));
    // A loop plays again for as long as the button is held.
    assert_eq!((block(1, 0), block(1, 1), block(1, 2)), (press.to_vec(), press.to_vec(), release.to_vec()));
    assert!(m.flags.values().all(|f| *f == 1) && m.flags.len() == 6);
    assert_eq!(m.settings[&0x12][..5], [0, 8, 0, 9, 0]);
    assert_eq!(m.settings[&0xFE], [3, 77, 0x13, 0x88]);
    assert_eq!(m.settings[&0x19], [1, 2, 3, 4, 5, 6, 7, 8, 9]);
    assert_eq!(m.settings[&0x17], [1]);
    // The rest is as it was, and the mouse was told to keep it.
    assert_eq!(d.io.slots[..3], before[..3]);
    assert_eq!((&d.io.saved, d.io.open, d.io.selected), (&d.io.slots, None, 3));
}

#[test]
fn every_preset_fits() {
    let mut d = sim();
    for preset in store::presets() {
        let mut p = Profile::new(Mouse::Rat6, "x");
        let c = preset.command.clone();
        let known = c.kind(Mouse::Rat6).is_some();
        p.assign_command(3, c);
        d.apply(4, &p, |_| {}).unwrap();
        // Whatever goes down comes up again.
        let m = &d.io.slots[3];
        let mut held = vec![];
        for kind in 0..3 {
            for a in (0..16).map_while(|i| m.actions.get(&(0, kind, i))).filter(|a| a[1..3] != [0, 1]) {
                held.retain(|h| *h != a[..5]);
                if a[5] != 0 {
                    held.push(a[..5].to_vec());
                }
            }
        }
        assert!(held.is_empty() && known == (m.buttons[3] == 0), "{}", preset.command.name);
    }
}

#[test]
fn commands_that_are_too_long_are_refused_before_writing() {
    let mut d = sim();
    let mut p = Profile::new(Mouse::Rat6, "x");
    let keys = |n: u16| (0..n).flat_map(|i| [Action::key(4 + i, true, 0), Action::key(4 + i, false, 0)]).collect::<Vec<_>>();
    p.assign_command(3, command("Fits", keys(8), vec![], vec![]));
    d.apply(4, &p, |_| {}).unwrap();
    let writes = d.io.writes;
    p.assign_command(3, command("Long", keys(9), vec![], vec![]));
    let e = d.apply(4, &p, |_| {}).unwrap_err().to_string();
    assert!(e.contains("Long") && e.contains("16"), "{e}");
    assert_eq!(d.io.writes, writes);
}

#[test]
fn lost_writes_are_repeated_or_reported() {
    let p = Profile::new(Mouse::Rat6, "x");
    let mut d = sim();
    d.io.lose = 1;
    d.apply(3, &p, |_| {}).unwrap();
    assert_eq!(d.io.slots[2].buttons, [255; 11]);
    let mut d = sim();
    d.io.lose = 1000;
    assert!(matches!(d.apply(3, &p, |_| {}), Err(Error::Differs("buttons"))));
    assert_eq!(d.io.open, None);
}

#[test]
fn missing_answers() {
    let mut d = sim();
    d.io.mute = 2;
    assert_eq!(d.profile_name(1).unwrap(), "Office");
    d.io.mute = 3;
    assert!(matches!(d.profile_name(1), Err(Error::NoReply(_))));
    assert_eq!(d.io.open, None, "a slot must not stay open");
    d.io.gone = true;
    assert!(matches!(d.backup(|_| {}), Err(Error::Io(_))));
}

#[test]
fn backups_bring_back_everything_that_can_be_read() {
    let mut d = sim();
    let mut p = Profile::new(Mouse::Rat6, "Mine");
    p.assign_feature(Feature::PrecisionAim, Some(1));
    p.assign_command(8, command("A", vec![Action::key(4, true, 0)], vec![], vec![]));
    d.apply(2, &p, |_| {}).unwrap();
    let before = d.io.slots.clone();
    let b = d.backup(|_| {}).unwrap();
    let b = store::parse_backup(&store::backup_text(&b)).unwrap();
    d.factory_reset(|_| {}).unwrap();
    d.set_indicators([1, 2]).unwrap();
    d.restore(&b, |_| {}).unwrap();
    assert_eq!(d.backup(|_| {}).unwrap(), b);
    // The buttons for DPI and precision aim too, if this program wrote the profile. If not, the usual ones.
    assert_eq!(d.io.slots[1..], before[1..]);
    assert_eq!(d.io.slots[0].features, [0, 0, 0, 0, 0, 2, 3, 0, 0, 0, 0]);
    assert_eq!(d.io.saved, d.io.slots);
}

#[test]
fn damaged_backups_are_refused() {
    let mut d = sim();
    let good = d.backup(|_| {}).unwrap();
    let text = store::backup_text(&good);
    assert_eq!(store::parse_backup(&text).unwrap(), good);
    // Even without the line that names the mouse.
    assert_eq!(store::parse_backup(text.split_once('\n').unwrap().1).unwrap(), good);
    let writes = d.io.writes;
    let slot = &good.slots[0];
    for len in 0..slot.len() {
        assert!(Slot::from_bytes(&slot[..len]).is_none_or(|s| s.to_bytes() == slot[..len]), "{len}");
    }
    for i in 0..slot.len() {
        let mut s = slot.clone();
        s[i] ^= 0xFF;
        assert!(Slot::from_bytes(&s).is_none_or(|p| p.to_bytes() == s), "{i}");
    }
    let mut b = good.clone();
    b.slots[3].truncate(50);
    assert!(d.restore(&b, |_| {}).is_err());
    b = good.clone();
    b.common.clear();
    assert!(d.restore(&b, |_| {}).is_err());
    b = good;
    b.mouse = Mouse::Rat6Plus;
    assert!(d.restore(&b, |_| {}).is_err());
    assert_eq!(d.io.writes, writes);
}

#[test]
fn hidden_buttons_are_only_those_of_other_programs() {
    let mut d = sim();
    assert_eq!([1, 2, 3, 4].map(|s| d.has_hidden_buttons(s).unwrap()), [true, false, false, false]);
    d.apply(4, &Profile::new(Mouse::Rat6, "x"), |_| {}).unwrap();
    assert!(!d.has_hidden_buttons(4).unwrap());
    d.clear(1).unwrap();
    assert!(!d.has_hidden_buttons(1).unwrap());
}

#[test]
fn clearing_and_factory_reset() {
    let mut d = sim();
    d.apply(4, &Profile::new(Mouse::Rat6, "x"), |_| {}).unwrap();
    d.clear(4).unwrap();
    assert_eq!(d.io.slots[3], Memory::factory(3));
    d.set_lift_height(9).unwrap();
    d.set_indicators([3, 4]).unwrap();
    d.factory_reset(|_| {}).unwrap();
    assert_eq!(d.io.slots, (0..4).map(Memory::factory).collect::<Vec<_>>());
    assert_eq!((d.slot_info(1).unwrap().lift, d.indicators().unwrap(), d.io.selected), (5, Some([255, 255]), 0));
}

#[test]
fn settings_of_the_whole_mouse() {
    let mut d = sim();
    let before = d.io.slots.clone();
    d.set_indicators([10, 20]).unwrap();
    d.set_lift_height(10).unwrap();
    assert_eq!((d.indicators().unwrap(), d.slot_info(2).unwrap().lift), (Some([10, 20]), 10));
    for v in [0, 11] {
        assert!(matches!(d.set_lift_height(v), Err(Error::Invalid(_))));
    }
    assert!(matches!(d.set_angle(0), Err(Error::Invalid(_))));
    assert!(matches!(d.start_calibration(), Err(Error::Invalid(_))));
    assert_eq!(d.io.slots, before);
}

#[test]
fn slot_changes_on_the_mouse_are_noticed() {
    assert_eq!(parse_event(&[0xFF, 0x0D, 2, 0], Mouse::Rat6), Some(Event::ProfileSwitched(3)));
    for other in [&[0xFF, 0x0D, 4][..], &[0xFF, 1, 3, 14], &[0xFF, 0x0D], &[]] {
        assert_eq!(parse_event(other, Mouse::Rat6), None);
    }
}

#[test]
fn profile_files_keep_their_mouse() {
    let mut p = Profile::new(Mouse::Rat6, "Mine");
    p.settings.lighting.effect = Effect::Heartbeat;
    let path = std::env::temp_dir().join(format!("ratnative-rat6-{}.pr0", std::process::id()));
    store::save(&path, &p).unwrap();
    let q = store::load(&path);
    std::fs::remove_file(&path).unwrap();
    let _ = std::fs::remove_file(path.with_extension("xml"));
    let q = q.unwrap();
    assert_eq!((q.mouse, &q.name, q.settings.lighting.effect), (Mouse::Rat6, &p.name, Effect::Heartbeat));
    assert_eq!(q.settings.feature(Feature::PrecisionAim), Some(4));
}
