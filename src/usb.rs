//! Finds the dongle, switches it to update mode and opens it.

use crate::boot::Link;
use crate::calibrate::Sticks;
use nusb::MaybeFuture;
use std::time::{Duration, Instant};

const BOOT: (u16, u16) = (0x0918, 0x0601);
/// USB identities found in the dongle's firmware. ShanWan uses them in other products too, so the firmware
/// itself is checked before anything is written.
const DONGLE: [(u16, u16); 4] = [(0x2563, 0x0575), (0x2563, 0x0068), (0x2563, 0x0119), (0x2563, 0x0526)];

/// The dongle's normal identity (original Xbox mode). The firmware ignores the update request in this mode.
/// Holding Back + A on the linked controller switches it to a PC mode (one of DONGLE) that accepts it. Other devices use this ID too: nothing is ever sent to it.
const XBOX: (u16, u16) = (0xffff, 0xffff);
const HOW: &str = "\
  1. Plug the dongle into this computer with its USB-C port. The cable must carry data, not only power.
  2. Turn the controller on and wait until it is linked to the dongle.
  3. Hold Back (the left arrow button) and A together for about 5 seconds.";

fn find(ids: &[(u16, u16)]) -> Result<Vec<nusb::DeviceInfo>, String> {
    let all = nusb::list_devices().wait().map_err(|e| format!("Could not list the USB devices: {e}"))?;
    Ok(all.filter(|d| ids.contains(&(d.vendor_id(), d.product_id()))).collect())
}

fn wait_for(ids: &[(u16, u16)], seconds: u64) -> Result<Vec<nusb::DeviceInfo>, String> {
    let end = Instant::now() + Duration::from_secs(seconds);
    loop {
        let found = find(ids)?;
        if !found.is_empty() || Instant::now() > end {
            return Ok(found);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn no_access(e: impl std::fmt::Display) -> String {
    let hint = if cfg!(target_os = "linux") {
        "\nLinux needs permission for this: start the tool with sudo, or install 70-hunterfix.rules (see the README)."
    } else {
        "\nClose other programs that use controllers, replug the dongle and try again."
    };
    format!("Could not open the dongle: {e}{hint}")
}

/// The same request the official updater sends: string 0xFF in "language" 0x6575. The firmware checks that the low byte
/// of the length is 0xFF: 255 here, and nusb asks for 4095 on Windows, where only the USB hub driver can send it.
fn request_update_mode(info: &nusb::DeviceInfo) -> Result<(), String> {
    let dev = info.open().wait().map_err(no_access)?;
    #[cfg(windows)]
    let _ = dev.get_descriptor(3, 0xff, 0x6575, Duration::from_secs(1)).wait();
    #[cfg(not(windows))]
    {
        use nusb::transfer::{ControlIn, ControlType, Recipient};
        let request = ControlIn {
            control_type: ControlType::Standard,
            recipient: Recipient::Device,
            request: 6,
            value: 0x03ff,
            index: 0x6575,
            length: 255,
        };
        let _ = dev.control_in(request, Duration::from_secs(1)).wait();
    }
    Ok(()) // an error is normal: the dongle may restart instead of answering
}

/// The PC mode the dongle settles in after Back + A.
const GAMEPAD: (u16, u16) = (0x2563, 0x0526);

/// The dongle as a normal gamepad, only for reading.
pub fn sticks() -> Result<Box<dyn Sticks>, String> {
    if find(&[GAMEPAD])?.is_empty() {
        println!("{HOW}\nWaiting up to 2 minutes...");
        wait_for(&[GAMEPAD], 120)?;
    }
    match find(&[GAMEPAD])?.len() {
        0 => return Err(format!("The dongle did not go into PC mode. Try again:\n{HOW}")),
        1 => {}
        _ => return Err("More than one matching device found. Unplug the others and try again.".into()),
    }
    Ok(Box::new(Hid(open(GAMEPAD)?)))
}

impl Sticks for Hid {
    fn read(&mut self) -> Result<Option<[u8; 4]>, String> {
        let mut r = [0u8; 64];
        match self.0.read_timeout(&mut r, 100) {
            Ok(n) if n >= 5 && r[0] == 7 => Ok(Some([r[1], r[2], r[3], r[4]])), // report 7: the four stick bytes first
            Ok(_) => Ok(None),
            Err(e) => Err(format!("Lost the connection to the dongle: {e}")),
        }
    }
}

pub fn connect() -> Result<Box<dyn Link>, String> {
    if find(&[BOOT])?.is_empty() {
        let mut dongles = find(&DONGLE)?;
        if dongles.is_empty() {
            if !find(&[XBOX])?.is_empty() {
                println!("A device in Xbox mode is connected, probably the dongle. It has to be switched to PC mode first.");
            }
            println!("{HOW}\nWaiting up to 2 minutes...");
            let mut ids = DONGLE.to_vec();
            ids.push(BOOT);
            wait_for(&ids, 120)?;
            std::thread::sleep(Duration::from_secs(1));
            dongles = find(&DONGLE)?;
        }
        if find(&[BOOT])?.is_empty() {
            match &dongles[..] {
                [] if !find(&[XBOX])?.is_empty() => {
                    return Err(format!("The dongle is still in Xbox mode. Nothing was changed. Try again:\n{HOW}"))
                }
                [] => return Err("No Hunter dongle found.".into()),
                [one] => {
                    println!("Dongle found, switching it to update mode...");
                    request_update_mode(one)?;
                }
                _ => return Err("More than one matching device found. Unplug the others and try again.".into()),
            }
            if wait_for(&[BOOT], 10)?.is_empty() {
                return Err(format!("The dongle did not go into update mode. Nothing was changed. Replug it and try again:\n{HOW}"));
            }
        }
    }
    if find(&[BOOT])?.len() > 1 {
        return Err("More than one device is in update mode. Unplug the others and try again.".into());
    }
    Ok(Box::new(Hid(open(BOOT)?)))
}

fn open(id: (u16, u16)) -> Result<hidapi::HidDevice, String> {
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        std::thread::sleep(Duration::from_millis(300)); // the system needs a moment to set the device up
        let api = hidapi::HidApi::new().map_err(|e| e.to_string())?;
        match api.open(id.0, id.1) {
            Ok(dev) => return Ok(dev),
            Err(e) if Instant::now() > end => return Err(no_access(e)),
            Err(_) => {}
        }
    }
}

struct Hid(hidapi::HidDevice);

impl Link for Hid {
    fn send(&mut self, packet: &[u8; 64]) -> Result<(), String> {
        let mut report = [0u8; 65]; // report number 0 first
        report[1..].copy_from_slice(packet);
        self.0.write(&report).map(|_| ()).map_err(|e| format!("Lost the connection to the dongle: {e}"))
    }

    fn recv(&mut self) -> Result<[u8; 64], String> {
        let mut r = [0u8; 64];
        match self.0.read_timeout(&mut r, 3000) {
            Ok(64) => Ok(r),
            Ok(0) => Err("The dongle stopped answering.".into()),
            Ok(_) => Err("The dongle sent a short answer.".into()),
            Err(e) => Err(format!("Lost the connection to the dongle: {e}")),
        }
    }
}
