"""Runs hunterfix (built with --features sim) against the dongle's REAL bootloader code in an emulator.
Needs python3 with unicorn, and a full dump: emulated_dongle.py HUNTERFIX_BINARY DUMP.bin [V404_APP.bin]"""
import ctypes, os, socket, struct, subprocess, sys, tempfile, threading, time
from unicorn import *
from unicorn.arm_const import *
TOOL, DUMP = os.path.abspath(sys.argv[1]), open(sys.argv[2], "rb").read()
FMC, REPLY, REQ, STOP = 0x4000B000, 0x20000104, 0x200000C4, 0x20000F00

class Dongle:
    """Flash survives; replug() clears only the RAM."""
    def __init__(s, img):
        s.mem = ctypes.create_string_buffer(img, 0x8000); s.n = 0; s.erased = []; s.finished = False; s.starts = []; s.bad = []; s.die_after = s.corrupt = None; s.replug()
    flash = property(lambda s: s.mem.raw[:0x8000])
    def replug(s):
        s.u = u = Uc(UC_ARCH_ARM, UC_MODE_THUMB | UC_MODE_MCLASS); s.ctrl = 0
        for base in (0, 0x08000000): u.mem_map_ptr(base, 0x8000, UC_PROT_ALL, ctypes.addressof(s.mem))
        u.mem_map(0x20000000, 0x1000); u.mem_map(0x40000000, 0x10000)
        u.hook_add(UC_HOOK_MEM_WRITE, s.reg, begin=0x40000000, end=0x4000FFFF)
        for b in (0, 0x08000000): u.hook_add(UC_HOOK_MEM_WRITE, s.prog, begin=b, end=b + 0x7FFF)
    def reg(s, u, t, a, size, v, x):
        if a != FMC + 0x10: return
        s.ctrl = v
        if v & 0x10002 == 0x10002:
            p = (int.from_bytes(u.mem_read(FMC + 8, 4), "little") & 0x3F) * 512; s.erased.append(p)
            if v & 8: s.bad.append("info page erase")
            else: ctypes.memset(ctypes.addressof(s.mem) + p, 0xFF, 512)
    def prog(s, u, t, a, size, v, x):
        o = a & 0x7FFF
        if not s.ctrl & 1: s.bad.append(f"write while locked {a:#x}")
        if size != 4 or s.flash[o:o + 4] != b"\xff" * 4: s.bad.append(f"write to non-erased {a:#x}")
        if o < 0x1000: s.bad.append(f"BOOTLOADER WRITE {a:#x}")
    def handle(s, p):
        s.n += 1; u = s.u
        u.mem_write(REQ, p); u.reg_write(UC_ARM_REG_R0, REQ); u.reg_write(UC_ARM_REG_SP, 0x20000770); u.reg_write(UC_ARM_REG_LR, STOP | 1)
        u.emu_start(0x080005CD, STOP, 0, 5000000)
        assert u.reg_read(UC_ARM_REG_PC) == STOP, "handler did not return"
        if p[0] == 0xC0: s.finished = True; assert int.from_bytes(u.mem_read(0x2000000C, 4), "little") == 1
        if s.corrupt and p[0] == 0xA0 and s.n > s.corrupt: s.mem[0x1100] = bytes([s.mem.raw[0x1100] ^ 1]); s.corrupt = None
        return bytes(u.mem_read(REPLY, 64))
    def serve(s, srv):
        while True:
            try: c, _ = srv.accept()
            except OSError: return
            if s.finished: s.replug(); s.finished = False; s.starts.append(s.flash)     # it restarted into the firmware
            s.talk(c)
    def talk(s, c):
        with c:
            while True:
                p = b""
                while len(p) < 64:
                    x = c.recv(64 - len(p))
                    if not x: return
                    p += x
                if s.die_after and s.n >= s.die_after: return           # cable pulled
                c.sendall(s.handle(p))

