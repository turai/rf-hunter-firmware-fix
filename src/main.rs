//! hunterfix: backs up and fixes the firmware of a Retro Fighters Hunter dongle (original Xbox) over USB.

mod boot;
mod calibrate;
#[cfg_attr(feature = "sim", path = "sim.rs")]
#[cfg_attr(not(feature = "sim"), path = "usb.rs")]
mod device;
mod image;

use boot::Bootloader;
use image::{State, Stretch, NO_STRETCH};
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};

const HELP: &str = "\
hunterfix - fixes the phantom left, the sticks and a delay of the Retro Fighters Hunter dongle (original Xbox)

  hunterfix                    back up, fix and check the dongle
  hunterfix calibrate          measure your sticks, then correct directions that do not reach the edge
  hunterfix backup             only save the dongle's firmware
  hunterfix restore FILE       write a saved backup back
  hunterfix exit               leave update mode, change nothing
  hunterfix patch-file IN OUT  fix a backup file, no dongle needed

  --down L,R  set the correction by hand, only for down: percent for the left and the right stick,
              for example --down 10,15. 0,0 turns every correction off
  -y          do not ask before writing
  --dir DIR   where backups go (default: hunterfix-backups next to this program)";

struct Store {
    dir: PathBuf,
}

impl Store {
    /// Exists while a write is not finished and checked. Holds the path of the backup.
    fn marker(&self) -> PathBuf {
        self.dir.join("write-not-finished.txt")
    }

    fn unfinished(&self) -> Option<PathBuf> {
        std::fs::read_to_string(self.marker()).ok().map(|s| PathBuf::from(s.trim()))
    }

    fn save(&self, path: &Path, data: &[u8]) -> Result<(), String> {
        let work = || -> std::io::Result<()> {
            if !self.dir.is_dir() {
                std::fs::create_dir_all(&self.dir)?;
                give_back(&self.dir)?;
            }
            let mut f = std::fs::File::create(path)?;
            f.write_all(data)?;
            f.sync_all()?;
            give_back(path)
        };
        work().map_err(|e| format!("Could not save {}: {e}\nNothing was changed. Choose another folder with --dir.", path.display()))
    }

    fn backup(&self, img: &[u8]) -> Result<PathBuf, String> {
        // FNV-1a: only names the file, so that different firmware never shares a name by accident.
        let hash = img.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
        let path = self.dir.join(format!("hunter-{hash:016x}.bin"));
        if !path.exists() {
            self.save(&path, img)?;
        }
        if load(&path)? != img {
            return Err(format!("The backup file is damaged, move it away and try again: {}", path.display()));
        }
        println!("Backup:   {}", path.display());
        Ok(path)
    }
}

/// Under sudo, new files should belong to the user and not to root.
#[cfg(unix)]
fn give_back(path: &Path) -> std::io::Result<()> {
    let id = |name| std::env::var(name).ok().and_then(|v| v.parse::<u32>().ok());
    match (id("SUDO_UID"), id("SUDO_GID")) {
        (Some(u), Some(g)) => std::os::unix::fs::chown(path, Some(u), Some(g)),
        _ => Ok(()),
    }
}
#[cfg(not(unix))]
fn give_back(_: &Path) -> std::io::Result<()> {
    Ok(())
}

fn load(path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|e| format!("Could not read {}: {e}", path.display()))
}

fn bar(label: &'static str) -> impl FnMut(usize, usize) {
    let (tty, mut last) = (std::io::stdout().is_terminal(), 101);
    move |done, all| {
        let pct = (done * 100 / all).min(100);
        if pct != last && (tty || pct == 100) {
            print!("\r{label} [{:<25}] {pct:3}%{}", "#".repeat(pct / 4), if pct == 100 { "\n" } else { "" });
            let _ = std::io::stdout().flush();
            last = pct;
        }
    }
}

fn ask(question: &str) -> String {
    print!("{question}");
    let _ = std::io::stdout().flush();
    let mut s = String::new();
    let _ = std::io::stdin().read_line(&mut s);
    s.trim().to_lowercase()
}

fn confirm(question: &str, yes: bool) -> bool {
    yes || matches!(ask(&format!("{question} [y/N] ")).as_str(), "y" | "yes")
}

fn read_twice(b: &mut Bootloader) -> Result<Vec<u8>, String> {
    let img = b.read_all(&mut bar("Reading "))?;
    if b.read_all(&mut bar("Checking"))? != img {
        return Err("Two reads gave different data. Nothing was changed; replug the dongle and try again.".into());
    }
    Ok(img)
}

