use ratnative::model::*;
use ratnative::settings::{Dpi, Effect, Feature, Lighting, Settings};
use ratnative::{hid, pr0, store};

fn scratch(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("ratNative-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

#[test]
fn profile_files_round_trip() {
    let dir = scratch("files");
    let lib = store::Library::open(dir.clone()).unwrap();
    let mut p = Profile::new(Mouse::Dws, "It's a [test] \\");
    p.settings.precision = Dpi { x: 700, y: 900, linked: false };
    p.settings.angle_snap = true;
    p.assign_feature(Feature::DpiUp, Some(8));
    p.assign_feature(Feature::PrecisionAim, None);
    let mut c = Profile::new_command("a=b", vec![Action::wheel(false, 0), Action::key(4, true, 250), Action::media(233)]);
    c.playback = true;
    c.repeat = vec![Action::mouse(2, true, 0)];
    p.assign_command(11, c);
    p.assign_command(12, store::preset("Copy").unwrap());
    let path = lib.new_path("a/b");
    assert_eq!(path.file_name().unwrap(), "a_b.pr0");
    store::save(&path, &p).unwrap();
    let q = store::load(&path).unwrap();
    assert_eq!((&q.name, &q.commands, &q.assignments, &q.settings), (&p.name, &p.commands, &p.assignments, &p.settings));
    // Saving what was loaded changes nothing, including parts this program does not use.
    let first = std::fs::read(&path).unwrap();
    store::save(&path, &q).unwrap();
    assert_eq!(first, std::fs::read(&path).unwrap());
    assert_eq!(&first[..2], &[0xFF, 0xFE]);
    assert!(pr0::decode_text(&first).contains("mousepointer=0x00010030"));
    assert_ne!(lib.new_path("a/b"), path);
    lib.delete(&path).unwrap();
    assert!(lib.profiles().is_empty() && !path.with_extension("xml").exists());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn bad_files_are_errors_not_crashes() {
    for t in ["", "hello", "[", "[profile", "[profile='x", "[profile=x [", "[profile=x []]", "[a<3", "[=]", "[profile ==]"] {
        assert!(pr0::parse(t).is_err(), "{t}");
    }
    assert!(pr0::parse(&"[a ".repeat(100_000)).is_err());
    assert!(Settings::from_xml("<x", Mouse::Dws).is_err());
    let odd = Settings::from_xml("<RATDWS><DpiValues><Dpi X='99999' Y='1'/></DpiValues><PollRate Value='_3'/><FeatureMapping><Feature Id='DPIUp' Assignment='99'/></FeatureMapping></RATDWS>", Mouse::Dws).unwrap();
    assert_eq!((odd.dpi[0].x, odd.dpi[0].y, odd.poll_rate, odd.feature(Feature::DpiUp)), (16000, 100, 1000, None));
}

#[test]
fn all_presets_are_usable() {
    let p = store::presets();
    for (i, x) in p.iter().enumerate() {
        assert!(!p[..i].iter().any(|o| o.command.id == x.command.id || (o.group, &o.command.name) == (x.group, &x.command.name)), "{} is there twice", x.command.name);
    }
    let copy = store::preset("Copy").unwrap();
    assert_eq!(copy.press, [Action::key(224, true, 0), Action::key(6, true, 0), Action::key(6, false, 0), Action::key(224, false, 0)]);
    assert_eq!(store::preset("Zoom out").unwrap().press, [Action::key(224, true, 0), Action::wheel(false, 0), Action::key(224, false, 0)]);
    assert_eq!(copy.id, "52415444-5753-4000-8000-000000000005", "saved favourites go by this id");
    for x in &p {
        assert!(Mouse::ALL.iter().all(|m| x.command.kind(*m).is_some()), "{} has no press actions", x.command.name);
    }
}

#[test]
fn new_profiles_list_the_controls_of_their_mouse() {
    for mouse in Mouse::ALL {
        let file = pr0::parse(&pr0::write(&Profile::new(mouse, "x").to_node())).unwrap();
        assert_eq!(Profile::mouse_of(&file), mouse);
        let controls = file.find("controls").unwrap();
        let known = |c: u32| controls.children.iter().any(|n| n.attr(&n.tag) == Some(&format!("0x{c:08X}")));
        assert!(mouse.buttons().iter().all(|b| known(b.control)));
    }
}

#[test]
fn events() {
    use hid::{parse_event, Event::*};
    let e = |d: &[u8]| parse_event(d, Mouse::Dws);
    assert_eq!(e(&[3, 0xA2, 1, 0, 0]), Some(ProfileSwitched(2)));
    assert_eq!(e(&[3, 0xAC, 210, 0, 0]), Some(MouseAsleep));
    // Seen on a DWS with the levels 800, 1600, 6400 and 16000.
    for (i, (code, dpi)) in [(7, 800), (15, 1600), (63, 6400), (159, 16000)].into_iter().enumerate() {
        assert_eq!(e(&[3, 0xA3, i as u8, code, 0]), Some(DpiLevel { level: i as u8 + 1, dpi: Some(dpi) }));
    }
    // Seen on an 8+ with the levels 800, 1600, 3200 and 16000. X and Y follow each other.
    for (m, level, dpi) in [([3, 0xA3, 1, 0x20, 0, 0x20, 0], 2, 1600), ([3, 0xA3, 2, 0x40, 0, 0x40, 0], 3, 3200), ([3, 0xA3, 3, 0x40, 1, 0x40, 1], 4, 16000)] {
        assert_eq!(parse_event(&m, Mouse::Rat8), Some(DpiLevel { level, dpi: Some(dpi) }));
    }
    assert_eq!(parse_event(&[3, 0xA3, 2, 32, 0], Mouse::Rat6Plus), Some(DpiLevel { level: 3, dpi: None }));
    assert_eq!(e(&[1, 0xA2, 1, 0, 0]), None);
    assert_eq!(e(&[3]), None);
}

#[test]
fn rat8_profiles_keep_their_mouse_and_lighting() {
    let dir = scratch("rat8");
    let lib = store::Library::open(dir.clone()).unwrap();
    let mut p = Profile::new(Mouse::Rat8, "Eight");
    p.settings.lighting = Lighting { effect: Effect::ColourChase, speed: 9000, brightness: 77, zones: [[1, 2, 3], [4, 5, 6], [7, 8, 9]] };
    p.settings.poll_rate = 2000;
    p.settings.dpi[0] = Dpi { x: 50, y: 850, linked: false };
    p.assign_feature(Feature::DpiCycle, Some(7));
    p.assign_command(8, store::preset("Copy").unwrap());
    let path = lib.new_path("Eight");
    store::save(&path, &p).unwrap();
    let q = store::load(&path).unwrap();
    assert_eq!((q.mouse, &q.commands, &q.assignments, &q.settings), (Mouse::Rat8, &p.commands, &p.assignments, &p.settings));
    let xml = pr0::decode_text(&std::fs::read(path.with_extension("xml")).unwrap());
    // The Windows program numbers the thumb wheel directions the other way round in this file.
    assert!(xml.contains("<RAT8P>") && xml.contains("Id=\"DPICycle\" Assignment=\"8\""), "{xml}");
    std::fs::remove_dir_all(dir).unwrap();

    let wild = Settings::from_xml("<RAT8P><DpiValues><Dpi X='1' Y='875'/></DpiValues><PrecisionAim><Dpi X='16000' Y='9'/></PrecisionAim><LedColourZones><LedColourZone Red='900'/></LedColourZones><LedEffect EffectType='Heartbeat' Duration='x' Brightness='999'/></RAT8P>", Mouse::Rat8).unwrap();
    assert_eq!((wild.dpi[0].x, wild.dpi[0].y, wild.precision.x, wild.precision.y), (50, 850, 8200, 50));
    assert_eq!((wild.lighting.zones[0], wild.lighting.brightness, wild.lighting.effect), ([255, 0, 0], 255, Effect::Breathing));
}

#[test]
fn feature_report_sizes_come_from_the_descriptor() {
    // Report 5: 736 + 3 bytes given as a two-byte count; report 12: 8 bytes, inside a push and pop.
    let d = [0x75, 8, 0x85, 5, 0x96, 0xE3, 0x02, 0xB1, 2, 0xA4, 0x85, 12, 0x95, 8, 0xB1, 2, 0xB4, 0x95, 1, 0xB1, 2];
    let s = hid::feature_sizes(&d);
    assert_eq!((s[&5], s[&12], s.len()), (741, 9, 2));
    assert!(hid::feature_sizes(&[0xFE]).is_empty() && hid::feature_sizes(&[0x97]).is_empty());
}

#[test]
fn rat6plus_profiles_keep_their_mouse_and_limits() {
    let dir = scratch("rat6");
    let lib = store::Library::open(dir.clone()).unwrap();
    let mut p = Profile::new(Mouse::Rat6Plus, "Six");
    p.settings.precision = Dpi::both(12000);
    let path = lib.new_path("Six");
    store::save(&path, &p).unwrap();
    let q = store::load(&path).unwrap();
    assert_eq!((q.mouse, &q.settings), (Mouse::Rat6Plus, &p.settings));
    assert!(pr0::decode_text(&std::fs::read(path.with_extension("xml")).unwrap()).contains("<RAT6P>"));
    std::fs::remove_dir_all(dir).unwrap();

    let wild = Settings::from_xml("<RAT6P><DpiValues><Dpi X='16000' Y='850'/></DpiValues></RAT6P>", Mouse::Rat6Plus).unwrap();
    assert_eq!((wild.dpi[0].x, wild.dpi[0].y), (12000, 800));
}

#[test]
fn profiles_from_before_the_rename_are_taken_over_once() {
    let base = scratch("rename");
    let old = base.join("ratdws/profiles/Mine.pr0");
    std::fs::create_dir_all(old.parent().unwrap()).unwrap();
    std::fs::write(&old, "mine").unwrap();
    let dir = store::data_dir_in(&base);
    assert_eq!(dir, base.join("ratNative"));
    assert_eq!(std::fs::read_to_string(dir.join("profiles/Mine.pr0")).unwrap(), "mine");
    assert!(!base.join("ratdws").exists());

    // An existing new folder is never replaced.
    std::fs::create_dir_all(old.parent().unwrap()).unwrap();
    assert_eq!(store::data_dir_in(&base), dir);
    assert!(dir.join("profiles/Mine.pr0").exists() && base.join("ratdws").exists());
    std::fs::remove_dir_all(base).unwrap();
}
