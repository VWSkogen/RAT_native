//! The R.A.T. DWS protocol against a simulated mouse that behaves like the real one was observed to.
use ratnative::device::{Device, Error};
use ratnative::hid::Transport;
use ratnative::model::{Mouse as Model, *};
use ratnative::settings::{Dpi, Feature};
use std::collections::HashMap;
use std::io;

type Report = [u8; 9];

struct Mouse {
    mem: Vec<[u8; 256]>,
    macros: HashMap<u8, Vec<u8>>,
    macro_index: Option<u8>,
    selected: u8,
    reloads: usize,
    /// Busy replies to give before each result.
    busy: usize,
    left: usize,
    reply: Report,
    asleep: bool,
    corrupt: bool,
    /// Commands to swallow, to exercise retries.
    drop: usize,
}

impl Mouse {
    fn new() -> Device<Self> {
        let mut slot = [0xEE; 256];
        slot[..DATA_LEN].copy_from_slice(&FACTORY_DATA);
        slot[3] = 0x41;
        slot[20..28].copy_from_slice(&[0xF1, 0xFF, 0, 0, 0xF6, 0xFF, 0, 0]);
        slot[113] = 0x0A;
        slot[NAME_OFFSET] = 0;
        Device::new(Self { mem: vec![slot; 5], macros: HashMap::new(), macro_index: None, selected: 1, reloads: 0, busy: 2, left: 0, reply: [0; 9], asleep: false, corrupt: false, drop: 0 }, Model::Dws)
    }
}

impl Transport for Mouse {
    fn sleep(&mut self, _: u64) {}
    fn set_feature(&mut self, r: &[u8]) -> io::Result<()> {
        let mut full = [0; 9];
        full[..r.len()].copy_from_slice(r);
        let r = full;
        assert_eq!(r[0], 0x0C);
        self.left = self.busy;
        self.reply = [0; 9];
        if self.asleep || self.drop > 0 {
            self.drop = self.drop.saturating_sub(1);
            return Ok(());
        }
        let mut a = [0u8; 9];
        a[0] = 0xB0;
        let (i, s) = (r[2] as usize, r[3] as usize);
        match r[1] {
            0xC4 => match r[2] {
                8 => a[3] = if r[3] == 2 { 18 } else { 9 },
                0x0B => { self.macro_index = Some(r[3]); self.macros.insert(r[3], vec![]); }
                0 => { self.reloads += 1; self.macro_index = None; }
                6 => {}
                x => panic!("unexpected system command {x}"),
            },
            0xDD if i == 0x10 && s == 0 => { a[1] = 0xC0; a[2] = 0x10; a[4] = self.selected - 1; }
            0xDE if i == 0x10 && s == 0 => self.selected = (r[4] & 0xF) + 1,
            0xDD => { a[1] = 0xC0; a[2] = r[2]; a[3] = r[3]; a[4..8].copy_from_slice(&self.mem[s][i..i + 4]); }
            0xDF => { a[1] = 0xC0; a[2] = r[2]; a[3] = r[3]; a[4] = self.mem[s][i]; }
            0xDC if r[3] & 0x80 != 0 => {
                let m = self.macros.get_mut(&self.macro_index.expect("macro selected")).unwrap();
                assert_eq!(m.len(), i | (s & 0x7F) << 8, "macro writes are sequential");
                m.extend_from_slice(&r[4..8]);
                a[1] = 0xC1; a[2] = r[2]; a[3] = r[3];
            }
            0xDC | 0xDE => {
                assert!((1..=4).contains(&s));
                let n = if r[1] == 0xDC { 4 } else { 1 };
                self.mem[s][i..i + n].copy_from_slice(&r[4..4 + n]);
                if self.corrupt && i == 4 { self.mem[s][i] ^= 1; }
                a[1] = 0xC1; a[2] = r[2]; a[3] = r[3];
            }
            x => panic!("unexpected command {x:#x}"),
        }
        self.reply = a;
        Ok(())
    }
    fn get_feature(&mut self, id: u8) -> io::Result<Vec<u8>> {
        assert_eq!(id, 0x0C);
        if self.left > 0 {
            self.left -= 1;
            return Ok(vec![0xB1, 0, 0, 0, 0, 0, 0, 0, 0]);
        }
        Ok(self.reply.to_vec())
    }
}

fn sample() -> Profile {
    let mut p = Profile::new(Model::Dws, "Grüße 🐭");
    p.settings.dpi[1] = Dpi { x: 2000, y: 1500, linked: false };
    p.settings.poll_rate = 500;
    p.assign_command(3, Profile::new_command("Copy", vec![Action::key(224, true, 0), Action::key(6, true, 0), Action::key(6, false, 0), Action::key(224, false, 0)]));
    p.assign_command(4, Profile::new_command("Louder", vec![Action::media(233)]));
    let mut m = Profile::new_command("Slow click", vec![Action::mouse(1, true, 0), Action::mouse(1, false, 100), Action::wheel(false, 0)]);
    m.release = vec![Action::key(4, true, 0), Action::key(4, false, 0)];
    p.assign_command(7, m);
    p
}

