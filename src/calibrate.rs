//! Measures how far the sticks go in each direction, from the reports of the dongle's PC mode (USB 2563:0526).

use crate::image::{Stretch, DIRECTIONS};
use std::io::{IsTerminal, Write};
use std::time::{Duration, Instant};

/// The stick bytes as the controller sends them: left X, left Y, right X, right Y. Below 127 = left or up.
pub trait Sticks {
    /// None if nothing new came for a moment.
    fn read(&mut self) -> Result<Option<[u8; 4]>, String>;
}

const PUSHES: usize = 3;
/// A push starts above ON, ends below OFF, and has to last for HOLD.
const ON: i32 = 60;
const OFF: i32 = 30;
const HOLD: Duration = Duration::from_millis(300);
/// How far a straight push may go sideways.
const SIDE: i32 = 40;
const REST: Duration = Duration::from_secs(2);
const PATIENCE: Duration = Duration::from_secs(60);

/// How far each stick went: [left, right][left, right, up, down], and the full distance in that direction.
type Reach = [[i32; 4]; 2];
const FULL: [i32; 4] = [127, 128, 127, 128];

/// (distance in the direction, distance sideways)
fn split(v: [u8; 4], stick: usize, dir: usize) -> (i32, i32) {
    let (x, y) = (v[stick * 2] as i32 - 127, v[stick * 2 + 1] as i32 - 127);
    match dir {
        0 => (-x, y.abs()),
        1 => (x, y.abs()),
        2 => (-y, x.abs()),
        _ => (y, x.abs()),
    }
}

fn show(text: &str, tty: bool) {
    if tty {
        print!("\r  {text:<60}");
        let _ = std::io::stdout().flush();
    }
}

/// Waits for three good pushes and returns the middle one.
fn pushes(s: &mut dyn Sticks, stick: usize, dir: usize) -> Result<i32, String> {
    let tty = std::io::stdout().is_terminal();
    let (mut good, mut start, mut top, mut side) = (Vec::new(), None::<Instant>, 0, 0);
    let mut last = Instant::now();
    while good.len() < PUSHES {
        if last.elapsed() > PATIENCE {
            return Err("No good push for a minute, so I stopped measuring. Is the controller still on and linked?".into());
        }
        let Some(v) = s.read()? else { continue };
        let (along, across) = split(v, stick, dir);
        if along > ON || (start.is_some() && along >= OFF) {
            start.get_or_insert_with(Instant::now);
            if along > top {
                (top, side) = (along, across);
            }
            show(&format!("{} of {PUSHES}   now {:3} %", good.len(), along.max(0) * 100 / FULL[dir]), tty);
        } else if let Some(began) = start.take() {
            if side > SIDE {
                show("That was not straight, please again.", tty);
            } else if began.elapsed() < HOLD {
                show("That was too short: hold it at the edge for a moment.", tty);
            } else {
                good.push(top);
                show(&format!("{} of {PUSHES}", good.len()), tty);
                last = Instant::now();
            }
            top = 0;
        }
    }
    println!("{}ok", if tty { "\r  " } else { "  " });
    good.sort();
    Ok(good[PUSHES / 2])
}

pub fn measure(s: &mut dyn Sticks) -> Result<Reach, String> {
    println!("\nLet go of both sticks.");
    let (began, mut rest) = (Instant::now(), None);
    while began.elapsed() < REST {
        rest = s.read()?.or(rest);
    }
    if rest.is_some_and(|v| v.iter().any(|&v| (v as i32 - 127).abs() > 6)) {
        println!("A stick is not in the centre while you do not touch it. Corrections cannot fix that.");
    }
    println!("Now push each stick straight to the edge, hold it there for a moment, and let go. {PUSHES} times per direction.\n");
    let mut reach = Reach::default();
    for (stick, name) in ["LEFT", "RIGHT"].iter().enumerate() {
        for dir in [2, 3, 0, 1] {
            println!("{name} stick {}", DIRECTIONS[dir].to_uppercase());
            reach[stick][dir] = pushes(s, stick, dir)?;
        }
    }
    Ok(reach)
}

/// The correction that makes every direction just reach the edge. None if a stick goes so short that it was not measured well.
pub fn correction(reach: &Reach) -> Option<Stretch> {
    let mut scales = [[128u8; 4]; 2];
    for (stick, dir) in (0..8).map(|i| (i / 4, i % 4)) {
        // rounded up, so that the edge is really reached
        let went = reach[stick][dir].max(1);
        scales[stick][dir] = u8::try_from((FULL[dir] * 128 + went - 1) / went).ok()?;
    }
    Stretch::from_scales(scales)
}

pub fn print(reach: &Reach) {
    println!("\nHow far your sticks go (100 % = full speed):\n");
    println!("  {:<12} {:>7} {:>7} {:>7} {:>7}", "", "up", "down", "left", "right");
    for (stick, name) in ["Left stick", "Right stick"].iter().enumerate() {
        let p = |dir: usize| format!("{} %", reach[stick][dir] * 100 / FULL[dir]);
        println!("  {name:<12} {:>7} {:>7} {:>7} {:>7}", p(2), p(3), p(0), p(1));
    }
    println!();
}
