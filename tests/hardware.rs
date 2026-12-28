//! Needs a real mouse: `cargo test --test hardware -- --ignored`
use ratnative::{device::Device, hid, model::Mouse};

/// R.A.T. DWS. Writes part of slot 4 back with the values it already has, so nothing changes.
#[test]
#[ignore]
fn rewriting_the_same_bytes_is_acknowledged() {
    let mut d = Device::new(hid::Hidraw::open(&hid::find(Mouse::Dws).expect("dongle")).unwrap(), Mouse::Dws);
    d.exclusive(|d| {
        for (at, len) in [(4, 8), (114, 1), (181, 4)] {
            let now = d.read(4, at, len)?;
            d.write_verified(4, at, &now)?;
            assert_eq!(d.read(4, at, len)?, now);
        }
        Ok(())
    })
    .unwrap();
}

/// R.A.T. 8+. Reads slot 4 and writes the same settings back, so nothing changes.
#[test]
#[ignore]
fn rat8_rewriting_the_same_settings_is_acknowledged() {
    rewrite_block(Mouse::Rat8);
}

/// R.A.T. 6+. The same as for the 8+.
#[test]
#[ignore]
fn rat6plus_rewriting_the_same_settings_is_acknowledged() {
    rewrite_block(Mouse::Rat6Plus);
}

fn rewrite_block(mouse: Mouse) {
    let mut d = Device::new(hid::Hidraw::open(&hid::find(mouse).expect(mouse.spec().name)).unwrap(), mouse);
    d.exclusive(|d| {
        let now = ratnative::rat8::read_data(&mut d.io, 4)?;
        ratnative::rat8::write_data(&mut d.io, 4, &now)?;
        assert_eq!(ratnative::rat8::read_data(&mut d.io, 4)?, now);
        Ok(())
    })
    .unwrap();
}

/// R.A.T. 6. Fills slot 4 with a test profile, and puts back what was there. The other slots are only read.
#[test]
#[ignore]
fn rat6_slot_4_stores_a_profile_and_nothing_else_changes() {
    use ratnative::rat6::{read_slot, write_slot, Slot};
    use ratnative::{model::*, settings::*};

    let mut p = Profile::new(Mouse::Rat6, "Tést 4 – with 29 characters.");
    let actions = [
        (0..8).flat_map(|i| [Action::key(4 + i, true, 0), Action::key(4 + i, false, 25)]).collect(),
        vec![Action::media(0xCD)],
        vec![Action::mouse(1, true, 0), Action::mouse(1, false, 300)],
        vec![Action::wheel(true, 0), Action::wheel(false, 0)],
        vec![Action::key(224, true, 0), Action::key(6, true, 0)],
    ];
    for (i, press) in actions.into_iter().enumerate() {
        p.assign_command([2, 3, 7, 8, 1][i], Command { id: new_guid(), name: format!("Command {i}"), playback: i == 0, press, repeat: vec![], release: vec![], extra: vec![] });
    }
    p.settings.dpi = [Dpi { x: 50, y: 100, linked: false }, Dpi::both(1250), Dpi::both(4000), Dpi::both(8200)];
    p.settings.precision = Dpi { x: 200, y: 250, linked: false };
    (p.settings.poll_rate, p.settings.angle_snap) = (500, true);

    let mut d = Device::new(hid::Hidraw::open(&hid::find(Mouse::Rat6).expect("R.A.T. 6")).unwrap(), Mouse::Rat6);
    d.exclusive(|d| {
        assert!(!d.has_hidden_buttons(4)?, "slot 4 has a profile that could not be put back completely");
        let (before, selected) = (d.backup(|_| {})?, d.selected_slot()?);
        let original = read_slot(&mut d.io, 4)?;
        // No assertions until the slot is as it was.
        let mut run = || {
            for e in Mouse::Rat6.spec().effects {
                p.settings.lighting = Lighting { effect: *e, speed: 3000, brightness: 120, zones: [[1, 2, 3], [40, 50, 60], [255, 0, 128]] };
                write_slot(&mut d.io, 4, &Slot::from_profile(&p)?)?;
            }
            d.apply(4, &p, |_| {})?;
            Ok((d.backup(|_| {})?, d.slot_info(4)?, d.selected_slot()?))
        };
        let result = run();
        write_slot(&mut d.io, 4, &original)?;
        d.select_slot(selected)?;
        let after = d.backup(|_| {})?;
        let (during, info, active) = result?;
        assert_eq!((&during.slots[..3], &during.common), (&before.slots[..3], &before.common));
        assert_ne!(during.slots[3], before.slots[3]);
        assert_eq!((info.name.as_str(), info.dpi[0], active), (p.name.as_str(), (50, 100), 4));
        assert_eq!((after, d.selected_slot()?), (before, selected));
        Ok(())
    })
    .unwrap();
}
