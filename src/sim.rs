//! Test only: the emulated dongle (tests/emulated_dongle.py) on a local TCP port.
use crate::boot::Link;
use crate::calibrate::Sticks;
use std::io::{Read, Write};
use std::net::TcpStream;

struct Sim(TcpStream);

fn open(name: &str) -> Result<Sim, String> {
    let port = std::env::var(name).map_err(|_| format!("{name} is not set"))?;
    TcpStream::connect(format!("127.0.0.1:{port}")).map(Sim).map_err(|e| e.to_string())
}

pub fn connect() -> Result<Box<dyn Link>, String> {
    Ok(Box::new(open("HUNTERFIX_SIM")?))
}

/// The gamepad reports of the PC mode, 11 bytes each.
pub fn sticks() -> Result<Box<dyn Sticks>, String> {
    Ok(Box::new(open("HUNTERFIX_STICKS")?))
}

impl Sticks for Sim {
    fn read(&mut self) -> Result<Option<[u8; 4]>, String> {
        let mut r = [0; 11];
        self.0.read_exact(&mut r).map_err(|e| e.to_string())?;
        Ok((r[0] == 7).then_some([r[1], r[2], r[3], r[4]]))
    }
}

impl Link for Sim {
    fn send(&mut self, p: &[u8; 64]) -> Result<(), String> {
        self.0.write_all(p).map_err(|e| e.to_string())
    }
    fn recv(&mut self) -> Result<[u8; 64], String> {
        let mut r = [0; 64];
        self.0.read_exact(&mut r).map(|()| r).map_err(|e| e.to_string())
    }
}
