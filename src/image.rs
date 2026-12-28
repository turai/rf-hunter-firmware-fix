//! The 32 KB flash image and the fix itself.

pub const FLASH: u32 = 0x0800_0000;
pub const SIZE: usize = 0x8000;
/// The bootloader is everything below this.
pub const APP: usize = 0x1000;

#[derive(PartialEq, Clone, Copy, Debug)]
pub enum State {
    /// Never fixed.
    Original,
    /// Fixed by the first hunterfix: phantom left only, and held triggers or d-pad stick when the link drops.
    OldFix,
    /// Fixed by version 0.1: everything but the answer to GET_REPORT.
    BlankReport(Stretch),
    Fixed(Stretch),
    Unknown,
}

/// The order of the directions in `Stretch` and in the measured values.
pub const DIRECTIONS: [&str; 4] = ["left", "right", "up", "down"];
/// How much further the left and the right stick go in each of the DIRECTIONS: 128 = as received, 141 = 10 % more.
#[derive(PartialEq, Clone, Copy, Debug)]
pub struct Stretch([[u8; 4]; 2]);
pub const NO_STRETCH: Stretch = Stretch([[128; 4]; 2]);
const MAX_SCALE: u8 = 192;

impl Stretch {
    pub fn from_scales(scales: [[u8; 4]; 2]) -> Option<Self> {
        scales.iter().flatten().all(|s| (128..=MAX_SCALE).contains(s)).then_some(Self(scales))
    }

    /// Only down, from "LEFT,RIGHT" in percent.
    pub fn parse_down(text: &str) -> Result<Self, String> {
        let one = |s: &str| s.trim().trim_end_matches('%').parse::<u32>().ok().filter(|p| *p <= 50).map(|p| (128 + (p * 128 + 50) / 100) as u8);
        match text.split(',').map(one).collect::<Vec<_>>()[..] {
            [Some(l), Some(r)] => Ok(Self([[128, 128, 128, l], [128, 128, 128, r]])),
            _ => Err("--down needs two numbers from 0 to 50, for the left and the right stick, like this: --down 10,15".into()),
        }
    }
}

impl std::fmt::Display for Stretch {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let mut parts = Vec::new();
        for (stick, scales) in ["left stick", "right stick"].iter().zip(self.0) {
            for (dir, s) in DIRECTIONS.iter().zip(scales).filter(|(_, s)| *s != 128) {
                parts.push(format!("{stick} {dir} +{} %", ((s as u32 - 128) * 100 + 64) / 128));
            }
        }
        f.write_str(&if parts.is_empty() { "no stick correction".into() } else { parts.join(", ") })
    }
}

const NOPS: [u8; 4] = [0x00, 0xbf, 0x00, 0xbf];
const ANY: u16 = 0x100;
/// The routine that runs while no controller is linked. It calls the input routine on old data (the 4 bytes at
/// NEUTRAL_CALL) BEFORE it centres the sticks, so for a moment the Xbox can see the left stick pushed.
/// ANY = differs per version, or changed by the fix.
const NEUTRAL: [u16; 50] = [
    0x10, 0xb5, ANY, 0x48, 0x00, 0x24, 0x04, 0x70, ANY, 0x48, 0x04, 0x70, ANY, 0x48, 0x04, 0x70, // clear buttons
    ANY, ANY, ANY, ANY, // bl input routine
    ANY, 0x49, 0x80, 0x20, 0x08, 0x70, ANY, 0x49, 0x08, 0x70, ANY, 0x49, 0x7f, 0x20, 0x08, 0x70, ANY, 0x49, 0x08, 0x70, // centre
    ANY, 0x48, 0x04, 0x70, ANY, 0x48, 0x04, 0x70, 0x10, 0xbd,
];
const NEUTRAL_CALL: usize = 16;
/// The start of the routine that unpacks a radio packet. It calls the input routine (at DECODE_CALL) before it stores
/// the new packet, so everything reaches the Xbox one packet late.
const DECODE: [u16; 18] =
    [0xf8, 0xb5, ANY, ANY, ANY, ANY, ANY, 0x49, ANY, 0x4a, 0x48, 0x79, 0xc0, 0x43, 0x10, 0x70, 0xca, 0x79];
