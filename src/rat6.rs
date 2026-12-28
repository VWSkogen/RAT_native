//! The protocol of the R.A.T. 6 (not the 6+), which shows no memory. Report 1 carries commands that set or
//! ask for one thing of a slot at a time: its name, a command, one key press of a command, or what a button
//! does. Answers come as input reports. Every other setting has a feature report of its own, which reads and
//! writes the slot that is open, or the active slot if none is. Slots are numbered from 0 on the wire.
use crate::device::{Error, Result};
use crate::hid::Transport;
use crate::model::{self, Action, Mouse, Profile, Source};
use crate::settings::{Effect, Feature};
use std::collections::BTreeMap;

const COMMAND: u8 = 1;
const SAVE: [u8; 2] = [COMMAND, 1];
const PROFILE: [u8; 2] = [COMMAND, 3];
/// Followed by a button and the number of the feature that sits on it. There is no known way to read these.
const SET_FEATURE_BUTTON: [u8; 3] = [COMMAND, 6, 1];

// Operations on a profile.
const OPEN: u8 = 0;
const SET_ACTION: u8 = 1;
const GET_ACTION: u8 = 2;
const SET_COMMAND_ID: u8 = 4;
const GET_COMMAND_ID: u8 = 5;
const SET_COMMAND_NAME: u8 = 6;
const GET_COMMAND_NAME: u8 = 7;
const SET_TIME: u8 = 9;
const GET_TIME: u8 = 10;
const SET_ID: u8 = 11;
const GET_ID: u8 = 12;
const SET_NAME: u8 = 13;
const GET_NAME: u8 = 14;
const SET_BUTTON: u8 = 15;
const GET_BUTTON: u8 = 16;
const CLEAR: u8 = 17;
const SET_LATCH: u8 = 18;
const GET_LATCH: u8 = 19;
const CLOSE: u8 = 20;
const SET_BLOCK_FLAGS: u8 = 21;
const GET_BLOCK_FLAGS: u8 = 22;

// Feature reports.
const DPI_LEVEL: u8 = 0x04;
const INDICATORS: u8 = 0x0C;
const SELECTED: u8 = 0x0D;
const PRECISION: u8 = 0x0F;
const DPI: u8 = 0x12;
const FIRMWARE: u8 = 0x15;
const POLL: u8 = 0x16;
const SNAP: u8 = 0x17;
const COLOURS: u8 = 0x19;
const MULTIPLY: u8 = 0x1B;
const WHITE: u8 = 0x1C;
const LIFT: u8 = 0xEF;
const EFFECT: u8 = 0xFE;

/// The settings of a slot: report id and size, in the order the original writes them.
/// Some reports are declared larger, but the mouse fills the rest with leftovers.
const SETTINGS: [(u8, usize); 7] = [(SNAP, 1), (COLOURS, 9), (MULTIPLY, 1), (EFFECT, 4), (POLL, 2), (PRECISION, 4), (DPI, 20)];
const SETTINGS_LEN: usize = 41;

const BUTTONS: usize = 11;
const NAME_LEN: usize = 58;
/// Per press, hold and release.
pub const MAX_ACTIONS: usize = 16;
const NOTHING: u8 = 0xFF;
/// "Play the whole macro", the only kind the Windows program is known to write.
const WHOLE: u8 = 1;

type Features = [Option<u8>; 4];
/// Which button has which feature cannot be read back, so profiles written by this program carry it in their
/// id. The Windows program gives all its profiles one and the same id, and only looks whether there is one.
const ID_MARK: &[u8; 12] = b"ratNative 1 ";

/// Everything the mouse keeps for one slot, as far as it can be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slot {
    name: [u8; NAME_LEN],
    id: [u8; 16],
    /// When it was written, in the Windows program's way of counting.
    time: [u8; 8],
    /// The command on each button, or `NOTHING`.
    buttons: [u8; BUTTONS],
    latched: [u8; BUTTONS],
    commands: BTreeMap<u8, Stored>,
    /// Contents of the `SETTINGS` reports, one after the other.
    settings: [u8; SETTINGS_LEN],
}
#[derive(Debug, Clone, PartialEq, Eq)]
struct Stored {
    name: [u8; NAME_LEN],
    id: [u8; 16],
    /// Press, hold and release: flags and actions.
    blocks: [(u8, Vec<[u8; 8]>); 3],
}

