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
fn rat6_rewriting_the_same_settings_is_acknowledged() {
    rewrite_block(Mouse::Rat6);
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
