//! hidraw access and device discovery.
use crate::model::Mouse;
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

/// Reports are identified by their first byte. Short reports are padded to their full size.
pub trait Transport {
    fn set_feature(&mut self, report: &[u8]) -> io::Result<()>;
    fn get_feature(&mut self, id: u8) -> io::Result<Vec<u8>>;
    /// The next input report, or `None` if there is none within the time. Only the R.A.T. 6 answers this way.
    fn read_input(&mut self, _timeout_ms: i32) -> io::Result<Option<Vec<u8>>> {
        Ok(None)
    }
    fn sleep(&mut self, ms: u64) {
        std::thread::sleep(std::time::Duration::from_millis(ms));
    }
    /// Exclusive access for a multi-packet operation (no-op for tests).
    fn lock(&mut self) -> io::Result<()> {
        Ok(())
    }
    fn unlock(&mut self) {}
}

pub struct Hidraw {
    file: File,
    sizes: HashMap<u8, usize>,
}

impl Hidraw {
    pub fn open(path: &Path) -> io::Result<Self> {
        let file = OpenOptions::new().read(true).write(true).custom_flags(libc::O_NONBLOCK).open(path)?;
        let sizes = feature_sizes(&fs::read(sys_dir(path)?.join("device/report_descriptor"))?);
        Ok(Self { file, sizes })
    }

    fn feature_ioctl(&self, nr: u64, buf: &mut [u8]) -> io::Result<usize> {
        let request = (3 << 30) | ((buf.len() as u64) << 16) | ((b'H' as u64) << 8) | nr;
        // SAFETY: the request number encodes the length of `buf`, which fits its 14 bits (see `buffer`).
        let r = unsafe { libc::ioctl(self.file.as_raw_fd(), request as _, buf.as_mut_ptr()) };
        if r < 0 { Err(io::Error::last_os_error()) } else { Ok(r as usize) }
    }

    fn buffer(&self, id: u8) -> io::Result<Vec<u8>> {
        match self.sizes.get(&id) {
            Some(n) if *n < 1 << 14 => {
                let mut b = vec![0; *n];
                b[0] = id;
                Ok(b)
            }
            _ => Err(io::Error::new(io::ErrorKind::Unsupported, format!("the device has no feature report {id}"))),
        }
    }
}