fn padded<const N: usize>(b: &[u8]) -> [u8; N] {
    let mut out = [0; N];
    out[..b.len()].copy_from_slice(b);
    out
}
fn name_bytes(s: &str) -> [u8; NAME_LEN] {
    let bytes: Vec<u8> = model::utf16_prefix(s, NAME_LEN / 2).iter().flat_map(|u| u.to_le_bytes()).collect();
    padded(&bytes)
}
/// A GUID as Windows stores it: the first three groups have their bytes reversed.
fn guid_bytes(s: &str) -> [u8; 16] {
    let hex: Vec<u8> = s.bytes().filter_map(|c| (c as char).to_digit(16).map(|d| d as u8)).collect();
    let mut b = [0; 16];
    for (b, h) in b.iter_mut().zip(hex.chunks_exact(2)) {
        *b = h[0] << 4 | h[1];
    }
    b[..4].reverse();
    b[4..6].reverse();
    b[6..8].reverse();
    b
}
/// Only the bytes that mean something for the chosen effect.
fn tidy_effect(e: &mut [u8]) {
    match e[0] {
        0 => e[1..].fill(0),
        3 => {}
        _ => e[3] = 0,
    }
}

fn encode_actions(actions: &[Action]) -> Vec<[u8; 8]> {
    actions.iter().map(|a| {
        let source = match a.source { Source::Keyboard => 1, Source::Mouse => 2, Source::Consumer => 3 };
        let (p, u, t) = (a.page.to_be_bytes(), a.usage.to_be_bytes(), a.time.to_be_bytes());
        [source, p[0], p[1], u[0], u[1], a.value, t[0], t[1]]
    }).collect()
}

/// Lets go of everything that a command leaves pressed, when the button is released.
/// The other mice do this by themselves; this one plays exactly what it is given.
fn releases(c: &model::Command) -> Vec<Action> {
    let mut held: Vec<Action> = vec![];
    for a in c.press.iter().chain(&c.repeat).chain(&c.release).filter(|a| a.page != 1) {
        held.retain(|h| (h.source, h.page, h.usage) != (a.source, a.page, a.usage));
        if a.value != 0 {
            held.push(Action { value: 0, time: 0, ..a.clone() });
        }
    }
    held.reverse();
    held
}

impl Slot {
    /// An untouched slot. Each has its own colour.
    pub fn factory(slot: u8) -> Self {
        let mut p = Profile::new(Mouse::Rat6, "");
        let l = &mut p.settings.lighting;
        l.zones = [match slot { 1 | 2 => [255, 0, 0], 3 => [0, 0, 255], _ => [255, 0, 255] }; 3];
        l.effect = if slot == 1 { Effect::Breathing } else { Effect::Steady };
        Self { name: [0; NAME_LEN], id: [0; 16], time: [0; 8], buttons: [0; BUTTONS], latched: [0; BUTTONS], commands: BTreeMap::new(), settings: encode_settings(&p) }
    }

    pub fn from_profile(p: &Profile) -> Result<Self> {
        let mut s = Self::factory(1);
        s.name = name_bytes(&p.name);
        s.buttons = [NOTHING; BUTTONS];
        s.settings = encode_settings(p);
        let mut seen: Vec<&str> = vec![];
        for (i, b) in p.mouse.buttons().iter().enumerate() {
            let Some(c) = p.command_for(i).filter(|c| c.kind(p.mouse).is_some()) else { continue };
            let n = seen.iter().position(|id| *id == c.id).unwrap_or_else(|| {
                seen.push(&c.id);
                seen.len() - 1
            }) as u8;
            s.buttons[b.index as usize] = n;
            if s.commands.contains_key(&n) {
                continue;
            }
            let mut release = c.release.clone();
            release.extend(releases(c));
            // A loop repeats the press actions for as long as the button is held.
            let hold = if c.playback && c.repeat.is_empty() { &c.press } else { &c.repeat };
            let blocks = [&c.press, hold, &release].map(|a| (WHOLE, encode_actions(a)));
            if blocks.iter().any(|b| b.1.len() > MAX_ACTIONS) {
                return Err(Error::Invalid(format!("The command \"{}\" is too long. The R.A.T. 6 has room for {MAX_ACTIONS} actions each for press, hold and release.", c.name)));
            }
            s.commands.insert(n, Stored { name: name_bytes(&c.name), id: guid_bytes(&c.id), blocks });
        }
        let features = Feature::ALL.map(|f| p.settings.feature(f).map(|b| p.mouse.buttons()[b].index).filter(|b| s.buttons[*b as usize] == NOTHING));
        s.id[..12].copy_from_slice(ID_MARK);
        for (to, f) in s.id[12..].iter_mut().zip(features) {
            *to = f.unwrap_or(NOTHING);
        }
        // 100 ns steps since the year 1.
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        s.time = ((now.as_nanos() / 100) as u64 + 621_355_968_000_000_000).to_le_bytes();
        Ok(s)
    }

