# Changelog

## [Unreleased]

### Added

- `spare-dongle devices` also lists the devices paired in the protocols the dongle does not run, each
  protocol under its own heading.
- The Linux and Windows apps show, where you change the connection, how many keyboards and mice are
  already paired with each one.
- In Unifying mode the events show each device the dongle refused to pair, and why.

### Changed

- The diagnostic protocol is now version 12, so 0.18.0 and earlier versions of the tool and the apps can
  only update a dongle with this firmware, and this version asks to update an older dongle.
- The firmware files are now named `spare-dongle-firmware-<firmware version>-<board>.uf2`, in place of
  `spare-dongle-<version>-<board>.uf2`.
- A new version of the tool or the apps offers to update a dongle only when the firmware changed, since the
  firmware now has a version of its own, given with each release here.

### Fixed

- The mouse wheel keeps its scrolling speed on Linux after the PC resets the dongle's USB port because of
  transfer errors, in place of scrolling an eighth as far until the dongle is replugged or the PC
  restarts or wakes.
- When the Linux app was allowed access to the dongle and still can't open it, the app says so and what to
  do, in place of asking for access again.

## [0.18.0] - 2026-12-27

### Added

- A desktop app for Windows 11 sets up, pairs and updates the dongle and shows each device's signal and
  battery, as the Linux app does.

### Fixed

- When no browser opens a page on the web from the Linux app, the app says so and shows the page's
  address, in place of doing nothing.

## [0.17.0] - 2026-12-23

### Changed

- The board called SuperMini is now called Super52840, its own name, since shops sell the Pro Micro as
  SuperMini too; its firmware file and `--board` say `super52840` in place of `supermini_nrf52840`, and
  0.16.0 and earlier versions of the app and the tool do not recognize a board updated to this name.
- The question which board you have says that the Pro Micro is also sold as SuperMini.
- The app has new, clearer photos of the boards, and shows the two you choose between at the same scale.

### Fixed

- The live view shows that the dongle restarts after a reboot, a protocol switch or a restart into the
  bootloader, in place of a "Disconnected" error.
- The live view says so when the dongle comes back from a switch in the protocol it ran before.
- `spare-dongle protocol` and the app give up sooner on a dongle that does not come back from the
  switch.

## [0.16.0] - 2026-12-23

### Added

- A desktop app for Linux sets up, pairs and updates the dongle and shows each device's signal and
  battery; `get.sh app` installs it.
- Unifying mode pairs mice, trackballs and touchpads beside keyboards, up to six devices in all, and
  scrolls in high resolution with a Logitech mouse that can; only the M720 Triathlon was tested.
- The events show a crash of the dongle's firmware, with its reason and the address of the code, after
  the restart it causes; a stock bootloader can lose it.

### Changed

- The diagnostic protocol is now 11, so the 0.15.0 tool and earlier can only `flash` new firmware.
- In NuPhy and Unifying mode a dongle with nothing paired in that mode opens pairing for 30
  seconds when it starts, so a first keyboard or mouse pairs without the tool.
- A Unifying dongle no longer uses channel 32, where the M720 Triathlon's pointer moves in jerks, and
  `move 32` is refused.
- In Unifying mode a device paired again replaces its earlier pairing, which stayed listed until it
  was forgotten, so a device paired from two of its Easy-Switch keys keeps only the later pairing.
- The live view opens a dongle whose firmware is too old or too new for the tool as a box over the
  board list, which asks to update firmware that is too old, in place of a screen of its own.
- The board list shows the dongles the live view opens first and every other board below them, and
  where it has both, each group is under a heading that says whether the tool can open its boards.
- In the live view `tab` steps only through the dongles it opens, and the place in the title counts
  only those; any other board opens from the board list.
- The live view's title shows the board's name, as `HOLYIOT`, also with one dongle plugged in, and
  its serial only beside another dongle on the same board.
- The board list colors a dongle's version green when it is up to date and yellow when it is older
  than the firmware the tool carries.
- The board list shows each dongle's protocol in the color the live view's title gives it.
- Flashing a dongle that already runs this release or later no longer opens its bootloader's drive on
  the PC, unless the bootloader is updated too, and starts writing sooner; `spare-dongle bootloader`
  still opens the drive.
- The tool's messages and help about a channel move, a running pairing, a reboot and a Unifying
  dongle with nothing paired speak of a device instead of a keyboard, and of a key or button instead
  of a key.
