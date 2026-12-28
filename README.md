# hunterfix

Fixes four problems of the Retro Fighters Hunter dongle for the original Xbox:

- **Phantom left:** with no controller linked, the console sometimes sees the left stick pushed, and menus move.
- **Sticks:** the dongle stretches them by about 27 %. Full speed comes at 79 % push, and small steps are skipped.
- **Delay:** sticks, buttons and triggers always reach the Xbox one radio packet late.
- **Missing buttons in some programs:** some programs ask the controller "what is pressed right now?" instead of waiting
  for its normal reports. The dongle always answers "nothing". The menus of XbPaprium 0.2.1 and
  the start of Broken Sword: The Sleeping Dragon ask this way.

One small program for Linux, Windows and macOS. No drivers, nothing to install, no soldering.

> **Status:** tested by running the dongle's own code in an emulator, and on two real dongles on Linux: backup, fix and
> `calibrate`. With the fix, XbPaprium and Broken Sword work; with an unfixed dongle they do not. Windows and macOS are untested.
> Writing firmware is always at your own risk.

## Download

Get the file for your computer from the [latest release](https://github.com/turai/rf-hunter-firmware-fix/releases/latest):

| Computer | File |
|---|---|
| Windows | `hunterfix-windows-x86_64.exe` |
| Linux | `hunterfix-linux-x86_64.tar.gz` |
| Mac with Apple chip (M1 or newer) | `hunterfix-macos-apple-silicon.tar.gz` |
| Mac with Intel chip | `hunterfix-macos-intel.tar.gz` |

Unpack the `.tar.gz` and run `./hunterfix` in a terminal. The program is not signed, so Windows and macOS may warn
about it or block it. On macOS, `xattr -d com.apple.quarantine hunterfix` removes the block.

## Use it

1. Unplug the dongle from the Xbox, and plug it into the computer with its USB-C port. The cable must carry data.
2. Start `hunterfix` (on Windows: double-click the `.exe`).
3. Turn the controller on, wait until it is linked, and hold Back (the left arrow button) + A for about 5 seconds.
4. It saves a backup of your firmware, says what it found, and asks before it changes anything.

| Command | What it does |
|---|---|
| `hunterfix` | back up, fix and check the dongle |
| `hunterfix calibrate` | measure the sticks and correct directions that stop short (see below) |
| `hunterfix backup` | only save the firmware |
| `hunterfix restore FILE` | write a backup back |
| `hunterfix exit` | leave update mode, change nothing |
| `hunterfix patch-file IN OUT` | fix a backup file, no dongle needed |

Backups go into `hunterfix-backups` next to the program. Keep them.

**Linux:** USB access needs `sudo`, or copy `70-hunterfix.rules` to `/etc/udev/rules.d/` and replug the dongle.

## Sticks that do not reach the edge

On the controller this was made with, both sticks stop short when pushed down: the left one at about 92 %, the right one
at 88 %. `hunterfix calibrate` measures this and corrects it:

1. It checks the dongle. If the dongle does not have the plain fix yet, it asks, and writes that first.
2. Hold Back + A again. Then push each stick up, down, left and right, three times each, and hold it at the edge for a moment.
3. It shows how far each direction goes. You choose: flash the correction, measure again, or quit.

Only directions that stop short are changed. The correction is stored in the dongle, so it fits the controller that you
measured. `hunterfix --down 10,15` sets down by hand instead (left and right stick, in percent), and
`hunterfix --down 0,0` turns every correction off.

## What it cannot fix

**The controller ignores roughly the first 25 % of stick movement.** It does this on each axis separately, and sends
"centred" over the radio until the stick is past that point. From there the values start at 1, so there is no jump. The
25 % is an estimate from slow pushes on one controller. The dongle never sees the small movements, so no dongle
firmware can bring them back.

The fix would have to go into the controller's own firmware, and there is no easy way to change that:

- Its USB-C port only charges. The data pins are not connected.
- It is hard to take apart without damaging the plastic.
- The main chip is unmarked. Reaching its debug port (SWD) very likely needs microsoldering, if it has one at all.

So the controller part is shelved, and this cannot be fixed at the moment.

## Help wanted: is it good enough for online FPS games?

I am very bad with controllers. The sticks feel a lot better to me with the fix, but I cannot tell whether that is enough
for online FPS games such as Halo. If you play them well, please try it and tell me what still feels wrong, apart from
the 25 % above. Useful to know: the game, which stick and direction, what you expected and what happened, and whether you
ran `hunterfix calibrate`.

## If something goes wrong

Unplug the dongle, plug it in again and start `hunterfix` again. It remembers that a write was not finished and
repairs the dongle from the backup. The bootloader is never written, and it keeps the dongle in update mode until
the firmware is complete.

### Bricked dongle: SWD

If the dongle no longer shows up over USB at all, there is still a way in, but it needs soldering. The test points on the
back of the dongle's circuit board are its debug port (SWD):

| Test point | Signal |
|---|---|
| 18 | SWCLK |
| 19 | SWDIO |
| GND | ground |

Solder a wire to each, connect them to an SWD probe, and power the dongle over USB. A Raspberry Pi Pico running
[debugprobe](https://github.com/raspberrypi/debugprobe) works as the probe. A J-Link should work too, and probably an
ST-Link, but neither has been tried.

**The board runs at about 3.0 V, not 3.3 V** (measured: 3.02 V). There is no public datasheet, so it is not known whether
the chip can take 3.3 V on its pins. To be safe, put a resistor of 100 to 500 ohm in series with SWCLK and with SWDIO
(100 ohm is what was used here), and do not connect the probe's 3.3 V output to the board.

> **Status:** connecting and reading the whole flash this way works on a real dongle. Repairing a bricked one has not
> been tried yet. The chip is not read-protected. Never use "unlock" or "mass erase": that could also wipe the bootloader.

As long as the bootloader is intact, SWD only has to start update mode, and `hunterfix` can do the rest. With OpenOCD and
a Pico (untested):

    openocd -f interface/cmsis-dap.cfg -c "transport select swd; adapter speed 100" \
      -c "swd newdap chip cpu -expected-id 0; dap create chip.dap -chain-position chip.cpu" \
      -c "target create chip.cpu cortex_m -dap chip.dap; cortex_m reset_config sysresetreq" \
      -c "init; halt; bp 0x08000dc2 2 hw; reset run; wait_halt 2000; reg r0 0x5a55aa5a; rbp 0x08000dc2; resume; shutdown"

This stops the bootloader where it decides whether to stay in update mode, and answers yes. It writes nothing to the
flash. Then run `hunterfix restore FILE` with your backup.

## What it changes

About 160 bytes of the firmware, never the bootloader:

- With no controller linked, all inputs are set to "nothing pressed" and centred before they are used. This also
  releases buttons that were held when the link dropped.
- The stick values go to the Xbox as the controller sends them. The old calculation is replaced.
- A new radio packet is unpacked first and used at once, not when the next one arrives.
- When the Xbox asks for the current state (GET_REPORT), it gets a new report with what is pressed, not a fixed blank one.

If your controller does not reach the edge of its range, a full push is now slower than before; `restore` undoes it.

hunterfix finds the places by their code, so it is not tied to one version, and it refuses firmware it does not
recognise. The official V4.0.4 has the same problems, and the fix fits it too (tested in the emulator only).

hunterfix contains no Retro Fighters firmware. It only works on what it reads from your own dongle.
It is not made or supported by Retro Fighters.

## Build and test

    cargo build --release

The tests need Python with `unicorn` and a backup of a dongle (not included, because it is Retro Fighters' code):

    cargo build --release --features sim --target-dir target/sim
    python3 tests/emulated_dongle.py target/sim/release/hunterfix BACKUP.bin
    target/release/hunterfix patch-file BACKUP.bin FIXED.bin
    python3 tests/input_path.py BACKUP.bin FIXED.bin        # see the file for corrected images

## License

[GPL-3.0](LICENSE)