    pub fn name(&self) -> String {
        model::decode_name(&self.name)
    }
    pub fn dpi(&self) -> [(u32, u32); 4] {
        dpi_levels(&self.settings[SETTINGS_LEN - 20..])
    }
    fn blank(&self) -> bool {
        self.id == [0; 16]
    }

    /// The buttons that DPI and precision aim are on. `None` if this slot was written by another program.
    pub fn features(&self) -> Option<Features> {
        if self.blank() {
            return Some(usual_features());
        }
        let f: [u8; 4] = self.id.strip_prefix(ID_MARK)?.try_into().ok()?;
        f.iter().all(|b| *b == NOTHING || (*b as usize) < BUTTONS).then(|| f.map(|b| Some(b).filter(|b| *b != NOTHING)))
    }
    /// What to write for the features if it is not known what they were: their own buttons, except those with a command.
    fn assumed_features(&self) -> Features {
        self.features().unwrap_or_else(|| usual_features().map(|f| f.filter(|b| self.buttons[*b as usize] == NOTHING)))
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut o = vec![1]; // version of this layout
        for part in [&self.name[..], &self.id, &self.time, &self.buttons, &self.latched, &self.settings] {
            o.extend_from_slice(part);
        }
        for (n, c) in &self.commands {
            o.push(*n);
            o.extend_from_slice(&c.name);
            o.extend_from_slice(&c.id);
            for (flags, actions) in &c.blocks {
                o.extend_from_slice(&[*flags, actions.len() as u8]);
                o.extend(actions.iter().flatten());
            }
        }
        o
    }
    /// `None` unless this is something the mouse could have contained: it may come from a damaged file.
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        fn take<const N: usize>(b: &mut &[u8]) -> Option<[u8; N]> {
            let (a, rest) = b.split_first_chunk()?;
            *b = rest;
            Some(*a)
        }
        let mut b = bytes;
        if take(&mut b)? != [1u8] {
            return None;
        }
        let mut s = Self { name: take(&mut b)?, id: take(&mut b)?, time: take(&mut b)?, buttons: take(&mut b)?, latched: take(&mut b)?, settings: take(&mut b)?, commands: BTreeMap::new() };
        while !b.is_empty() {
            let [n] = take(&mut b)?;
            let (name, id) = (take(&mut b)?, take(&mut b)?);
            let mut blocks: [(u8, Vec<[u8; 8]>); 3] = Default::default();
            for block in &mut blocks {
                let [flags, len] = take(&mut b)?;
                if flags > 1 || len as usize > MAX_ACTIONS {
                    return None;
                }
                *block = (flags, (0..len).map(|_| take(&mut b)).collect::<Option<_>>()?);
            }
            if n == NOTHING || !s.buttons.contains(&n) || s.commands.insert(n, Stored { name, id, blocks }).is_some() {
                return None;
            }
        }
        let max = (Mouse::Rat6.spec().dpi_max / Mouse::Rat6.spec().dpi_step) as u32;
        let dpi_ok = |b: &[u8]| b.as_chunks::<2>().0.iter().all(|c| (1..=max).contains(&(u16::from_be_bytes(*c) as u32)));
        let ok = s.latched.iter().all(|l| *l <= 1)
            && s.setting(EFFECT)[0] <= 5
            && Mouse::Rat6.spec().poll_rates.contains(&u16::from_be_bytes(s.setting(POLL).try_into().ok()?))
            && dpi_ok(s.setting(PRECISION))
            && s.setting(DPI).chunks(5).all(|l| dpi_ok(&l[..4]));
        ok.then_some(s)
    }

    fn setting(&self, id: u8) -> &[u8] {
        let mut at = 0;
        for (i, n) in SETTINGS {
            if i == id {
                return &self.settings[at..at + n];
            }
            at += n;
        }
        &[]
    }

    /// The first thing in which two slots differ.
    fn difference(&self, o: &Self) -> Option<&'static str> {
        [
            ("profile name", self.name == o.name),
            ("profile id", (self.id, self.time) == (o.id, o.time)),
            ("buttons", (self.buttons, self.latched) == (o.buttons, o.latched)),
            ("commands", self.commands == o.commands),
            ("settings", self.settings == o.settings),
        ].into_iter().find(|p| !p.1).map(|p| p.0)
    }
}