impl Transport for Hidraw {
    fn set_feature(&mut self, report: &[u8]) -> io::Result<()> {
        let mut buf = self.buffer(report[0])?;
        if report.len() > buf.len() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "the data does not fit in the mouse's report"));
        }
        buf[..report.len()].copy_from_slice(report);
        self.feature_ioctl(0x06, &mut buf).map(drop)
    }

    fn get_feature(&mut self, id: u8) -> io::Result<Vec<u8>> {
        let mut buf = self.buffer(id)?;
        let n = self.feature_ioctl(0x07, &mut buf)?;
        buf.truncate(n);
        Ok(buf)
    }

    fn read_input(&mut self, timeout_ms: i32) -> io::Result<Option<Vec<u8>>> {
        if !wait_readable(&self.file, timeout_ms)? {
            return Ok(None);
        }
        let mut buf = vec![0; 4096];
        let n = (&self.file).read(&mut buf)?;
        buf.truncate(n);
        Ok(Some(buf))
    }

    fn lock(&mut self) -> io::Result<()> {
        // SAFETY: plain flock on an fd we own. Keeps the GUI and CLI from interleaving packets.
        if unsafe { libc::flock(self.file.as_raw_fd(), libc::LOCK_EX) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn unlock(&mut self) {
        // SAFETY: as above.
        unsafe { libc::flock(self.file.as_raw_fd(), libc::LOCK_UN) };
    }
}

/// False if nothing arrived in time.
fn wait_readable(f: &File, timeout_ms: i32) -> io::Result<bool> {
    let mut p = libc::pollfd { fd: f.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    // SAFETY: one valid pollfd.
    let r = unsafe { libc::poll(&mut p, 1, timeout_ms) };
    if r >= 0 {
        return Ok(r > 0);
    }
    let e = io::Error::last_os_error();
    if e.kind() == io::ErrorKind::Interrupted { Ok(false) } else { Err(e) }
}

/// The size of each feature report in a HID descriptor, including the id byte.
pub fn feature_sizes(desc: &[u8]) -> HashMap<u8, usize> {
    let mut bits: HashMap<u8, usize> = HashMap::new();
    // Report id, size and count: the "global" state, which can be pushed and popped.
    let (mut now, mut stack) = ((0u8, 0usize, 0usize), vec![]);
    let mut i = 0;
    while i < desc.len() {
        let b = desc[i];
        if b == 0xFE {
            i += 3 + *desc.get(i + 1).unwrap_or(&0) as usize;
            continue;
        }
        let size = [0, 1, 2, 4][(b & 3) as usize];
        let v = desc.iter().skip(i + 1).take(size).rev().fold(0usize, |v, b| v << 8 | *b as usize);
        match b & 0xFC {
            0x84 => now.0 = v as u8,
            0x74 => now.1 = v,
            0x94 => now.2 = v,
            0xA4 => stack.push(now),
            0xB4 => now = stack.pop().unwrap_or(now),
            0xB0 => *bits.entry(now.0).or_default() += now.1.saturating_mul(now.2),
            _ => {}
        }
        i += 1 + size;
    }
    bits.into_iter().map(|(id, n)| (id, n.div_ceil(8) + 1)).collect()
}

fn sys_dir(node: &Path) -> io::Result<PathBuf> {
    let real = node.canonicalize()?;
    Ok(Path::new("/sys/class/hidraw").join(real.file_name().unwrap_or_default()))
}

fn mouse_at(sys: &Path) -> Option<Mouse> {
    let uevent = fs::read_to_string(sys.join("device/uevent")).ok()?;
    let id = uevent.lines().find_map(|l| l.strip_prefix("HID_ID="))?;
    let mut parts = id.split(':').skip(1).map(|x| u32::from_str_radix(x, 16).unwrap_or(0));
    let (vid, pid) = (parts.next()?, parts.next()?);
    let mouse = Mouse::ALL.into_iter().find(|m| m.spec().vid == vid && m.spec().pids.contains(&pid))?;
    // Each mouse has several interfaces; only one of them has the configuration reports.
    let sizes = feature_sizes(&fs::read(sys.join("device/report_descriptor")).ok()?);
    mouse.spec().reports.iter().all(|r| sizes.contains_key(r)).then_some(mouse)
}

/// The mouse behind a /dev/hidraw node, if it is a supported configuration interface.
pub fn identify(node: &Path) -> Option<Mouse> {
    mouse_at(&sys_dir(node).ok()?)
}

/// All supported mice that are plugged in.
pub fn find_all() -> Vec<(Mouse, PathBuf)> {
    let mut nodes: Vec<_> = fs::read_dir("/sys/class/hidraw").into_iter().flatten().flatten().map(|e| e.path()).collect();
    nodes.sort();
    nodes.into_iter().filter_map(|p| Some((mouse_at(&p)?, Path::new("/dev").join(p.file_name()?)))).collect()
}
pub fn find(mouse: Mouse) -> Option<PathBuf> {
    find_all().into_iter().find(|f| f.0 == mouse).map(|f| f.1)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    ProfileSwitched(u8),
    CalibrationStarted,
    CalibrationSucceeded,
    CalibrationFailed,
    MouseAsleep,
    MouseAwake,
    /// Level 1 to 4. The DWS and 8+ are known to send the DPI along with it.
    DpiLevel { level: u8, dpi: Option<u32> },
}

pub fn parse_event(d: &[u8], mouse: Mouse) -> Option<Event> {
    if mouse == Mouse::Rat6 {
        return match d {
            [0xFF, 0x0D, p @ 0..=3, ..] => Some(Event::ProfileSwitched(p + 1)),
            _ => None,
        };
    }
    if d.len() < 5 || d[0] != 3 {
        return None;
    }
    Some(match (d[1], d[2]) {
        (0xA2, p) => Event::ProfileSwitched(p.wrapping_add(1)),
        (0xAB, 0) => Event::CalibrationStarted,
        (0xAB, 1) => Event::CalibrationSucceeded,
        (0xAB, 2) => Event::CalibrationFailed,
        (0xAC, 210) => Event::MouseAsleep,
        (0xAC, 211) => Event::MouseAwake,
        (0xA3, l) => {
            // The DPI has the same form as in the profile, see `Mouse::read_dpi`.
            let code = u32::from(u16::from_le_bytes([d[3], d[4]]));
            let dpi = match mouse {
                Mouse::Dws => Some((code + 1) * 100),
                Mouse::Rat8 => Some(code * 50),
                _ => None,
            };
            Event::DpiLevel { level: l.wrapping_add(1), dpi }
        }
        _ => return None,
    })
}

/// Reads input reports until the device goes away or `on_event` returns false.
/// `on_event(None)` is called at least every 500 ms so the caller can stop.
pub fn read_events(path: &Path, mouse: Mouse, mut on_event: impl FnMut(Option<Event>) -> bool) -> io::Result<()> {
    let mut f = File::open(path)?;
    let mut buf = [0u8; 4096];
    loop {
        let ev = if wait_readable(&f, 500)? {
            let n = f.read(&mut buf)?;
            match parse_event(&buf[..n], mouse) {
                None => continue,
                e => e,
            }
        } else {
            None
        };
        if !on_event(ev) {
            return Ok(());
        }
    }
}