- The events show how a mouse's wheel was set only when it changed, where they repeated it at every
  connect.
- In Unifying mode the events no longer show two "reconnected" lines before each line for a device
  that woke or connected.
- In NuPhy and Unifying mode the live view and `spare-dongle status` show the protocol's security
  once, with a device paired or not, where they repeated it for each paired device.
- The live view shows whether pairing is open or closed on a row of its own and, except in a narrow
  terminal, the protocol's channels and security beside the dongle's state.
- The live view draws each device's state and its signal chart in one box.
- Where only one device's box fits, the live view shows at the end of its title the keyboard or mouse
  it leaves out, whether that is connected, and the key that brings it up.
- The live view shows a key beside what it acts on, in place of the bottom row: `k` and `m` in the
  title of the box each steps, `p` before the protocol it switches, `a` after a closed pairing it
  opens, `[` and `]` around the channels they step, and the arrows that scroll the events and the
  chart in the title of the events and, where it has room, in the chart's legend.
- The live view shows an update, or the conversion to SpareDongle's bootloader, beside the version in
  its title, where each had a row of its own; `u` opens the details as before.
- An update, a setup or a conversion started in the live view runs in a box over it, with a progress
  bar and the time left for all of it, in place of two lines on an empty screen.
- The live view highlights every key it takes in one color, also `enter` on a board's screen, `esc`
  and the numbers in the pairing box, and the numbers of the stored devices and of the boards to pick
  from.
- `moves` and the live view's channel chart count the noise on the channel in use on the same scale as
  on the others, so its counts are smaller and very rare noise on it shows as 0.0%.
- `moves` and the live view's channel chart list the channels by number, where the paired NuPhy
  keyboard's own channels came last.
- A stored NuPhy or Unifying device's address shows only its values in color, not their labels.
- The tool writes every key in lowercase, as `enter` and `home`.

### Fixed

- On macOS the tool runs with its input from `/dev/tty`, as the installer opens it, where it
  stopped with "Failed to initialize input reader".
- On Linux, resizing the terminal no longer makes the live view show the dongle as disconnected with
  "Interrupted system call".
- In the live view, `a` brings back a pairing box hidden with `esc` and leaves the running pairing as
  it is, where it started pairing over, in Bluetooth mode with a new passkey.
- For a dongle whose firmware is too old or too new, the tool says so and what to update, where it
  compared diagnostic protocol numbers.
- In Unifying mode a device the dongle refuses no longer cuts off another device's pairing in progress
  or leaves pairing open with no time limit.
- In NuPhy and Unifying mode, opening pairing again while a device pairs no longer leaves pairing open
  after that pairing fails, which in Unifying mode the events already showed as closed.
- A Bluetooth mouse whose entry is missing from the stored device list keeps its pairing, where the
  dongle took it for a keyboard and forgot it.
- In Bluetooth mode a new device that sends its name apart from its first advert is listed with that
  name, and Solaar pairs it.
- A dongle whose USB fails to start, or in NuPhy and Unifying mode its radio, restarts to try again,
  and with SpareDongle's bootloader waits for new firmware after three failed starts.
- In Bluetooth mode a burst of input or of devices nearby can no longer keep every device from
  connecting until the dongle restarts.
- In NuPhy and Unifying mode the dongle no longer moves back to a channel it left while quiet that has
  since become noisy.
- In NuPhy mode a key pressed on the paired keyboard while another one pairs is no longer held down
  when that keyboard goes silent.
- A Logitech device that answers late no longer loses its battery level or its media keys until the
  dongle restarts.
- In Unifying mode Solaar shows a device that paired while Solaar was closed, which stayed hidden until
  the next pairing.
- In Unifying mode a mouse that connects while it moves can no longer miss its battery level or high
  resolution scrolling because the dongle gave up too soon.
- In Bluetooth mode Solaar shows that a pairing failed when the dongle refuses the device after it
  paired, where it kept waiting.
- In Unifying mode Solaar shows that pairing closed when the last device is forgotten during it.
- In Unifying mode Solaar no longer gets an answer to a request it was already told had failed.
- In Unifying mode the events no longer give an earlier device's events the name of the device paired
  in its place later.
- The LED no longer flashes once as if nothing was paired each time a dongle with a paired device
  starts.

## [0.15.0] - 2026-12-17

### Added