const DECODE_CALL: usize = 2;
/// The input routine turns received values into the ones for the Xbox: triggers and buttons first, then the sticks
/// (from STICKS on, in slow floating point, stretched by 1.27), then the rest (from REST on).
/// This is the part right before STICKS.
const BEFORE_STICKS: [u16; 26] = [
    0x20, 0x79, 0x20, 0x72, 0x20, 0x3b, 0x98, 0x72, 0x60, 0x79, 0x60, 0x72, 0xd8, 0x72, 0xa0, 0x79, 0xe0, 0x72, 0x18, 0x73,
    0xe0, 0x79, 0xa0, 0x72, 0x58, 0x73,
];
const STICKS: usize = 0xf6;
const REST: usize = 0x366;
/// Copies the remaining values, then clears the received ones (from CLEAR on), then returns (at RETURN).
const REST_CODE: [u8; 58] = [
    0xf8, 0x7b, 0xf8, 0x75, 0x38, 0x7c, 0x38, 0x76, 0x78, 0x7c, 0x78, 0x76, 0xb8, 0x7b, 0xb8, 0x75, 0x78, 0x7d, 0x78, 0x77,
    0xf8, 0x7c, 0xf8, 0x76, 0xb8, 0x7c, 0xb8, 0x76, 0x38, 0x7d, 0x38, 0x77, 0xf8, 0x7f, 0x60, 0x70, 0xb8, 0x7f, 0x20, 0x70,
    0x00, 0x20, 0xe0, 0x70, 0xa0, 0x70, 0x60, 0x71, 0x20, 0x71, 0xe0, 0x71, 0xa0, 0x71, 0x07, 0xb0, 0xf0, 0xbd,
];
const CLEAR: usize = REST + 40;
const RETURN: usize = REST + 54;

/// The answers to two requests of the Xbox, one behind the other. GET_REPORT ("what is pressed now?") is answered with
/// a blank report from the flash, so a program that asks this way never sees a button.
const GET_REPORT: [u16; 12] = [0xca, 0x88, 0x14, 0x2a, 0x00, 0xd3, 0x14, 0x22, ANY, 0x49, 0x2d, 0xe0];
const SET_REPORT: [u16; 16] = [0xca, 0x88, ANY, 0x49, ANY, ANY, ANY, ANY, 0x2d, 0xe0, ANY, ANY, ANY, ANY, 0x2a, 0xe0];
/// The routine that makes the Xbox report from the live values: its start, and its end, where it also sends the report
/// (from BUILD_SEND on: mov r1, r0; movs r2, #20; movs r0, #0x81; bl send; pop {r4, pc}).
const BUILD: [u16; 10] = [0x10, 0xb5, 0x00, 0x23, 0x03, 0x70, 0x14, 0x21, 0x41, 0x70];
const BUILD_END: [u16; 16] = [0xc1, 0x74, ANY, ANY, 0x14, 0x22, 0x81, 0x20, ANY, ANY, ANY, ANY, 0x10, 0xbd, 0xff, 0x22];
const BUILD_SEND: usize = 2;
/// The last instructions before REST, where report_code goes.
const BEFORE_REST: [u16; 10] = [0x01, 0x46, 0xf8, 0x78, ANY, ANY, ANY, ANY, 0xf8, 0x71];
const REPORT_CODE_LEN: usize = 44;
/// The second routine in report_code.
const STREAM: usize = 22;

fn word(img: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(img[at..at + 4].try_into().unwrap())
}

pub fn check(img: &[u8]) -> Result<(), String> {
    if img.len() != SIZE {
        return Err(format!("This is not a full dongle image: {} bytes instead of {SIZE}.", img.len()));
    }
    for (name, at) in [("bootloader", 0), ("firmware", APP)] {
        let (sp, reset) = (word(img, at), word(img, at + 4));
        let code = FLASH + at as u32..FLASH + SIZE as u32;
        if !(0x2000_0001..=0x2000_2000).contains(&sp) || reset & 1 == 0 || !code.contains(&reset) {
            return Err(format!("The {name} part of this image does not look valid."));
        }
    }
    Ok(())
}