/// Writes `new` and reads it back. `recovery` is the file that repairs the dongle if this gets interrupted.
fn write(b: &mut Bootloader, store: &Store, old: &[u8], new: &[u8], recovery: &Path) -> Result<(), String> {
    if new[..image::APP] != old[..image::APP] {
        return Err("This image has another bootloader than the dongle, so it is probably from a different device. Nothing was changed.".into());
    }
    let recovery = std::path::absolute(recovery).map_err(|e| e.to_string())?;
    store.save(&store.marker(), recovery.to_string_lossy().as_bytes())?;
    let result = b.write_firmware(new, &mut bar("Writing ")).and_then(|()| match b.read_all(&mut bar("Checking"))? == new {
        true => Ok(()),
        false => Err("The dongle does not contain what was written.".into()),
    });
    result.map_err(|e| {
        format!(
            "{e}\n\nThe write did not finish. The dongle's bootloader was not touched, so it can be repaired:\n\
             \x20 1. unplug the dongle and plug it in again\n  2. start hunterfix again"
        )
    })?;
    std::fs::remove_file(store.marker()).map_err(|e| format!("Written and checked, but could not remove {}: {e}", store.marker().display()))
}

fn restore(b: &mut Bootloader, store: &Store, file: &Path, yes: bool) -> Result<(), String> {
    let new = load(file)?;
    image::check(&new)?;
    if image::state(&new) == State::Unknown {
        return Err("This file is not a Hunter dongle firmware I know. Nothing was changed.".into());
    }
    let old = read_twice(b)?;
    println!("File:     {}", image::describe(&new));
    if old == new {
        println!("The dongle already contains exactly this firmware.");
        let _ = std::fs::remove_file(store.marker());
    } else if confirm("Write this file to the dongle?", yes) {
        write(b, store, &old, &new, file)?;
        println!("Done: written and checked.");
    } else {
        println!("Nothing was changed.");
    }
    Ok(())
}

fn fix(b: &mut Bootloader, store: &Store, only_backup: bool, stretch: Option<Stretch>, yes: bool) -> Result<(), String> {
    let img = read_twice(b)?;
    image::check(&img)?;
    println!("Dongle:   {}", image::describe(&img));
    let backup = store.backup(&img)?;
    if only_backup {
        return Ok(());
    }
    let was_fixed = match image::state(&img) {
        State::Fixed(have) if stretch.is_none_or(|s| s == have) => {
            println!("Nothing to do.");
            return Ok(());
        }
        State::BlankReport(_) => {
            println!("\nThis update makes the buttons work in programs that ask for them in another way, such as the menus of XbPaprium.");
            true
        }
        State::Fixed(_) => true,
        _ => false,
    };
    let new = image::fixed(&img, stretch)?;
    if !was_fixed {
        println!("\nThis fixes the phantom left, passes the sticks on as they are, removes a delay of one radio\npacket, and makes the buttons work in programs that ask for them in another way, such as the menus of XbPaprium.");
    }
    if let Some(s) = stretch {
        println!("\nNew stick setting: {s}.");
    }
    println!("\"hunterfix restore\" with the backup above undoes it.");
    println!("Do not unplug the dongle while it writes.");
    if !confirm("Write this to the dongle now?", yes) {
        println!("Nothing was changed.");
        return Ok(());
    }
    write(b, store, &img, &new, &backup)?;
    println!("Done: written and checked.");
    Ok(())
}

fn run(args: Vec<String>) -> Result<(), String> {
    let (mut words, mut yes, mut dir, mut stretch) = (Vec::new(), false, None, None);
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-h" | "--help" | "help" => {
                println!("{HELP}");
                return Ok(());
            }
            "-V" | "--version" => {
                println!("hunterfix {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            "-y" => yes = true,
            "--dir" => dir = Some(PathBuf::from(it.next().ok_or("--dir needs a folder.")?)),
            "--down" => stretch = Some(Stretch::parse_down(&it.next().unwrap_or_default())?),
            _ => words.push(a),
        }
    }
    let dir = match dir {
        Some(d) => d,
        None => std::env::current_exe().map_err(|e| e.to_string())?.with_file_name("hunterfix-backups"),
    };
    let store = Store { dir };
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    if stretch.is_some() && !matches!(words[..], [] | ["fix"] | ["patch-file", ..]) {
        return Err("--down only works when fixing, not with this command.".into());
    }
    match words[..] {
        ["patch-file", from, to] => {
            let new = image::fixed(&load(Path::new(from))?, stretch)?;
            let mut f = std::fs::File::create_new(to).map_err(|e| format!("Could not create {to}: {e}"))?;
            f.write_all(&new).map_err(|e| e.to_string())?;
            println!("Fixed image saved to {to}");
            return Ok(());
        }
        ["restore", file] => image::check(&load(Path::new(file))?)?, // before the dongle is touched
        [] | ["fix" | "backup" | "exit" | "calibrate"] => {}
        _ => return Err(format!("I do not understand that command.\n\n{HELP}")),
    }

    if words == ["calibrate"] {
        return calibrate(&store, yes);
    }
    session(&store, |b, unfinished| match (&words[..], unfinished) {
        (["restore", file], _) => restore(b, &store, Path::new(file), yes),
        ([] | ["fix"], Some(backup)) => {
            println!("The last write was not finished. Repairing the dongle with {}", backup.display());
            restore(b, &store, &backup, yes)
        }
        (_, Some(_)) => Err(UNFINISHED.into()),
        (["exit"], None) => Ok(()),
        (w, None) => fix(b, &store, w == &["backup"], stretch, yes),
    })
}

