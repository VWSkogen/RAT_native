//! Operations on a mouse, and the protocol of the R.A.T. DWS: 9-byte feature reports, id 0x0C.
//! A reply is ready when its first byte is 0xB0 (0xB1 means busy). See `rat8` for the R.A.T. 6+ and 8+.
use crate::hid::Transport;
use crate::model::{self, Mouse, Profile, DATA_LEN, NAME_OFFSET, SLOT_LEN};
use crate::rat8;
use crate::store::Backup;
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Nothing answered: usually the mouse is off, asleep or out of range.
    NoReply(&'static str),
    Io(String),
    Verify(usize),
    Invalid(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::NoReply(op) => write!(f, "The mouse did not answer ({op}). Check that it is plugged in, or switched on and near its dongle."),
            Error::Io(e) => write!(f, "Could not talk to the mouse: {e}"),
            Error::Verify(at) => write!(f, "Read-back check failed at byte {at}. Try again, with a wireless mouse close to its dongle."),
            Error::Invalid(e) => f.write_str(e),
        }
    }
}
impl std::error::Error for Error {}
pub type Result<T> = std::result::Result<T, Error>;

const REPORT_ID: u8 = 0x0C;
const REPORT_LEN: usize = 9;
type Report = [u8; REPORT_LEN];
pub(crate) const READY: u8 = 0xB0;
/// What fits in the 6+ and 8+'s macro report, which the original's firmware tools put at 2053 bytes.
const RAT8_MAX_MACRO: usize = 2053 - 4;
const READ_OK: u8 = 0xC0;
const WRITE_OK: u8 = 0xC1;

pub struct Device<T: Transport> {
    pub io: T,
    pub mouse: Mouse,
}

/// What a slot contains, for display.
pub struct SlotInfo {
    pub name: String,
    pub dpi: [(u32, u32); 4],
    pub lift: u8,
    pub angle: i8,
}

pub fn check_slot(slot: u8) -> Result<()> {
    if (1..=4).contains(&slot) { Ok(()) } else { Err(Error::Invalid(format!("Profile slot must be 1 to 4, not {slot}"))) }
}

impl<T: Transport> Device<T> {
    pub fn new(io: T, mouse: Mouse) -> Self {
        Self { io, mouse }
    }

    /// Runs `f` with exclusive access to the device.
    pub fn exclusive<R>(&mut self, f: impl FnOnce(&mut Self) -> Result<R>) -> Result<R> {
        self.io.lock().map_err(|e| Error::Io(e.to_string()))?;
        let r = f(self);
        self.io.unlock();
        r
    }

    fn command(&mut self, op: &'static str, payload: &[u8], accept: impl Fn(&Report) -> bool) -> Result<Report> {
        let mut report: Report = [0; REPORT_LEN];
        report[0] = REPORT_ID;
        report[1..=payload.len()].copy_from_slice(payload);
        let mut last_err = None;
        for _ in 0..3 {
            if let Err(e) = self.io.set_feature(&report) {
                last_err = Some(e.to_string());
                self.io.sleep(40);
                continue;
            }
            self.io.sleep(40);
            for _ in 0..40 {
                match self.io.get_feature(REPORT_ID).map(|r| Report::try_from(r.as_slice())) {
                    Ok(Ok(r)) if r[0] == READY && accept(&r) => return Ok(r),
                    Ok(_) => {}
                    Err(e) => last_err = Some(e.to_string()),
                }
                self.io.sleep(10);
            }
        }
        Err(last_err.map_or(Error::NoReply(op), Error::Io))
    }