fn usual_features() -> Features {
    Feature::ALL.map(|f| Mouse::Rat6.home(f).map(|b| Mouse::Rat6.buttons()[b].index))
}

fn encode_settings(p: &Profile) -> [u8; SETTINGS_LEN] {
    let (s, l, step) = (&p.settings, &p.settings.lighting, p.mouse.spec().dpi_step);
    let axes = |d: &crate::settings::Dpi| {
        let (x, y) = ((d.x / step).to_be_bytes(), (d.y / step).to_be_bytes());
        [x[0], x[1], y[0], y[1]]
    };
    let mut o = vec![s.angle_snap as u8];
    o.extend(l.zones.iter().flatten());
    o.push(s.dpi_multiply.parse().unwrap_or(1));
    let t = l.speed.max(1000).to_be_bytes();
    o.extend(match l.effect {
        Effect::Steady => [0; 4],
        Effect::Breathing => [1, t[0], t[1], 0],
        Effect::Heartbeat => [2, t[0], t[1], 0],
        Effect::Rainbow => [3, l.brightness, t[0], t[1]],
        Effect::ColourCycle => [4, t[0], t[1], 0],
        Effect::ColourChase => [5, t[0], t[1], 0],
    });
    o.extend(s.poll_rate.to_be_bytes());
    o.extend(axes(&s.precision));
    for d in &s.dpi {
        o.extend(axes(d));
        o.push(d.linked as u8);
    }
    padded(&o)
}
fn dpi_levels(b: &[u8]) -> [(u32, u32); 4] {
    let step = Mouse::Rat6.spec().dpi_step as u32;
    let v = |at: usize| u16::from_be_bytes([b[at], b[at + 1]]) as u32 * step;
    std::array::from_fn(|i| (v(i * 5), v(i * 5 + 2)))
}

fn send(io: &mut impl Transport, report: &[u8]) -> Result<()> {
    let mut last = String::new();
    for _ in 0..3 {
        match io.set_feature(report) {
            Ok(()) => return Ok(()),
            Err(e) => last = e.to_string(),
        }
        io.sleep(20);
    }
    Err(Error::Io(last))
}
fn profile_command(io: &mut impl Transport, payload: &[u8]) -> Result<()> {
    send(io, &[&PROFILE, payload].concat())
}
fn get<const N: usize>(io: &mut impl Transport, id: u8) -> Result<[u8; N]> {
    let mut last = Error::NoReply("read setting");
    for _ in 0..3 {
        match io.get_feature(id) {
            Ok(r) if r.len() > N && r[0] == id => return Ok(padded(&r[1..=N])),
            Ok(_) => {}
            Err(e) => last = Error::Io(e.to_string()),
        }
        io.sleep(20);
    }
    Err(last)
}
/// Asks for a part of the open profile. The answer repeats the question, followed by the data.
fn ask<const N: usize>(io: &mut impl Transport, payload: &[u8]) -> Result<[u8; N]> {
    let err = |e: std::io::Error| Error::Io(e.to_string());
    let question = [&[0xFF], &PROFILE[..], payload].concat();
    for _ in 0..3 {
        while io.read_input(0).map_err(err)?.is_some() {} // old answers
        profile_command(io, payload)?;
        for _ in 0..16 {
            match io.read_input(150).map_err(err)? {
                Some(r) if r.starts_with(&question) && r.len() >= question.len() + N => return Ok(padded(&r[question.len()..question.len() + N])),
                Some(_) => {} // a DPI or profile change, for instance
                None => break,
            }
        }
    }
    Err(Error::NoReply("read profile"))
}

