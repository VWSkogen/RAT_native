//! The protocol of the R.A.T. 8+ and 6+ against simulated mice, written from the Windows program's code.
use ratnative::device::{Device, Error};
use ratnative::hid::Transport;
use ratnative::model::*;
use ratnative::rat8::{self, checksum};
use ratnative::settings::{Effect, Feature};
use ratnative::store;
use std::collections::HashMap;
use std::io;

struct Sim {
    data: Vec<Vec<u8>>,
    names: Vec<Vec<u8>>,
    macros: HashMap<u8, Vec<u8>>,
    selected: u8,
    reloads: usize,
    writes: usize,
    command: Vec<u8>,
    bulk: HashMap<u8, Vec<u8>>,
    /// Replies to withhold after each request.
    busy: usize,
    left: usize,
    /// Damage this many block writes on the way in.
    garble: usize,
    /// Store something else than was sent.
    corrupt: bool,
    gone: bool,
    firmware: u8,
}

fn sim() -> Device<Sim> {
    sim_of(Mouse::Rat8)
}
fn sim_of(mouse: Mouse) -> Device<Sim> {
    let data = (0..4u8).map(|s| (0..RAT8_DATA_LEN).map(|i| (i as u8).wrapping_mul(7).wrapping_add(s)).collect()).collect();
    Device::new(
        Sim { data, names: vec![vec![0; RAT8_NAME_LEN]; 4], macros: HashMap::new(), selected: 0, reloads: 0, writes: 0, command: vec![0; 2053], bulk: HashMap::new(), busy: 2, left: 0, garble: 0, corrupt: false, gone: false, firmware: mouse.spec().firmware.0 as u8 },
        mouse,
    )
}

impl Transport for Sim {
    fn sleep(&mut self, _: u64) {}
    fn set_feature(&mut self, r: &[u8]) -> io::Result<()> {
        assert!(r.len() <= 2053, "larger than the report");
        self.left = self.busy;
        self.command = vec![0; 2053];
        if self.gone {
            return Ok(());
        }
        let mut full = r.to_vec();
        full.resize(2053, 0);
        let answer = |c: &mut Vec<u8>, a: &[u8]| c[..a.len()].copy_from_slice(a);
        match r[0] {
            0x0C => {
                assert_eq!(r[1], 0xC4);
                let slot = full[3] as usize;
                match r[2] {
                    8 => answer(&mut self.command, &[0xB0, 0x55, 0xAA, self.firmware]),
                    22 => answer(&mut self.command, &[0xB0, 0xC6, self.selected]),
                    7 => { assert!(slot < 4); self.selected = slot as u8; }
                    0 => self.reloads += 1,
                    23 => {
                        self.data[slot] = vec![0; RAT8_DATA_LEN];
                        self.data[slot][0] = 1;
                        self.names[slot] = vec![0; RAT8_NAME_LEN];
                        answer(&mut self.command, &[0xB0, slot as u8]);
                    }
                    12 => {
                        // A real 8+ replies with just the header and the data: 51 or 737 bytes.
                        let (id, body) = if full[4] == 2 { (6, &self.names[slot]) } else { (5, &self.data[slot]) };
                        let mut b = vec![id, 0xB0, slot as u8, 0];
                        b.extend(body);
                        b[3] = checksum(&b[4..]);
                        self.bulk.insert(id, b);
                    }
                    x => panic!("unexpected command {x}"),
                }
            }
            id @ 4..=6 => {
                self.writes += 1;
                if self.garble > 0 {
                    self.garble -= 1;
                    full[10] ^= 0x40;
                }
                let (index, sum) = (r[2], checksum(&full[4..]));
                answer(&mut self.command, &[0xB0, id, index, full[3], sum]);
                if full[3] == sum {
                    match id {
                        4 => { self.macros.insert(index, r[4..].to_vec()); }
                        5 => {
                            assert_eq!(r.len(), 737);
                            self.data[index as usize] = r[4..].to_vec();
                            if self.corrupt {
                                self.data[index as usize][20] ^= 1;
                            }
                        }
                        _ => { assert_eq!(r.len(), 51); self.names[index as usize] = r[4..].to_vec(); }
                    }
                }
            }
            x => panic!("unexpected report {x}"),
        }
        Ok(())
    }
    fn get_feature(&mut self, id: u8) -> io::Result<Vec<u8>> {
        if self.left > 0 {
            self.left -= 1;
            return Ok(vec![0; 2053]);
        }
        Ok(if id == 0x0C { self.command[..8].to_vec() } else { self.bulk.get(&id).cloned().unwrap_or(vec![0; 2053]) })
    }
}

