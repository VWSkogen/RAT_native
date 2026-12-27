//! The R.A.T. 8+ protocol against a simulated mouse, written from the Windows program's code.
use ratdws::device::{Device, Error};
use ratdws::hid::Transport;
use ratdws::model::*;
use ratdws::rat8::checksum;
use ratdws::settings::{Effect, Feature};
use ratdws::store;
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
}

fn sim() -> Device<Sim> {
    let data = (0..4u8).map(|s| (0..RAT8_DATA_LEN).map(|i| (i as u8).wrapping_mul(7).wrapping_add(s)).collect()).collect();
    Device::new(
        Sim { data, names: vec![vec![0; RAT8_NAME_LEN]; 4], macros: HashMap::new(), selected: 0, reloads: 0, writes: 0, command: vec![0; 2053], bulk: HashMap::new(), busy: 2, left: 0, garble: 0, corrupt: false, gone: false },
        Mouse::Rat8,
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
                    8 => answer(&mut self.command, &[0xB0, 0x55, 0xAA, 18]),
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
                        let (id, body, checked) = if full[4] == 2 { (6, &self.names[slot], 47) } else { (5, &self.data[slot], 736) };
                        let mut b = vec![id, 0xB0, slot as u8, 0];
                        b.extend(body);
                        b.resize(2053, 0);
                        b[3] = checksum(&b[4..4 + checked]);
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
        Ok(if id == 0x0C { self.command.clone() } else { self.bulk.get(&id).cloned().unwrap_or(vec![0; 2053]) })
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
    assert_eq!((i.lift, i.angle), (2, -30));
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
    let dws = store::Backup { mouse: Mouse::Dws, slots: vec![vec![0; 256]; 4] };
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
