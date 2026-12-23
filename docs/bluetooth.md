# Bluetooth LE

This page compares SpareDongle with the PC's own Bluetooth, then describes the link as the dongle
uses it. The Air75 V2, the MX Keys and the MX Master 3S were tested.

The dongle keeps up to four devices connected at once, keyboards and mice in any mix and from
different makers, and passes on every key press, click and movement from each as it comes. Keys and
buttons held on any of them stay held together, so Shift held on one keyboard applies to the keys
typed on another.

- [Features](#features)
- [Reliability](#reliability)
- [Security](#security)
- [On air](#on-air)

In the comparison tables, 🟢 marks a row where SpareDongle does better, ⚪ one where neither is better
for a regular user, 🔴 one where the PC's Bluetooth does better, and no mark one where the other side
was not checked.

## Features

| | PC's Bluetooth | SpareDongle |  |
|---|---|---|---|
| **Devices** | | | |
| Keyboards | yes | yes | ⚪ |
| Mice | yes | yes | ⚪ |
| Devices paired | as many as the PC pairs | up to eight | ⚪ |
| Devices connected at once | as many as the PC pairs | up to four | ⚪ |
| Mouse wheel | high resolution with Logitech Options or Linux's HID++ driver[^hidpp-driver] | high resolution on Logitech mice | ⚪ |
| **Keys** | | | |
| Keyboard keys (6KRO) | yes | yes | ⚪ |
| More than six held keys | yes | yes | ⚪ |
| Media keys | yes | yes | ⚪ |
| Power and sleep keys | yes | yes | ⚪ |
| Vendor-specific keys | with the maker's software | on Logitech devices with a patched Solaar, besides the brightness keys; other makers' are dropped | 🔴 |
| **Back to the keyboard** | | | |
| Lock LEDs | yes | yes | ⚪ |
| Wakes a suspended PC | on any key or mouse movement | the same | ⚪ |
| Tells the keyboard the PC suspended | on Linux | yes | ⚪ |
| **Pairing** | | | |
| Pairing opens | in the PC's settings | on request from the tool or a patched Solaar | ⚪ |
| Forgets a device | in the PC's settings | yes, with the tool or a patched Solaar | ⚪ |
| **Use** | | | |
| Boot menus | no | yes | 🟢 |
| Moves to another PC with the dongle | no: a pairing per PC | yes | 🟢 |
| Longest radio delay, on a clean channel | 7.5 ms with an MX Master 3S, 22.5 ms with an MX Keys[^pc-interval] | 7.5 ms with an MX Master 3S, 20 ms with an MX Keys | ⚪ |
| **Shown by the tool** | | | |
| Name | in the PC's settings | yes | ⚪ |
| Battery | in the PC's settings | yes, with charging on Logitech devices ([Reports](#reports)) | ⚪ |
| Signal | in the PC's settings | yes | ⚪ |
| Signal history | no | per minute | 🟢 |
| Noise history | no | per minute, across the data channels | 🟢 |
| Noise on the link's channels | no | no: the devices hop across every channel | ⚪ |
| Noise map | no | no | ⚪ |
| Latency | no | per minute | 🟢 |
| Events | no | connects, disconnects, pairings and refused pairings | 🟢 |
| **[Logitech HID++](unifying.md#hid)** | | | |
| HID++ used by the dongle | no: left to software on the PC | brightness keys, battery and wheel resolution ([Reports](#reports)) | 🟢 |
| HID++ passed to Logitech Options and Solaar | yes | to Solaar patched to know the dongle; Logitech Options not tried | 🔴 |
| **Bluetooth only** | | | |
| PCs without Bluetooth | no | yes | 🟢 |
| Logi Bolt mice pair with a passkey | no | yes, entered as clicks ([Logi Bolt](bolt.md#security)) | 🟢 |

The PC's USB poll adds about 1 ms to the dongle's radio delay.

A report map the dongle cannot parse refuses the device, and so does a keyboard's map with no
keyboard in it or a mouse's map with no relative pointer, such as a tablet's.

The dongle switches a Logitech mouse's vertical wheel to high resolution when the PC turns on the
dongle's high-resolution wheel, and the thumb wheel stays in notches.

Solaar needs a patch to know the dongle; no patch is published yet, and it was tried locally on
Solaar 1.1.20. So patched, it shows the dongle in Bluetooth mode as a Logi Bolt receiver:

- It lists up to six paired Logitech devices, connected or not, and no other makers' devices. A
  device paired with firmware 0.7.0 or earlier appears after its next connection.
- It configures the connected ones; DPI and scroll resolution were checked.
- It unpairs a device, which the dongle forgets as `spare-dongle forget` does.
- It pairs the first named device in pairing mode the dongle hears, and shows its passkey; a typed
  passkey was checked. A device that does not speak HID++ pairs, but Solaar shows the pairing as
  failed and does not list it.

The dongle still sets a mouse's wheel and diverts a keyboard's brightness keys at each connect.
Solaar cannot change what the brightness keys send: their setting in Solaar has no effect, and they
keep changing the screen brightness. A wheel resolution Solaar sets overrides the PC's
high-resolution switch, and scrolling speed stays right. A reconnect ends the override only if the
setting is set to be ignored in Solaar: otherwise Solaar sets its saved resolution again at every
connect, for as long as it runs. In NuPhy mode a patched Solaar shows an empty receiver, and
Unifying mode is on [its own page](unifying.md#features). Without the patch, Solaar shows the
dongle, in every mode, as an unrecognized device, "Unknown device 4E44", with nothing to configure.
The patched Solaar was tried on Linux only.

When the PC sleeps the dongle drops every link, and the Air75 V2 turns its lights off. A device
that reconnects while the PC sleeps, as the Air75 V2 does within seconds, wakes it only with a key
press or mouse movement. Whether input wakes the PC depends on its Bluetooth settings for its own
Bluetooth and on its USB settings for the dongle. Over the PC's own Bluetooth, Logitech Options,
Solaar or Linux's HID++ driver[^hidpp-driver] speaks HID++.

## Reliability

The dongle connects to stored devices as it hears them, up to four at a time, and a stored device
heard with four connected waits until one goes. A device switched on usually reconnects within a
second or two, but a connect the device never joins can keep it away for up to a couple of minutes,
which the Mi Silent Mouse does often. After the dongle restarts, the stored devices, up to the four
most recently connected, show as not connected until they return, and the MX Keys can come back only
at its next key press, which reaches the PC a second or two late. Pairing a new device with four
connected drops the device used longest ago, never the keyboard or mouse used last.

A patched Solaar learns that a device connected as soon as the dongle has it ready. Its first read
then takes about 3 s for the MX Master 3S and about 7 s for the MX Keys, and about 1.5 s for the MX
Keys when it reconnects later. Mouse input was unaffected while Solaar read the devices.

## Security

A Bluetooth link is as secure as the way its device paired, and the device decides that way. The
dongle accepts all four, as the PC's Bluetooth does, so the table compares the ways rather than the
two hosts; its marks are the colors the [tool](tool.md#bluetooth-mode) shows for each way. Every way
encrypts the link, and whoever holds the link's key can read its keys and type keys of their own as
the device.

| Pairing | Who can read and type as the device | Tool shows |
|---|---|---|
| LE Secure Connections, passkey | no one | 🟢 secure, passkey |
| LE Secure Connections, no passkey | one who stood in the middle of the pairing | 🟡 secure, no passkey |
| Legacy, passkey | one who recorded the pairing, by trying every passkey[^crackle] | 🔴 legacy, passkey |
| Legacy, no passkey | one who recorded the pairing[^crackle] | 🔴 legacy, no passkey |

Each attack needs someone in radio range during the pairing itself, and a recorded legacy pairing
also opens the traffic recorded before the key was found. Later, an attacker can only make the
link drop by jamming the radio, whatever the way, and the device reconnects once the jamming stops,
at the latest when it is next used.

Outside pairing, only a stored device connects. Pairing opens only from the tool and pairs only the
device picked from the list of those heard, or the only one heard for 5 seconds, so a device nearby
cannot slip in while another is listed. A device that is alone in pairing mode while pairing is
open, or that spoofs the picked one's name and address, can. The dongle offers every picked device a
passkey, which a device that asks for one has to type, and offers each passkey to one attempt only,
since a failed attempt can reveal it. A keyboard that cannot take a passkey pairs without one. Each
pairing shows in the events and in `spare-dongle devices`.

The MX Master 3S, a Logi Bolt mouse, pairs with LE Secure Connections and a passkey of ten clicks,
one of only 1024 ([Logi Bolt](bolt.md#security)). The Air75 V2 pairs legacy with no passkey step,
and the MX Keys legacy with the passkey typed. Pairing again does not change a device's way.

Any program running as the user can change a connected Logitech device's settings through the
dongle, including what its keys send, as it can through a Logitech receiver.

| | PC's Bluetooth | SpareDongle |  |
|---|---|---|---|
| Firmware | the adapter maker's, updated with the PC's system | any image, see [Firmware updates](../README.md#firmware-updates) | 🔴 |

Firmware written to the dongle can read the bond keys it keeps in flash.

## On air

The dongle is the Bluetooth LE central and each device a peripheral. As a HID over GATT host it
reads each device's report map at every connection and translates a keyboard's keyboard, media and
system reports and a mouse's pointer reports into the dongle's own USB reports. It holds each device
in one of four slots, and a device returns to the slot it last held so its signal and history stay
together. Each USB report holds what every device holds together: the keys and buttons held on any
of them, the movement of each mouse added up, and of the media and system keys, one at a time, the
one pressed last, or once it is let go one still held on another device. A device that disconnects
releases only what it held. Each device sends on its BLE connection interval (up to 7.5 ms on a
7.5 ms link, or up to 20 ms on a 20 ms keyboard such as the MX Keys); peripheral latency lets a
device skip only idle events, not input.

Scanning, connecting, pairing and the GATT reads are in `src/ble.c`, the choice of device, the
device of each kind used last and the pairing policy in `src/btpolicy.c`, the report-map parse in
`hidmap/src/lib.rs`, the forwarding and HID++ in `src/bluetooth_main.c` and `src/hidpp.c`, and the
combining of the devices' held keys and buttons in `src/reports.c`.

### Scanning and connecting

What the code does not show:

- While a stored device is not connected, a slot is free and pairing is closed, the dongle runs an
  auto-connect over the controller's Filter Accept List all the time (60 ms of every 60), so the
  controller answers a matching advert without a scan-to-connect handoff; while pairing is open it
  scans actively for 30 ms of every 60. A scan of 11.25 ms every 1.28 s took tens of seconds to hear
  the Air75 V2, which advertises about every 650 ms; the continuous auto-connect cost a moving mouse
  no reports it could measure.
- The MX Keys reconnects to its bonded host with a short burst of directed adverts only, which
  Zephyr's host drops during a scan unless the central scans under its identity address; the
  auto-connect answers that burst at once. The Air75 V2 reconnects with undirected adverts carrying
  the HID service.
- Between one connect in six and one in two to the Air75 V2 or the Mi Silent Mouse fails with
  reason `0x3e`: the dongle runs the first six connection events and hears nothing in any of them,
  at a 7.5 ms and a 30 ms connection interval alike and with fresh batteries in the mouse. Sometimes
  the device advertises again at once, and at other times it stays silent for 5 to 100 seconds, and
  the Mi Silent Mouse also falls silent that long after being switched off and on.
- After the dongle connects at 7.5 ms, the MX Keys asks for 20 to 25 ms with peripheral latency 20
  and the MX Master 3S for 7.5 to 11.25 ms with latency 44. The dongle grants the shortest of each.
  The Air75 V2 and the Mi Silent Mouse ask for nothing and stay at 7.5 ms; moved to 15 ms, the Air75
  V2 asks for 7.5 ms with latency 6 within five seconds. With the controller's default 7.5 ms
  connection event, two links at 7.5 ms took turns and a mouse sent half its reports, and with
  2.5 ms three of them filled the interval and one of them ran one event in two or three, sending
  its reports in bursts. `prj.conf` caps the event at 1.25 ms, which fits four, but an event that
  short carries one report when another link's event follows it: placed so, the Mi Silent Mouse
  sent fewer reports than it made and fell about 100 ms behind. Which link loses out changes with
  every reconnect.
- A key pressed on the MX Keys while it is disconnected is sent once the dongle has subscribed,
  late by the connection setup.
- When the PC suspends, the dongle drops every link with reason `0x15`, as Linux does with its own
  Bluetooth. The Air75 V2's radio module ignores the HID Control Point's suspend, so losing its
  link is the only notice of a suspend it acts on.
- After its link is dropped the Air75 V2 advertises for over 13 minutes, through a suspend and
  whether or not anyone types on it, with gaps of up to 4 s between the adverts a continuous scan
  heard. Once reconnected it stays silent until a key is pressed. An advert cannot tell a keyboard
  in use from one looking for its host, so the dongle keeps every link and passes on the input of
  each.

### Pairing

What the code does not show:

- Zephyr refuses security level 3 for a legacy pairing with a passkey, so a security level cannot
  demand the passkey step.
- Every device tried takes a new address at every pairing and keeps at least four of its six
  address bytes: the MX Keys and the MX Master 3S count up their low bytes, the Air75 V2 changes its
  lowest byte and the Mi Silent Mouse its second highest. A device of another make that changes
  more stays listed twice, its old entry left to forget.
- Zephyr keeps the pairing method in the bond's keys, so it reads the same after a reboot and for a
  device that is not connected.
- The MX Keys sends no keypress notifications for typed digits, so the tool shows no progress while
  a passkey is typed.

### Reports

What the code does not show:

- The MX Keys's keyboard report is 7 bytes, the modifiers and six keys with no reserved byte, and
  its consumer report carries two 16-bit usages. Its report map also declares a mouse.
- The MX Master 3S sends every button, its motion and both wheels in report 2, and HID++ both ways
  in report 17 on a vendor page.
- The MX Master 3S's vertical wheel reports notches until high resolution is switched on over HID++
  feature `0x2121`, which reports 15 steps per notch.
- The MX Master 3S's Battery Service carries only the level; its charging state comes over HID++.

### Solaar

The dongle answers HID++ on a USB interface of its own as a Logi Bolt receiver does, and relays a
request for a listed device to that device's link and its replies and events back.

The interface is in `src/usb.c`, the receiver's queries and the relaying in `src/receiver.c`, the
device numbers in `src/rcvtable.c`, the turns of the dongle's requests and Solaar's in
`src/hidchan.c`, the link side in `src/bluetooth_main.c`, and the product and unit IDs, the
following of a wheel mode, the undivert of the brightness keys answered in the device's place and
the filtering of their held-controls events in `src/hidpp.c`.

What the code does not show:

- Solaar knows a receiver by its USB ID alone, so it needs a table entry for the dongle's, of the
  Bolt kind with unpairing on and six devices: Solaar's Bolt receiver takes the number from the
  entry. It takes any other HID++ interface for one directly attached device, which cannot list
  paired devices that are away. All of this is read from Solaar 1.1.20's source.
- Solaar signs its requests with software ID `0x0B`, apart from the dongle's own.
- Solaar's listener has to take the unpaired notice before Solaar reads the unpair's
  acknowledgment, which the dongle sends right after it; on the board it did, with under a
  millisecond to spare.
- A device keeps only the later of two HID++ requests it is sent at once, so the dongle sends a
  device one at a time, its own and Solaar's taking turns.
- A Bluetooth device takes long HID++ reports only, so the dongle pads a short request to a long
  one.
- Solaar sends a few hundred requests to read one device.
- With the brightness keys set to Regular in Solaar they went dead, and set to Diverted each press
  gave both the dongle's and Solaar's brightness events, and a lagging Solaar added a wrong step.
  Solaar sets its saved diverts at connect in one batch and stops at the first error.

[^pc-interval]: Read with `btmon` on one Linux PC with an Intel adapter. The PC and the device agree on
    the connection interval, so another system or adapter may settle on a different one.
[^hidpp-driver]: Linux [`hid-logitech-hidpp.c`](https://github.com/torvalds/linux/blob/master/drivers/hid/hid-logitech-hidpp.c):
    reports a HID++ device's battery level and charging state, and turns on a Logitech mouse's
    high-resolution wheel.
[^crackle]: Mike Ryan, [crackle](https://github.com/mikeryan/crackle): recovers the key of a recorded
    LE legacy pairing, by brute force when a passkey was used.