def player(srv, takes):
    """Somebody with a controller. Each connection is one measurement: for left and right stick the furthest up, down, left, right."""
    for take in takes:
        try: c, _ = srv.accept()
        except OSError: return
        def hold(v, sec):
            end = time.time() + sec
            while time.time() < end: c.sendall(bytes([7, *v, 8, 0, 0, 0, 0, 0])); time.sleep(.008)
        with c:
            try:
                hold((127, 128, 127, 128), 2.3)
                for n, far in enumerate(take):
                    for k in range(5):      # k = 0 is too short and 1 not straight: neither may count
                        v = [127, 128, 127, 128]; dir = n % 4; axis = n // 4 * 2 + (dir < 2); sign = 1 if dir % 2 else -1
                        v[axis] = 127 + sign * (far if k > 1 else 100)
                        if k == 1: v[axis ^ 1] = 230
                        hold(v, .1 if k == 0 else .36); hold((127, 128, 127, 128), .05)
                hold((127, 128, 127, 128), 9)
            except OSError: pass

def run(d, dir, *a, inp="", takes=()):
    d.finished = False; d.starts = []
    game = socket.socket(); game.bind(("127.0.0.1", 0)); game.listen(1); threading.Thread(target=player, args=(game, takes), daemon=True).start()
    srv = socket.socket(); srv.bind(("127.0.0.1", 0)); srv.listen(1); t = threading.Thread(target=d.serve, args=(srv,)); t.start()
    r = subprocess.run([TOOL, "--dir", dir, *a], env={"HUNTERFIX_SIM": str(srv.getsockname()[1]), "HUNTERFIX_STICKS": str(game.getsockname()[1])}, input=inp, capture_output=True, text=True)
    srv.shutdown(socket.SHUT_RDWR); srv.close(); t.join(); game.close(); return r.returncode, r.stdout + r.stderr

fails = 0
def ok(name, c, *info):
    global fails; fails += not c; print(("ok    " if c else "FAIL  ") + name); c or print("      ", *info)
def bins(t): return [os.path.join(t, x) for x in os.listdir(t) if x.endswith(".bin")]
tmp = tempfile.mkdtemp
def patch(img, *a):
    t = tmp(); open(t + "/i", "wb").write(img); r = subprocess.run([TOOL, "patch-file", t + "/i", t + "/o", *a], capture_output=True, text=True)
    return open(t + "/o", "rb").read() if r.returncode == 0 else r.stderr
GOOD = patch(DUMP)
def same(a, b):     # equal, except for unused bytes between the end of the new code (the address of the values) and the rest of the routine
    if not (isinstance(a, bytes) and isinstance(b, bytes)): return False
    end = b.index(b"\x39\x00\x00\x20", 0x65CA) + 4; return end < 0x680C and a[:end] == b[:end] and a[0x680C:] == b[0x680C:]
where = [range(0x583C, 0x5840), range(0x3F6E, 0x3F72), range(0x3538, 0x353C), range(0x65CA, 0x6628), range(0x6862, 0x6864)]
REPORT = [range(0x680C, 0x6838), range(0x6F08, 0x6F14), range(0x2CDC, 0x2CDE), range(0x226C, 0x2270)]; where += REPORT     # the answer to GET_REPORT
ok("the fix changes only its nine places", isinstance(GOOD, bytes) and GOOD != DUMP and all(any(i in w for w in where) for i in range(0x8000) if GOOD[i] != DUMP[i]), GOOD if isinstance(GOOD, str) else "")
OLD = bytearray(DUMP); OLD[0x583C:0x5840] = b"\x00\xbf\x00\xbf"; OLD = bytes(OLD)
ok("a dongle with the first fix gets the same result", patch(OLD) == GOOD)
ok("an already fixed file is refused", "already fixed" in str(patch(GOOD)))
for i in (0x583C, 0x3F6E, 0x3538, 0x65CA, 0x65F0, 0x6862, 0x680C, 0x6820, 0x6834, 0x6F08, 0x6F0C, 0x6F12, 0x2CDC, 0x226C):
    x = bytearray(GOOD); x[i] ^= 1; r = patch(bytes(x)); ok(f"half-fixed firmware (byte {i:#x} differs): refused", isinstance(r, str), "accepted")