    /// Firmware of the wireless dongle, if the mouse has one.
    pub fn dongle_firmware(&mut self) -> Result<Option<u8>> {
        match self.mouse {
            Mouse::Dws => Ok(Some(self.command("dongle firmware", &[0xC4, 8], |_| true)?[3])),
            Mouse::Rat6 | Mouse::Rat8 => Ok(None),
        }
    }
    pub fn mouse_firmware(&mut self) -> Result<u8> {
        match self.mouse {
            Mouse::Dws => Ok(self.command("mouse firmware", &[0xC4, 8, 2], |_| true)?[3]),
            Mouse::Rat6 | Mouse::Rat8 => rat8::firmware(&mut self.io),
        }
    }
    pub fn selected_slot(&mut self) -> Result<u8> {
        if self.mouse != Mouse::Dws {
            return rat8::selected_slot(&mut self.io);
        }
        let r = self.command("active profile", &[0xDD, 0x10], |r| r[1] == READ_OK && r[2] == 0x10)?;
        let slot = (r[4] & 0x0F) + 1;
        Ok(if slot > 4 { 1 } else { slot })
    }
    pub fn select_slot(&mut self, slot: u8) -> Result<()> {
        check_slot(slot)?;
        match self.mouse {
            Mouse::Dws => self.command("select profile", &[0xDE, 0x10, 0, 64 + slot - 1], |_| true).map(drop),
            Mouse::Rat6 | Mouse::Rat8 => rat8::select_slot(&mut self.io, slot),
        }
    }
    /// Makes a slot active, as when the user picks it.
    pub fn activate(&mut self, slot: u8) -> Result<()> {
        self.select_slot(slot)?;
        if self.mouse == Mouse::Dws { self.reload() } else { Ok(()) }
    }
    /// Prepares the DWS for configuration. The others need nothing.
    pub fn enter_ap_mode(&mut self) -> Result<()> {
        match self.mouse {
            Mouse::Dws => self.command("enter configuration mode", &[0xC4, 6, 2], |_| true).map(drop),
            Mouse::Rat6 | Mouse::Rat8 => Ok(()),
        }
    }
    pub fn reload(&mut self) -> Result<()> {
        if self.mouse != Mouse::Dws {
            return rat8::reload(&mut self.io);
        }
        self.command("reload", &[0xC4, 0], |_| true)?;
        self.enter_ap_mode()
    }
    pub fn start_calibration(&mut self) -> Result<()> {
        match self.mouse {
            Mouse::Dws => self.command("calibrate", &[0xC4, 6, 7], |_| true).map(drop),
            Mouse::Rat6 | Mouse::Rat8 => rat8::start_calibration(&mut self.io),
        }
    }

    pub fn slot_info(&mut self, slot: u8) -> Result<SlotInfo> {
        check_slot(slot)?;
        let m = self.mouse;
        let d = match m {
            Mouse::Dws => self.read(slot, 0, 20)?,
            Mouse::Rat6 | Mouse::Rat8 => rat8::read_data(&mut self.io, slot)?,
        };
        Ok(SlotInfo { name: self.profile_name(slot)?, dpi: m.read_dpi(&d), lift: d[m.lift_offset()], angle: d[m.angle_offset()] as i8 })
    }

    // Reading and writing any part of a slot: DWS only.

    pub fn read(&mut self, slot: u8, start: usize, len: usize) -> Result<Vec<u8>> {
        check_slot(slot)?;
        if start + len > SLOT_LEN {
            return Err(Error::Invalid("read outside the profile".into()));
        }
        let mut out = Vec::with_capacity(len);
        while out.len() < len {
            let at = (start + out.len()) as u8;
            let four = len - out.len() >= 4;
            let op = if four { 0xDD } else { 0xDF };
            let r = self.command("read profile", &[op, at, slot], |r| r[1] == READ_OK && r[2] == at && r[3] == slot)?;
            out.extend_from_slice(if four { &r[4..8] } else { &r[4..5] });
        }
        Ok(out)
    }

    /// Writes exactly `data`. The original pads short writes to four bytes and so
    /// overwrites neighbouring settings; the tail is written byte by byte here.
    pub fn write(&mut self, slot: u8, start: usize, data: &[u8]) -> Result<()> {
        check_slot(slot)?;
        if start + data.len() > SLOT_LEN {
            return Err(Error::Invalid("write outside the profile".into()));
        }
        let mut done = 0;
        while done < data.len() {
            let at = (start + done) as u8;
            let n = if data.len() - done >= 4 { 4 } else { 1 };
            let mut p = vec![if n == 4 { 0xDC } else { 0xDE }, at, slot];
            p.extend_from_slice(&data[done..done + n]);
            self.command("write profile", &p, |r| r[1] == WRITE_OK && r[2] == at && r[3] == slot)?;
            done += n;
        }
        Ok(())
    }

    pub fn write_verified(&mut self, slot: u8, start: usize, data: &[u8]) -> Result<()> {
        self.write(slot, start, data)?;
        let back = self.read(slot, start, data.len())?;
        match data.iter().zip(&back).position(|(a, b)| a != b) {
            Some(i) => Err(Error::Verify(start + i)),
            None => Ok(()),
        }
    }