#[test]
fn apply_writes_only_what_it_should() {
    let mut d = Mouse::new();
    let before = d.io.mem.clone();
    d.apply(3, &sample(), |_| {}).unwrap();
    let m = &d.io.mem[3];
    assert_eq!(&m[4..12], &[7, 0, 7, 0, 14, 0, 19, 0], "Y is stored before X");
    assert_eq!(m[114], 0x82);
    assert_eq!(&m[28 + 18..28 + 24], &[2, 1, 6, 0, 0, 0]);
    assert_eq!(&m[28 + 24..28 + 30], &[3, 233, 0, 0, 0, 0]);
    assert_eq!(m[28 + 42], 6);
    assert_eq!(&m[58..63], &[16, 3, 0, 3, 0]);
    assert_eq!(&m[181..185], &[3, 0, 3, 0]);
    assert_eq!((m[3], m[113]), (0x41, 0x0A), "unknown bytes are kept");
    assert_eq!(m[115..181], before[3][115..181]);
    assert_eq!(m[185..191], before[3][185..191]);
    for s in [1, 2, 4] {
        assert_eq!(d.io.mem[s], before[s], "other slots are untouched");
    }
    assert_eq!((d.io.selected, d.io.reloads), (3, 1));
    assert_eq!(d.profile_name(3).unwrap(), "Grüße 🐭");

    let mac = &d.io.macros[&(7 + 2 * 14)];
    assert_eq!(mac.len(), 256);
    assert_eq!(&mac[..6], &[5, 0, 1, 6, 0, 20]);
    assert_eq!(&mac[48..60], &[120, 1, 14, 0, 248, 126, 1, 0, 1, 2, 0, 20]);
    assert_eq!(&mac[102..104], &[4, 0x84]);
    assert!(mac[104..].iter().all(|b| *b == 0xFF));
}

#[test]
fn recovers_from_lost_commands_and_reports_failures() {
    let mut d = Mouse::new();
    d.io.drop = 2;
    assert_eq!(d.mouse_firmware().unwrap(), 18);
    d.io.corrupt = true;
    assert_eq!(d.apply(1, &sample(), |_| {}), Err(Error::Verify(4)));
    d.io.asleep = true;
    assert!(matches!(d.mouse_firmware(), Err(Error::NoReply(_))));
}

#[test]
fn common_settings_change_one_byte_in_every_slot() {
    let mut d = Mouse::new();
    let mut want = d.io.mem.clone();
    d.set_angle(-30).unwrap();
    d.set_lift_height(2).unwrap();
    for s in &mut want[1..] {
        s[0] = 226;
        s[1] = 2;
    }
    assert_eq!(d.io.mem, want);
    assert!(d.set_angle(31).is_err());
    assert!(d.set_lift_height(4).is_err());
    assert!(d.read(1, 254, 4).is_err());
    assert!(d.clear(0).is_err());
}

#[test]
fn backup_and_restore_round_trip() {
    let mut d = Mouse::new();
    d.apply(2, &sample(), |_| {}).unwrap();
    let want = d.io.mem.clone();
    let text = ratnative::store::backup_text(&d.backup(|_| {}).unwrap());
    d.factory_reset(|_| {}).unwrap();
    assert_ne!(d.io.mem, want);
    assert_eq!((d.io.mem[2][3], d.io.mem[2][113]), (0x41, 0x0A));
    d.restore(&ratnative::store::parse_backup(&text).unwrap(), |_| {}).unwrap();
    assert_eq!(d.io.mem, want);
    assert!(ratnative::store::parse_backup("00\n00\n").is_err());
}

#[test]
fn features_and_commands_share_buttons_sensibly() {
    let mut p = Profile::new(Model::Dws, "x");
    let at = |i: usize| 28 + i * 6;
    let enc = |p: &Profile| { let mut d = FACTORY_DATA; p.encode_data(&mut d); d };
    p.assign_feature(Feature::PrecisionAim, None);
    p.assign_feature(Feature::DpiCycle, None);
    assert_eq!((enc(&p)[at(5)], enc(&p)[at(6)]), (255, 255));
    p.assign_feature(Feature::DpiUp, Some(5));
    assert_eq!(enc(&p)[at(5)], 9);
    p.assign_command(5, Profile::new_command("A", vec![Action::key(4, true, 0)]));
    assert_eq!(enc(&p)[at(5)], 2);
    p.assign_feature(Feature::DpiDown, Some(5));
    assert_eq!((enc(&p)[at(5)], p.settings.feature(Feature::DpiUp)), (10, None));
    assert!(!p.loses_left_click());
    p.assign_feature(Feature::DpiDown, Some(0));
    assert!(p.loses_left_click());
}

#[test]
fn the_level_in_use_is_read_from_the_slot() {
    let mut d = Mouse::new();
    for (stored, level) in [(0x40, Some(1)), (0x41, Some(2)), (0x43, Some(4)), (0x44, None), (0xFF, None)] {
        d.io.mem[2][3] = stored;
        assert_eq!(d.slot_info(2).unwrap().level, level);
    }
}