fn sample() -> Profile {
    let mut p = Profile::new(Mouse::Rat8, "Grüße 🐭");
    p.settings.poll_rate = 500;
    p.settings.angle_snap = true;
    p.settings.dpi[0].x = 850;
    p.settings.lighting.effect = Effect::Steady;
    p.settings.lighting.zones = [[1, 2, 3], [4, 5, 6], [7, 8, 9]];
    p.assign_command(2, Profile::new_command("Copy", vec![Action::key(224, true, 0), Action::key(6, true, 0), Action::key(6, false, 0), Action::key(224, false, 0)]));
    p.assign_command(3, Profile::new_command("Louder", vec![Action::media(233)]));
    p.assign_command(7, Profile::new_command("Slow", vec![Action::key(4, true, 0), Action::key(4, false, 300)]));
    p
}

#[test]
fn apply_changes_only_what_it_should() {
    let mut d = sim();
    let before = d.io.data.clone();
    d.apply(3, &sample(), |_| {}).unwrap();
    let m = &d.io.data[2];
    let was = &before[2];
    assert_eq!(m[0], was[0] & 0xF0 | 2);
    assert_eq!((m[1], m[2], m[3..18].to_vec()), (was[1], 0x80, was[3..18].to_vec()), "lift, angle and unknown bytes are kept");
    assert_eq!(&m[18..22], &[16, 0, 17, 0], "Y is stored before X, in steps of 50");
    // The table has unused places at 0 and 5.
    assert_eq!(m[34..85], was[34..85]);
    assert_eq!(m[105..110], was[105..110]);
    assert_eq!(&m[80 + 3 * 5..][..5], &[2, 1, 6, 0, 0]);
    assert_eq!(m[80 + 4 * 5], 6, "media keys are macros");
    assert_eq!(&m[80 + 6 * 5..][..3], &[16, 8, 8]);
    assert_eq!(m[80 + 9 * 5], 6);
    assert_eq!(m[145..160], was[145..160]);
    assert_eq!((&m[160..165], &m[351..356], &m[542..547]), (&[1, 255, 4, 5, 6][..], &[1, 255, 7, 8, 9][..], &[1, 255, 1, 2, 3][..]));
    for s in [0, 1, 3] {
        assert_eq!(d.io.data[s], before[s], "other slots are untouched");
    }
    assert_eq!((d.io.selected, d.io.reloads, d.selected_slot().unwrap()), (2, 1, 3));
    assert_eq!(d.profile_name(3).unwrap(), "Grüße 🐭");

    let slow = &d.io.macros[&(9 + 2 * 13)];
    assert_eq!(&slow[..6], &[5, 0, 3, 5, 0, 8]);
    assert_eq!(&slow[56..], &[4, 1, 0x2C, 1, 0x84], "delays are in milliseconds");
    assert_eq!(&d.io.macros[&(4 + 2 * 13)][56..], &[3, 233, 0, 0, 3, 0, 0, 0]);
    assert_eq!(d.io.macros.len(), 2);
}

#[test]
fn damaged_writes_are_repeated_and_lasting_faults_reported() {
    let mut d = sim();
    d.io.garble = 1;
    d.apply(1, &sample(), |_| {}).unwrap();
    assert_eq!(d.profile_name(1).unwrap(), "Grüße 🐭");
    d.io.corrupt = true;
    assert_eq!(d.apply(1, &sample(), |_| {}), Err(Error::Verify(20)));
    d.io.gone = true;
    assert!(matches!(d.mouse_firmware(), Err(Error::NoReply(_))));
}

#[test]
fn common_settings_change_one_byte_in_every_slot() {
    let mut d = sim();
    let mut want = d.io.data.clone();
    d.set_angle(-30).unwrap();
    d.set_lift_height(2).unwrap();
    for s in &mut want {
        s[7] = 226;
        s[3] = 2;
    }
    assert_eq!(d.io.data, want);
    let writes = d.io.writes;
    d.set_lift_height(2).unwrap();
    assert_eq!(d.io.writes, writes, "nothing is written when nothing changes");
    let i = d.slot_info(1).unwrap();
    assert_eq!((i.lift, i.angle), (2, Some(-30)));
    assert_eq!((d.mouse_firmware().unwrap(), d.dongle_firmware().unwrap()), (18, None));
}