const UNFINISHED: &str = "The last write was not finished. Start hunterfix without a command to repair the dongle first.";

/// Connects in update mode, does `work`, and goes back to normal mode.
fn session<T>(store: &Store, work: impl FnOnce(&mut Bootloader, Option<PathBuf>) -> Result<T, String>) -> Result<T, String> {
    let mut b = Bootloader::new(device::connect()?);
    let version = b.version().map_err(|e| format!("{e}\nReplug the dongle and try again."))?;
    println!("Update mode, bootloader version {version}");
    let result = work(&mut b, store.unfinished());
    // Back to normal mode, unless the firmware in the dongle may be incomplete.
    if store.unfinished().is_none() {
        let left = b.finish();
        let done = result?;
        left?;
        println!("The dongle is back in normal mode.");
        return Ok(done);
    }
    println!("The dongle stays in update mode until it is repaired.");
    result
}

/// Measures the sticks and writes the correction they need.
fn calibrate(store: &Store, yes: bool) -> Result<(), String> {
    if store.unfinished().is_some() {
        return Err(UNFINISHED.into());
    }
    // An old correction or the original firmware would change what is measured.
    println!("Step 1 of 3: check the dongle\n");
    let checked = session(store, |b, _| {
        let img = read_twice(b)?;
        image::check(&img)?;
        println!("Dongle:   {}", image::describe(&img));
        let backup = store.backup(&img)?;
        if image::state(&img) == State::Fixed(NO_STRETCH) {
            return Ok(Some((img, None)));
        }
        let plain = image::fixed(&img, Some(NO_STRETCH))?;
        println!("\nTo measure the sticks, the dongle first needs the fix without any stick correction.");
        println!("\"hunterfix restore\" with the backup above undoes it. Do not unplug the dongle while it writes.");
        if !confirm("Write it now?", yes) {
            println!("Nothing was changed.");
            return Ok(None);
        }
        write(b, store, &img, &plain, &backup)?;
        Ok(Some((plain, Some(backup))))
    })?;
    let Some((plain, before)) = checked else { return Ok(()) };

    println!("\nStep 2 of 3: measure the sticks\n");
    let mut sticks = device::sticks()?;
    let stretch = loop {
        let result = calibrate::measure(&mut *sticks).map(|reach| {
            calibrate::print(&reach);
            calibrate::correction(&reach)
        });
        let good = match result {
            Ok(Some(NO_STRETCH)) => {
                println!("Your sticks reach the edge everywhere. No correction is needed.");
                None
            }
            Ok(Some(s)) => {
                println!("Correction: {s}");
                Some(s)
            }
            Ok(None) => {
                println!("At least one direction is far too short to correct. Push all the way to the edge and measure again.");
                None
            }
            Err(e) => {
                println!("\n{e}");
                None
            }
        };
        match (ask(if good.is_some() { "\n[f] flash this   [r] measure again   [q] quit: " } else { "\n[r] measure again   [q] quit: " }).as_str(), good) {
            ("f" | "flash", Some(s)) => break s,
            ("r" | "retry", _) => sticks = device::sticks()?,
            ("q" | "quit" | "", _) => {
                println!("The correction was not written. Replug the dongle to use it on the Xbox again.");
                if let Some(backup) = before {
                    println!("It now has the fix without stick correction. To go back to what it had before:\n  hunterfix restore {}", backup.display());
                }
                return Ok(());
            }
            _ => println!("Measuring again."),
        }
    };
    drop(sticks);

    println!("\nStep 3 of 3: write the correction\n");
    session(store, |b, _| {
        let img = read_twice(b)?;
        if img != plain {
            return Err("This is not the dongle from step 1, or its firmware changed. Nothing was written.".into());
        }
        let new = image::fixed(&img, Some(stretch))?;
        let backup = store.backup(&img)?;
        println!("Do not unplug the dongle while it writes.");
        write(b, store, &img, &new, &backup)?;
        println!("Done: written and checked. {stretch}.");
        Ok(())
    })
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let double_clicked = cfg!(windows) && args.is_empty() && std::io::stdin().is_terminal();
    let result = run(args);
    if let Err(e) = &result {
        eprintln!("\n{e}");
    }
    if double_clicked {
        println!("\nPress Enter to close this window.");
        let _ = std::io::stdin().read_line(&mut String::new());
    }
    std::process::exit(result.is_err() as i32);
}