- The live view offers a dongle the firmware and bootloader updates the tool carries, or the
  firmware alone when both are behind, and a dongle on an older diagnostic protocol is offered the
  firmware update on its board screen.
- A board waiting in its bootloader or running its factory program is set up from its screen: the
  tool asks which board it is where the bootloader cannot tell, installs SpareDongle's bootloader
  and firmware, then asks which protocol the dongle receives.
- On Linux, a board the tool cannot reach offers to install the udev rule with sudo from its
  screen, and `spare-dongle udev` installs it from the command line; a command that cannot reach a
  board names it, where it printed three commands to copy the rule by hand.
- The tool converts a HOLYIOT on Nordic's bootloader, or on firmware built for it, to
  SpareDongle's bootloader from the board's screen or live view, or with `spare-dongle flash`.
- `spare-dongle flash` with no file writes the firmware the tool carries for the plugged-in board,
  and the tool carries it for every supported board; `--board` names a board its bootloader cannot.
- Firmware for the SuperMini nRF52840, a nice!nano clone, which shows the dongle's state on its
  RGB LED in green.
- `spare-dongle boards`, `board` and `flash` name a board waiting in SpareDongle's bootloader fork,
  and `flash` refuses a board in an Adafruit bootloader whose name it cannot read.
- `spare-dongle status` and the live view name a bootloader built from SpareDongle's fork, with its
  revision, as `SpareDongle 0.11.0 r1`.
- `spare-dongle flash --bootloader` installs the SpareDongle bootloader the tool carries for the
  board before the firmware.

### Changed

- `spare-dongle` with no arguments opens on a list of every board plugged in, whatever it runs,
  with the update or setup each needs, where it opened the first dongle; Enter opens a board, esc
  returns to the list and tab steps through every board.
- The installer installs the tool and opens it on the board list, where it saved the release's
  firmware, offered to flash it and offered to install the udev rule, and the Linux archive no
  longer carries the rule.
- The HOLYIOT firmware runs only under SpareDongle's bootloader fork, and `spare-dongle flash` says
  so.
- `spare-dongle boards` and `spare-dongle board` list a board in a stock Adafruit bootloader as
  `promicro_nrf52840,supermini_nrf52840`, where they listed `promicro_nrf52840`, and the tool asks
  which of the two it is.
- `spare-dongle flash` puts a Pro Micro image on a SuperMini or the reverse, and its question names
  the board the image is for when the board runs the other one's image or waits in the bootloader.

### Fixed

- `spare-dongle boards` lists a dongle the tool may not open as `no-access` and goes on with the
  others, where it stopped with an error.
- `spare-dongle flash` refuses a board that changed between its question and the flash, such as
  one replugged in another state, before writing anything.

## [0.14.0] - 2026-12-14

### Added

- In Bluetooth mode, pairing pairs a device heard alone for 5 seconds without its number being
  typed, and shows the seconds left, so a keyboard paired again pairs while it cannot type.
- The live view counts down the seconds before pairing closes, in the pairing box and beside the
  dongle, and `status` shows them on its pairing row.
- A keyboard's All Applications key and its keys for picking input method candidates reach the PC.

### Changed

- The diagnostic protocol is now 10, so the 0.13.0 tool and earlier can only `flash` new firmware.
- The LED stays off while a keyboard or a mouse is paired, where it was solid while one was
  connected, and gives the short flash only while nothing is paired.

### Fixed

- The live view recovers on its own when a dongle stops answering after USB errors on Linux, where
  it kept showing a failed reply until it was switched to another dongle or closed.

## [0.13.0] - 2026-12-10

### Added

- With several boards plugged in, the installer can download and flash firmware for all of them at
  once, or for none.

### Changed

- `spare-dongle flash` asks with the version a board runs and the one it would get, or says the
  board already runs that build, and names the file only for firmware that states no version.
- `spare-dongle flash` refuses firmware built for another board before restarting any board,
  including a dongle on a release before 0.12.0.
- The installer's output marks each step done or left to do, lists the boards in aligned columns
  and asks again after an answer it cannot use.
- The tool's questions are bold with the file, serial, device, address and protocol they name in
  color, and the live view's device list shows addresses in color.

## [0.12.0] - 2026-12-10

### Added

- `spare-dongle boards` shows what each board runs: its firmware version, `older` for firmware
  before 0.12.0, `bootloader` or `factory`.
- The installer shows what each plugged-in board runs and marks one already on the release it
  installs.
