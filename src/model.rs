//! Profiles and how they are laid out in the mouse's memory.
use crate::pr0::Node;
use crate::settings::{Dpi, Effect, Feature, Settings};

pub const SLOT_LEN: usize = 256;
/// R.A.T. DWS: bytes 0..115 of a slot are the settings this program manages.
pub const DATA_LEN: usize = 115;
pub const NAME_OFFSET: usize = 191;
pub const PRECISION_VALUE: usize = 59;
pub const PRECISION_COPY: usize = 181;
pub const MAX_ACTIONS: usize = 498;

/// Everything that differs between the supported mice, apart from how they are talked to.
pub struct Spec {
    pub name: &'static str,
    /// Name for the command line.
    pub id: &'static str,
    /// `HID_ID` vendor and product ids.
    pub vid: u32,
    pub pids: [u32; 2],
    /// Feature reports of the interface used for configuration.
    pub reports: &'static [u8],
    /// The mouse talks through a dongle and can be asleep.
    pub wireless: bool,
    /// Lighting effects of the mouse. None at all means it has no lighting that can be set.
    pub effects: &'static [Effect],
    /// Where the three lighting zones are, as far as that is known.
    pub zones: [&'static str; 3],
    /// Brightness of the DPI and profile lights can be set.
    pub indicators: bool,
    /// The sensor's angle can be set.
    pub angle: bool,
    /// The mouse can measure the surface it is on.
    pub calibration: bool,
    /// Choices for the lift height, and their names.
    pub lift: &'static [(u8, &'static str)],
    pub buttons: &'static [Button],
    pub dpi_min: u16,
    pub dpi_max: u16,
    pub dpi_step: u16,
    pub precision_max: u16,
    pub poll_rates: &'static [u16],
    /// Longest profile name, in UTF-16 units.
    pub max_name: usize,
    /// Mouse and dongle firmware shipped with the Windows software.
    pub firmware: (u16, Option<u8>),
    /// Ids of the mouse in .pr0 files, and the outer tag of its .xml files.
    pub controller: &'static str,
    pub member: &'static str,
    pub xml_root: &'static str,
    /// Sensor named in the .xml files.
    pub sensor: &'static str,
    /// Buttons that each feature normally sits on.
    home: [Option<u8>; 4],
    pub protocol: Protocol,
    /// For the mice that keep a slot's settings in one block of memory.
    layout: Option<Layout>,
}
/// How a mouse is talked to, and how it stores a profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protocol {
    /// R.A.T. DWS: any part of a slot's memory can be read and written. See `device`.
    Memory,
    /// R.A.T. 6+ and 8+: a slot's memory is moved as a whole. See `rat8`.
    Block,
    /// R.A.T. 6: there is no memory to see, only commands that read or set one thing each. See `rat6`.
    Commands,
}
/// Where things are in a slot's settings.
struct Layout {
    poll: usize,
    snap: usize,
    snap_on: u8,
    lift: usize,
    angle: usize,
    dpi: usize,
    /// Bytes per axis of a DPI level.
    dpi_len: usize,
    buttons: usize,
    button_len: usize,
    /// A macro block's header has room for this many UTF-16 units of its name.
    macro_name: usize,
    macro_flag: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mouse {
    Dws,
    Rat6,
    Rat6Plus,
    Rat8,
}
impl Mouse {
    pub const ALL: [Mouse; 4] = [Mouse::Dws, Mouse::Rat6, Mouse::Rat6Plus, Mouse::Rat8];
    pub fn spec(self) -> &'static Spec {
        match self { Mouse::Dws => &DWS, Mouse::Rat6 => &RAT6, Mouse::Rat6Plus => &RAT6PLUS, Mouse::Rat8 => &RAT8 }
    }
    pub fn buttons(self) -> &'static [Button] {
        self.spec().buttons
    }
    /// The button a feature sits on by default.
    pub fn home(self, f: Feature) -> Option<usize> {
        self.spec().home[f as usize].map(Into::into)
    }
    pub fn protocol(self) -> Protocol {
        self.spec().protocol
    }
    fn layout(self) -> &'static Layout {
        self.spec().layout.as_ref().expect("a mouse that keeps its settings in one block")
    }
    /// Half a byte with the number of DPI levels, and half a byte with the one in use, counted from 0.
    pub fn level_offset(self) -> usize {
        self.layout().dpi - 1
    }
    pub fn lift_offset(self) -> usize {
        self.layout().lift
    }
    pub fn angle_offset(self) -> usize {
        self.layout().angle
    }
    pub fn lift_name(self, value: u8) -> String {
        self.spec().lift.iter().find(|l| l.0 == value).map_or(value.to_string(), |l| l.1.into())
    }
    pub fn firmware_name(self, version: u16) -> String {
        // The R.A.T. 6 counts in hexadecimal: 0x0117 is version 1.17.
        if self == Mouse::Rat6 { format!("{:x}.{:02x}", version >> 8, version & 0xFF) } else { version.to_string() }
    }
    fn dpi_code(self, v: u16) -> [u8; 2] {
        let s = self.spec();
        let v = v.clamp(s.dpi_min, s.dpi_max) / s.dpi_step;
        if self == Mouse::Dws { v - 1 } else { v }.to_le_bytes()
    }
    /// The mouse stores Y before X.
    fn dpi_bytes(self, d: &Dpi) -> [u8; 4] {
        let (y, x) = (self.dpi_code(d.y), self.dpi_code(d.x));
        [y[0], y[1], x[0], x[1]]
    }
    /// The four (x, y) DPI levels in a slot's settings.
    pub fn read_dpi(self, data: &[u8]) -> [(u32, u32); 4] {
        let (s, l) = (self.spec(), self.layout());
        std::array::from_fn(|i| {
            let n = l.dpi_len;
            let v = |axis: usize| {
                let code = data[l.dpi + (i * 2 + axis) * n..][..n].iter().rev().fold(0, |v, b| v << 8 | *b as u32);
                (code + (self == Mouse::Dws) as u32) * s.dpi_step as u32
            };
            (v(1), v(0))
        })
    }
}