/// Opens a slot, runs `f`, and closes it again whatever happens.
fn open<T: Transport, R>(io: &mut T, slot: u8, write: bool, f: impl FnOnce(&mut T) -> Result<R>) -> Result<R> {
    let r = profile_command(io, &[OPEN, slot - 1, !write as u8]).and_then(|()| f(io));
    let closed = profile_command(io, &[CLOSE]);
    r.and_then(|r| closed.map(|()| r))
}

fn read_command(io: &mut impl Transport, n: u8) -> Result<Stored> {
    let mut c = Stored { name: ask(io, &[GET_COMMAND_NAME, n])?, id: ask(io, &[GET_COMMAND_ID, n])?, blocks: Default::default() };
    for (kind, block) in c.blocks.iter_mut().enumerate() {
        let kind = kind as u8;
        block.0 = ask::<1>(io, &[GET_BLOCK_FLAGS, n, kind])?[0];
        for i in 0..MAX_ACTIONS as u8 {
            let a: [u8; 8] = ask(io, &[GET_ACTION, n, kind, i])?;
            if a[0] == 0 {
                break;
            }
            block.1.push(a);
        }
    }
    Ok(c)
}

pub fn read_slot(io: &mut impl Transport, slot: u8) -> Result<Slot> {
    open(io, slot, false, |io| {
        let mut s = Slot::factory(slot);
        s.name = ask(io, &[GET_NAME])?;
        s.id = ask(io, &[GET_ID])?;
        s.time = ask(io, &[GET_TIME])?;
        for b in 0..BUTTONS {
            [s.buttons[b]] = ask(io, &[GET_BUTTON, b as u8])?;
            [s.latched[b]] = ask(io, &[GET_LATCH, b as u8])?;
        }
        for n in s.buttons {
            if n != NOTHING && !s.commands.contains_key(&n) {
                let c = read_command(io, n)?;
                // In an untouched slot, every button refers to a command that is not there.
                if c.id != [0; 16] || c.blocks.iter().any(|b| !b.1.is_empty()) {
                    s.commands.insert(n, c);
                }
            }
        }
        let mut at = 0;
        for (id, len) in SETTINGS {
            let r: [u8; 20] = match id {
                DPI => get(io, id)?,
                COLOURS => padded(&get::<9>(io, id)?),
                EFFECT | PRECISION => padded(&get::<4>(io, id)?),
                POLL => padded(&get::<2>(io, id)?),
                _ => padded(&get::<1>(io, id)?),
            };
            s.settings[at..at + len].copy_from_slice(&r[..len]);
            if id == EFFECT {
                tidy_effect(&mut s.settings[at..at + len]);
            }
            at += len;
        }
        Ok(s)
    })
}

/// Replaces a slot and reads it back.
pub fn write_slot(io: &mut impl Transport, slot: u8, s: &Slot) -> Result<()> {
    let mut wrong = "";
    for _ in 0..2 {
        write_once(io, slot, s)?;
        match read_slot(io, slot)?.difference(s) {
            None => return Ok(()),
            Some(d) => wrong = d,
        }
    }
    Err(Error::Differs(wrong))
}

