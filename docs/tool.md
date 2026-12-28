# The spare-dongle tool

`spare-dongle` reads and controls a running dongle over its vendor HID interface while the keyboard
types, and flashes its firmware. `spare-dongle --help` lists the commands and each one's options;
`--serial` picks a board when more than one is plugged in. `reboot`, `bootloader`, `flash`, `clear`,
`reset` and `forget` ask first, and `--yes` skips the question.

- [Access on Linux](#access-on-linux)
- [Live view](#live-view)
- [Reading the dongle](#reading-the-dongle)
- [Pairing and channels](#pairing-and-channels)
- [Devices](#devices)
- [Bluetooth mode](#bluetooth-mode)
- [Firmware and reset](#firmware-and-reset)

## Access on Linux

A udev rule lets the tool and the app reach the board without root in every state. The tool offers
to install it with sudo on the screen of a board it cannot reach, and `spare-dongle udev` installs
it from the command line. A source checkout has it in `tools/udev`.

## Live view

`spare-dongle` with no arguments shows the link state, signal and counter totals, a chart of the
per-minute history and the latest events, refreshed as they change. Some keys stand beside what they
act on: `p` before the protocol it switches, `a` after a closed pairing it opens or an open one
whose box it brings back, `[` and `]` around the channels, which step the link to its previous or
next one, and up and down in the title of the events, which they scroll, once there are more than
fit. Left and right, which scroll the chart, stand in its legend, or in the footer where a box is
too narrow for them. The footer lists the rest: `n` takes a noise map and `c` shows the noise on
each channel that decides the next channel move, each in place of the chart until `esc`. The view
can also restart the dongle into its firmware or its bootloader, and clear the history.

With several boards plugged in, the view opens on the board list, or on the board `--serial` names,
and `tab` steps through the dongles it can open. The dongle box's title ends in the board's name,
after its place among those, as `board 1 of 2 · HOLYIOT`, and with its serial where another of them
is the same board. A dongle that restarts or is unplugged is waited for by its serial until `tab`
moves on.

## Reading the dongle

- `status`: the board and the firmware's version, commit and build ID, the link, USB state and
  counter totals, and each device's signal, battery and counters, and under Bluetooth its link
  parameters and what it asked for.
- `history`: the per-minute counters and noise the devices share, oldest first, and under NuPhy
  and Unifying the packets, signal and longest latency of the first device in `devices` beside
  them.
- `history <n>`: the per-minute packets, signal and longest latency of the device at that place in
  `devices`.
- `events`: the latest events, oldest first, among them every channel move with the noise on both
  channels.
- `noise`: a noise map of every channel.
- `moves`: the noise on each of the link's channels, which decides the dongle's next move.

The history lives in the dongle's RAM, so it covers only the time since the dongle was last plugged
in, reset or switched to the other protocol. A noise map takes the same noise survey as NuPhy
pairing, whose readings fit between the keyboard's packets, so typing goes on meanwhile. Each
minute of history also records the noise on the home channel, the one the dongle listens on, and
each gap or loss event records the noise on the link's channel. Both are read between keyboard
packets. A NuPhy keyboard's home channel is the first of its three. In Unifying mode the minute's
noise is recorded only while a device is stored, because a dongle with none has no home channel. A
Unifying device's silence is logged but not counted as a link loss, because an idle MX Keys sleeps
after a few minutes. Each time a Unifying keyboard connects or wakes, an event records how many keys
the dongle diverted over HID++, or what stopped it. An event records how a Unifying mouse's wheel
was set, by the dongle or by another program such as Solaar, whenever that changes.

## Pairing and channels

- `pair` opens pairing for 30 seconds, or 60 [under Bluetooth](#bluetooth-mode), and the live view
  and `status` show the seconds left. A device that starts pairing keeps it open until it pairs or
  fails, and a failed attempt closes pairing. A connected NuPhy keyboard keeps `pair` from hearing
  another one, so switch it off first; the new one replaces it. A Unifying dongle that stores six
  devices refuses `pair`, for a device paired again too, until one is forgotten. A device paired again
  replaces its old entry once it connects. In NuPhy and Unifying mode a dongle with nothing paired
  in that mode also opens pairing by itself, for the same 30 seconds, each time it starts.
- `move <channel>` moves the link to one of its channels, until the dongle moves it again
  or restarts.
- `protocol` shows the protocol the dongle runs; `protocol nuphy`, `unifying` or `bluetooth`
  switches it, and the tool waits for the dongle to come back in the new one. A new dongle runs
  Bluetooth. Each protocol keeps its own pairing, so switching back needs no new pairing.

### Forced channels

`channels <a> <b> <c>` makes every NuPhy pairing offer those three channels instead of the ones the
noise survey picks, and `channels auto` returns to the survey. The dongle keeps them in flash. A
Unifying device's channels are fixed by its firmware, so the command exists only in NuPhy mode.

## Devices

The dongle holds one device under NuPhy, the keyboard, up to six under Unifying, each a stored
keyboard or mouse, and up to four under Bluetooth, each a keyboard or a mouse. `status` and the live
view show each device paired or connected, each with its own name, signal and counters, and
`status` also its last packet; the channel, noise, USB and the other link-wide counters are shared.
The live view shows the shared state in one dongle box, and below it a keyboard's box and chart
beside a mouse's, each showing the device of its kind used last. `k` steps the keyboard's box to
the next keyboard, connected ones first, then those not connected, and `m` does the same for mice; a
box stepped away from the device used last stays on its device until its key wraps back. With more
than one device of a kind, its box's title gives the key and the device's place among them, as
`k keyboard 1 of 2`, the first being the one used last. A terminal too narrow for both shows one,
with the other's key and device at the end of its title, and `k` or `m` brings up its kind's box
before stepping it. Event lines name the device they are about.

Each connected device's latency is the delay from a report's arrival at the dongle to the PC
fetching it over USB, as its average and maximum since the last `clear`, or "no report yet" before
the first one. `history` and the live view's `latency` strip give each minute's longest delay,
rounded up to a tenth of a millisecond, `-` for a minute with no report and "over 6.5 s" (or
`>6.5 s` in the live view) past the most a minute holds. Either figure leaves out the time on air
and in the Bluetooth controller, which the dongle cannot see, so normal readings look the same
across NuPhy, Unifying and Bluetooth: around 1 ms on average (from the PC's 1 ms USB poll) and
2 to 3 ms at a minute's peak when back-to-back reports wait for consecutive USB polls. Peaks well
above a few milliseconds point to USB retries or a stall rather than normal polling. Reports the
dongle makes up itself, such as the release when a device drops out, are not counted.

A connected Bluetooth device's `params` are its connection interval, peripheral latency, supervision
timeout and radio PHY as the link runs them, and `asked` the interval range, latency and timeout of
the device's last connection parameter request on this connection, or "nothing". The dongle grants
the shortest interval a device asks for, so the two differ where a device asked for a range. The
live view shows the interval and PHY on each device's `link` row.

The dongle keeps a Bluetooth device's history with its connection, so `history <n>` reads it
only while the device is connected. A device connects back into the place it last held, and one
that takes over another's place shows that device's earlier minutes as its own. A Unifying
device keeps its place, so `history <n>` reads its history while it sleeps too.

`devices` lists the paired devices with their kind, marking the keyboard and mouse used last as
`used last` and the other connected ones as `connected`, and `forget <n>` removes the one at that
place in the list. The protocol the dongle runs comes first, marked `in use`. The devices paired in
the other protocols follow without numbers, since `forget` takes only a device of the running one,
and each works again once the dongle switches to its protocol. In the live view `d` shows the
running protocol's list in place of the chart, and a device's number asks to forget it. A NuPhy
dongle that forgets its keyboard stops taking its keys.

## Bluetooth mode

The devices hop across all channels, so the dongle has no channel, gaps or moves to show, and
refuses `noise`, `moves`, `move` and `channels`. Its noise is read across the data channels the
devices hop over, leaving out the three advertising channels, where nearby devices advertise all the
time. Each device's signal is its connection's, read from the radio once a second while it is
connected. The events record each device's connects, disconnects with their reason, pairings and
refused pairings, each device forgotten, on request or for a report map it cannot use, a device that
lost its pairing, which has to be forgotten and paired again, and how a Logitech mouse's wheel was
set, by the dongle or by another program such as Solaar.

Every connected device's key presses, clicks and movements reach the PC, and the keys and buttons
held on any of them stay held together.

- `pair` opens pairing for 60 seconds and lists the new devices in pairing mode, in the order it
  hears them, each with its kind, a Bolt mark and its signal; typing a device's number pairs that
  device only. A device heard alone for 5 seconds pairs without a number, with the seconds left
  shown, so a keyboard paired again can pair while it cannot type. It then prints the passkey if the
  device asks for one, and once pairing closes says whether the device paired. A Logi Bolt mouse
  takes its passkey as ten left and right clicks, which `pair` prints in their place, then counts
  the clicks made. Running `pair` again after a failed attempt gives a new passkey. In the live view
  `a` opens pairing, the pairing box lists the devices and a number picks one or counts down to the
  one heard alone, the footer shows the passkey once the device waits for it, and for a Bolt mouse
  the pairing box dims the clicks made and highlights the next. Opening pairing keeps the connected devices, and a device that pairs with four connected
  takes the place of the one used longest ago, never the keyboard or mouse used last.
- `devices` lists the stored keyboards and mice, the most recently connected first. The dongle
  stores up to eight, and a full list refuses a new pairing, a device paired again included, until
  one is forgotten. A device paired again under a new address replaces its old entry once it
  connects.
- `devices` and the live view's list give each stored device's pairing, and `status` and the live
  view's device box the connected one's: secure for LE Secure Connections or legacy, and whether a
  passkey was typed. [Bluetooth security](bluetooth.md#security) says what each way protects
  against and how the live view colors it. A Logi Bolt mouse paired with its clicked passkey has
  Bolt after its name. While another protocol runs, the security of a device paired by firmware
  0.18.0 or earlier is unknown until the dongle has run Bluetooth once more.

Event lines name a stored device and give a forgotten one's address.

## Firmware and reset

The board list shows every board plugged in, with what each runs and what it needs. A board in its bootloader, or a new one still running its factory program, is set up from its
screen with `enter`; for a dongle running an older version, `u` in the live view installs the
update. The tool carries the firmware and the bootloader for every supported board and downloads
none. The firmware has a version of its own, which can be older than the tool's.

- `flash` writes that firmware to a running dongle, a board in its bootloader, or a new board still
  running its factory program, restarting it into the bootloader as needed. `flash <file.uf2>`
  writes a file instead, such as an image built from source. Before it restarts anything, it refuses
  firmware built for a board with another bootloader and asks with the version the board runs and
  the one it would get. [Boards](boards.md) says how to reach the bootloader of a board it does not
  find.
- `flash --board <board>` names the board where its bootloader cannot: `promicro_nrf52840`,
  `super52840` or `holyiot_nrf52840_usb`.
- `flash --bootloader` installs [SpareDongle's bootloader](boards.md#the-bootloader) before the
  firmware, over the same USB link. The firmware is written again after it, and the stored devices
  and settings stay.
- `board` prints the name of the plugged-in board, and `boards` each board's serial and name, with
  the firmware version it runs. For a board in a stock Adafruit bootloader they print both boards it
  may be, split by a comma, and `boards` prints `no-access` for a dongle the tool may not open, as
  on Linux without the [udev rule](#access-on-linux).
- `bootloader` restarts the dongle into its bootloader, which shows its UF2 drive, and `reboot`
  restarts its firmware. `flash` restarts it with no drive, as the upload goes over the serial port;
  the drive still shows from firmware 0.15.0 and earlier, and after a bootloader update.
- `clear` zeroes the counters, history and events.
- `reset` erases every device, Bluetooth bond and setting the dongle stores, its protocol included,
  and reboots it as a new dongle.
