"""Runs the dongle's own code from radio packet to Xbox report, original against fixed. Needs python3 with unicorn.
input_path.py ORIGINAL.bin FIXED.bin [SETTING]   (SETTING = what FIXED.bin was made with: the two --down numbers, or eight scales, 128 = 1:1:
left stick left, right, up, down, right stick the same; full 32 KB images of the dump this was written for; the addresses are fixed)"""
import random, struct, sys
from unicorn import *
from unicorn.arm_const import *
R, STOP, PACKET, LIVE, BUF = 0x20000000, 0x08009000, 0x20000394, 0x2000003D, 0x20000E00
A, B = (open(p, "rb").read() for p in sys.argv[1:3])
SCALE = [int(x) for x in sys.argv[3].split(",")] if len(sys.argv) > 3 else [0, 0]
if len(SCALE) == 2: SCALE = [128] * 3 + [128 + (SCALE[0] * 128 + 50) // 100] + [128] * 3 + [128 + (SCALE[1] * 128 + 50) // 100]
def stretched(i, v):    # value i (left X, left Y, right X, right Y) after the correction
    n = v - 127; return 127 + min(128, n * SCALE[2 * i + 1] >> 7) if n > 0 else 127 - min(127, -n * SCALE[2 * i] >> 7)
fails = 0
def ok(name, c, *info):
    global fails; fails += not c; print(("ok    " if c else "FAIL  ") + name); c or print("      ", *info)
def bl_to(img, a):
    x, y = struct.unpack_from("<HH", img, a - 0x08000000); o = (x & 0x7FF) << 12 | (y & 0x7FF) << 1
    return a + 4 + (o - (1 << 23) if o & 1 << 22 else o)

class Fw:
    def __init__(s, img):
        s.img = img; s.u = u = Uc(UC_ARCH_ARM, UC_MODE_THUMB | UC_MODE_MCLASS); s.n = 0; s.watch = False; s.off = 0
        u.mem_map(0x08000000, 0x10000); u.mem_write(0x08000000, img); u.mem_map(R, 0x1000); u.mem_map(0x40000000, 0x100000); u.mem_map(0xE0000000, 0x100000)
        u.reg_write(UC_ARM_REG_SP, R + 0x7E8); u.emu_start(struct.unpack_from("<I", img, 0x1004)[0] | 1, 0x0800597C, 0, 3000000)  # the real startup code fills the RAM
        assert u.reg_read(UC_ARM_REG_PC) == 0x0800597C, hex(u.reg_read(UC_ARM_REG_PC))
        u.hook_add(UC_HOOK_CODE, s.step)
        s.call(0x08006494)      # main sets the input values up before USB and the radio start
    def step(s, u, a, size, x):
        s.n += 1
        if s.watch and any(b not in (127, 128) for b in u.mem_read(LIVE, 4)): s.off += 1
    def call(s, f, r0=0, until=STOP):
        s.n = 0; s.u.reg_write(UC_ARM_REG_R0, r0); s.u.reg_write(UC_ARM_REG_SP, R + 0xD00); s.u.reg_write(UC_ARM_REG_LR, STOP | 1)
        s.u.emu_start(f | 1, until, 0, 3000000); assert s.u.reg_read(UC_ARM_REG_PC) & ~1 == until; return s.n
    def packet(s, p): s.u.mem_write(PACKET, bytes(p)); return s.call(bl_to(s.img, 0x08003538))   # as the radio code calls it
    def neutral(s): return s.call(0x0800582C)
    def report(s): s.call(0x08002BA8, BUF, 0x08002CDC); return bytes(s.u.mem_read(BUF, 20))
    def ram(s, a, n): return bytes(s.u.mem_read(a, n))

def pkt(sticks=(128,) * 4, buttons=(0, 0, 0), analog=(0,) * 12, trig=(0, 0)):
    p = bytearray(32); p[5:8] = bytes(b ^ 255 for b in buttons); p[8:12] = bytes(sticks); p[12:24] = bytes(analog[:10]) + bytes(trig); return p
def axis(rep, i): return struct.unpack_from("<h", rep, 12 + 2 * i)[0]

random.seed(7)
a, b = Fw(A), Fw(B); a.neutral(); b.neutral(); seq = []   # the dongle always starts without a controller
for k in range(400):
    r = random.random
    seq.append(pkt([random.randrange(256) for _ in range(4)], [random.randrange(256) if r() < .6 else 0 for _ in range(3)],
                   [random.choice((0, random.randrange(256))) for _ in range(12)], [random.choice((0, 255, random.randrange(256))) for _ in range(2)]))
a.packet(seq[0]); bad = []; same = True; prev = None
for k, p in enumerate(seq):
    b.packet(p); rb = b.report()
    a.packet(seq[k + 1] if k + 1 < len(seq) else pkt()); ra = a.report()      # the original shows packet k only when k+1 arrives
    if ra[:12] != rb[:12]: bad.append((k, ra.hex(), rb.hex()))
ok("400 random packets: buttons and triggers in the report as in the original, one packet earlier", not bad, len(bad), bad[:2])

b = Fw(B); wrong = []; seen = set()
for v in range(256):
    for i in range(4):
        s = [128] * 4; s[i] = v; b.packet(pkt(s)); rep = b.report(); x = [axis(rep, j) for j in range(4)]
        seen.add((i, x[i]))
        # packet bytes 8..11 land in values 2, 3, 0, 1 = right X, right Y, left X, left Y
        want = {0: 2, 1: 3, 2: 0, 3: 1}[i]
        o = stretched(want, v); d = o - 128 if want in (0, 2) else 127 - o
        if any(x[j] for j in range(4) if j != want) or abs((x[want] >> 8) - d) > 1 or (o in (127, 128)) != (x[want] == 0): wrong.append((v, i, x))
ok(f"every stick value on every axis: right axis and direction, scales {SCALE}, centre is 0", not wrong, len(wrong), wrong[:4])
bad = []      # the report of the PC mode 2563:0526, which "hunterfix calibrate" reads
for k in range(300):
    s = [random.randrange(256) for _ in range(4)]; b.packet(pkt(s)); b.call(0x08002D80, BUF, 0x08002E34); g = b.ram(BUF, 5)
    if g != bytes([7] + [stretched(i, v) for i, v in enumerate((s[2], s[3], s[0], s[1]))]): bad.append((s, g.hex()))
ok("PC mode report: 7, then left X, left Y, right X, right Y", not bad, bad[:3])
for i, peak in ((3, 118), (1, 112)):      # the furthest straight down of the recorded left and right stick
    s = [128] * 4; s[i] = 127 + peak; b.packet(pkt(s)); print(f"      {'left' if i == 3 else 'right'} stick pushed down as recorded ({peak} of 128): the Xbox gets {-axis(b.report(), {3: 1, 1: 3}[i]) >> 8}")
for name, img in (("original", A), ("fixed", B)):
    f = Fw(img); out = set()
    for v in range(256): f.packet(pkt((128, 128, v, 128))); f.packet(pkt((128, 128, v, 128))); out.add(axis(f.report(), 0))
    print(f"      {name}: {len(out)} different left X values, from {min(out)} to {max(out)}")
    if img is B: ok("left X: no step lost, full range", len(out) >= (255 if SCALE[:2] == [128] * 2 else 200) and min(out) == -32768 and max(out) >= 32512, len(out))

for name, img in (("original", A), ("fixed", B)):
    held = 0; f = Fw(img); f.watch = True; f.neutral(); start = f.off
    for _ in range(60):
        f = Fw(img); p = pkt([random.randrange(256) for _ in range(4)], [255] * 3, [200] * 12, [255, 255]); f.packet(p); f.packet(p)
        f.neutral(); f.neutral(); held += any(f.report()[2:])
    print(f"      {name}: after power-up {start} steps off centre; inputs left after a lost link in {held} of 60 runs")
    if img is B: ok("no phantom stick after power-up, nothing stays pressed after a lost link", start == 0 and held == 0)
f = Fw(B); f.packet(pkt((255,) * 4)); f.neutral(); f.off = 0; f.watch = True; [f.neutral() for _ in range(5)]; ok("no controller: the sticks never leave the centre", f.off == 0)

def combo(img, buttons, ticks):       # packets with buttons held, and the 8 ms tick that counts them; which mode is asked for
    f = Fw(img); f.u.mem_write(0x20000038, b"\x06")
    f.packet(pkt(buttons=buttons)); out = []
    for t in range(ticks): f.packet(pkt(buttons=buttons)); out.append((f.ram(0x20000030, 1), f.ram(0x2000005D, 4), f.ram(0x20000093, 2)))
    return out
same = [bytes(x) for x in ([1, 0, 0], [0, 1, 0], [0, 0, 1], [0, 4, 8], [0, 16, 0], [0, 0, 3], [0, 0, 128])]
diff = [c.hex() for c in same if combo(A, c, 260)[-1] != combo(B, c, 260)[-1]]
ok("held button combinations (Back + A and others): same counters and state as the original", not diff, diff)
ca, cb = Fw(A), Fw(B); print("      instructions per packet: original", ca.packet(pkt()), "fixed", cb.packet(pkt()))
print("ALL OK" if not fails else f"{fails} FAILED"); sys.exit(bool(fails))