- `status` and the live view's info box show the commit and build ID of the firmware.
- With several dongles plugged in, `tab` keeps the live view's info box open on the next dongle.

### Changed

- The diagnostic protocol is now 9, so the 0.11.0 tool and earlier can only `flash` new firmware.
- `status` and the live view's info box name the board beside its bootloader and SoftDevice.
- `spare-dongle flash` refuses firmware built for another bootloader before restarting a dongle
  that runs 0.12.0 or later, even one on another diagnostic protocol.

## [0.11.0] - 2026-12-10

### Added

- With several dongles plugged in, the live view opens the first and `tab` switches between them,
  instead of asking for `--serial`.
- `spare-dongle boards` lists each plugged-in board with its serial and the name of its firmware
  image.

### Changed

- With several boards plugged in, the installer asks which one to download the firmware for.

## [0.10.0] - 2026-12-09

### Added

- A release has firmware for the HOLYIOT nRF52840 USB dongle, which returns to its bootloader after
  failing to start three times in a row.
- Several Unifying keyboards can type at once, each holding its own keys, instead of the last one
  used taking over.
- `spare-dongle flash` also writes firmware to a board with Nordic's USB DFU bootloader, and
  refuses firmware built for a different bootloader than the board has.
- `spare-dongle board` prints the name of the plugged-in board that its firmware image is named
  after, whether it runs SpareDongle, its bootloader or its factory program.
- `status` and the live view name the dongle's bootloader, Adafruit or Nordic USB DFU, beside its
  version.

### Changed

- The diagnostic protocol is now 8, for six devices instead of four, so the 0.9.0 tool and earlier
  can only `flash` new firmware.
- The installer downloads the firmware for the plugged-in board, and none when no board is
  plugged in.
- In Unifying mode the events, `status` and `history` show each keyboard's own name, details and
  minutes, and `history` reads a keyboard while it sleeps.
- In Bluetooth mode keys and buttons held on one device stay held while another device of the same
  kind is used, so Shift held on one keyboard applies to the keys typed on another.
- `status`, `devices` and the live view no longer show a connected Bluetooth device as standby, and
  `devices` marks the keyboard and mouse used last as `used last` instead of `active` and the other
  connected ones as `connected`.
- The events no longer list a switch from one Bluetooth device to another or the Unifying keyboard
  that became active.

### Fixed

- A Unifying keyboard paired after the last one was forgotten shows the PC's Caps Lock state.
- A paired Bluetooth device that wakes up connects without the few-second delay it sometimes had.

## [0.9.0] - 2026-12-02

### Added

- In Unifying mode the dongle passes HID++ between the PC and the keyboard typing, as in Bluetooth
  mode, so a program that speaks it can read and change the keyboard's settings, as Solaar does once
  patched to know the dongle.
- Solaar, once patched to know the dongle, can unpair a device in Bluetooth and Unifying mode,
  which the dongle then forgets.
- Solaar, once patched to know the dongle, can pair a device in Bluetooth mode and a keyboard in
  Unifying mode.
- The live view shows each device's longest report latency per minute under its signal chart.

### Changed

- `spare-dongle noise` and the live view's `n` take a noise map without asking first.
- A NuPhy dongle with no keyboard waits on the pairing channel only, so a keyboard pairs without
  waiting for the dongle to come back to that channel.
- A patched Solaar shows a Bluetooth device online as soon as it connects, without waiting for the
  dongle to finish reading the device.

### Fixed

- A noise map no longer pauses typing or releases held keys, and neither does a NuPhy keyboard
  pairing.
- A Logitech mouse no longer scrolls at the wrong speed until it reconnects when the PC's wheel
  setting changes while the mouse connects.
- In Unifying mode a few lost frames from a busy keyboard no longer show as a silence in the events.

## [0.8.0] - 2026-11-30

### Added

- The live view sets the terminal's title to SpareDongle, the protocol and the link's state.
- In Bluetooth mode up to four stored devices stay connected at once and each one's input reaches
  the PC, while keys and buttons stay held only for the keyboard and the mouse used last.
- `status` shows each connected Bluetooth device's connection interval, latency, timeout and radio
  PHY, and what the device asked for, and the live view shows the interval and PHY on its link row.
- `history <n>` shows one device's packets, signal and longest latency in every minute, by its
  number in `devices`, so a late report has a time to set against the events. In Bluetooth mode
  `history` alone shows the counters and noise the devices share, where it listed every device on
  one line.
