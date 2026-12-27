//! The protocol of the dongle's bootloader (update mode).
//! 64-byte packets: [command][sum of the rest][62 bytes]. Answers: [command][sum of 2..5][2..4 echoed][status or data].

use crate::image::{APP, FLASH, SIZE};

const PAGE: usize = 512;
const OK: u8 = 0x5a;
const HELLO: u8 = 0xd0;
const READ: u8 = 0xe0; // not used by the official tools
const ERASE: u8 = 0xb0;
const WRITE: u8 = 0xa0;
const FINISH: u8 = 0xc0;

pub trait Link {
    fn send(&mut self, packet: &[u8; 64]) -> Result<(), String>;
    fn recv(&mut self) -> Result<[u8; 64], String>;
}

pub struct Bootloader {
    link: Box<dyn Link>,
    count: u16,
}

pub type Progress<'a> = &'a mut dyn FnMut(usize, usize);

fn packet(cmd: u8, body: &[u8]) -> [u8; 64] {
    let mut p = [0u8; 64];
    p[0] = cmd;
    p[2..2 + body.len()].copy_from_slice(body);
    p[1] = p[2..].iter().fold(0, |sum: u8, b| sum.wrapping_add(*b));
    p
}

impl Bootloader {
    pub fn new(link: Box<dyn Link>) -> Self {
        Self { link, count: 0 }
    }

    fn ask(&mut self, cmd: u8, body: &[u8]) -> Result<[u8; 64], String> {
        let p = packet(cmd, body);
        self.link.send(&p)?;
        let r = self.link.recv()?;
        if r[0] != cmd || r[2..4] != p[2..4] || r[1] != r[2].wrapping_add(r[3]).wrapping_add(r[4]) {
            return Err("The dongle sent an unexpected answer.".into());
        }
        Ok(r)
    }

    pub fn version(&mut self) -> Result<String, String> {
        let v = self.ask(HELLO, &[0xaa, 0x55])?[4];
        Ok(format!("{}.{}", v >> 4, v & 15))
    }

    pub fn read_all(&mut self, progress: Progress) -> Result<Vec<u8>, String> {
        const WORDS: usize = 14; // 15 would still fit in an answer
        let mut out = Vec::with_capacity(SIZE + 64);
        while out.len() < SIZE {
            let words = WORDS.min((SIZE - out.len()) / 4);
            self.count = self.count.wrapping_add(1); // echoed, so an old answer cannot be mistaken for this one
            let mut body = self.count.to_le_bytes().to_vec();
            body.extend((FLASH + out.len() as u32).to_be_bytes());
            body.extend((words as u32).to_be_bytes());
            let r = self.ask(READ, &body)?;
            for w in r[4..4 + words * 4].chunks(4) {
                out.extend(w.iter().rev());
            }
            progress(out.len(), SIZE);
        }
        Ok(out)
    }

    /// Erases and writes the firmware part. The address is fixed, so this cannot touch the bootloader.
    pub fn write_firmware(&mut self, image: &[u8], progress: Progress) -> Result<(), String> {
        let app = &image[APP..SIZE];
        let used = app.iter().rposition(|&b| b != 0xff).map_or(1, |i| i + 1);
        let size = used.div_ceil(PAGE) * PAGE;
        let mut body = vec![0xaa, 0x55];
        body.extend((APP as u32).to_le_bytes());
        body.extend((size as u32).to_le_bytes());
        if self.ask(ERASE, &body)?[4] != OK {
            return Err("The dongle could not erase its firmware.".into());
        }
        let mut number = 0u16;
        for (i, page) in app[..size].chunks(PAGE).enumerate() {
            for part in page.chunks(60) {
                let mut body = number.to_le_bytes().to_vec();
                body.extend(part);
                body.resize(62, 0xff);
                if self.ask(WRITE, &body)?[4] != OK {
                    return Err(format!("The dongle reported a write error at {:#x}.", APP + i * PAGE));
                }
                number += 1;
            }
            progress((i + 1) * PAGE, size);
        }
        Ok(())
    }

    /// Leaves update mode and starts the normal firmware. Erases no firmware.
    pub fn finish(&mut self) -> Result<(), String> {
        self.link.send(&packet(FINISH, &[0xaa, 0x55]))?;
        let _ = self.link.recv(); // it may restart before it answers
        Ok(())
    }
}