/// Where a Thumb `bl` at `at` goes, if it is one.
fn bl_target(img: &[u8], at: usize) -> Option<usize> {
    let (a, b) = (word(img, at) & 0xffff, word(img, at) >> 16);
    if a & 0xf800 != 0xf000 || b & 0xf800 != 0xf800 {
        return None;
    }
    let raw = ((a & 0x7ff) << 12 | (b & 0x7ff) << 1) as i64;
    let jump = if raw & 1 << 22 != 0 { raw - (1 << 23) } else { raw };
    usize::try_from(at as i64 + 4 + jump).ok()
}

/// The bytes of a `bl` at `at` that goes to `to`.
fn bl(at: usize, to: usize) -> [u8; 4] {
    let jump = to as i32 - (at as i32 + 4);
    let (a, b) = (0xf000 | (jump >> 12 & 0x7ff) as u16, 0xf800 | (jump >> 1 & 0x7ff) as u16);
    let ([a0, a1], [b0, b1]) = (a.to_le_bytes(), b.to_le_bytes());
    [a0, a1, b0, b1]
}

/// The only place in the firmware part where `code` is, or None.
fn find(img: &[u8], code: &[u16]) -> Option<usize> {
    let mut hits = (APP..=SIZE - code.len())
        .step_by(2)
        .filter(|&at| code.iter().zip(&img[at..]).all(|(&want, &have)| want == ANY || want == have as u16));
    hits.next().filter(|_| hits.next().is_none())
}

fn matches(img: &[u8], at: usize, code: &[u16]) -> bool {
    img.get(at..at + code.len()).is_some_and(|have| code.iter().zip(have).all(|(&want, &have)| want == ANY || want == have as u16))
}

fn halfwords(code: &[u16]) -> Vec<u8> {
    code.iter().flat_map(|h| h.to_le_bytes()).collect()
}

/// One change: where, the original bytes, the new bytes.
type Patch = (usize, Vec<u8>, Vec<u8>);

/// Copies values[i] to values[i + 4]. The distance from the centre (127) is multiplied by `low` / 128 below it
/// (left, up) and by `high` / 128 above it (right, down), and stops at the edge.
fn copy_axis(i: u16, low: u8, high: u8) -> Vec<u16> {
    let (load, store) = (0x7818 | i << 6, 0x7118 | i << 6); // ldrb r0, [r3, #i]; strb r0, [r3, #i + 4]
    let scale = |s: u8| [0x2100 | s as u16, 0x4348, 0x09c0]; // movs r1, #s; muls r0, r1; lsrs r0, r0, #7
    let mut c = vec![load];
    if (low, high) != (128, 128) {
        c.push(0x387f); // subs r0, #127
        c.push(if low == 128 { 0xdd05 } else { 0xdd06 }); // ble add, or ble low
        c.extend(scale(high));
        if low == 128 {
            c.extend([0x2880, 0xdd00, 0x2080]); // cmp r0, #128; ble add; movs r0, #128
        } else {
            c.extend([0x2880, 0xdd09, 0x2080, 0xe007]); // cmp r0, #128; ble add; movs r0, #128; b add
            c.push(0x4240); // low: negs r0, r0
            c.extend(scale(low));
            c.extend([0x287f, 0xdd00, 0x207f, 0x4240]); // cmp r0, #127; ble 1f; movs r0, #127; 1: negs r0, r0
        }
        c.push(0x307f); // add: adds r0, #127
    }
    c.push(store);
    c
}

/// The correction in the code at `sticks`; NO_STRETCH if there is none. The caller compares all of the code.
fn stretch_in(img: &[u8], sticks: usize) -> Stretch {
    let read = || {
        let (mut at, mut scales) = (sticks, [[128u8; 4]; 2]);
        for i in 0..4 {
            // copy_axis has the scales in its instructions 3 and 11
            let (high, low) = (*img.get(at + 6)?, *img.get(at + 22)?);
            let (l, h, len) = [(128, 128), (128, high), (low, high)].into_iter().find_map(|(l, h)| {
                let code = halfwords(&copy_axis(i as u16, l, h));
                (img.get(at..at + code.len())? == code).then_some((l, h, code.len()))
            })?;
            (scales[i / 2][i % 2 * 2], scales[i / 2][i % 2 * 2 + 1]) = (l, h);
            at += len;
        }
        Stretch::from_scales(scales)
    };
    read().unwrap_or(NO_STRETCH)
}

