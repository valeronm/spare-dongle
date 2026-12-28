# SpareDongle

An open USB receiver for wireless keyboards and mice, for when the original receiver is lost or not
good enough. You put it on a ready-made board that costs from about €5, with no soldering, and your
keyboard and mouse keep their own firmware.

- It works with Bluetooth LE, Logitech Unifying and NuPhy 2.4G devices, one kind at a time.
- In Bluetooth mode it holds up to four keyboards and mice from different makers at once, works in
  boot menus, and moves to another PC with its pairings.
- In NuPhy and Unifying mode it moves the link away from Wi-Fi noise, and it loses no valid report
  of a NuPhy keyboard, where NuPhy's own dongle drops some.

<p align="center">
  <img src="docs/images/app.png" width="290" alt="The desktop app with a connected keyboard and mouse, each with its signal and battery">
  <img src="docs/images/live-view.png" width="494" alt="The terminal tool's live view in Bluetooth mode, with a keyboard and a mouse connected">
</p>

A desktop app for Linux and Windows sets the dongle up and pairs your devices. On macOS a
[terminal tool](#the-terminal-tool) does the same, and on every system it shows how well each link
works.

- [Does it work with my device?](#does-it-work-with-my-device)
- [Get started](#get-started)
- [Using the dongle](#using-the-dongle)
- [The terminal tool](#the-terminal-tool)
- [Firmware updates](#firmware-updates)
- [Building and contributing](#building-and-contributing)

## Does it work with my device?

| Your keyboard or mouse | Works? | Good to know | Wireless security |
|---|---|---|---|
| **Bluetooth**, any brand | ✅ up to 8 paired, 4 connected at once | Needs Bluetooth LE, which most current devices use | 🟡 [depends on the device](docs/bluetooth.md#security) |
| **Logitech Unifying** (orange star logo) | ✅ up to 6 paired, all connected at once | The power and sleep keys don't work | 🔴 [weak](docs/unifying.md#security) |
| **Logi Bolt** (lightning bolt logo) | ✅ mice<br>❔ keyboards not tried | Pairs in the dongle's Bluetooth mode and shares its limits | 🟢 [strong](docs/bolt.md#security) |
| **NuPhy 2.4G**, QMK/VIA models such as the Air75 V2 | ✅ 1 keyboard | NuPhyIO models don't work over 2.4G; their Bluetooth was not tried | ❌ [none](docs/nuphy.md#security) |
| **Any other brand's 2.4G receiver** | ❌ | If the device also has Bluetooth LE, use that | |

The dongle runs one kind at a time, Bluetooth with Logi Bolt, Unifying or NuPhy, and you can switch
between them whenever you like.

The NuPhy Air75 V2 and Logitech's MX Keys, MX Master 3S and M720 were tested; others of the same kind
should work too. The pages on [Bluetooth](docs/bluetooth.md), [Unifying](docs/unifying.md),
[Logi Bolt](docs/bolt.md) and [NuPhy](docs/nuphy.md) compare the dongle with the original receiver in
detail, radio delay included.

The dongle is a standard USB keyboard and mouse, so the PC needs no driver; it has been used on
Linux, macOS and Windows.

## Get started

### 1. Get a board

<p align="center">
  <img src="desktop/data/pro-micro.png" width="130" alt="The Pro Micro nRF52840, a long board with pins along both sides">
  &emsp;&emsp;
  <img src="desktop/data/super52840.png" width="130" alt="The Super52840, a short board with a reset button beside its USB port">
  &emsp;&emsp;
  <img src="desktop/data/holyiot.png" width="130" alt="The HOLYIOT dongle, a white stick with a full-size USB plug">
</p>
<p align="center">
  Pro Micro, Super52840 and HOLYIOT, at the same scale
</p>

- A [Pro Micro nRF52840](https://aliexpress.com/item/1005007010555229.html), about €5, also sold
  as SuperMini or as a nice!nano clone. It needs a USB-C cable to the PC and fits the
  [printed case](enclosure/README.md).
- A [Super52840](https://aliexpress.com/item/1005013592880967.html), about €5, a small board in
  the Seeed XIAO's format, also on a USB-C cable.
- A [HOLYIOT nRF52840 USB dongle](https://aliexpress.com/item/1005004764864987.html), about €11,
  which plugs straight into a USB-A port and is about the size of NuPhy's own dongle.

[docs/boards.md](docs/boards.md) compares the three.

### 2. Install the app or the tool

**The app, on Linux:** it runs on x86_64 with GTK 4.14 and libadwaita 1.5 or later, as in Ubuntu
24.04.

```
curl -fsSL https://raw.githubusercontent.com/valeronm/spare-dongle/main/tools/get.sh | sh -s app
```

The installer adds SpareDongle to the applications menu and opens it. When GTK or libadwaita is
missing, it prints the command that installs them.

**The app, on Windows 11:** download `spare-dongle-app-<version>-x86_64-windows.zip` from the
[latest release](https://github.com/valeronm/spare-dongle/releases/latest), unzip the whole folder
and open `SpareDongle.exe` in it. The first time, Windows warns about an unknown publisher: press
**More info**, then **Run anyway**.

**The tool, on Apple Silicon macOS or x86_64 Linux:**

```
curl -fsSL https://raw.githubusercontent.com/valeronm/spare-dongle/main/tools/get.sh | sh
```

The installer puts `spare-dongle` into `~/.local/bin`, or into `PREFIX` when it is set, and opens
it.

**The tool, on x86_64 Windows:** download `spare-dongle-<version>-x86_64-windows.zip` from the
[latest release](https://github.com/valeronm/spare-dongle/releases/latest), unzip it and run
`spare-dongle.exe` from a terminal.

### 3. Set up the board

Plug the board in and follow the app. In the tool, open the board in the list and press `enter`.
Either one puts SpareDongle on the board, then asks which protocol your devices use. A new Pro Micro
and a new Super52840 can look the same over USB, so you may be asked which one you have.

On Linux, the system may not let programs reach a new board. The app or the tool then asks for your
password to allow it.

### 4. Pair your devices

In the app, press **Add Device**, or **+** once a device is paired, and follow the steps. In the
tool, press `a`, or run `spare-dongle pair`. Then, on the device:

- **Bluetooth:** put the keyboard or mouse in pairing mode and pick it from the list. Some keyboards
  ask for six digits, which you type on the keyboard being paired and end with `enter`. A Logi Bolt
  mouse asks for ten clicks instead.
- **Unifying:** if the device has Easy-Switch keys, first hold one until it blinks fast. Then switch
  the device off and on.
- **NuPhy:** switch the keyboard to 2.4G, keep it close to the dongle and hold Fn+4 for 3 seconds.
  The dongle holds one NuPhy keyboard, so a new one takes the place of the one before; switch the
  old one off first.

## Using the dongle

**To update it,** close the app and
[install the latest app or tool](#2-install-the-app-or-the-tool). Each carries the dongle's
firmware and offers to update a dongle with an older one. The firmware has a version of its own, which
goes up only when the firmware changes. [CHANGELOG.md](CHANGELOG.md) lists what changed and which
firmware each release carries.

**To switch the protocol,** use Connection in the app, or press `p` in the tool. The dongle restarts
into the new one. Each protocol keeps its own pairings, so switching back needs no new pairing.

**If a NuPhy keyboard's link gets worse** after the Wi-Fi around you changes, pair it again.

**The LED** shows what the dongle is doing:

| LED | Meaning |
|-----|---------|
| short flash every second | no keyboard or mouse is paired |
| fast blink | pairing is open |
| off | a device is paired, or the PC has suspended USB |
| three flashes every two seconds | the radio failed to start |

## The terminal tool

`spare-dongle` sets up, pairs and updates the dongle, as the app does, and also shows how each link
works: every device's signal over time, its latency through the dongle, losses, the dongle's events
and, in NuPhy and Unifying mode, the radio noise. It does so in a live view or one command at
a time. [docs/tool.md](docs/tool.md) describes it.

## Firmware updates

The board's bootloader accepts any image, and a diagnostic command restarts the dongle into it
over USB. Any program that can open the dongle's diagnostic interface, or anyone who plugs the
dongle into their own computer, can replace its firmware, including with one that reads the stored
Unifying link key or Bluetooth bond keys.

## Building and contributing

[docs/building.md](docs/building.md) covers building the firmware, the tool and the app from source,
the tests and releases. Each protocol's page describes its radio link beyond what the code shows:
[NuPhy](docs/nuphy.md#on-air), [Unifying](docs/unifying.md#on-air),
[Bluetooth](docs/bluetooth.md#on-air) and [Logi Bolt](docs/bolt.md#on-air).

## License and trademarks

SpareDongle is under the [MIT License](LICENSE). The firmware builds on the nRF Connect SDK and
Zephyr, which carry their own licenses. The Windows app comes with Microsoft's Windows App SDK, under
[Microsoft's terms](app-windows/data/licenses).

SpareDongle is not affiliated with or endorsed by NuPhy, Logitech, Nordic Semiconductor or the
Bluetooth SIG. Product and company names in this repository are trademarks of their owners, used
only to say what SpareDongle works with.