fn write_once(io: &mut impl Transport, slot: u8, s: &Slot) -> Result<()> {
    open(io, slot, true, |io| {
        profile_command(io, &[CLEAR])?;
        if !s.blank() {
            profile_command(io, &[&[SET_NAME], &s.name[..]].concat())?;
            profile_command(io, &[&[SET_TIME], &s.time[..]].concat())?;
        }
        profile_command(io, &[&[SET_ID], &s.id[..]].concat())?;
        for (n, c) in &s.commands {
            profile_command(io, &[&[SET_COMMAND_NAME, *n], &c.name[..]].concat())?;
            profile_command(io, &[&[SET_COMMAND_ID, *n], &c.id[..]].concat())?;
            for (kind, (flags, actions)) in c.blocks.iter().enumerate() {
                profile_command(io, &[SET_BLOCK_FLAGS, *n, kind as u8, *flags])?;
                for (i, a) in actions.iter().enumerate() {
                    profile_command(io, &[&[SET_ACTION, *n, kind as u8, i as u8], &a[..]].concat())?;
                }
            }
        }
        if !s.blank() {
            for b in 0..BUTTONS {
                profile_command(io, &[SET_BUTTON, b as u8, s.buttons[b]])?;
                profile_command(io, &[SET_LATCH, b as u8, s.latched[b]])?;
            }
        }
        let features = s.assumed_features();
        for b in 0..BUTTONS as u8 {
            // Numbered from 1, in the order of `Feature::ALL`; 0 is none.
            let f = features.iter().position(|f| *f == Some(b)).map_or(0, |f| f as u8 + 1);
            send(io, &[&SET_FEATURE_BUTTON[..], &[b, 0, f]].concat())?;
        }
        let mut at = 0;
        for (id, len) in SETTINGS {
            send(io, &[&[id], &s.settings[at..at + len]].concat())?;
            at += len;
        }
        Ok(())
    })?;
    save(io)
}

/// Makes the mouse keep what it was sent.
fn save(io: &mut impl Transport) -> Result<()> {
    send(io, &SAVE)?;
    io.sleep(50);
    Ok(())
}

/// Name and DPI only, which is much quicker than the whole slot.
pub fn summary(io: &mut impl Transport, slot: u8) -> Result<(String, [(u32, u32); 4])> {
    open(io, slot, false, |io| Ok((model::decode_name(&ask::<NAME_LEN>(io, &[GET_NAME])?), dpi_levels(&get::<20>(io, DPI)?))))
}
pub fn name(io: &mut impl Transport, slot: u8) -> Result<String> {
    open(io, slot, false, |io| Ok(model::decode_name(&ask::<NAME_LEN>(io, &[GET_NAME])?)))
}
/// True if the slot has a profile of which the DPI and precision aim buttons cannot be known.
pub fn has_hidden_buttons(io: &mut impl Transport, slot: u8) -> Result<bool> {
    let mut s = Slot::factory(slot);
    s.id = open(io, slot, false, |io| ask(io, &[GET_ID]))?;
    Ok(s.features().is_none())
}

pub fn firmware(io: &mut impl Transport) -> Result<u16> {
    get(io, FIRMWARE).map(u16::from_be_bytes)
}
pub fn selected_slot(io: &mut impl Transport) -> Result<u8> {
    let [s] = get(io, SELECTED)?;
    Ok(if s < 4 { s + 1 } else { 1 })
}
pub fn select_slot(io: &mut impl Transport, slot: u8) -> Result<()> {
    send(io, &[SELECTED, slot - 1])?;
    io.sleep(50);
    Ok(())
}

/// Settings of the whole mouse: lift height, and brightness of the DPI and the profile lights.
pub fn read_common(io: &mut impl Transport) -> Result<[u8; 3]> {
    let ([lift], [dpi, profile]) = (get(io, LIFT)?, get(io, INDICATORS)?);
    Ok([lift, dpi, profile])
}
pub fn write_common(io: &mut impl Transport, c: [u8; 3]) -> Result<()> {
    send(io, &[LIFT, c[0]])?;
    send(io, &[INDICATORS, c[1], c[2]])?;
    save(io)?;
    if read_common(io)? == c { Ok(()) } else { Err(Error::Differs("settings of the whole mouse")) }
}
/// The rest of what the original's factory reset does, besides clearing the slots.
pub fn reset_common(io: &mut impl Transport) -> Result<()> {
    write_common(io, [5, 255, 255])?;
    send(io, &[WHITE, 0x90, 255, 255, 0x90, 255, 255, 0x90, 255, 255])?;
    save(io)?;
    send(io, &[DPI_LEVEL, 2])?;
    select_slot(io, 1)
}