/// The code that takes the room of the old stick calculation, STICKS..REST. Returns it with the addresses of its
/// two routines, `fresh` and `clean`.
fn new_code(sticks: usize, rest: usize, decode: usize, input: usize, values: u32, stretch: Stretch) -> (Vec<u8>, usize, usize) {
    // values[4..8] = values[0..4], in the order left X, left Y, right X, right Y
    let mut c: Vec<u16> =
        (0..4).flat_map(|i| copy_axis(i as u16, stretch.0[i / 2][i % 2 * 2], stretch.0[i / 2][i % 2 * 2 + 1])).collect();
    c.push(0x461f); // mov r7, r3: what REST expects
    let jump = sticks + c.len() * 2;
    c.push(0xe000 | ((rest - (jump + 4)) / 2) as u16); // b REST
    let mut code = halfwords(&c);
    // Instead of DECODE: unpack the new packet first, then use it.
    let fresh = sticks + code.len();
    code.extend(halfwords(&[0xb510])); // push {r4, lr}
    code.extend(bl(fresh + 2, decode));
    code.extend(bl(fresh + 6, input));
    code.extend(halfwords(&[0xbd10])); // pop {r4, pc}
    // While no controller is linked: sticks centred and everything else 0, then the input routine.
    let clean = sticks + code.len();
    let mut c = vec![0xb510, 0x4800, 0x2180, 0x7001, 0x7081, 0x217f, 0x7041, 0x70c1, 0x2100]; // the ldr is completed below
    c.extend((14..=21).map(|i| 0x7001 | i << 6)); // buttons with pressure
    c.push(0x301e); // adds r0, #30
    c.extend([0, 1, 4, 5, 6, 7, 8, 9].map(|i| 0x7001 | i << 6)); // black, white, triggers, buttons
    let call = clean + c.len() * 2;
    let mut tail = bl(call, input).to_vec();
    tail.extend(halfwords(&[0xbd10]));
    if (call + tail.len()) % 4 != 0 {
        tail.extend(halfwords(&[0xbf00]));
    }
    c[1] |= ((call + tail.len() - ((clean + 2 + 4) & !3)) / 4) as u16;
    code.extend(halfwords(&c));
    code.extend(tail);
    code.extend(values.to_le_bytes());
    (code, fresh, clean)
}

/// Where report_code starts: at the end of the room of the old stick calculation, so that it does not move when the
/// stick correction changes.
fn report_code_at(rest: usize) -> usize {
    (rest - REPORT_CODE_LEN) & !3
}

/// Two routines and the address of the report buffer. `at` must be a multiple of 4.
fn report_code(at: usize, build: usize, send: usize, buffer: u32) -> Vec<u8> {
    // GET_REPORT: make a new report, and return what the code there needs: r0 as it was, r1 = report, r2 = length
    let mut code = halfwords(&[0xb513, 0x4809]); // push {r0, r1, r4, lr}; ldr r0, buffer
    code.extend(bl(at + 4, build));
    code.extend(halfwords(&[
        0x4601, 0x9a01, 0x88d2, // mov r1, r0; ldr r2, [sp, #4]; ldrh r2, [r2, #6]: the length the Xbox asked for
        0x2a14, 0xd900, 0x2214, // cmp r2, #20; bls 1f; movs r2, #20
        0xbd19, // 1: pop {r0, r3, r4, pc}
    ]));
    // STREAM, the normal way: make a report and send it, as the original routine did.
    code.extend(halfwords(&[0xb510])); // push {r4, lr}
    code.extend(bl(at + 24, build));
    code.extend(halfwords(&[0x4601, 0x2214, 0x2081])); // mov r1, r0; movs r2, #20; movs r0, #0x81
    code.extend(bl(at + 34, send));
    code.extend(halfwords(&[0xbd10])); // pop {r4, pc}
    code.extend(buffer.to_le_bytes());
    code
}