- In Bluetooth mode Solaar, once patched to know the dongle with a patch not yet published, lists up
  to six paired Logitech devices, connected or not, and configures the connected ones, while pairing
  and forgetting stay in the tool.
- Any program running as the user can now change a connected Logitech device's settings through the
  dongle, including what its keys send, as through a Logitech receiver, except a keyboard's screen
  brightness keys, whose setting in Solaar has no effect.
- The events record a Logitech mouse's wheel resolution set by another program, such as Solaar.

### Changed

- A new dongle, or one after `spare-dongle reset`, runs Bluetooth instead of NuPhy, as does one
  updated from a release before 0.7.0 without ever running `spare-dongle protocol`.
- The live view marks a device's link with a symbol before its state, open pairing with `◉` and a
  keyboard's box with `⌨`.
- `status`, `devices` and the live view mark a connected device other than the keyboard or mouse
  used last as standby, the live view dimmed, and the events list each switch from one device to
  another.
- `devices` marks the keyboard and mouse used last as active instead of naming their slots.
- The live view shows a keyboard's box beside a mouse's, each on the one used last, and `k` and `m`
  step them through the other keyboards and mice in place of `o`, each box's title giving its place
  among the devices of its kind.
- The live view opens the channels with `c` instead of `m`, and clears with `x` instead of `c`.
- A stored Bluetooth device reconnects within a few seconds of advertising, instead of up to a
  minute later.
- Without that patch, Solaar shows the dongle, in every mode, as an unrecognized device, "Unknown
  device 4E44", with nothing to configure.
- The diagnostic protocol is now 7, so the 0.7.0 tool and earlier can only `flash` new firmware.

### Removed

- The live view no longer shows when a device's last packet arrived, which `status` still shows,
  so two devices' boxes fit side by side in a narrower terminal.

### Fixed

- The dongle no longer restarts a few seconds after a Bluetooth device pairs.
- In Bluetooth mode a keyboard that reconnects on its own while the PC sleeps no longer wakes it;
  a key press or mouse movement does.
- A Bluetooth mouse keeps its full report rate beside a keyboard or mouse that asks for no
  connection interval, such as the Air75 V2, where it moved in jerks.
- A Bluetooth mouse whose report flags disagree with its report types, such as the Mi Silent Mouse,
  connects instead of dropping its link after every setup.
- A Bluetooth device paired again under a new address replaces its earlier pairing, which the
  dongle forgets instead of listing the device twice.
- The events name the right kind of device it forgot, where a keyboard no longer connected could
  read as a mouse.

## [0.7.0] - 2026-11-26

### Added

- A Logi Bolt mouse pairs with a passkey, entered as left and right clicks that the tool shows, as on
  a Logi Bolt receiver, and `devices`, `status` and the live view mark it Bolt after its name.
- While a Logi Bolt mouse enters its passkey, `pair` counts the clicks made and the live view
  highlights the next click.
- `spare-dongle reset` erases every device, bond and setting the dongle stores and reboots it as new.

### Changed

- Bluetooth keyboards and mice send their input more often, a mouse as often as it does on a Logi
  Bolt receiver.
- In Bluetooth mode `spare-dongle pair` and the live view's `a` list the devices heard in pairing
  mode and pair only the one picked by its number, and pairing stays open for 60 seconds or until
  that device refuses.
- Pairing opens only after `spare-dongle pair` or the live view's `a`, not when the dongle is plugged
  in or a NuPhy or Unifying keyboard is forgotten, and in NuPhy and Unifying mode it closes after 30
  seconds even on a dongle with nothing paired.
- In NuPhy and Unifying mode a failed pairing closes pairing, as in Bluetooth mode, instead of
  leaving it open for the rest of its 30 seconds.
- `status` and the live view name the link's state with the same words in every mode: "not
  connected" for a paired device not heard, where NuPhy said "searching", Unifying "silent" and
  Bluetooth "nothing connected", and "not paired", with no channel, for a dongle with nothing
  paired, where the live view's NuPhy channels row also said "never paired".
- In NuPhy and Unifying mode the pairing row of `status` and the live view says "a keyboard is
  pairing" until a pairing in progress ends, where NuPhy's link row said "surveying", "pairing" or
  "pairing confirmed", and a NuPhy keyboard moving to its home channel shows as connected instead of
  "moving home".
