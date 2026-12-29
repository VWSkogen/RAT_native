//! The protocol of the R.A.T. 8+ and 6+. Whole blocks are moved in one feature report each:
//! 4 = macro, 5 = settings of a slot, 6 = name of a slot. Report 0x0C carries short
//! commands and the mouse's acknowledgements. Slots are numbered from 0 on the wire.
use crate::device::{Error, Result, READY};
use crate::hid::Transport;
use crate::model::{self, Mouse, RAT8_DATA_LEN, RAT8_NAME_LEN};

const COMMAND: u8 = 0x0C;
const MACRO: u8 = 4;
const DATA: u8 = 5;
const NAME: u8 = 6;

/// Makes the sum of the data and the checksum zero.
pub fn checksum(d: &[u8]) -> u8 {
    d.iter().fold(0u8, |s, b| s.wrapping_add(*b)).wrapping_neg()
}

/// Sends a report, then asks for `reply` until `accept` is satisfied.
fn exchange(io: &mut impl Transport, op: &'static str, send: &[u8], reply: u8, wait: u64, accept: impl Fn(&[u8]) -> bool) -> Result<Vec<u8>> {
    let mut last_err = None;
    for _ in 0..3 {
        if let Err(e) = io.set_feature(send) {
            last_err = Some(e.to_string());
            io.sleep(wait);
            continue;
        }
        for _ in 0..12 {
            io.sleep(wait);
            match io.get_feature(reply) {
                Ok(r) if r.len() >= 5 && accept(&r) => return Ok(r),
                Ok(_) => {}
                Err(e) => last_err = Some(e.to_string()),
            }
        }
    }
    Err(last_err.map_or(Error::NoReply(op), Error::Io))
}

fn write_block(io: &mut impl Transport, op: &'static str, report: u8, index: u8, data: &[u8]) -> Result<()> {
    let mut r = vec![report, 0, index, checksum(data)];
    r.extend_from_slice(data);
    // The acknowledgement repeats the checksum it received and the one it calculated.
    exchange(io, op, &r, COMMAND, 150, |a| a[0] == READY && a[1] == report && a[2] == index && a[3] == a[4]).map(drop)
}

fn simple(io: &mut impl Transport, payload: &[u8]) -> Result<()> {
    let mut r = vec![COMMAND, 0xC4];
    r.extend_from_slice(payload);
    // The original does not wait for an answer to these.
    io.set_feature(&r).map_err(|e| Error::Io(e.to_string()))?;
    io.sleep(100);
    Ok(())
}

pub fn firmware(io: &mut impl Transport) -> Result<u8> {
    Ok(exchange(io, "mouse firmware", &[COMMAND, 0xC4, 8], COMMAND, 50, |r| r[..3] == [READY, 0x55, 0xAA])?[3])
}
pub fn selected_slot(io: &mut impl Transport) -> Result<u8> {
    let r = exchange(io, "active profile", &[COMMAND, 0xC4, 22], COMMAND, 50, |r| r[..2] == [READY, 0xC6])?;
    Ok(if r[2] < 4 { r[2] + 1 } else { 1 })
}
pub fn select_slot(io: &mut impl Transport, slot: u8) -> Result<()> {
    simple(io, &[7, slot - 1])
}
pub fn reload(io: &mut impl Transport) -> Result<()> {
    simple(io, &[0])
}
pub fn start_calibration(io: &mut impl Transport) -> Result<()> {
    simple(io, &[6, 7])
}
/// The mouse resets the slot itself.
pub fn clear(io: &mut impl Transport, slot: u8) -> Result<()> {
    exchange(io, "clear profile", &[COMMAND, 0xC4, 23, slot - 1], COMMAND, 100, |r| r[..2] == [READY, slot - 1])?;
    reload(io)
}

pub fn read_data(io: &mut impl Transport, slot: u8) -> Result<Vec<u8>> {
    let r = exchange(io, "read profile", &[COMMAND, 0xC4, 12, slot - 1], DATA, 100, |r| {
        // The original's checksum takes in three bytes more, but those are only padding that Windows adds.
        r.len() >= 4 + RAT8_DATA_LEN && r[..3] == [DATA, READY, slot - 1] && r[3] != 0 && r[3] == checksum(&r[4..4 + RAT8_DATA_LEN])
    })?;
    Ok(r[4..4 + RAT8_DATA_LEN].to_vec())
}
pub fn write_data(io: &mut impl Transport, slot: u8, data: &[u8]) -> Result<()> {
    if data.len() != RAT8_DATA_LEN {
        return Err(Error::Invalid("wrong size of profile data".into()));
    }
    write_block(io, "write profile", DATA, slot - 1, data)
}

/// The name block: length in bytes, then UTF-16.
pub fn read_name(io: &mut impl Transport, slot: u8) -> Result<Vec<u8>> {
    let r = exchange(io, "read name", &[COMMAND, 0xC4, 12, slot - 1, 2], NAME, 100, |r| {
        r.len() >= 4 + RAT8_NAME_LEN && r[..3] == [NAME, READY, slot - 1] && r[3] == checksum(&r[4..4 + RAT8_NAME_LEN])
    })?;
    Ok(r[4..4 + RAT8_NAME_LEN].to_vec())
}
pub fn decode_name(block: &[u8]) -> String {
    // A slot without a name has 255 here, and whatever happens to be in the mouse behind it.
    block.get(1..1 + block[0] as usize).map_or(String::new(), model::decode_name)
}
pub fn encode_name(name: &str) -> Vec<u8> {
    let mut b = model::encode_name(name, Mouse::Rat8);
    b.resize(RAT8_NAME_LEN, 0);
    b
}
pub fn write_name(io: &mut impl Transport, slot: u8, block: &[u8]) -> Result<()> {
    write_block(io, "write name", NAME, slot - 1, block)
}

pub fn write_macro(io: &mut impl Transport, index: u8, data: &[u8]) -> Result<()> {
    write_block(io, "write macro", MACRO, index, data)
}