/// The changes that make GET_REPORT return what is pressed now, and whether they are in `img` already. None if they
/// do not fit, or if only some of them are there.
fn report_patches(img: &[u8], rest: usize) -> Option<(Vec<(usize, Vec<u8>)>, bool)> {
    let get = find(img, &SET_REPORT)?.checked_sub(GET_REPORT.len())?;
    let build = find(img, &BUILD)?;
    let end = find(img, &BUILD_END)? + BUILD_SEND;
    let send = bl_target(img, end + 6)?;
    let at = report_code_at(rest);
    let mut callers = (APP..SIZE - 4)
        .step_by(2)
        .filter(|a| !(at..rest).contains(a))
        .filter(|&a| bl_target(img, a).is_some_and(|t| [build, at + STREAM].contains(&t)));
    let caller = callers.next().filter(|_| callers.next().is_none())?;
    // right before the call: ldr r0, [pc, ...] = the buffer
    if !(build..build + 0x200).contains(&end) || img[caller - 1] != 0x48 {
        return None;
    }
    let literal = ((caller + 2) & !3) + img[caller - 2] as usize * 4;
    let buffer = Some(literal).filter(|l| l + 4 <= SIZE).map(|l| word(img, l)).filter(|b| (0x2000_0000..0x2000_0800).contains(b))?;

    let mut answer = bl(get, at).to_vec();
    answer.extend(halfwords(&[0xe030, 0xbf00, 0xbf00, 0xbf00])); // b to where the original goes, which sends r1, r2
    let new = vec![
        (at, report_code(at, build, send, buffer)),
        (get, answer),
        (end, halfwords(&[0xbd10])), // pop {r4, pc}: do not send
        (caller, bl(caller, at + STREAM).to_vec()),
    ];
    if new.iter().all(|(at, code)| img[*at..at + code.len()] == code[..]) {
        return Some((new, true));
    }
    let original = matches(img, rest - BEFORE_REST.len(), &BEFORE_REST)
        && matches(img, get, &GET_REPORT)
        && img[end..end + 2] == [0x01, 0x46]
        && bl_target(img, caller) == Some(build);
    original.then_some((new, false))
}

/// All changes but those of report_patches, the one in NEUTRAL last, and where REST is. None if this is not a firmware the fix fits.
fn patches(img: &[u8], stretch: Stretch) -> Option<(Vec<Patch>, usize)> {
    let neutral = find(img, &NEUTRAL)?;
    let decode = find(img, &DECODE)?;
    let input = find(img, &BEFORE_STICKS)?.checked_sub(STICKS - BEFORE_STICKS.len()).filter(|&at| at >= APP)?;
    let end = input + RETURN + 4;
    // push {r4-r7, lr}; ldr r4, [pc, ...] from right behind the routine
    if end + 8 > SIZE || img[input..input + 2] != [0xf0, 0xb5] || img[input + 3] != 0x4c {
        return None;
    }
    let literal = ((input + 2 + 4) & !3) + img[input + 2] as usize * 4;
    if literal != (end + 3) & !3 {
        return None;
    }
    let values = word(img, literal).checked_sub(0x20).filter(|v| (0x2000_0000..0x2000_0800).contains(v))?;

    let sticks = input + STICKS;
    let rest = input + REST;
    let have = stretch_in(img, sticks);
    let build = |stretch| new_code(sticks, rest, decode, input, values, stretch);
    let (code, fresh, clean) = build(stretch);
    let (now_code, now_fresh, _) = build(have);
    if sticks + code.len().max(now_code.len()) > report_code_at(rest) {
        return None;
    }

    // DECODE is called from one place: find it, or see that it already goes to `fresh` (which moves when `stretch` changes).
    let mut callers = (APP..SIZE - 4)
        .step_by(2)
        .filter(|at| !(sticks..rest).contains(at))
        .filter(|&at| bl_target(img, at).is_some_and(|t| [decode, fresh, now_fresh].contains(&t)));
    let caller = callers.next().filter(|_| callers.next().is_none())?;

    // The original code there: ldrb r0, [r3]; bl ...; mov r5, r0
    let old = img[sticks..sticks + code.len()].to_vec();
    let known = old == code || img[sticks..sticks + now_code.len()] == now_code[..] || (old[..2] == [0x18, 0x78] && bl_target(img, sticks + 2).is_some() && old[6..8] == [0x05, 0x46]);
    let skip_clear = halfwords(&[0xe000 | ((RETURN - CLEAR - 4) / 2) as u16]);
    let mut now = img[rest..rest + REST_CODE.len()].to_vec();
    if now[40..42] == skip_clear[..] {
        now[40..42].copy_from_slice(&REST_CODE[40..42]);
    }
    if !known || now != REST_CODE {
        return None;
    }
    let (n, d) = (neutral + NEUTRAL_CALL, decode + DECODE_CALL);
    let patches = vec![
        (sticks, old, code),
        (input + CLEAR, REST_CODE[40..42].to_vec(), skip_clear),
        (d, bl(d, input).to_vec(), NOPS.to_vec()),
        (caller, bl(caller, decode).to_vec(), bl(caller, fresh).to_vec()),
        (n, bl(n, input).to_vec(), bl(n, clean).to_vec()),
    ];
    Some((patches, rest))
}