- The event for a pairing window that closes with nothing paired reads "pairing closed without a
  pairing" instead of "pairing closed, nothing paired".
- A radio that failed to start reads "the radio failed to start" in `status` and the live view,
  where Bluetooth mode said "Bluetooth failed to start".
- The live view shows no signal for a device not connected, and `status` and the live view show
  none for a dongle with nothing paired, where `status` also leaves out the device's counters.
- The diagnostic protocol is now 6, so the 0.6.1 tool can only `flash` new firmware.

### Removed

- `spare-dongle pair --no-passkey` and the live view's choice between a passkey and none are gone:
  every device is offered a passkey, and a keyboard that cannot take one pairs without it.

### Fixed

- A device's packets, gaps, link losses and latency start over from zero when it pairs, instead of
  carrying on from the device paired before it.
- The live view ignores pasted text, which it used to take as key presses.
- A button already held when a Bluetooth mouse connects, such as both buttons closing a Logi Bolt
  passkey, does nothing until it is released.
- Bluetooth input no longer pauses while the dongle saves its device list or forgets a device.

## [0.6.1] - 2026-11-26

### Added

- The tool runs on Windows, and each release has a Windows build.

## [0.6.0] - 2026-11-25

### Added

- In Bluetooth mode the dongle disconnects its devices when the PC sleeps, so they sleep too, and a
  device that reconnects wakes the PC.
- In Unifying mode the dongle stores up to six keyboards instead of one, and pairing another no
  longer replaces the stored one.
- In Unifying mode a stored keyboard takes over when a key is pressed on it.
- In Unifying mode `pair` is refused while six keyboards are stored.
- In Unifying mode `devices`, `forget` and the events show each keyboard's address.
- In NuPhy and Unifying mode `status` and the live view show the keyboard's security: no
  protection, or weak at any time.

### Changed

- In Unifying mode `forget` removes one keyboard and leaves the others, and the forgotten keyboard
  sees its link drop.
- In Unifying mode a stored keyboard keeps typing normally while pairing is open, and `move` works
  then too.
- A Unifying keyboard paired with an earlier version has to be paired again.
- The event for a link's first connection no longer gives the time since boot.
- In Unifying mode the LED is solid only while a keyboard is heard, and shows the short flash for
  a stored keyboard that is asleep, out of range or paired elsewhere.
- In Unifying mode the LED keeps blinking fast until a pairing in progress ends, even after the
  30 seconds pairing stays open.
- In NuPhy mode pairing may give the keyboard channels 26, 50 and 80.
- In NuPhy mode `channels` accepts 50 and 80.
- The live view asks its questions, shows how to pair and the passkey while pairing is open, and
  shows a failure or a lost dongle, in a box over the view instead of on the bottom line.
- The live view highlights each key in its footer and its boxes, and shows the protocol in the
  dongle box's title in its own color: NuPhy teal, Unifying orange, Bluetooth blue.
- The live view shows the firmware version in the dongle box's title, and the `i` key opens a box
  with the bootloader and SoftDevice versions, the last reset cause and the tool's version, in
  place of the firmware row.

### Fixed

- In NuPhy mode the dongle repeats its notice that the PC suspended, so the keyboard still sleeps
  with the PC when one notice is lost.
- `protocol` no longer reports that the dongle did not come back when it switches a dongle that
  has just started.
- In Bluetooth mode the LED blinks fast while pairing is open even with a device connected, as in
  the other modes.
- In Bluetooth mode the LED shows a radio that failed to start even while the PC sleeps, as in the
  other modes.
- In NuPhy mode a keyboard paired onto channel 50 stays paired when the dongle restarts.

## [0.5.0] - 2026-11-21

### Added

- In NuPhy mode the mouse reports a keyboard sends reach the PC.
- In Unifying and Bluetooth mode a Logitech keyboard's screen brightness keys, such as the MX
  Keys's F1 and F2, work without Logitech's software.
- The events record each time the dongle diverts a Logitech keyboard's keys or sets a Logitech
  mouse's wheel resolution, or what stopped it.
- In Bluetooth mode a Logitech mouse's wheel scrolls in high resolution where the PC turns it on,
  as Linux and Windows do, and in notches elsewhere.
- The events record each time a keyboard waits for the passkey.
- In NuPhy mode the dongle remembers the paired keyboard's ID and name across restarts for
  `status` and `devices`.
- `spare-dongle forget` and the live view's `d` also list and remove the NuPhy or Unifying
  keyboard, and the events record it.