#[test]
fn backup_and_restore_round_trip() {
    let mut d = sim();
    d.apply(2, &sample(), |_| {}).unwrap();
    let want = (d.io.data.clone(), d.io.names.clone());
    let text = store::backup_text(&d.backup(|_| {}).unwrap());
    d.factory_reset(|_| {}).unwrap();
    assert_ne!(d.io.data, want.0);
    let b = store::parse_backup(&text).unwrap();
    assert_eq!(b.mouse, Mouse::Rat8);
    d.restore(&b, |_| {}).unwrap();
    assert_eq!((d.io.data.clone(), d.io.names.clone()), want);
}

#[test]
fn files_for_the_other_mouse_and_oversized_macros_are_refused_before_writing() {
    let mut d = sim();
    assert!(matches!(d.apply(1, &Profile::new(Mouse::Dws, "x"), |_| {}), Err(Error::Invalid(_))));
    let dws = store::Backup { mouse: Mouse::Dws, slots: vec![vec![0; 256]; 4], common: vec![] };
    assert!(matches!(d.restore(&dws, |_| {}), Err(Error::Invalid(_))));
    let mut p = sample();
    p.assign_command(0, Profile::new_command("Long", (0..498).map(|i| Action::key(4, i % 2 == 0, 300)).collect()));
    assert_eq!(d.io.writes, 0);
    d.apply(1, &p, |_| {}).unwrap(); // 2048 bytes, one less than fits
    let mut p = sample();
    let mut c = Profile::new_command("Longest", vec![Action::media(233); 400]);
    c.repeat = c.press.clone();
    p.assign_command(0, c);
    let writes = d.io.writes;
    assert!(matches!(d.apply(1, &p, |_| {}), Err(Error::Invalid(_))));
    assert_eq!(d.io.writes, writes);
}

#[test]
fn switching_a_feature_off_disables_its_own_button() {
    // The original disables Forward when precision aim is switched off.
    let mut p = Profile::new(Mouse::Rat8, "x");
    let enc = |p: &Profile| { let mut d = vec![0; RAT8_DATA_LEN]; p.encode_data(&mut d); d };
    p.assign_feature(Feature::PrecisionAim, None);
    let d = enc(&p);
    assert_eq!((d[100], d[110], d[115], d[120]), (1, 0xFF, 9, 10));
    assert!(!p.loses_left_click());
}

#[test]
fn rat6plus_differs_in_dpi_format_and_scroll_order() {
    let mut d = sim_of(Mouse::Rat6Plus);
    let was = d.io.data[1].clone();
    let mut p = Profile::new(Mouse::Rat6Plus, "Six");
    assert_eq!(p.settings.dpi[3].x, 12000);
    p.settings.dpi[0].x = 900;
    p.settings.precision.x = 12000;
    p.assign_command(9, Profile::new_command("Up", vec![Action::media(233)]));
    d.apply(2, &p, |_| {}).unwrap();
    let m = &d.io.data[1];
    assert_eq!(m[18..26], [8, 9, 16, 16, 32, 32, 120, 120], "one byte per axis, Y first, in steps of 100");
    assert_eq!(m[26..80], was[26..80], "the bytes the 8+ has DPI in are left alone");
    assert_eq!(m[80 + 6 * 5..][..3], [16, 4, 120]);
    assert_eq!((&m[80 + 11 * 5..][..2], m[80 + 12 * 5]), (&[0, 1][..], 6), "scroll down comes before scroll up");
    assert_eq!(d.io.macros.keys().collect::<Vec<_>>(), [&(12 + 13)]);
    let i = d.slot_info(2).unwrap();
    assert_eq!((i.name.as_str(), i.dpi), ("Six", [(900, 800), (1600, 1600), (3200, 3200), (12000, 12000)]));
    assert_eq!((d.mouse_firmware().unwrap(), d.dongle_firmware().unwrap()), (6, None));
}

#[test]
fn rat6plus_and_rat8_do_not_accept_each_others_files() {
    // Their memory has the same size but not the same layout.
    let (mut six, mut eight) = (sim_of(Mouse::Rat6Plus), sim());
    assert!(matches!(six.apply(1, &Profile::new(Mouse::Rat8, "x"), |_| {}), Err(Error::Invalid(_))));
    let text = store::backup_text(&six.backup(|_| {}).unwrap());
    let b = store::parse_backup(&text).unwrap();
    assert_eq!(b.mouse, Mouse::Rat6Plus);
    assert!(matches!(eight.restore(&b, |_| {}), Err(Error::Invalid(_))));
    assert_eq!((six.io.writes, eight.io.writes), (0, 0));
    six.restore(&b, |_| {}).unwrap();

    let (_, headless) = text.split_once('\n').unwrap();
    assert!(store::parse_backup(headless).unwrap_err().contains("which mouse"));
    assert!(store::parse_backup(&text.replace("6+", "DWS")).is_err(), "the size must fit the named mouse");
    let dws = store::Backup { mouse: Mouse::Dws, slots: vec![vec![7; 256]; 4], common: vec![] };
    let text = store::backup_text(&dws);
    assert_eq!(store::parse_backup(text.split_once('\n').unwrap().1).unwrap(), dws);
}