DOWN = patch(DUMP, "--down", "10,15"); 
def older(img):     # as version 0.1 left it: without the answer to GET_REPORT
    x = bytearray(img)
    for w in REPORT: x[w.start:w.stop] = DUMP[w.start:w.stop]
    return bytes(x)
V01, V01D = older(GOOD), older(DOWN)
ok("a dongle fixed by version 0.1 gets the same result and keeps its setting", (patch(V01), patch(V01D), patch(V01, "--down", "10,15"), patch(V01D, "--down", "0,20")) == (GOOD, DOWN, DOWN, patch(DOWN, "--down", "0,20")))
for w in REPORT:
    x = bytearray(GOOD); x[w.start:w.stop] = DUMP[w.start:w.stop]; y = bytearray(DUMP); y[w.start:w.stop] = GOOD[w.start:w.stop]
    ok(f"only some of the changes for GET_REPORT ({w.start:#x}): refused", all(isinstance(patch(bytes(z)), str) for z in (x, y)))
x = bytearray(DUMP)
for w in REPORT: x[w.start:w.stop] = GOOD[w.start:w.stop]
ok("only the changes for GET_REPORT: refused", isinstance(patch(bytes(x)), str))
where[3] = range(0x65CA, 0x6650)
ok("--down 10,15: changes only the nine places", isinstance(DOWN, bytes) and DOWN != GOOD and all(any(i in w for w in where) for i in range(0x8000) if DOWN[i] != DUMP[i]), DOWN if isinstance(DOWN, str) else "")
ok("--down 0,0 is the plain fix", patch(DUMP, "--down", "0,0") == GOOD)
ok("--down on a fixed firmware or the first fix: same result", patch(GOOD, "--down", "10,15") == DOWN == patch(OLD, "--down", "10,15"))
ok("the setting is kept without --down, and the same one is refused", all("already fixed" in str(patch(DOWN, *a)) for a in ((), ("--down", "10,15"))))
ok("another setting: same as from the original", same(patch(DOWN, "--down", "0,20"), patch(DUMP, "--down", "0,20")))
off = patch(DOWN, "--down", "0,0"); ok("off again: only unused bytes behind the new code differ from the plain fix", isinstance(off, bytes) and all(0x6628 <= i < 0x6650 for i in range(0x8000) if off[i] != GOOD[i]) and patch(off, "--down", "10,15") == DOWN, off if isinstance(off, str) else "")
ok("wrong numbers are refused", all("--down needs" in str(patch(DUMP, "--down", x)) for x in ("51,0", "10", "-1,3", "a,b", "1,2,3")))
for i in (0x583C, 0x3F6E, 0x3538, 0x65CA, 0x65D0, 0x65D5, 0x65E6, 0x65EF, 0x6600, 0x6862):
    x = bytearray(DOWN); x[i] ^= 1; r = patch(bytes(x), "--down", "20,20"); ok(f"half-written --down firmware (byte {i:#x} differs): refused", isinstance(r, str), "accepted")
t = tmp(); d = Dongle(GOOD); rc, o = run(d, t, "--down", "10,15", inp="y\n"); print("\n".join("      | " + l for l in o.replace("\r", "\n").splitlines()))
ok("--down on a fixed dongle: written, backup saved, bootloader untouched", rc == 0 and d.flash == DOWN and d.finished and not d.bad and min(d.erased) >= 0x1000 and open(bins(t)[0], "rb").read() == GOOD, rc, d.bad[:3]); first = bins(t)[0]
n = len(d.erased); rc, o = run(d, t, "-y"); ok("plain start afterwards: nothing to do", rc == 0 and "Nothing to do" in o and "left stick down +10 %, right stick down +15 %" in o and len(d.erased) == n, o)
rc, o = run(d, t, "restore", first, "-y"); ok("restore: back to the version before", rc == 0 and d.flash == GOOD and not d.bad, o)
rc, o = run(d, t, "backup", "--down", "1,1"); ok("--down with another command: refused", rc == 1 and "only works when fixing" in o, o)

