//! GSA 70 / GSP 670 control channel over /dev/hidraw (Linux).
//!
//! Frame format and SECOM opcodes from gsp670-linux (MIT License, Copyright (c) 2026
//! gsp670-linux contributors): https://github.com/mrcanofcatfood/gsp670-linux
//! Verified on a GSA 70 (1395:0300, firmware 3.14.2).
//!
//! Report (107 bytes): 01 | EB FE 01 00 | marker(2) | opcode u16 | size u16 | crc8 | 00 | payload

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::AsRawFd;
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub const VID: &str = "00001395";
pub const PIDS: [&str; 2] = ["00000300", "0000008A"]; // GSA 70 dongle, GSP 670 wired

pub const GET_FW_VERSION: u8 = 0x00;
pub const GET_SERIAL_NO: u8 = 0x01;
pub const GET_DEVICE_NAME: u8 = 0x02;
// Accepted by the GSA 70 (firmware 3.14.2) but no audible effect; done in software instead.
#[allow(dead_code)]
pub const SET_SIDETONE: u8 = 0x11;
#[allow(dead_code)]
pub const SET_NOISE_REDUCTION: u8 = 0x12;
pub const SET_AUTO_POWER_OFF: u8 = 0x1A;

fn request_payload(op: u8) -> Option<[u8; 4]> {
    Some(match op {
        0x00 => [0x01, 0x00, 0x03, 0x00],
        0x01 => [0x01, 0x00, 0x0b, 0x00],
        0x02 => [0x09, 0x00, 0x01, 0x00],
        0x11 => [0x0a, 0x00, 0x0b, 0x00],
        0x12 => [0x0a, 0x00, 0x11, 0x00],
        0x1A => [0x01, 0x00, 0x1f, 0x00],
        _ => return None,
    })
}

fn crc8(data: &[u8]) -> u8 {
    let mut c = 0xFFu8;
    for &b in data {
        c ^= b;
        for _ in 0..8 {
            c = if c & 0x80 != 0 { (c << 1) ^ 0x07 } else { c << 1 };
        }
    }
    c
}

pub fn frame(op: u8, payload: &[u8]) -> [u8; 107] {
    let mut r = [0u8; 107];
    r[0] = 0x01;
    r[1..5].copy_from_slice(&[0xEB, 0xFE, 0x01, 0x00]);
    r[5..7].copy_from_slice(&[0x04, 0x00]);
    r[7] = op;
    r[9] = payload.len() as u8;
    r[11] = crc8(payload);
    r[13..13 + payload.len()].copy_from_slice(payload);
    r
}

#[derive(Debug)]
pub struct Reply {
    pub marker: [u8; 2],
    pub payload: Vec<u8>,
}

impl Reply {
    fn parse(raw: &[u8]) -> Option<Reply> {
        if raw.len() < 13 || raw[1..5] != [0xEB, 0xFE, 0x01, 0x00] {
            return None;
        }
        let size = u16::from_le_bytes([raw[9], raw[10]]) as usize;
        let end = (13 + size).min(raw.len());
        Some(Reply { marker: [raw[5], raw[6]], payload: raw[13..end].to_vec() })
    }
    pub fn is_nak(&self) -> bool {
        self.marker == [0x04, 0x10]
    }
    /// Value bytes after the echoed 4-byte request header.
    pub fn value(&self) -> &[u8] {
        if self.payload.len() > 4 { &self.payload[4..] } else { &[] }
    }
    /// Device event (button press, link change, keepalive).
    pub fn is_event(&self) -> bool {
        self.marker == [0x00, 0x01] || self.marker == [0xff, 0x01]
    }
}

/// UTF-16LE, NUL terminated (device name and serial are both UTF-16 on this firmware).
pub fn utf16(v: &[u8]) -> String {
    let units: Vec<u16> = v.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&u| u != 0).collect();
    String::from_utf16_lossy(&units).trim().to_string()
}