#[test]
fn commands_of_which_the_mouse_skips_a_part() {
    let key = || vec![Action::key(4, true, 0), Action::key(4, false, 50)];
    let c = |press, repeat, release| Command { id: new_guid(), name: "x".into(), playback: false, press, repeat, release, extra: vec![] };
    for m in Mouse::ALL {
        let block = matches!(m, Mouse::Rat6Plus | Mouse::Rat8);
        assert_eq!(c(key(), vec![], key()).is_cut_short(m), block, "{m:?}");
        assert_eq!(c(key(), key(), vec![]).is_cut_short(m), block, "{m:?}");
        assert!(!c(key(), vec![], vec![]).is_cut_short(m), "{m:?}");
    }
    let mut l = c(key(), vec![], vec![]);
    l.playback = true;
    assert!(!l.is_cut_short(Mouse::Rat8));
}

#[test]
fn single_mouse_buttons_are_not_macros() {
    let preset = |n: &str| store::preset(n).unwrap();
    for mouse in [Mouse::Rat8, Mouse::Rat6Plus] {
        let mut d = sim_of(mouse);
        let mut p = Profile::new(mouse, "x");
        for (b, n) in ["Left click", "Right click", "Middle click", "Mouse back", "Mouse forward"].into_iter().enumerate() {
            assert!(!preset(n).is_cut_short(mouse), "{n}");
            p.assign_command(b, preset(n));
        }
        d.apply(4, &p, |_| {}).unwrap();
        let at = |b: usize| 80 + 5 * mouse.buttons()[b].index as usize;
        assert_eq!([0, 1, 2, 3, 4].map(|b| d.io.data[3][at(b)..][..5].to_vec()), [1u8, 2, 4, 8, 16].map(|m| vec![1, m, 0, 0, 0]));
        assert!(d.io.macros.is_empty());

        // Anything more than holding one button is still a macro.
        let hold = preset("Left click");
        let click = Command { press: vec![Action::mouse(1, true, 0), Action::mouse(1, false, 0)], repeat: vec![], release: vec![], ..hold.clone() };
        let double = Command { press: [click.press.clone(), click.press.clone()].concat(), ..click.clone() };
        let late = Command { press: vec![Action::mouse(1, true, 100)], ..hold.clone() };
        let other = Command { release: vec![Action::mouse(2, false, 0)], ..hold.clone() };
        let repeating = Command { playback: true, ..hold.clone() };
        for c in [click, double, late, other, repeating, preset("Scroll up")] {
            assert_eq!(c.kind(mouse), Some(Kind::Macro), "{c:?}");
        }
        assert_eq!(hold.kind(mouse), Some(Kind::Button));
    }
    // The other mice get them as before.
    assert_eq!([Mouse::Dws, Mouse::Rat6].map(|m| preset("Left click").kind(m)), [Some(Kind::Macro); 2]);
}

#[test]
fn a_slot_without_a_name_shows_none() {
    // Seen on an 8+ after its buttons were used. The slots had never been given a name.
    let mut used = vec![0xFF; RAT8_NAME_LEN];
    for i in [1, 3, 4, 8, 12, 19, 23, 24, 25] {
        used[i] = 0;
    }
    (used[7], used[26], used[27]) = (0x66, 0xE8, 3);
    assert_eq!(rat8::decode_name(&used), "");
    assert_eq!(rat8::decode_name(&[0xFF; RAT8_NAME_LEN]), "");
    assert_eq!(rat8::decode_name(&[0; RAT8_NAME_LEN]), "");
    let long = "A name with 23 letters.";
    assert_eq!(rat8::decode_name(&rat8::encode_name(long)), long);
}

#[test]
fn the_level_in_use_is_read_from_the_slot() {
    for (mouse, known) in [(Mouse::Rat8, true), (Mouse::Rat6Plus, false)] {
        let mut d = sim_of(mouse);
        for (stored, level) in [(0x40, Some(1)), (0x43, Some(4)), (0x44, None)] {
            d.io.data[1][mouse.level_offset()] = stored;
            assert_eq!(d.slot_info(2).unwrap().level, level.filter(|_| known));
        }
    }
    assert_eq!(Mouse::Rat8.level_offset(), 17);
}