    /// Reads the slot again and compares, for the 6+ and 8+. A reply can be left over from before the write, so look twice.
    fn verify_rat8(&mut self, slot: u8, data: &[u8]) -> Result<()> {
        let mut bad = 0;
        for _ in 0..2 {
            let back = rat8::read_data(&mut self.io, slot)?;
            match data.iter().zip(&back).position(|(a, b)| a != b) {
                None => return Ok(()),
                Some(i) => bad = i,
            }
        }
        Err(Error::Verify(bad))
    }

    pub fn write_macro(&mut self, index: u8, data: &[u8]) -> Result<()> {
        if self.mouse != Mouse::Dws {
            return rat8::write_macro(&mut self.io, index, data);
        }
        self.command("select macro", &[0xC4, 0x0B, index, 1], |_| true)?;
        for (i, at) in (0..data.len().div_ceil(256) * 256).step_by(4).enumerate() {
            let mut w = [0xFF; 4];
            for (j, b) in w.iter_mut().enumerate() {
                if let Some(v) = data.get(i * 4 + j) {
                    *b = *v;
                }
            }
            let (lo, hi) = (at as u8, (at >> 8) as u8 | 0x80);
            self.command("write macro", &[0xDC, lo, hi, w[0], w[1], w[2], w[3]], |r| r[1] == WRITE_OK && r[2] == lo && r[3] == hi)?;
        }
        Ok(())
    }

    pub fn profile_name(&mut self, slot: u8) -> Result<String> {
        check_slot(slot)?;
        if self.mouse != Mouse::Dws {
            return Ok(rat8::decode_name(&rat8::read_name(&mut self.io, slot)?));
        }
        let len = self.read(slot, NAME_OFFSET, 1)?[0] as usize;
        if len == 0 || len == 0xFF {
            return Ok(String::new());
        }
        // Read whole dwords: it is much quicker than reading a tail byte by byte.
        let bytes = self.read(slot, NAME_OFFSET + 1, len.min(58).div_ceil(4) * 4)?;
        Ok(model::decode_name(&bytes[..len.min(58)]))
    }
    pub fn set_profile_name(&mut self, slot: u8, name: &str) -> Result<()> {
        check_slot(slot)?;
        match self.mouse {
            Mouse::Dws => self.write_verified(slot, NAME_OFFSET, &model::encode_name(name, Mouse::Dws)),
            Mouse::Rat6 | Mouse::Rat8 => rat8::write_name(&mut self.io, slot, &rat8::encode_name(name)),
        }
    }

    /// Sends a whole profile to a slot and makes it active.
    pub fn apply(&mut self, slot: u8, profile: &Profile, mut progress: impl FnMut(&str)) -> Result<()> {
        check_slot(slot)?;
        if profile.mouse != self.mouse {
            return Err(Error::Invalid(format!("This profile is for a {}, not a {}", profile.mouse.spec().name, self.mouse.spec().name)));
        }
        let macros = profile.encode_macros(slot);
        if self.mouse != Mouse::Dws && macros.iter().any(|m| m.1.len() > RAT8_MAX_MACRO) {
            return Err(Error::Invalid(format!("A macro in this profile is too long for the {}", self.mouse.spec().name)));
        }
        progress("Reading current settings");
        let mut data = match self.mouse {
            Mouse::Dws => self.read(slot, 0, DATA_LEN)?,
            Mouse::Rat6 | Mouse::Rat8 => rat8::read_data(&mut self.io, slot)?,
        };
        profile.encode_data(&mut data);
        progress("Writing profile name");
        self.set_profile_name(slot, &profile.name)?;
        for (n, (index, bytes)) in macros.iter().enumerate() {
            progress(&format!("Writing macro {} of {}", n + 1, macros.len()));
            self.write_macro(*index, bytes)?;
        }
        progress("Writing settings");
        if self.mouse != Mouse::Dws {
            rat8::write_data(&mut self.io, slot, &data)?;
            // Compare before the mouse starts using the slot, but let it do so either way.
            let check = self.verify_rat8(slot, &data);
            self.reload()?;
            self.select_slot(slot)?;
            return check;
        }
        self.select_slot(slot)?;
        self.write_data(slot, &data)?;
        self.reload()
    }