- The tool shows a device's battery level and whether it is charging, as far as the device
  reports them, in `status` and in the title of the live view's device box.
- The installer offers to install the udev rule with sudo, and to flash the release's firmware onto
  a plugged-in dongle or board.

### Changed

- In NuPhy mode the PC receives every held key in the keyboard's Windows mode, not only six.
- In Bluetooth mode the tool shows the passkey once the keyboard has connected and waits for it,
  naming the keyboard where it advertises a name, and `pair` waits until pairing closes and says
  whether the keyboard paired.
- In Bluetooth mode a failed passkey pairing closes pairing, and opening it again gives a new
  passkey.
- In the live view, the protocol to switch to is chosen with `n` for NuPhy, `u` for Unifying and
  `b` for Bluetooth, and Bluetooth pairing with `p` for a passkey and `n` for none, instead of `1`
  and `2`.
- In NuPhy mode `devices` names the keyboard as `status` does, without "Dongle" at the end.
- In NuPhy mode a dongle with no keyboard paired ignores keyboards until one pairs, so a keyboard
  paired before this update has to pair again once with Fn+4.
- The tool shows a legacy Bluetooth pairing in red even when a passkey was typed.
- A connected device's latency reads "no report yet" until its first report reaches the PC.
- On Linux, `flash` reports a missing udev rule before it asks to flash, not after.
- The diagnostic protocol is now 5, so the 0.4.0 tool can only `flash` new firmware.

### Removed

- The dongle no longer counts channel changes, so the live view's chart, `status`, `history` and the
  console's counters line show none; each channel move is in the events.

### Fixed

- In Bluetooth mode the `noise` command no longer lets go of held keys.
- In Unifying mode a media key let go during a noise survey no longer comes back as held after a
  brightness key.
- In Bluetooth mode the PC receives every held key, where a seventh key used to make it drop them
  all.
- In Bluetooth mode the history and the live view's chart show the radio noise again.

## [0.4.0] - 2026-11-19

### Added

- In Bluetooth mode the dongle connects a mouse beside the keyboard, or either alone, and stores up
  to eight devices.
- A mouse pairs in any pairing window without a passkey, and a device that pairs replaces the
  connected one of its kind.
- Events name the device they are about, and record each Bluetooth device the dongle forgets.
- The tool shows the bootloader's and the SoftDevice's versions.

### Changed

- The tool shows each device separately, with its own signal, latency and pairing security; the
  live view puts the device boxes side by side below the dongle's own, or steps through them with
  `o` in a narrow terminal.
- In Bluetooth mode the live view leaves out the channel noise and busy readings, since Bluetooth
  hops across every channel, and its dropped count counts Bluetooth events lost to a full queue.
- A link loss or disconnect gives the time since the last key to the second, up to 18 h.
- The LED shows connected while a keyboard or a mouse is connected.
- `spare-dongle keyboards` is now `spare-dongle devices`, and the live view's `k` is now `d`.
- Bluetooth keyboards' reports reach the PC sooner.
- A Bluetooth keyboard may need a key press to reconnect after the dongle restarts.
- On Linux, a dongle the tool cannot access gets an error naming the udev rule and the commands
  that install it.
- The installer's udev commands apply the rule to a board already plugged in, with no replug.
- The diagnostic protocol is now 4, so the 0.3.0 tool can only `flash` new firmware.

## [0.3.0] - 2026-11-18

### Added

- A third protocol, Bluetooth LE, stores up to four keyboards and connects one at a time.
- In Bluetooth mode `spare-dongle pair` prints a passkey to type on the keyboard.
- `spare-dongle pair --no-passkey` pairs a keyboard without a passkey step, such as the Air75 V2.
- `spare-dongle keyboards` lists the stored Bluetooth keyboards and `spare-dongle forget` removes
  one.
- The history records Bluetooth connects, disconnects, pairings and refused pairings.
- In Bluetooth mode the live view's `k` lists and forgets keyboards.
- The status and live view show a Bluetooth keyboard's name, signal and last packet.

### Changed

- The project is renamed SpareDongle, and its tool `spare-dongle`.
- The diagnostic protocol is now 3, so the 0.2.0 tool can only `flash` new firmware.

### Fixed

- Before the first packet the status shows no signal level instead of 0 dBm.

## [0.2.0] - 2026-11-16

### Added