FULL = [127, 128, 127, 128] * 2; WEAK = [127, 118, 127, 128, 127, 112, 127, 128]; ALL = [100, 118, 120, 90, 95, 112, 127, 125]
t = tmp(); d = Dongle(DUMP); rc, o = run(d, t, "calibrate", inp="y\nr\nf\n", takes=[ALL, WEAK]); print("\n".join("      | " + l for l in o.replace("\r", "\n").splitlines() if l.strip()))
want = bytearray(DOWN); want[0x65D4] = 139     # 118 needs 139/128 to reach the edge, 112 needs 147/128 = the 15 % of DOWN
ok("calibrate, original dongle: plain fix first, measure, again, flash", rc == 0 and d.starts == [GOOD, GOOD][:len(d.starts)] and d.starts and d.flash == want and d.finished and not d.bad and min(d.erased) >= 0x1000, rc, len(d.starts), d.bad[:3])
ok("calibrate: too short and crooked pushes did not count, both tables right", "92 %" in o and "87 %" in o and "78 %" in o and o.count("Correction: ") == 2)
n = len(d.erased); rc, o = run(d, t, "calibrate", "-y", inp="q\n", takes=[WEAK]); ok("calibrate on a corrected dongle: measured without the old correction, quit keeps the plain fix and says how to go back", rc == 0 and d.starts == [] and d.finished and same(d.flash, GOOD) and "hunterfix restore" in o and "92 %" in o, rc, o)
t = tmp(); d = Dongle(GOOD); rc, o = run(d, t, "calibrate", inp="f\n", takes=[ALL]); every = d.flash
ok("calibrate, all directions short: written, nothing written before that", rc == 0 and "Write it now" not in o and d.starts == [GOOD] and not d.bad and d.finished and "left stick left +" in o, rc, o)
if os.environ.get("KEEP"): open(os.environ["KEEP"], "wb").write(every)
rc, o = run(d, t); ok("its setting is recognised afterwards", rc == 0 and "Nothing to do" in o and "left stick left +" in o, o)
ok("from there to --down 10,15 and back to none", same(patch(every, "--down", "10,15"), DOWN) and same(patch(every, "--down", "0,0"), GOOD))
for i in range(0x65CA, 0x66B0, 2):
    x = bytearray(every); x[i + 1] ^= 0x20
    if x[i] != 0 and not isinstance(patch(bytes(x), "--down", "20,20"), str): ok(f"changed code at {i:#x}: refused", all(every[j] == DUMP[j] for j in (i, i + 1)))