    fn write_data(&mut self, slot: u8, data: &[u8]) -> Result<()> {
        // The firmware keeps a second copy of the precision-aim value at 181.
        self.write(slot, model::PRECISION_COPY, &data[model::PRECISION_VALUE..model::PRECISION_VALUE + 4])?;
        self.write_verified(slot, 0, data)
    }

    pub fn clear(&mut self, slot: u8) -> Result<()> {
        check_slot(slot)?;
        if self.mouse != Mouse::Dws {
            return rat8::clear(&mut self.io, slot);
        }
        let mut data = model::FACTORY_DATA.to_vec();
        // The original also zeroes the DPI level count and bytes 20-27 and 113, although the
        // factory image has values there. Their purpose is unknown, so keep the mouse's own.
        let now = self.read(slot, 0, DATA_LEN)?;
        data[3] = now[3] & 0xF0 | 1;
        data[20..28].copy_from_slice(&now[20..28]);
        data[113] = now[113];
        self.write_data(slot, &data)?;
        self.set_profile_name(slot, "")
    }

    pub fn factory_reset(&mut self, mut progress: impl FnMut(&str)) -> Result<()> {
        for slot in 1..=4 {
            progress(&format!("Resetting profile {slot} of 4"));
            self.clear(slot)?;
        }
        self.io.sleep(150);
        self.reload()
    }

    /// Lift height and angle are common settings: the original stores them in every slot.
    fn write_common(&mut self, offset: usize, value: u8) -> Result<()> {
        for slot in 1..=4 {
            if self.mouse == Mouse::Dws {
                self.write_verified(slot, offset, &[value])?;
                continue;
            }
            let mut data = rat8::read_data(&mut self.io, slot)?;
            if data[offset] != value {
                data[offset] = value;
                rat8::write_data(&mut self.io, slot, &data)?;
                self.verify_rat8(slot, &data)?;
            }
        }
        self.reload()
    }
    pub fn set_lift_height(&mut self, v: u8) -> Result<()> {
        if v > 3 {
            return Err(Error::Invalid("Lift height must be 0 to 3".into()));
        }
        self.write_common(self.mouse.lift_offset(), v)
    }
    pub fn set_angle(&mut self, degrees: i8) -> Result<()> {
        if !(-30..=30).contains(&degrees) {
            return Err(Error::Invalid("Angle must be between -30 and 30".into()));
        }
        self.write_common(self.mouse.angle_offset(), degrees as u8)
    }

    pub fn backup(&mut self, mut progress: impl FnMut(&str)) -> Result<Backup> {
        let slots = (1..=4)
            .map(|s| {
                progress(&format!("Reading profile {s} of 4"));
                if self.mouse == Mouse::Dws {
                    return self.read(s, 0, SLOT_LEN);
                }
                let mut d = rat8::read_data(&mut self.io, s)?;
                d.extend(rat8::read_name(&mut self.io, s)?);
                Ok(d)
            })
            .collect::<Result<_>>()?;
        Ok(Backup { mouse: self.mouse, slots })
    }
    /// Restores the areas this program can change, from a backup.
    pub fn restore(&mut self, b: &Backup, mut progress: impl FnMut(&str)) -> Result<()> {
        if b.mouse != self.mouse {
            return Err(Error::Invalid(format!("This backup is from a {}, not a {}", b.mouse.spec().name, self.mouse.spec().name)));
        }
        if b.slots.len() != 4 || b.slots.iter().any(|s| s.len() != self.mouse.backup_len()) {
            return Err(Error::Invalid("Not a complete four-profile backup".into()));
        }
        for (i, s) in b.slots.iter().enumerate() {
            let slot = i as u8 + 1;
            progress(&format!("Restoring profile {slot} of 4"));
            if self.mouse != Mouse::Dws {
                let (data, name) = s.split_at(model::RAT8_DATA_LEN);
                rat8::write_name(&mut self.io, slot, name)?;
                rat8::write_data(&mut self.io, slot, data)?;
                self.verify_rat8(slot, data)?;
                continue;
            }
            self.write(slot, model::PRECISION_COPY, &s[model::PRECISION_COPY..model::PRECISION_COPY + 4])?;
            self.write_verified(slot, 0, &s[..DATA_LEN])?;
            self.write_verified(slot, NAME_OFFSET, &s[NAME_OFFSET..])?;
        }
        self.reload()
    }
}