pub fn state(img: &[u8]) -> State {
    if check(img).is_err() {
        return State::Unknown;
    }
    let Some(input) = find(img, &BEFORE_STICKS).map(|at| at + BEFORE_STICKS.len()).filter(|&at| at < SIZE) else { return State::Unknown };
    let stretch = stretch_in(img, input);
    let Some((p, rest)) = patches(img, stretch) else { return State::Unknown };
    let Some((_, live_report)) = report_patches(img, rest) else { return State::Unknown };
    let is = |at: usize, bytes: &[u8]| img[at..at + bytes.len()] == *bytes;
    let (at, original, _) = &p[4];
    if p.iter().all(|(at, _, new)| is(*at, new)) {
        if live_report { State::Fixed(stretch) } else { State::BlankReport(stretch) }
    } else if live_report || p[0].1 == p[0].2 || !p[..4].iter().all(|(at, old, _)| is(*at, old)) {
        State::Unknown
    } else if is(*at, original) {
        State::Original
    } else if is(*at, &NOPS) {
        State::OldFix
    } else {
        State::Unknown
    }
}

pub fn describe(img: &[u8]) -> String {
    match state(img) {
        State::Original => "original firmware: phantom left, stretched sticks, input one packet late, some programs see no buttons".into(),
        State::OldFix => "first hunterfix version: only the phantom left is fixed. It needs an update".into(),
        State::BlankReport(NO_STRETCH) => "older hunterfix: some programs see no buttons. It needs an update".into(),
        State::BlankReport(stretch) => format!("older hunterfix: some programs see no buttons. It needs an update; {stretch}"),
        State::Fixed(NO_STRETCH) => "FIXED: phantom left, sticks, delay and missing buttons".into(),
        State::Fixed(stretch) => format!("FIXED: phantom left, sticks, delay and missing buttons; {stretch}"),
        State::Unknown => "unknown firmware, not one this tool can fix".into(),
    }
}

/// The fixed image. `stretch`: None keeps what is there, or adds no correction to an unfixed firmware.
pub fn fixed(img: &[u8], stretch: Option<Stretch>) -> Result<Vec<u8>, String> {
    check(img)?;
    let stretch = match (state(img), stretch) {
        (State::Unknown, _) => return Err("I do not know this firmware version, so I cannot fix it. Nothing was changed.".into()),
        (State::Fixed(have), want) if want.is_none_or(|w| w == have) => return Err("This firmware is already fixed.".into()),
        (State::BlankReport(have), want) => want.unwrap_or(have),
        (_, want) => want.unwrap_or(NO_STRETCH),
    };
    let mut new = img.to_vec();
    if let Some((p, rest)) = patches(img, stretch) {
        let report = report_patches(img, rest).map(|(r, _)| r).unwrap_or_default();
        for (at, bytes) in p.into_iter().map(|(at, _, bytes)| (at, bytes)).chain(report) {
            new[at..at + bytes.len()].copy_from_slice(&bytes);
        }
    }
    match state(&new) == State::Fixed(stretch) {
        true => Ok(new),
        false => Err("The fix does not fit this firmware. Nothing was changed.".into()),
    }
}
