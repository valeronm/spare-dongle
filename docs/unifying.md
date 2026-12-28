# Logitech Unifying

This page compares SpareDongle with a Logitech Unifying receiver, from Logitech's public
specifications, its receiver release notes and the Unifying security research, then describes the
link on air. Only the original MX Keys and an M720 Triathlon mouse were tested. HID++ is Logitech's
protocol for configuring the receiver and its devices.

- [Features](#features)
- [Reliability](#reliability)
- [Security](#security)
- [On air](#on-air)

In the comparison tables, 🟢 marks a row where SpareDongle does better, ⚪ one where neither is better
for a regular user, 🔴 one where the Unifying receiver does better, and no mark one where the other
side was not checked.

## Features

| | Unifying receiver | SpareDongle |  |
|---|---|---|---|
| **Devices** | | | |
| Keyboards | yes | yes | ⚪ |
| Mice | yes | yes, with trackballs and touchpads | ⚪ |
| Devices paired | up to six | up to six | ⚪ |
| Devices connected at once | up to six[^unifying] | up to six | ⚪ |
| Mouse wheel | in notches until Logitech Options, Solaar or Linux's HID++ driver[^hidpp-driver] turns on high resolution | high resolution on Logitech mice | ⚪ |
| **Keys** | | | |
| Keyboard keys (6KRO) | yes | yes | ⚪ |
| More than six held keys | no: the keyboard sends six | the same | ⚪ |
| Media keys | yes | yes | ⚪ |
| Power and sleep keys | yes[^dj] | not forwarded | 🔴 |
| Vendor-specific keys | with Logitech Options or Solaar | no, besides the brightness keys it diverts | 🔴 |
| **Back to the keyboard** | | | |
| Lock LEDs | yes[^dj] | yes ([After pairing](#after-pairing)) | ⚪ |
| Wakes a suspended PC | on any key or mouse movement | the same | ⚪ |
| Tells the keyboard the PC suspended | no: the link carries no such message | the same | ⚪ |
| **Pairing** | | | |
| Pairing opens | on request from Logitech Options or Solaar | on request from the tool or a patched Solaar, and for 30 s at start with nothing paired | 🟢 |
| Forgets a device | with Logitech Options or Solaar | yes, with the tool or a patched Solaar | ⚪ |
| **Use** | | | |
| Boot menus | yes | yes | ⚪ |
| Moves to another PC with the dongle | yes | yes | ⚪ |
| Longest radio delay, on a clean channel | under 1 ms | under 1 ms | ⚪ |
| **Shown by the tool** | | | |
| Name | through HID++, with serial and type | yes, with serial and type | ⚪ |
| Battery | with Logitech Options, Solaar or Linux's HID++ driver[^hidpp-driver] | yes, with charging ([HID++](#hid)) | ⚪ |
| Signal | no | yes | 🟢 |
| Signal history | no | per minute | 🟢 |
| Noise history | no | per minute, on the channel it listens on, while a device is stored | 🟢 |
| Noise on the link's channels | no | yes | 🟢 |
| Noise map | no | yes | 🟢 |
| Latency | no | per minute | 🟢 |
| Events | no | connects, silences, refused keystrokes, channel moves, pairings and refused pairings | 🟢 |
| **[Logitech HID++](#hid)** | | | |
| HID++ used by the dongle | no: left to software on the PC | brightness keys, mouse wheel and battery ([HID++](#hid)) | 🟢 |
| HID++ passed to Logitech Options and Solaar | yes[^solaar] | to Solaar patched to know the dongle; Logitech Options not tried | 🔴 |

The PC's USB poll adds about 1 ms to the dongle's radio delay.

On the PC, Logitech Options, Solaar or Linux's HID++ driver[^hidpp-driver] speaks HID++. SpareDongle
stores up to six devices, and every one it hears works at once, the keys held on each keyboard
merged with the others' as on a USB hub, so Shift held on one keyboard applies to the keys typed on
another. A device paired again replaces its earlier pairing once it connects, so a device keeps one
pairing with the dongle even when paired from two of its Easy-Switch keys. Pairing needs a free
place, also for a device stored already. SpareDongle and the Unifying receiver both pair a
device that is switched off and on while pairing is open[^solaar-pair] ([Pairing](#pairing)).

A mouse, a trackball or a touchpad pairs as a keyboard does, and it points, clicks, scrolls and
tilts its wheel. The dongle switches its wheel to high resolution when the PC turns on the dongle's
high-resolution wheel. A button that sends keys, as the M720's gesture button does, types them. Only
the M720 was tested: a trackball and a touchpad pair on the assumption that they report as it does.
A keyboard with a built-in touchpad that pairs as a keyboard types, but its touchpad does not move
the pointer ([Security](#security)); none was tested.

In Unifying mode the dongle passes HID++ between the PC and each keyboard it hears, as in Bluetooth
mode, and what can be configured is up to the program on the PC. Solaar, once patched to know the
dongle as for [Bluetooth](bluetooth.md#features), lists the stored keyboards, shows each one online
while the dongle hears it, and reads and changes its settings; the Fn swap was checked, and a
first read of the MX Keys takes about 5 s. It also unpairs a keyboard, which the dongle forgets as
`spare-dongle forget` does, and pairs one from its pairing window with no passkey. The dongle
stores the keyboard as soon as it pairs, before Solaar asks for it, so a keyboard that pairs as
Solaar's window is closed stays stored. Solaar was not tried with a mouse in Unifying mode.

## Reliability

| | Unifying receiver | SpareDongle |  |
|---|---|---|---|
| Channel after pairing | moves after a missed keep-alive[^newlin] | moves only to a quieter channel | 🟢 |

SpareDongle keeps measuring the noise on the link's channels between packets and moves to a
clearly quieter one. Only noise strong enough to matter at the signal of the weakest device
heard counts, so devices close to the dongle rarely cause a move.

A device that goes silent or reconnects releases only what is held on it, and what the other
devices hold stays held. A held mouse button outlasts a short dropout, so a lost frame does not end
a drag, and is released once the mouse has been silent for a little over 2 s. A held key is
released sooner, because the PC repeats a key for as long as it stays held.

No public source reports how often a Unifying receiver drops reports. SpareDongle lost none of
49,832 packets from an MX Keys at close range.

## Security

The receiver comes in two hardware versions with separate firmware lines: RQR12 on the C-U0007 and
RQR24 on the C-U0008[^bastille-11]. Logitech's release notes list some fixes for only one of them.

A keyboard picks a new counter at every boot, so a receiver cannot require counters to keep rising
([After pairing](#after-pairing)). Replayed frames recorded while known keys were typed let an
attacker type any key[^mengs-2]. A link key derived from a recorded pairing reads and types
keystrokes.

SpareDongle refuses a keystroke that fails decryption or carries a counter used since the keyboard
last connected, and forgets those counters at the keyboard's connect frame, which a single forged
frame can fake. Before the keyboard's counter is known, and for 5 s after a failed decryption, it
types a key press only once the next frame confirms it. A forged media key or connect frame sent to
a stored keyboard's address releases no keys held on the other keyboards.

A mouse does not encrypt its pointer reports[^mousejack-mice], so anyone in radio range who knows
a paired mouse's address can move the pointer and click. SpareDongle accepts a pointer report only
on the address of a device that paired as a mouse, a trackball or a touchpad, so a dongle with only
keyboards paired accepts none. It types every encrypted keystroke a paired mouse sends, where the
Unifying receiver refuses some[^rqr-10].

| | Unifying receiver | SpareDongle |  |
|---|---|---|---|
| Unencrypted keystrokes (MouseJack) | refused[^mousejack-fix] | refused | ⚪ |
| Unencrypted media keys | accepted[^newlin] | accepted, any usage ([After pairing](#after-pairing)) | ⚪ |
| Unencrypted pointer reports | accepted[^mousejack-mice] | accepted on the address of a paired mouse, trackball or touchpad | ⚪ |
| Replayed keystrokes (KeyJack, CVE-2019-13053) | refused until 23 replays flush its cache[^keyjack-fix][^mengs-2] | refused until a forged connect frame | ⚪ |
| Key derived from a recorded pairing (CVE-2019-13052) | not fixed[^mengs-1][^logi-advisory] | not fixed | ⚪ |
| A new device's pair request | answered while Logitech Options or Solaar has pairing open | answered while pairing is opened from the tool or a patched Solaar, or for 30 s at start with nothing paired | 🔴 |
| Pairing while pairing is closed (forced pairing) | refused on RQR12[^forced] | refused | ⚪ |
| Keyboard keys sent by a paired mouse | some refused[^rqr-10] | typed when encrypted | 🔴 |
| Link key read over USB (CVE-2019-13055) | refused on RQR24[^rqr-10][^logi-advisory] | no command returns it | ⚪ |
| Firmware | Logitech-signed only[^mengs-2] | any image, see [Firmware updates](../README.md#firmware-updates) | 🔴 |

The keyboard sends the brightness keys SpareDongle diverts unencrypted, so anyone in radio range
can change the screen brightness, as with the media keys.

## On air

A device and the receiver talk over Nordic Enhanced ShockBurst (ESB) at 2 Mbps, as on the
[NuPhy link](nuphy.md#on-air), sending on demand with no polling interval (under 1 ms on air for a
clean frame). The original MX Keys has wireless product ID (WPID) `408A` and the M720 Triathlon
`405E`.

Each stored place is a device of its own, and the dongle keeps its link, silence, LEDs, HID++
channel and battery apart from the other places', in `src/unifying.c`. The dongle's own frames, LED
and HID++, ride on the ACK payloads of each keyboard's pipe, at most one waiting per pipe. ESB hands
a queued payload to the next frame on that pipe and drops it at the one after, so the dongle counts
a frame as taken once two frames have arrived on the pipe since it was queued. While a keyboard
pairs, the pairing replies share the radio's queue, and the other keyboards' frames wait until it
ends.

### Radio settings

The ESB configuration is in `unifying_radio()` in `src/unifying_main.c`. The pairing address is in
`src/unifying_pairing.h` and the channels a paired keyboard searches are in `wire/src/lib.rs`. What
the code does not show:

- Nordic's ESB matches a Unifying address only with its first four bytes reversed as the base and
  the fifth as the prefix. Neither the address written forward nor all five bytes reversed matched
  the MX Keys.
- A receiver hands each device its own last address octet; `unifying_place_octet()` in
  `src/unifying_pairing.c` holds the ones SpareDongle uses, which are its own choice.
- A receiver moved off the pairing channels, to 38, 50 or 68, was never found again.
- Devices also search channel 32, which the dongle never uses. The M720 sent each frame there three
  to six times to either of two boards, which made the pointer jerk, though the dongle measured the
  channel as quiet and received nearly every copy intact. On the other channels it sent almost every
  frame once. An MX Keys, checked on one board, sent about 1.3 copies of each frame there and as many
  new frames as on channel 5. The cause is unknown.

### Pairing

Frame layouts, the checksum and the key derivation are in `src/unifying_pairing.c`.

1. The keyboard sends Request 1 on the pairing address. The receiver answers with Response 1, which
   gives the keyboard its new address and the receiver's WPID.
2. The keyboard sends Request 2 on its new address, carrying its nonce and serial. The receiver
   answers with its own nonce. Both sides then derive the link key.
3. The keyboard sends Request 3 with its name. The receiver answers with the final response.
4. The keyboard sends a completion frame, which gets no reply.

What the code does not show:

- The MX Keys sends Request 1 only at power-on, with a genuine receiver too. Holding an Easy-Switch
  key until it blinks fast makes it advertise over Bluetooth LE on that slot; the Unifying request
  goes out once the keyboard is then switched off and on.
- An MX Keys key put into pairing by a long press sends a new random address in bytes 3 to 7 of
  Request 1 each time, so the receiver cannot tell a re-pairing from a new device by it. The serial
  in Request 2 stays the same, for every Easy-Switch key too.
- The filler bytes in the responses are values the MX Keys accepted.

### After pairing

- At every connect, the keyboard first sends two frames to the receiver's own address (device octet
  `0x00`) and moves to the address its place was given only once they are ACKed.
- The keyboard sets its own keep-alive timeout; the receiver need not send one.
- The keystroke counter rises by one per frame, starts from a new value after a new pairing, and
  survives a receiver restart.
- Media keys arrive unencrypted, one HID consumer usage per frame; a release carries usage 0. Byte 6
  of the frame is `0x34` while Fn is held.
- The keyboard lights its Caps Lock LED from an LED frame with marker `0x0e`, and ignores the same
  frame with marker `0x4e`.
- In its default Windows mode, the MX Keys's top row sends Windows shortcuts and media usages, and
  F1 to F12 with Fn. Its lock key sends Super+L, and it has no power or sleep key.
- In macOS mode (Fn+O held, Fn+P back to Windows), F1 and F2 send the brightness usages `0x70` and
  `0x6f`, F3 to F5 and the lock key send macOS shortcuts, and Alt and Super swap places. The key
  labeled Clear in macOS mode sends Num Lock `0x53` in both modes.
- Fn and the keyboard's own backlight changes arrive as unencrypted HID++ notifications (type
  `0x51`) that carry no key: Fn as feature index `0x08` with value `0x0034` while held and 0 on
  release, the backlight as feature index `0x0b` with its new level.
- In Windows mode, F1 and F2 (screen brightness without Fn) send no frame of any type until the
  receiver diverts them over HID++, as Solaar does on a genuine receiver[^solaar-1374].

### Pointing devices

The pointer report's layout is in `unifying_pointer_report()` in `src/unifying.c`, and the device
types that pair and point are in `src/unifying_pairing.c`. What the code does not show:

- The M720 pairs through the same requests as the MX Keys, with device type `0x02` in Request 1.
- A pointer report is not encrypted. The M720 sends its back button as bit `0x08` and its forward
  button as `0x10`, and a wheel tilt as a horizontal step.
- The M720's wheel reports notches until high resolution is switched on over HID++ feature `0x2121`,
  which reports 8 steps per notch; the finer steps arrive in the same byte of the pointer report.
- Turning its wheel does not wake a sleeping M720; moving it does.
- The M720's gesture button sends no pointer report: it types Ctrl+Alt+Tab as encrypted keystrokes
  with the same key and counter as a keyboard's.
- The M720 shortens its keep-alive to 8 ms while it moves, then lengthens it to 88 ms and to 1.1 s
  as it rests. The dongle releases a held key after twice the keep-alive, which is too short for a
  held button, so a button is held until the place counts as silent.
- The set-keep-alive frames of a moving M720 repeat bytes 5 and 6 of its last pointer report in
  their own bytes 5 and 6; the dongle does not read them.
- The dongle ignores the pointer reports of a device that paired as a keyboard, a keyboard with a
  built-in touchpad included: the type a device paired with is all it has to tell such a keyboard
  from one without a touchpad.

### HID++

The requests and the control IDs the receiver diverts are in `src/unifying.c`. What the code does
not show:

- The keyboard reads a HID++ request from an ACK payload whose type is `0x10` or `0x11`, and copies
  its device index byte into the reply unchecked. A request typed `0x50` got no reply.
- A request can go unanswered, with the keyboard heard meanwhile.
- The MX Keys answers a request about 30 ms after it is queued, in the frame that also tells the
  receiver the ACK payload was taken, and answers each copy of a request it takes.
- While requests keep coming, the MX Keys shortens its keep-alive from 1.1 s to 88 ms or less.
- The MX Keys has feature `0x1B04` at index 8 and lists Fn as control `0x0034` in its events, though
  nothing diverts it.
- The MX Keys forgets a divert whenever it reconnects, a receiver restart included.
- Feature index `0x0e` on the MX Keys reports its lock state in HID LED bits at connect and on
  each change: Num Lock `0x01`, Caps Lock `0x02`, Scroll Lock `0x04`.
- Feature index `0x10` on the MX Keys reports a switch of mode in byte 6: `0x00` for Windows,
  `0x01` for macOS.
- The MX Keys has feature `0x1000` (battery) at index 7 and sends its battery event at every
  connect, before a receiver can have looked the feature up.
- While it charges, the MX Keys reports its battery level as 0, which means unknown.

### Implementations

The frame layouts and the key derivation come from public implementations of the keyboard side,
checked against the MX Keys on air:

- [LOGITacker](https://github.com/RoganDawes/LOGITacker): pairing frame offsets and the key
  derivation.
- Marcus Mengs' [UnifyingVulnsDisclosureRepo](https://github.com/mame82/UnifyingVulnsDisclosureRepo)
  and [munifying](https://github.com/mame82/munifying): the key derivation, and the capability and
  device-type values.
- [decrazyo/unifying](https://github.com/decrazyo/unifying): frame structures, channel tables and
  the keystroke encryption.
- Marc Newlin's [MouseJack](https://github.com/BastilleResearch/mousejack) research: radio
  parameters and addressing.
- [Solaar](https://github.com/pwr-Solaar/Solaar): the HID++ functions and control IDs for diverting
  keys, and an MX Keys feature table in issue #1374.

### Open questions

- How long the MX Keys keeps searching for a receiver it lost.
- Which response filler bytes a keyboard checks.
- What the connect frames' fields mean beyond their observed bytes.
- How two keyboards sending at the same moment share the channel, since only one was on air.
- Whether a trackball and a touchpad send the pointer report the M720 sends.
- Whether a Unifying receiver accepts a pointer report on a keyboard's address.

[^unifying]: Logitech, [What is Unifying](https://www.logitech.com/en-hk/resource-center/what-is-unifying.html):
    "Connect up to six Logitech Unifying wireless mice or keyboards".
[^mousejack-mice]: Bastille, [MouseJack technical details](https://www.bastille.net/research/vulnerabilities/mousejack/technical-details):
    "none of the mice that were tested encrypt their wireless communications", so an attacker can
    "transmit their own movement/click packets to a dongle"; the Unifying dongle is listed as
    affected.
[^newlin]: Marc Newlin, [MouseJack white paper](https://github.com/BastilleResearch/mousejack/blob/master/doc/pdf/DEFCON-24-Marc-Newlin-MouseJack-Injecting-Keystrokes-Into-Wireless-Mice.whitepaper.pdf):
    Unifying keyboards encrypt keyboard packets with 128-bit AES but not multimedia key packets, and
    a dongle and its device stay on a channel until a keepalive is missed (section 5.2.2).
[^dj]: Linux [`hid-logitech-dj.c`](https://github.com/torvalds/linux/blob/master/drivers/hid/hid-logitech-dj.c):
    the receiver's system control reports (System Sleep, System Power Down) and LED output reports.
[^hidpp-driver]: Linux [`hid-logitech-hidpp.c`](https://github.com/torvalds/linux/blob/master/drivers/hid/hid-logitech-hidpp.c):
    reports a HID++ device's battery level and charging state, and turns on a Logitech mouse's
    high-resolution wheel.
[^solaar]: [Solaar](https://github.com/pwr-Solaar/Solaar) manages devices connected to a Unifying
    receiver.
[^solaar-1374]: [Solaar issue #1374](https://github.com/pwr-Solaar/Solaar/issues/1374): an MX Keys
    on a genuine receiver sends no keycode for these keys unless Solaar diverts them.
[^solaar-pair]: Solaar's [pairing window](https://github.com/pwr-Solaar/Solaar/blob/master/lib/solaar/ui/pair_window.py):
    "If the device is already turned on, turn it off and on again."
[^bastille-11]: Bastille, [advisory 11](https://github.com/BastilleResearch/mousejack/blob/master/doc/advisories/bastille-11.logitech.public.txt): the C-U0007 on
    firmware 012.005 and the C-U0008 on 024.003.
[^mousejack-fix]: Logitech's release notes for [RQR12.05](https://github.com/Logitech/fw_updates/blob/master/RQR12/RQR12.05/RQR12.05_B0028.txt),
    [RQR24.03](https://github.com/Logitech/fw_updates/blob/master/RQR24/RQR24.03/RQR24.03_B0027.txt),
    [RQR12.07](https://github.com/Logitech/fw_updates/blob/master/RQR12/RQR12.07/RQR12.07_B0029.txt) and
    [RQR24.05](https://github.com/Logitech/fw_updates/blob/master/RQR24/RQR24.05/RQR24.05_B0029.txt), fixing Bastille's advisories
    [2](https://github.com/BastilleResearch/mousejack/blob/master/doc/advisories/bastille-2.logitech.public.txt) and [11](https://github.com/BastilleResearch/mousejack/blob/master/doc/advisories/bastille-11.logitech.public.txt).
[^keyjack-fix]: Logitech's release notes for [RQR12.08](https://github.com/Logitech/fw_updates/blob/master/RQR12/RQR12.08/RQR12.08_B0030.txt)
    and [RQR24.06](https://github.com/Logitech/fw_updates/blob/master/RQR24/RQR24.06/RQR24.06_B0030.txt), fixing Bastille's
    [advisory 13](https://github.com/BastilleResearch/keyjack/blob/master/doc/advisories/bastille-13.logitech.public.txt).
[^mengs-2]: Marcus Mengs, [report 2](https://github.com/mame82/UnifyingVulnsDisclosureRepo/blob/master/vulnerability_reports/report2_git.pdf), tested on signed RQR24.07 firmware.
[^mengs-1]: Marcus Mengs, [report 1](https://github.com/mame82/UnifyingVulnsDisclosureRepo/blob/master/vulnerability_reports/report1_git.pdf).
[^logi-advisory]: Logitech, [Unifying Receiver Update](https://support.logi.com/hc/en-us/articles/360026159553-Logitech-Unifying-Receiver-Update):
    CVE-2019-13052 and CVE-2019-13053 will not be fixed; firmware since August 2019 addresses
    CVE-2019-13054/55.
[^forced]: Logitech's release notes for [RQR12.05](https://github.com/Logitech/fw_updates/blob/master/RQR12/RQR12.05/RQR12.05_B0028.txt), fixing
    Bastille's [advisory 1](https://github.com/BastilleResearch/mousejack/blob/master/doc/advisories/bastille-1.logitech.public.txt), which tested only RQR12 firmware.
[^rqr-10]: Logitech's release notes for [RQR24.10](https://github.com/Logitech/fw_updates/blob/master/RQR24/RQR24.10/RQR24.10_B0036.txt), fixing
    CVE-2019-13055 and refusing some keystrokes from pointing devices, and for
    [RQR12.10](https://github.com/Logitech/fw_updates/blob/master/RQR12/RQR12.10/RQR12.10_B0032.txt), refusing the keystrokes only.