pub fn find() -> Option<PathBuf> {
    let dir = std::fs::read_dir("/sys/class/hidraw").ok()?;
    for e in dir.flatten() {
        let Ok(ue) = std::fs::read_to_string(e.path().join("device/uevent")) else { continue };
        let Some(id) = ue.lines().find_map(|l| l.strip_prefix("HID_ID=")) else { continue };
        let id = id.to_ascii_uppercase();
        if id.contains(VID) && PIDS.iter().any(|p| id.ends_with(p)) {
            return Some(PathBuf::from("/dev").join(e.file_name()));
        }
    }
    None
}

pub struct Device {
    f: File,
    pub path: PathBuf,
}

impl Device {
    pub fn open(path: PathBuf) -> std::io::Result<Device> {
        let f = OpenOptions::new().read(true).write(true).custom_flags(libc::O_NONBLOCK).open(&path)?;
        Ok(Device { f, path })
    }

    fn wait_readable(&self, ms: i32) -> bool {
        let mut p = libc::pollfd { fd: self.f.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        unsafe { libc::poll(&mut p, 1, ms) > 0 }
    }

    /// Read one report, waiting up to `ms`. Errors mean the device is gone.
    pub fn read(&mut self, ms: i32) -> std::io::Result<Option<Reply>> {
        if !self.wait_readable(ms) {
            return Ok(None);
        }
        let mut buf = [0u8; 256];
        match self.f.read(&mut buf) {
            Ok(0) => Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, "device closed")),
            Ok(n) => Ok(Reply::parse(&buf[..n])),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn drain(&mut self) {
        while let Ok(Some(_)) = self.read(0) {}
    }

    /// Send a SECOM command and wait for its data reply or link ACK/NAK.
    pub fn secom(&mut self, op: u8, value: Option<u8>) -> Result<Reply, String> {
        let base = request_payload(op).ok_or(format!("unknown opcode {op:#04x}"))?;
        let mut payload = base.to_vec();
        if let Some(v) = value {
            payload.extend_from_slice(&[v, 0x00]);
        }
        self.drain();
        self.f.write_all(&frame(op, &payload)).map_err(|e| format!("write failed: {e}"))?;
        let end = Instant::now() + Duration::from_millis(1000);
        let mut ack = None;
        while Instant::now() < end {
            match self.read(100) {
                Err(e) => return Err(format!("device lost: {e}")),
                Ok(None) => continue,
                Ok(Some(r)) => {
                    if r.is_event() {
                        continue;
                    }
                    if r.is_nak() {
                        return Err("the headset rejected the command".into());
                    }
                    if r.marker == [0x04, 0x00] && r.payload.len() > 4 && r.payload[..4] == base {
                        return Ok(r); // data reply
                    }
                    if r.marker == [0x05, 0x30] {
                        if value.is_some() {
                            return Ok(r); // set commands only get an ACK
                        }
                        ack = Some(r);
                    }
                }
            }
        }
        ack.ok_or_else(|| "no reply from the dongle".into())
    }

    pub fn firmware(&mut self) -> Option<String> {
        let r = self.secom(GET_FW_VERSION, None).ok()?;
        let v = r.value();
        (v.len() >= 6).then(|| {
            let n = |i: usize| u16::from_le_bytes([v[i], v[i + 1]]);
            format!("{}.{}.{}", n(0), n(2), n(4))
        })
    }

    pub fn name(&mut self) -> Option<String> {
        self.secom(GET_DEVICE_NAME, None).ok().map(|r| utf16(r.value())).filter(|s| !s.is_empty())
    }

    pub fn serial(&mut self) -> Option<String> {
        self.secom(GET_SERIAL_NO, None).ok().map(|r| utf16(r.value())).filter(|s| !s.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_matches_live_capture() {
        // GET_FW_VERSION request as sent to a real GSA 70.
        let f = frame(0x00, &[0x01, 0x00, 0x03, 0x00]);
        assert_eq!(&f[..13], &[0x01, 0xEB, 0xFE, 0x01, 0x00, 0x04, 0x00, 0x00, 0x00, 0x04, 0x00, crc8(&[1, 0, 3, 0]), 0x00]);
    }

    #[test]
    fn utf16_serial() {
        let raw = [0x41, 0, 0x30, 0, 0x30, 0, 0x32, 0, 0, 0, 0x55, 0];
        assert_eq!(utf16(&raw), "A002");
    }
}
