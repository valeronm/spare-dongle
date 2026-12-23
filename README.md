# SpareDongle

An open USB receiver for wireless keyboards and mice, for when the original receiver is lost or not
good enough, running on a
[Pro Micro nRF52840, a SuperMini nRF52840 or a HOLYIOT nRF52840 USB dongle](#hardware). It
supports NuPhy 2.4G on NuPhy's QMK keyboards and Logitech Unifying and Bluetooth LE keyboards and
mice, one at a time; [Protocols](#protocols) lists what each supports and how it compares.
The keyboard keeps its own firmware.

Compared with NuPhy's own dongle it drops no valid keyboard report, and in NuPhy and Unifying
mode it moves the link away from Wi-Fi noise. In Bluetooth mode it holds a keyboard and a mouse
from different makers, such as the Air75 V2 with the MX Master 3S, where each maker's receiver
takes only its own devices. Compared with the PC's Bluetooth it works in boot menus and moves to
another PC with the dongle. A [desktop app](#installing-the-app) for Linux sets it up and pairs
devices, and a terminal tool also shows each device's signal and losses, and in NuPhy and Unifying
mode the radio noise.

<p align="center">
  <img src="docs/images/live-view.png" width="640" alt="The live view in Bluetooth mode, with two keyboards and two mice connected">
</p>

The `spare-dongle` live view, here in Bluetooth mode with two keyboards and two mice connected,
showing the MX Keys and the MX Master 3S used last: each device's signal over time, its latency
through the dongle, and the dongle's events.

## Protocols

| Protocol | Support | Security | On-air latency |
|---|---|---|---|
| NuPhy 2.4G, QMK keyboards | [🟢 full](docs/nuphy.md) | [❌ no protection](docs/nuphy.md#security) | [under 1 ms](docs/nuphy.md#on-air) (1 Mbps ESB, on demand) |
| Logi Bolt | [🟡 partial](docs/bolt.md): Bolt mice, in Bluetooth mode | [🟢 safe even during pairing](docs/bolt.md#security) | [up to 7.5 ms](docs/bolt.md#reliability) (7.5 ms BLE interval) |
| Bluetooth LE | [🟡 partial](docs/bluetooth.md): up to four devices at once | [🔴 to 🟢, by how the device paired](docs/bluetooth.md#security) | [up to 7.5–20 ms](docs/bluetooth.md#on-air), by device interval |
| Logitech Unifying | [🟡 partial](docs/unifying.md): up to six keyboards and mice at once | [🔴 weak at any time](docs/unifying.md#security) | [under 1 ms](docs/unifying.md#on-air) (2 Mbps ESB, on demand) |
| NuPhy 2.4G, NuPhyIO keyboards | 🔴 none yet | ❌ no protection | — |
| Bluetooth Classic | ❌ not supported: the nRF52840 has no Classic radio | 🔴 to 🟢, by how the device paired | — |

Support is compared with the original receiver, or for Bluetooth the PC's own. On-air latency is
the radio wait on a clean channel; the dongle adds about 1 ms for the PC's USB poll.

One firmware speaks NuPhy, Unifying and Bluetooth LE, but only one runs at a time, chosen by a
setting the dongle keeps in flash. A new dongle runs Bluetooth. `spare-dongle protocol nuphy`,
`unifying` or `bluetooth` switches it, and the dongle reboots into the new protocol. Each protocol
keeps its own pairing, so switching back needs no new pairing.

## Hardware

- A [Pro Micro nRF52840](https://aliexpress.com/item/1005007010555229.html), about €5, often sold
  as a nice!nano clone, with a USB-C cable to the PC and optionally the
  [printed case](enclosure/README.md).
- Or a SuperMini nRF52840, another nice!nano clone, whose own image shows the dongle's state on
  its RGB LED in green.
- Or a [HOLYIOT nRF52840 USB dongle](https://aliexpress.com/item/1005004764864987.html), about
  €11, which plugs straight into a USB-A port and is about the size of NuPhy's own dongle.

No soldering is needed. The Pro Micro ships with the Adafruit UF2 bootloader on SoftDevice S140 6.x,
under a factory program that [`spare-dongle flash`](#flashing-the-firmware) replaces. A nice!nano
or another clone with the same bootloader should work with the Pro Micro's image. In that
bootloader a SuperMini looks the same as a Pro Micro, so the tool asks which one a board in it is.

The HOLYIOT dongle ships with Nordic's USB DFU bootloader, which SpareDongle's fork of the Adafruit
bootloader replaces once through `spare-dongle flash`, as [docs/boards.md](docs/boards.md#holyiot)
describes. It has no button to reach the bootloader, so the bootloader keeps the board after the
firmware fails to start three times in a row.

[docs/boards.md](docs/boards.md) compares the three. Other nRF52840 boards need their own Zephyr
board target.

The dongle is a standard USB keyboard and mouse, so it needs no driver; it has been used on Linux,
macOS and Windows.

<p align="center">
  <img src="docs/images/dongle.jpg" width="400" alt="The Pro Micro nRF52840 in the printed case, with the lid beside it">
  <img src="docs/images/holyiot-dongle.jpg" width="400" alt="The HOLYIOT nRF52840 USB dongle">
</p>

## Installing the app

<p align="center">
  <img src="docs/images/app.png" width="345" alt="The desktop app with two connected devices and one that is not connected, each connected one with its signal and battery">
</p>

The desktop app sets up a new board, pairs and forgets keyboards and mice, shows each one's signal
and battery, switches the protocol and updates the dongle. It runs on x86_64 Linux with GTK 4.14 and
libadwaita 1.5 or later, as in Ubuntu 24.04. To install the latest release:

```
curl -fsSL https://raw.githubusercontent.com/valeronm/spare-dongle/main/tools/get.sh | sh -s app
```

The installer adds SpareDongle to the applications menu and opens it. When GTK or libadwaita is
missing, it prints the command that installs them. To update the app, close it and run the installer
again.

The app needs no terminal tool. On macOS and Windows, or for the dongle's diagnostics, install the
tool.

## Installing the tool

`spare-dongle` sets up and updates the dongle and reads its [diagnostics](#diagnostics). It runs on
x86_64 Linux, Apple Silicon macOS and x86_64 Windows. To install the latest release into
`~/.local/bin`, or into `PREFIX` when it is set:

```
curl -fsSL https://raw.githubusercontent.com/valeronm/spare-dongle/main/tools/get.sh | sh
```

The installer then opens the tool, which [sets up or updates](#flashing-the-firmware) each board
plugged in. Run the installer again to install the latest release.

On Windows, download `spare-dongle-<version>-x86_64-windows.zip` from the
[latest release](https://github.com/valeronm/spare-dongle/releases/latest), unzip it and run
`spare-dongle.exe` from a terminal.

On Linux, a udev rule lets the tool reach the board without root in every state. The tool offers
to install it with sudo on the screen of a board it cannot reach, `spare-dongle udev` installs it
from the command line, and a source checkout has it in `tools/udev`.

## Flashing the firmware

`spare-dongle` with no arguments lists every board plugged in, with what each runs and what it
needs. To set up a board waiting in its bootloader, or a new board still running its factory
program, open it and press `enter`: the tool installs SpareDongle's bootloader and firmware, then
asks which protocol the dongle receives. In a stock Adafruit bootloader a Pro Micro and a SuperMini
look alike, so the tool asks which one the board is first. For a dongle running an older version,
the live view shows the update; press `u` to install it.

The tool carries the firmware of its own version for every supported board and downloads none.
From the command line, `spare-dongle flash` writes the one for the plugged-in board;
`--board <board>` names the board where its bootloader cannot. `spare-dongle flash <file>` writes a
firmware file in place of the one the tool carries, such as an image built from source.

`<board>` is `promicro_nrf52840`, `supermini_nrf52840` or `holyiot_nrf52840_usb`; `spare-dongle
board` prints it for the plugged-in board, and `spare-dongle boards` for each one when several are
plugged in, with the firmware version it runs. For a board in a stock Adafruit bootloader they
print both boards it may be, split by a comma, and `boards` prints `no-access` for a dongle the tool
may not open, as on Linux without the udev rule.

`spare-dongle flash` writes firmware to a running dongle, to a board in its bootloader, or to a new
board still running its factory program, restarting it into the bootloader as needed. Before it
restarts anything, it refuses firmware built for a board with another bootloader and asks with the
version the board runs and the one it would get. A Pro Micro `spare-dongle flash` does not find
enters its bootloader when RST is shorted to GND twice quickly.

The tool also carries SpareDongle's build of the bootloader for each board, which names the board
and lets a board whose firmware keeps failing wait for a new one. `spare-dongle flash --bootloader`
installs it before the firmware, over the same USB link as a flash; the firmware is written again
after it, and the stored devices and settings stay.

Changes between releases are in [CHANGELOG.md](CHANGELOG.md).

### Firmware updates

The board's bootloader accepts any image, and a diagnostic command restarts the dongle into it
over USB. Any program that can open the dongle's diagnostic interface, or anyone who plugs the
dongle into their own computer, can replace its firmware, including with one that reads the stored
Unifying link key or Bluetooth bond keys.

## Pairing

`spare-dongle pair`, or `a` in the live view, opens pairing for 30 seconds, or 60 in Bluetooth
mode, and the live view and `spare-dongle status` show the seconds left. In NuPhy and Unifying mode
a dongle with nothing paired in that mode also opens pairing for 30 seconds each time it starts, as
when it is plugged in. A device that starts pairing keeps it open until it pairs or fails, and a
failed attempt closes pairing.

A connected NuPhy keyboard keeps `spare-dongle pair` from hearing another one, so switch it off
first.
In NuPhy mode a new keyboard replaces the one paired before; in Unifying mode it takes a free place,
and a device paired again replaces its earlier pairing.

**NuPhy:** in 2.4G mode, hold Fn+4 for 3 seconds. Keep the keyboard close, since it transmits at
low power while pairing. If the link gets worse after the Wi-Fi around you changes, pair again.

**Unifying:** switch the keyboard or mouse off and on. On a device with Easy-Switch keys, such as
the MX Keys, first hold an Easy-Switch key until it blinks fast.

**Bluetooth:** the dongle keeps up to four keyboards and mice connected at once and passes on the
input of each. Run `spare-dongle pair` and put the keyboard or mouse in Bluetooth pairing mode. The
tool lists the devices it hears in pairing mode, each keeping its number; type the number of yours,
or wait 5 seconds while it is the only one listed, as for a keyboard paired again.
If the device asks for a passkey, the tool prints six digits to type on the keyboard and press
`enter`, or for a Logi Bolt mouse ten clicks. A keyboard with no passkey step, such as the Air75 V2,
and most mice pair without one. Running `pair` again after a failed attempt gives a new passkey.
Opening pairing keeps the connected devices, and a device that pairs with four connected takes the
place of the one used longest ago, never the keyboard or mouse used last.
[docs/tool.md](docs/tool.md#bluetooth-mode) covers the stored devices.

## LED

| LED | Meaning |
|-----|---------|
| short flash every second | no keyboard or mouse is paired |
| fast blink | pairing is open |
| off | a device is paired, or the PC has suspended USB |
| three flashes every two seconds | the radio failed to start |

## Diagnostics

`spare-dongle` reads the dongle's link state and signal, counters, history, events and radio noise
over USB, in a live view or one command at a time. [docs/tool.md](docs/tool.md) describes what it
shows and every command.

## Building from source

- [mise](https://mise.jdx.dev), which installs Rust, CMake, Ninja, Python and uv at the versions in
  `mise.toml`.
- A C compiler, for the tests.
- On macOS, the Xcode command line tools and `dtc` (for example `brew install dtc`).

In the clone:

```
mise trust
mise install
mise run setup
```

`mise run setup` downloads the nRF Connect SDK release named in `mise.toml` and the Zephyr SDK it
requires, about 8 GB, into `~/ncs`, or into `NCS_ROOT` when it is set. It skips what is already in
place, so it is safe to rerun. The ESB library and the USB device stack change their APIs between
SDK releases, so other versions are untested.

On Linux, install the [udev rule](#installing-the-tool) from `tools/udev` before flashing.

```
mise run build
mise run flash [serial]
mise run install
```

`mise run build` first applies the fixes in `patches` to the SDK, those not already in it, and stops
when one no longer applies. `mise run flash` flashes the image it wrote. Both take
`--board supermini_nrf52840` or `--board holyiot_nrf52840_usb` for those boards.

`mise run install` installs the tool with every released board's firmware and the pinned bootloader
files inside it, as a release ships it, so `flash` and the board list need no file; `mise run tool`
builds the same tool into `target/release` without installing it. `mise run install-app` installs the
desktop app the same way, without a menu entry, so start it with `spare-dongle-app`; it needs the
[development packages](#development) of GTK 4 and libadwaita.

## Development

`mise run test` runs the firmware modules' tests on the host and the Rust crates' tests. It does not
need the SDKs. `mise run lint` runs rustfmt, clippy and shellcheck. CI runs both on `main` and on pull
requests.

`mise run app` builds and starts the desktop app, with the firmware inside once `mise run bundle` has
built it. `mise run test-app` and `mise run lint-app` check the app, also in CI. They need the
development packages of GTK 4 and libadwaita, on Ubuntu `libgtk-4-dev` and `libadwaita-1-dev`, and
`lint-app` also `desktop-file-utils`.

Each protocol page's On air section describes the link beyond what the code shows:
[NuPhy](docs/nuphy.md#on-air), [Unifying](docs/unifying.md#on-air),
[Bluetooth](docs/bluetooth.md#on-air) and [Logi Bolt](docs/bolt.md#on-air).

A release is built when a `v<version>` tag is pushed. Set the version in `Cargo.toml`, which
the firmware reads too, add its section to `CHANGELOG.md`, commit, and push the tag. The release
fails when the tag, the version and the changelog disagree.

## License and trademarks

SpareDongle is under the [MIT License](LICENSE). The firmware builds on the nRF Connect SDK and
Zephyr, which carry their own licenses.

SpareDongle is not affiliated with or endorsed by NuPhy, Logitech, Nordic Semiconductor or the
Bluetooth SIG. Product and company names in this repository are trademarks of their owners, used
only to say what SpareDongle works with.