static DWS: Spec = Spec {
    zones: ZONES,
    name: "R.A.T. DWS",
    id: "dws",
    vid: 0x0738,
    pids: [0x0C09, 0xBC09],
    reports: &[0x0C],
    wireless: true,
    effects: &[],
    indicators: false,
    angle: true,
    calibration: true,
    lift: &LIFT,
    buttons: &DWS_BUTTONS,
    dpi_min: 100,
    dpi_max: 16000,
    dpi_step: 100,
    precision_max: 16000,
    poll_rates: &[125, 250, 500, 1000],
    max_name: 29,
    firmware: (25, Some(9)),
    controller: "D2A9B44D-29F6-4D1E-9FFB-BF1220160BAD",
    member: "E2ACEB80-605C-4B2C-88BB-09C7B3B08C0B",
    xml_root: "RATDWS",
    sensor: "PMW3389",
    protocol: Protocol::Memory,
    home: [Some(6), None, None, Some(5)],
    layout: Some(Layout { poll: 114, snap: 2, snap_on: 1, lift: 1, angle: 0, dpi: 4, dpi_len: 2, buttons: 28, button_len: 6, macro_name: 21, macro_flag: 1 }),
};
const ZONES: [&str; 3] = ["Zone 1", "Zone 2", "Zone 3"];
const RAT8: Spec = Spec {
    zones: ["Below thumb wheel", "DPI button", "Logo"],
    name: "R.A.T. 8+",
    id: "8+",
    vid: 0x12CF,
    pids: [0x0C05, 0x0399],
    reports: &[4, 5, 6, 0x0C],
    wireless: false,
    effects: &[Effect::Steady, Effect::Breathing, Effect::Rainbow, Effect::ColourCycle, Effect::ColourChase],
    indicators: false,
    angle: true,
    calibration: true,
    lift: &LIFT,
    buttons: &RAT8_BUTTONS,
    dpi_min: 50,
    dpi_max: 16000,
    dpi_step: 50,
    precision_max: 8200,
    // The original offers 2000 Hz but has no code for it, so the mouse receives "no rate".
    poll_rates: &[125, 250, 500, 1000, 2000],
    max_name: 23,
    firmware: (18, None),
    controller: "D2A9B44D-29F6-4D1E-9FFB-BF1220160BAB",
    member: "E2ACEB80-605C-4B2C-88BB-09C7B3B08C09",
    xml_root: "RAT8P",
    sensor: "PMW3389",
    protocol: Protocol::Block,
    home: [None, Some(5), Some(6), Some(4)],
    layout: Some(RAT8_LAYOUT),
};
const RAT8_LAYOUT: Layout = Layout { poll: 0, snap: 2, snap_on: 0x80, lift: 3, angle: 7, dpi: 18, dpi_len: 2, buttons: 80, button_len: 5, macro_name: 25, macro_flag: 3 };
static RAT6PLUS: Spec = Spec {
    zones: ZONES,
    name: "R.A.T. 6+",
    id: "6+",
    pids: [0x0C04, 0x0398],
    buttons: &RAT6PLUS_BUTTONS,
    dpi_min: 100,
    dpi_max: 12000,
    dpi_step: 100,
    precision_max: 12000,
    firmware: (6, None),
    controller: "FD2B497A-0963-4835-82BA-2F3303D37476",
    member: "A7F481F2-74A0-4411-8820-E5606B8E2CD1",
    xml_root: "RAT6P",
    layout: Some(Layout { dpi_len: 1, ..RAT8_LAYOUT }),
    ..RAT8
};
static RAT6: Spec = Spec {
    zones: ["Logo below side buttons", "DPI button", "R.A.T. 6 logo"],
    name: "R.A.T. 6",
    id: "6",
    vid: 0x0738,
    pids: [0x1732, 0x1732],
    reports: &[1, 0x0D, 0x0F, 0x12, 0x16, 0x17, 0x19, 0x1B, 0xEF, 0xFE],
    wireless: false,
    effects: &[Effect::Steady, Effect::Breathing, Effect::Heartbeat, Effect::Rainbow, Effect::ColourCycle, Effect::ColourChase],
    indicators: true,
    angle: false,
    calibration: false,
    // In steps of 0.3 mm.
    lift: &[(1, "0.3 mm"), (2, "0.6 mm"), (3, "0.9 mm"), (4, "1.2 mm"), (5, "1.5 mm"), (6, "1.8 mm"), (7, "2.1 mm"), (8, "2.4 mm"), (9, "2.7 mm"), (10, "3.0 mm")],
    buttons: &RAT6_BUTTONS,
    dpi_min: 50,
    dpi_max: 8200,
    dpi_step: 50,
    precision_max: 8200,
    poll_rates: &[125, 250, 500, 1000],
    max_name: 29,
    firmware: (0x0117, None),
    controller: "D2A9B44D-29F6-4D1E-9FFB-BF1220160BAB",
    member: "7C1B1FD1-0C66-49D6-9E62-253B5F84EDCD",
    xml_root: "RAT6",
    sensor: "ADNS9800",
    home: [None, Some(5), Some(6), Some(4)],
    protocol: Protocol::Commands,
    layout: None,
};
const LIFT: [(u8, &str); 4] = [(0, "Dynamic"), (1, "Calibrated"), (2, "2 mm"), (3, "3 mm")];
/// R.A.T. 6+ and 8+: settings per slot, and the size of the name block stored beside them.
pub const RAT8_DATA_LEN: usize = 733;
pub const RAT8_NAME_LEN: usize = 47;
const LED_BASE: usize = 160;
const LED_ZONE_LEN: usize = 191;