- One firmware runs either the NuPhy Air75 V2 or a Logitech Unifying keyboard such as the MX Keys.
- `open-dongle protocol` switches between the two and keeps each one's pairing.
- The history, events and noise map work in Unifying mode too.
- In Unifying mode a silence is logged but not counted as a link loss, since an idle MX Keys sleeps.
- In Unifying mode the live view and `open-dongle history` leave out losses and gaps.
- The dongle moves to a quieter channel on its own and logs the noise on both channels.
- A Unifying dongle moves only among the pairing channels, the only ones its keyboard searches.
- A NuPhy dongle moves among the keyboard's three paired and seven fixed channels.
- `open-dongle moves`, or `m` in the live view, shows the noise behind those moves without stopping
  the keyboard.
- The noise map marks the channels a move can reach.
- `open-dongle move`, or `[` and `]` in the live view, moves the link by hand for testing.
- A NuPhy dongle does not move while the PC is suspended.
- A channel move waits until no key is held, so no key release is lost on the old channel.
- Silence events record the minutes since the last key and whether the keyboard woke.
- In the live view, `p` switches the protocol after asking and `a` opens pairing for 30 s.
- The history panel charts channel changes per minute.
- `open-dongle status` and the live view name the paired keyboard in both modes.
- An install script installs the latest release.
- The channels pairing offers can be set by hand, for interference too brief for the survey to see.
- The tool names the errors the dongle reports.
- The history and events record the noise on the link's channel, read between keyboard packets.
- The live view charts that noise beside the signal.
- The live view shows why it lost the dongle or why a reply failed.

### Changed

- A keyboard pairs only while pairing is open, after `open-dongle pair` or plugging the dongle in.
- A NuPhy dongle without a link no longer accepts pairing at any time.
- A paired NuPhy dongle that loses its keyboard stays on its channel instead of checking pairing
  channel 2.
- The live view's status box gives the link, the keyboard's channels and the dongle a row each.
- The live view's signal chart is labeled in dBm and wall-clock time and fits a 24-row terminal.
- The live view's noise map fits in 80 columns.
- The diagnostic protocol is now 2, so the 0.1.0 tool can only `flash` new firmware.

## [0.1.0] - 2026-11-11

First release.

### Added

- The dongle receives the NuPhy Air75 V2's keyboard, media and system keys in 2.4G mode.
- It runs on a Pro Micro nRF52840 and queues reports while USB is busy.
- Pairing measures the radio noise and gives the keyboard the three quietest channels.
- `open-dongle` shows a live view, status, a day of per-minute history, events and a noise map.
- `open-dongle flash` writes firmware to a running dongle, a board in its bootloader, or a new
  board.

[Unreleased]: https://github.com/valeronm/spare-dongle/compare/v0.18.0...HEAD
[0.18.0]: https://github.com/valeronm/spare-dongle/compare/v0.17.0...v0.18.0
[0.17.0]: https://github.com/valeronm/spare-dongle/compare/v0.16.0...v0.17.0
[0.16.0]: https://github.com/valeronm/spare-dongle/compare/v0.15.0...v0.16.0
[0.15.0]: https://github.com/valeronm/spare-dongle/compare/v0.14.0...v0.15.0
[0.14.0]: https://github.com/valeronm/spare-dongle/compare/v0.13.0...v0.14.0
[0.13.0]: https://github.com/valeronm/spare-dongle/compare/v0.12.0...v0.13.0
[0.12.0]: https://github.com/valeronm/spare-dongle/compare/v0.11.0...v0.12.0
[0.11.0]: https://github.com/valeronm/spare-dongle/compare/v0.10.0...v0.11.0
[0.10.0]: https://github.com/valeronm/spare-dongle/compare/v0.9.0...v0.10.0
[0.9.0]: https://github.com/valeronm/spare-dongle/compare/v0.8.0...v0.9.0
[0.8.0]: https://github.com/valeronm/spare-dongle/compare/v0.7.0...v0.8.0
[0.7.0]: https://github.com/valeronm/spare-dongle/compare/v0.6.1...v0.7.0
[0.6.1]: https://github.com/valeronm/spare-dongle/compare/v0.6.0...v0.6.1
[0.6.0]: https://github.com/valeronm/spare-dongle/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/valeronm/spare-dongle/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/valeronm/spare-dongle/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/valeronm/spare-dongle/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/valeronm/spare-dongle/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/valeronm/spare-dongle/releases/tag/v0.1.0