t = tmp(); d = Dongle(GOOD); rc, o = run(d, t, "calibrate", inp="f\nq\n", takes=[FULL, FULL]); ok("calibrate, sticks are fine: f is not accepted, nothing written", rc == 0 and "No correction is needed" in o and not d.erased, rc, o)
rc, o = run(d, t, "calibrate", inp="q\n", takes=[[70] * 8]); ok("calibrate, far too short: cannot be flashed", rc == 0 and "far too short" in o and "[f]" not in o and not d.erased, rc, o)
d = Dongle(DUMP); rc, o = run(d, tmp(), "calibrate", inp="n\n"); ok("calibrate, plain fix declined: nothing erased", rc == 0 and not d.erased and d.finished, rc, o)
t = tmp(); d = Dongle(DUMP); rc, o = run(d, t, "backup")
ok("backup: exact copy, nothing erased, leaves update mode", rc == 0 and open(bins(t)[0], "rb").read() == DUMP == d.flash and d.finished and not d.erased and not d.bad, rc, o, d.bad[:3])
rc, o = run(d, t, inp="n\n"); ok("fix, answered no: nothing erased", rc == 0 and not d.erased and d.finished, o)
rc, o = run(d, t, inp="y\n"); print("\n".join("      | " + l for l in o.replace("\r", "\n").splitlines()))
total = d.n
ok("fix, answered yes: correct, bootloader untouched", rc == 0 and d.flash == GOOD and d.finished and not d.bad and min(d.erased) >= 0x1000, rc, d.bad[:3])
t2 = tmp(); d2 = Dongle(OLD); rc2, o2 = run(d2, t2, "-y"); ok("update a dongle that has the first fix", rc2 == 0 and d2.flash == GOOD and d2.finished and not d2.bad and open(bins(t2)[0], "rb").read() == OLD, o2)
t2 = tmp(); d2 = Dongle(V01D); rc2, o2 = run(d2, t2, "-y"); ok("update a dongle that has version 0.1 with a setting", rc2 == 0 and d2.flash == DOWN and d2.finished and not d2.bad and "XbPaprium" in o2 and open(bins(t2)[0], "rb").read() == V01D, o2)
n = len(d.erased); rc, o = run(d, t, "-y"); ok("fix again: nothing to do", rc == 0 and "Nothing to do" in o and len(d.erased) == n, o)
b = [x for x in bins(t) if open(x, "rb").read() == DUMP][0]
rc, o = run(d, t, "restore", b, "-y"); ok("restore: byte-for-byte original", rc == 0 and d.flash == DUMP and not d.bad and d.finished, o)
reads = 2 * -(-0x8000 // 56) + 1
for cut in (reads + 1, reads + 2, reads + 5, reads + 100, reads + 400, reads + 1 + 53 * 9, reads + 53 * 9 + 300):
    t = tmp(); d = Dongle(DUMP); d.die_after = cut; rc, o = run(d, t, "-y"); hurt = d.flash not in (DUMP, GOOD); held = not d.finished
    d.die_after = None; d.replug(); e, eo = run(d, t, "exit"); held2 = not d.finished; d.replug(); r2, o2 = run(d, t, "-y")
    ok(f"cable pulled at packet {cut} (firmware damaged: {hurt}): held in update mode, next start repairs it", (rc, e, r2) == (1, 1, 0) and held and held2 and d.flash == DUMP and d.finished and not d.bad, rc, held, e, held2, r2, d.bad[:2], o, o2)
t = tmp(); d = Dongle(DUMP); d.die_after = reads + 5; run(d, t, "-y"); d.die_after = None; rc, o = run(d, t, "-y"); a = d.finished; ok("retry WITHOUT replugging: never leaves update mode with bad firmware", d.flash == DUMP if rc == 0 else not a, rc, a, o)
t = tmp(); d = Dongle(DUMP); d.corrupt = reads + 300; rc, o = run(d, t, "-y"); ok("bad data after writing: caught, held in update mode", rc == 1 and not d.finished, o)
x = bytearray(DUMP); x[0x583A] ^= 1; d = Dongle(bytes(x)); rc, o = run(d, tmp(), "-y"); ok("unknown firmware: refused", rc == 1 and not d.erased and d.finished, o)
t = tmp(); x = bytearray(DUMP); x[0x900] ^= 1; p = t + "/other.bin"; open(p, "wb").write(x); d = Dongle(DUMP); rc, o = run(d, t, "restore", p, "-y"); ok("file with another bootloader: refused", rc == 1 and not d.erased and d.finished, o)
open(p, "wb").write(DUMP[:5000]); d = Dongle(DUMP); rc, o = run(d, t, "restore", p, "-y"); ok("short file: refused before talking to the dongle", rc == 1 and d.n == 0, o)
if len(sys.argv) > 3:
    v = (DUMP[:0x1000] + open(sys.argv[3], "rb").read()).ljust(0x8000, b"\xff"); g = patch(v); ok("official V4.0.4: has the bug, fix fits", isinstance(g, bytes) and 60 < sum(a != b for a, b in zip(v, g)) < 180 and v[:0x1000] == g[:0x1000], g if isinstance(g, str) else "")
print("ALL OK" if not fails else f"{fails} FAILED"); sys.exit(bool(fails))