pub struct Button {
    pub name: &'static str,
    /// Control id used in .pr0 files.
    pub control: u32,
    /// The scroll wheel is one control with an increment and a decrement direction.
    pub wheel: Option<bool>,
    default: [u8; 6],
    /// Place in the mouse's button table, which also numbers its macros.
    pub index: u8,
    /// Number used for this button in the .xml settings.
    pub xml: u8,
}
const fn b(name: &'static str, control: u32, wheel: Option<bool>, default: [u8; 6], index: u8, xml: u8) -> Button {
    Button { name, control, wheel, default, index, xml }
}
static DWS_BUTTONS: [Button; 14] = [
    b("Left button", 0x90001, None, [1, 1, 0, 0, 0, 0], 0, 0),
    b("Right button", 0x90002, None, [1, 2, 0, 0, 0, 0], 1, 1),
    b("Scroll click", 0x90003, None, [1, 4, 0, 0, 0, 0], 2, 2),
    b("Back", 0x90004, None, [1, 8, 0, 0, 0, 0], 3, 3),
    b("Forward", 0x90005, None, [1, 16, 0, 0, 0, 0], 4, 4),
    b("Precision aim", 0x90006, None, [16, 4, 4, 0, 0, 0], 5, 5),
    b("DPI button", 0x90007, None, [11, 0, 0, 0, 0, 0], 6, 6),
    b("Profile button", 0x90008, None, [24, 0, 0, 0, 0, 0], 7, 7),
    b("Scroll wheel right", 0x9000C, None, [7, 0, 0, 0, 0, 0], 8, 8),
    b("Scroll wheel left", 0x9000B, None, [8, 0, 0, 0, 0, 0], 9, 9),
    b("Scroll up", 0x10038, Some(true), [0, 0, 0, 0, 0, 0], 10, 10),
    b("Scroll down", 0x10038, Some(false), [0, 1, 0, 0, 0, 0], 11, 11),
    b("Thumb wheel left", 0x90009, None, [0, 0, 1, 0, 0, 0], 12, 12),
    b("Thumb wheel right", 0x9000A, None, [0, 1, 1, 0, 0, 0], 13, 13),
];
// The original's code calls the thumb wheel directions by each other's names, twice, which
// cancels out for the user but leaves the two .xml numbers swapped.
static RAT8_BUTTONS: [Button; 11] = rat8_buttons(11, 12);
// The 6+ has the scroll directions the other way round in its button table.
static RAT6PLUS_BUTTONS: [Button; 11] = rat8_buttons(12, 11);
const fn rat8_buttons(scroll_up: u8, scroll_down: u8) -> [Button; 11] {[
    b("Right button", 0x90002, None, [1, 2, 0, 0, 0, 0], 1, 0),
    b("Scroll click", 0x90003, None, [1, 4, 0, 0, 0, 0], 2, 1),
    b("Back", 0x90004, None, [1, 8, 0, 0, 0, 0], 3, 2),
    b("Forward", 0x90005, None, [1, 16, 0, 0, 0, 0], 4, 3),
    b("Precision aim", 0x90006, None, [16, 4, 4, 0, 0, 0], 6, 4),
    b("DPI up", 0x90007, None, [9, 0, 0, 0, 0, 0], 7, 5),
    b("DPI down", 0x90008, None, [10, 0, 0, 0, 0, 0], 8, 6),
    b("Thumb wheel left", 0x90009, None, [7, 0, 0, 0, 0, 0], 9, 8),
    b("Thumb wheel right", 0x9000A, None, [8, 0, 0, 0, 0, 0], 10, 7),
    b("Scroll up", 0x10038, Some(true), [0, 0, 0, 0, 0, 0], scroll_up, 9),
    b("Scroll down", 0x10038, Some(false), [0, 1, 0, 0, 0, 0], scroll_down, 10),
]}

