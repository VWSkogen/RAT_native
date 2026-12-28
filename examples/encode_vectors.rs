//! Development aid: prints random profiles, or their encoding, for comparison with the original encoder.
//! Arguments: `input` or `output`, then `dws`, `6+` or `8+`. The R.A.T. 6 has no such encoding.
use ratnative::{model::*, settings::*};

struct Rng(u64);
impl Rng {
    fn n(&mut self, max: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) % max
    }
}

fn main() {
    let show_input = std::env::args().nth(1).as_deref() == Some("input");
    let id = std::env::args().nth(2).unwrap_or("dws".into());
    let mouse = Mouse::ALL.into_iter().find(|m| m.spec().id == id && *m != Mouse::Rat6).expect("dws, 6+ or 8+");
    let (spec, count) = (mouse.spec(), mouse.buttons().len());
    let mut r = Rng(0x9E37_79B9_7F4A_7C15);
    for _ in 0..20_000 {
        let mut p = Profile::new(mouse, "x");
        let mut dpi = |max: u16| {
            let mut v = || (r.n((max / spec.dpi_step) as u64) as u16 + 1) * spec.dpi_step;
            Dpi { x: v(), y: v(), linked: false }
        };
        for d in &mut p.settings.dpi {
            *d = dpi(spec.dpi_max);
        }
        p.settings.precision = dpi(spec.precision_max);
        p.settings.poll_rate = spec.poll_rates[r.n(spec.poll_rates.len() as u64) as usize];
        p.settings.angle_snap = r.n(2) == 1;
        if !spec.effects.is_empty() {
            let mut c = || [r.n(256) as u8, r.n(256) as u8, r.n(256) as u8];
            let zones = [c(), c(), c()];
            p.settings.lighting = Lighting { effect: spec.effects[r.n(5) as usize], speed: (r.n(60) as u16 + 1) * 1000, brightness: r.n(256) as u8, zones };
        }
        for f in Feature::ALL {
            let b = r.n(20) as usize;
            p.assign_feature(f, (b < count).then_some(b));
        }
        for c in 0..r.n(5) {
            let mode = r.n(4);
            let mut block = |max: u64| -> Vec<Action> {
                (0..r.n(max)).map(|_| {
                    let time = if r.n(3) == 0 { r.n(3000) as u16 } else { 0 };
                    match if mode == 3 { r.n(3) } else { mode } {
                        0 => Action::key(if r.n(3) == 0 { 224 + r.n(8) } else { 4 + r.n(120) } as u16, r.n(2) == 1, if mode == 0 { 0 } else { time }),
                        1 => Action::media(r.n(600) as u16),
                        _ if r.n(3) == 0 => Action::wheel(r.n(2) == 1, time),
                        _ => Action::mouse(1 + r.n(5) as u16, r.n(2) == 1, time),
                    }
                }).collect()
            };
            let (press, repeat, release) = (block(9), block(4), block(4));
            let cmd = Command { id: format!("c{c}"), name: format!("Name{c}é"), playback: r.n(2) == 1, press, repeat, release, extra: vec![] };
            p.assign_command(r.n(count as u64) as usize, cmd);
        }
        let slot = 1 + r.n(4) as u8;
        // Known, deliberate difference: a feature switched off while its usual button has another feature.
        let taken = |f: &Feature| mouse.home(*f).is_some_and(|h| Feature::ALL.iter().any(|o| p.settings.feature(*o) == Some(h)));
        if Feature::ALL.iter().any(|f| p.settings.feature(*f).is_none() && taken(f)) {
            continue;
        }
        // Another one: the 6+ and 8+ get ordinary mouse buttons instead of macros that click once.
        if p.commands.iter().any(|c| c.kind(mouse) == Some(Kind::Button)) {
            continue;
        }
        if show_input {
            let s = &p.settings;
            let mut n: Vec<u16> = s.dpi.iter().chain([&s.precision]).flat_map(|d| [d.x, d.y]).collect();
            n.extend([s.poll_rate, s.angle_snap as u16]);
            n.extend(Feature::ALL.map(|f| s.feature(f).map_or(255, |b| spec.buttons[b].xml as u16)));
            n.push(slot as u16);
            if !spec.effects.is_empty() {
                let l = &s.lighting;
                let effect = spec.effects.iter().position(|e| *e == l.effect).unwrap_or(0);
                n.extend([effect as u16, l.speed, l.brightness as u16]);
                n.extend(l.zones.iter().flatten().map(|v| *v as u16));
            }
            let n: Vec<_> = n.iter().map(u16::to_string).collect();
            let a: Vec<_> = p.assignments.iter().map(|a| a.clone().unwrap_or("-".into())).collect();
            print!("{}|{}", n.join(","), a.join(","));
            for c in &p.commands {
                let b = |v: &[Action]| v.iter().map(|a| format!("{}:{}:{}:{}:{}", a.source as u8, a.page, a.usage, a.value, a.time)).collect::<Vec<_>>().join(",");
                print!("|{};{};{};{};{};{}", c.id, c.name, c.playback as u8, b(&c.press), b(&c.repeat), b(&c.release));
            }
            println!();
        } else {
            let hex = |b: &[u8]| b.iter().map(|b| format!("{b:02X}")).collect::<String>();
            // The 6+ and 8+ keep unknown bytes, so start from something recognisable.
            let mut d = if mouse == Mouse::Dws { vec![0; DATA_LEN] } else { vec![0x5A; RAT8_DATA_LEN] };
            p.encode_data(&mut d);
            print!("{}", hex(&d));
            for (i, m) in p.encode_macros(slot) {
                print!(" m{i}:{}", hex(&m));
            }
            println!();
        }
    }
}