/// The R.A.T. 6 has the 6+'s buttons, numbered from 0 without gaps, in the same order as in the .xml files.
static RAT6_BUTTONS: [Button; 11] = {
    const NONE: [u8; 6] = [0; 6];
    [
        b("Right button", 0x90002, None, NONE, 0, 0),
        b("Scroll click", 0x90003, None, NONE, 1, 1),
        b("Back", 0x90004, None, NONE, 2, 2),
        b("Forward", 0x90005, None, NONE, 3, 3),
        b("Precision aim", 0x90006, None, NONE, 4, 4),
        b("DPI up", 0x90007, None, NONE, 5, 5),
        b("DPI down", 0x90008, None, NONE, 6, 6),
        b("Thumb wheel left", 0x90009, None, NONE, 7, 7),
        b("Thumb wheel right", 0x9000A, None, NONE, 8, 8),
        b("Scroll up", 0x10038, Some(true), NONE, 9, 9),
        b("Scroll down", 0x10038, Some(false), NONE, 10, 10),
    ]
};

#[rustfmt::skip]
pub const FACTORY_DATA: [u8; DATA_LEN] = [
    0,0,0,1, 7,0,7,0, 15,0,15,0, 31,0,31,0, 159,0,159,0, 0,0,0,0,0,0,0,0,
    1,1,0,0,0,0, 1,2,0,0,0,0, 1,4,0,0,0,0, 1,8,0,0,0,0, 1,16,0,0,0,0,
    16,3,0,3,0,0, 11,0,0,0,0,0, 24,0,0,0,0,0, 7,0,0,0,0,0, 8,0,0,0,0,0,
    0,0,0,0,0,0, 0,1,0,0,0,0, 0,0,1,0,0,0, 0,1,1,0,0,0, 0,0,129,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Keyboard,
    Mouse,
    Consumer,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Action {
    pub source: Source,
    pub page: u16,
    pub usage: u16,
    /// 1 = down, 0 = up. For the wheel: 1 = up, 255 = down.
    pub value: u8,
    /// Delay before the action, in milliseconds.
    pub time: u16,
}

impl Action {
    pub fn key(usage: u16, down: bool, time: u16) -> Self {
        Self { source: Source::Keyboard, page: 7, usage, value: down as u8, time }
    }
    pub fn mouse(button: u16, down: bool, time: u16) -> Self {
        Self { source: Source::Mouse, page: 9, usage: button, value: down as u8, time }
    }
    pub fn wheel(up: bool, time: u16) -> Self {
        Self { source: Source::Mouse, page: 1, usage: 56, value: if up { 1 } else { 255 }, time }
    }
    pub fn media(usage: u16) -> Self {
        Self { source: Source::Consumer, page: 12, usage, value: 1, time: 0 }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Command {
    pub id: String,
    pub name: String,
    pub playback: bool,
    pub press: Vec<Action>,
    pub repeat: Vec<Action>,
    pub release: Vec<Action>,
    /// Attributes we do not interpret, kept when saving.
    pub extra: Vec<(String, String)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Keys,
    Media,
    /// An ordinary mouse button, down for as long as the button is held.
    Button,
    Macro,
}

fn is_modifier(a: &Action) -> bool {
    (224..=231).contains(&a.usage)
}
fn is_plain_key(a: &Action) -> bool {
    (4..=110).contains(&a.usage)
}

impl Command {
    /// The press actions with repeated usages removed.
    fn distinct(&self) -> Vec<&Action> {
        let mut out: Vec<&Action> = vec![];
        for a in &self.press {
            if !out.iter().any(|o| o.usage == a.usage) {
                out.push(a);
            }
        }
        out
    }

    /// The mouse button (1 is left) that this command stands for, if it does nothing but hold one down.
    fn as_button(&self) -> Option<u16> {
        let [a] = self.press.as_slice() else { return None };
        let same = |o: &Action, value| *o == Action { value, ..a.clone() };
        let ok = a.source == Source::Mouse && a.page == 9 && (1..=5).contains(&a.usage) && a.value == 1 && a.time == 0
            && !self.playback && self.repeat.iter().all(|o| same(o, 1)) && self.release.iter().all(|o| same(o, 0));
        ok.then_some(a.usage)
    }

    /// Simple key combinations and media keys live in the button table; the rest needs macro memory.
    /// `None` means the command has no press actions and the original ignores it.
    /// The R.A.T. 6+ and 8+ have no button code for media keys, so there they are macros.
    /// They do have codes for mouse buttons. The original sends those as macros too, but then a real 8+ gives
    /// one short click, whether the button is held or not.
    /// The R.A.T. 6 stores every kind in the same way; there this is only for display.
    pub fn kind(&self, mouse: Mouse) -> Option<Kind> {
        let d = self.distinct();
        if d.is_empty() {
            return None;
        }
        if mouse.protocol() == Protocol::Block && self.as_button().is_some() {
            return Some(Kind::Button);
        }
        Some(if d.iter().all(|a| a.source == Source::Keyboard) {
            let mods = d.iter().filter(|a| is_modifier(a)).count();
            let keys = d.iter().filter(|a| is_plain_key(a)).count();
            let timed = self.press.iter().any(|a| a.time != 0);
            if mods > 4 || keys > 3 || timed || (mods + keys) * 2 < self.press.len() { Kind::Macro } else { Kind::Keys }
        } else if mouse.protocol() != Protocol::Block && d.iter().all(|a| a.source == Source::Consumer) {
            Kind::Media
        } else {
            Kind::Macro
        })
    }

    /// True if the mouse leaves out the hold and release actions. A real R.A.T. 8+ plays only the first block of
    /// a macro. The 6+ is assumed to do the same, as it takes the same format. The original has no remedy either.
    pub fn is_cut_short(&self, mouse: Mouse) -> bool {
        mouse.protocol() == Protocol::Block && !self.press.is_empty() && self.as_button().is_none() && !(self.repeat.is_empty() && self.release.is_empty())
    }

    fn write_button(&self, kind: Kind, out: &mut [u8]) {
        match kind {
            Kind::Keys => {
                let d = self.distinct();
                let mods = d.iter().filter(|a| is_modifier(a)).fold(0u8, |m, a| m | 1 << (a.usage - 224));
                let mut keys = d.iter().filter(|a| is_plain_key(a)).map(|a| a.usage as u8);
                out[0] = 2;
                out[1] = mods;
                out[2..5].fill_with(|| keys.next().unwrap_or(0));
            }
            Kind::Media => {
                let u = self.distinct().last().map_or(0, |a| a.usage).to_le_bytes();
                out[..5].copy_from_slice(&[3, u[0], u[1], 0, 0]);
            }
            Kind::Button => out[..5].copy_from_slice(&[1, 1 << (self.as_button().unwrap_or(1) - 1), 0, 0, 0]),
            Kind::Macro => out[0] = 6,
        }
    }

    pub fn encode_macro(&self, mouse: Mouse) -> Vec<u8> {
        let mut out = vec![];
        let l = mouse.layout();
        let enter = if self.playback { 7 } else { 5 };
        let name: Vec<u8> = utf16_prefix(&self.name, l.macro_name).iter().flat_map(|u| u.to_le_bytes()).collect();
        for (code, actions) in [(enter, &self.press), (7, &self.repeat), (1, &self.release)] {
            if actions.is_empty() {
                continue;
            }
            let body = encode_actions(&actions[..actions.len().min(MAX_ACTIONS)], mouse);
            let len = (body.len() as u16).to_le_bytes();
            out.extend_from_slice(&[code, 0, l.macro_flag, len[0], len[1], name.len() as u8]);
            out.extend_from_slice(&name);
            out.resize(out.len() + l.macro_name * 2 - name.len(), 0);
            out.extend_from_slice(&body);
        }
        out
    }
}

fn encode_actions(actions: &[Action], mouse: Mouse) -> Vec<u8> {
    let mut out = vec![];
    for a in actions {
        // The DWS counts delays in 7.5 ms ticks, the others in milliseconds.
        let ticks = if mouse == Mouse::Dws { ((a.time as f64 + 7.0) / 7.5) as u16 } else { a.time };
        if a.source != Source::Consumer && ticks != 0 {
            let t = ticks.to_le_bytes();
            out.extend_from_slice(&[1, t[0], t[1]]);
        }
        let down = a.value == 1;
        match a.source {
            Source::Keyboard if is_modifier(a) => out.push(if down { 112 } else { 240 } + (a.usage - 224) as u8),
            Source::Keyboard if is_plain_key(a) => out.push(a.usage as u8 | if down { 0 } else { 0x80 }),
            Source::Mouse if a.page == 9 && (1..=5).contains(&a.usage) => {
                out.push(if down { 120 } else { 248 } + a.usage as u8 - 1)
            }
            Source::Mouse if a.page == 1 && a.usage == 56 => match a.value {
                1 => out.push(254),
                255 => out.push(126),
                _ => {}
            },
            Source::Consumer => {
                let u = a.usage.to_le_bytes();
                out.extend_from_slice(&[3, u[0], u[1], 0, 3, 0, 0, 0]);
            }
            _ => {}
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    pub mouse: Mouse,
    pub name: String,
    pub commands: Vec<Command>,
    /// Command id per button, in `Mouse::buttons` order.
    pub assignments: Vec<Option<String>>,
    pub settings: Settings,
    /// The file the profile came from, so parts we do not use survive a save.
    pub base: Node,
}

impl Profile {
    pub fn command_for(&self, button: usize) -> Option<&Command> {
        let id = self.assignments[button].as_ref()?;
        self.commands.iter().find(|c| c.id.eq_ignore_ascii_case(id))
    }

    /// Macro memory writes needed for `slot`: (macro index, contents).
    pub fn encode_macros(&self, slot: u8) -> Vec<(u8, Vec<u8>)> {
        let buttons = self.mouse.buttons();
        let per_slot = buttons.iter().map(|b| b.index + 1).max().unwrap_or(0);
        buttons.iter().enumerate()
            .filter_map(|(i, b)| {
                let c = self.command_for(i).filter(|c| c.kind(self.mouse) == Some(Kind::Macro))?;
                Some((b.index + (slot - 1) * per_slot, c.encode_macro(self.mouse)))
            })
            .collect()
    }

    /// Updates `data` (the slot's current settings) with this profile. Not for the R.A.T. 6, which has no such block.
    pub fn encode_data(&self, data: &mut [u8]) {
        let (s, l, buttons) = (&self.settings, self.mouse.layout(), self.mouse.buttons());
        let rate = match s.poll_rate { 125 => 8, 250 => 4, 500 => 2, 1000 => 1, _ => 0 };
        data[l.poll] = if self.mouse == Mouse::Dws { 0x80 } else { data[l.poll] & 0xF0 } | rate;
        data[l.snap] = if s.angle_snap { l.snap_on } else { 0 };
        for (i, d) in s.dpi.iter().enumerate() {
            let b = self.mouse.dpi_bytes(d);
            match l.dpi_len {
                1 => data[l.dpi + i * 2..][..2].copy_from_slice(&[b[0], b[2]]),
                _ => data[l.dpi + i * 4..][..4].copy_from_slice(&b),
            }
        }
        let at = |i: usize| l.buttons + buttons[i].index as usize * l.button_len;
        for (i, b) in buttons.iter().enumerate() {
            data[at(i)..][..l.button_len].copy_from_slice(&b.default[..l.button_len]);
        }
        for f in [Feature::DpiCycle, Feature::DpiDown, Feature::DpiUp, Feature::PrecisionAim] {
            match s.feature(f) {
                Some(i) => {
                    data[at(i)] = f.code();
                    if f == Feature::PrecisionAim {
                        let d = self.mouse.dpi_bytes(&s.precision);
                        match self.mouse {
                            Mouse::Dws => data[at(i) + 1..][..4].copy_from_slice(&d),
                            // One byte per axis, which is why precision aim stops at 8200 on the 8+.
                            _ => data[at(i) + 1..][..2].copy_from_slice(&[d[0], d[2]]),
                        }
                    }
                }
                None => {
                    // A feature taken off its own button leaves that button dead, unless something else uses it.
                    if let Some(home) = self.mouse.home(f).filter(|h| !Feature::ALL.iter().any(|o| s.feature(*o) == Some(*h))) {
                        data[at(home)] = 0xFF;
                    }
                }
            }
        }
        for i in 0..buttons.len() {
            if let Some((c, kind)) = self.command_for(i).and_then(|c| Some((c, c.kind(self.mouse)?))) {
                c.write_button(kind, &mut data[at(i)..][..l.button_len]);
            }
        }
        if !self.mouse.spec().effects.is_empty() {
            self.encode_lighting(&mut data[LED_BASE..]);
        }
    }

    /// Each lighting zone has a block with room for every effect; only the chosen effect's part is written.
    fn encode_lighting(&self, data: &mut [u8]) {
        let l = &self.settings.lighting;
        let light = |zone: usize| {
            let [r, g, b] = l.zones[zone % 3];
            [l.brightness, r, g, b]
        };
        // The mouse keeps the zones in another order than the window shows them.
        for (block, zone) in [1, 2, 0].into_iter().enumerate() {
            let z = &mut data[block * LED_ZONE_LEN..][..LED_ZONE_LEN];
            match l.effect {
                Effect::Heartbeat => {} // not offered by these mice
                Effect::Steady => {
                    z[0] = 1;
                    z[1..5].copy_from_slice(&light(zone));
                }
                Effect::Breathing => {
                    z[0] = 2;
                    z[5..7].copy_from_slice(&(l.speed / 1000).to_le_bytes());
                    z[11] = 1;
                    z[12..16].copy_from_slice(&light(zone));
                }
                Effect::Rainbow => {
                    z[0] = 3;
                    z[52..54].copy_from_slice(&(l.speed / 7).to_le_bytes());
                    for i in 0..10 {
                        z[55 + i * 4] = l.brightness;
                    }
                }
                Effect::ColourCycle | Effect::ColourChase => {
                    z[0] = 5;
                    let step = (l.speed / 3).to_le_bytes();
                    z[142..146].copy_from_slice(&[step[0], step[1], step[0], step[1]]);
                    z[146] = 3;
                    let first = if l.effect == Effect::ColourChase { block } else { 0 };
                    for i in 0..3 {
                        z[151 + i * 4..][..4].copy_from_slice(&light(first + i));
                    }
                }
            }
        }
    }

    /// True if applying this would leave the left button without its normal click.
    pub fn loses_left_click(&self) -> bool {
        // The others do not let their left button be changed.
        if self.mouse != Mouse::Dws {
            return false;
        }
        let mut d = FACTORY_DATA;
        self.encode_data(&mut d);
        d[Mouse::Dws.layout().buttons..][..2] != [1, 1]
    }

    /// Assigns a feature to a button (or nowhere). One button holds one thing.
    pub fn assign_feature(&mut self, f: Feature, button: Option<usize>) {
        if let Some(b) = button {
            for o in Feature::ALL {
                if self.settings.feature(o) == Some(b) {
                    self.settings.set_feature(o, None);
                }
            }
            self.assignments[b] = None;
        }
        self.settings.set_feature(f, button);
    }

    /// Assigns a command, adding it to the profile if needed.
    pub fn assign_command(&mut self, button: usize, c: Command) {
        self.assignments[button] = Some(c.id.clone());
        match self.commands.iter_mut().find(|o| o.id.eq_ignore_ascii_case(&c.id)) {
            Some(o) => *o = c,
            None => self.commands.push(c),
        }
    }

    pub fn delete_command(&mut self, id: &str) {
        self.commands.retain(|c| c.id != id);
        for a in &mut self.assignments {
            if a.as_deref() == Some(id) {
                *a = None;
            }
        }
    }
}

/// At most `max` UTF-16 units, never splitting a surrogate pair.
pub(crate) fn utf16_prefix(s: &str, max: usize) -> Vec<u16> {
    let mut out = vec![];
    for c in s.chars() {
        if out.len() + c.len_utf16() > max {
            break;
        }
        out.extend_from_slice(c.encode_utf16(&mut [0; 2]));
    }
    out
}

pub fn encode_name(name: &str, mouse: Mouse) -> Vec<u8> {
    let units = utf16_prefix(name, mouse.spec().max_name);
    let mut out = vec![units.len() as u8 * 2];
    out.extend(units.iter().flat_map(|u| u.to_le_bytes()));
    out
}
pub fn decode_name(bytes: &[u8]) -> String {
    let u: Vec<u16> = bytes.as_chunks().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
    String::from_utf16_lossy(&u).trim_matches(['\0', '\u{ffff}']).to_string()
}

pub fn new_guid() -> String {
    // The kernel hands out random version 4 UUIDs.
    std::fs::read_to_string("/proc/sys/kernel/random/uuid").unwrap_or_default().trim().to_uppercase()
}
