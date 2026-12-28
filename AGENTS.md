# Working on SpareDongle

## Module boundaries

- `src/nuphy.*`, `src/reports.*`, `src/chanpick.*`, `src/noise.*`, `src/link.*`, `src/history.*`,
  `src/protocol.*`, `src/pairwin.*`, `src/unifying.*`, `src/unifying_pairing.*`, `src/chanwatch.*`,
  `src/hidmap.*`, `src/hidkeys.*`, `src/hidpp.*`, `src/hidpp_transport.h`, `src/hidchan.*`,
  `src/btpolicy.*`, `src/btpair.*`, `src/hostpair.*`, `src/receiver.*`, `src/btlist.*`,
  `src/rcvtable.*`, `src/btseen.*`, `src/bootinfo.*`, `src/blink.*`, `src/crash.*`,
  `src/radiogap.*`, `src/survey.*`, `src/wheelres.*`, `src/chanmove.h` and `src/device.h` include
  only the C standard library, each other and the header `ffi` generates.
  Their tests build them with the host compiler, where no Zephyr, nrfx or ESB header exists.
- The `hidmap`, `hidkeys` and `nuphy` crates read the report map, the input reports and the radio
  frames of any device in range, and a panic restarts the board, so they answer every input with a
  result; their Clippy lints refuse slice indexing and unchecked arithmetic.
- Radio, USB, flash and the clock reach those modules only through `src/core.c`,
  `src/nuphy_main.c`, `src/unifying_main.c`, `src/bluetooth_main.c`, `src/main.c`, `src/diag.c`,
  `src/boot.c`, `src/store.c` and `src/elsewhere.c`.
- `src/radio.c` is the only file that uses the ESB library, and `src/radio.h` must not change if
  it is replaced by a receiver that checks the NuPhy checksum before acknowledging.
- `src/ble.c` is the only file that uses the Bluetooth stack, and one radio stack starts per boot:
  `src/bluetooth_main.c` starts Bluetooth and never starts ESB, and `src/nuphy_main.c` and
  `src/unifying_main.c` start ESB through `src/radio.c`, which first shuts down the Bluetooth
  controller's radio layer.
- `client` holds what every program that talks to a dongle needs, whatever it runs on: the protocol
  as Rust types, the requests and the words. It reaches a dongle only through `Transport`, whose
  USB implementation is `host`'s, so a USB, terminal or windowing library never becomes its
  dependency.
- `host` holds what a program on a PC needs on top of `client`: finding boards over USB, opening
  them, and setting up and updating them with the firmware the build carries. It never prints or
  asks: it reports a flash's steps to its caller, and a missing permission as `Seen::NoAccess` in the
  board list and as the `NoAccess` error on opening; the tool or an app decides how to get it.
- `desktop` holds what the desktop apps of every system share, and uses no window library.
  `desktop/src/model` decides what an app shows and asks of the dongle, and uses no USB, threads or
  clock: the time comes in as an argument, so its tests need no board and no display.
  `desktop/src/worker.rs` is the only file that reaches USB, on a thread of its own.
- `desktop/src/page.rs` holds the words of every page and question, their buttons and the rules for
  when each shows, for the windows of all systems. A window holds layout, focus and drawing, and
  takes everything it says from there or from `desktop/src/text.rs`, also when it updates a page in
  place. Only the names of boards come from `host`.
- `desktop/src/focus.rs` decides where the focus goes and what is announced in a window whose library
  can only ask for the focus, as WinUI's. The GTK window decides both for itself.
- `app` is the desktop app for Linux, and only `app/src/window` and `app/src/main.rs` use GTK.
- `app` stays out of the workspace's `default-members`, so `cargo test` and `mise run lint` need no
  GTK. It calls nothing newer than GTK 4.14, libadwaita 1.5 and GLib 2.80, the versions of Ubuntu
  24.04.
- `app-windows` is the desktop app for Windows and the only crate that uses WinUI, through
  `windows-reactor`. Only `app-windows/src/native.rs` calls Win32 and holds `unsafe`. The crate stays
  out of `default-members`, and builds elsewhere as a program that does nothing.
- Text that describes the dongle or its devices, needs only `protocol` types and could be shown by an
  app belongs in `client`'s `words`, so the tool and the apps word it alike; questions and
  text about keys, tables, channels, noise and events stay in the tool's `format`.

## Flashing

- Ask before anything that restarts the board or drops its links, such as a flash, a reboot, the
  bootloader, a protocol switch or a forget, say what it is for, and run it only once the user says
  they are ready: it drops what the board carries, often the desk's only keyboard and mouse.

## Trying the Linux app

- A test or a check opens no window on the user's screen: windows pop up over the user's work and
  take the focus. Pictures of the app's pages come from `mise run screens`.
- Ask before starting the app on the screen, `mise run app` included, and start it only once the
  user says yes.

## Diagnostic protocol

- `wire` is the one definition of the protocol's numbers, the records the firmware stores and
  sends, and their byte layout; the firmware reaches it only through `ffi`, whose C header cbindgen
  generates from the crates it links on every build.
- The hex files in `tool/fixtures` are the wire format as shipped, and `wire`'s tests check its
  encoding against them, so a frame change starts in a fixture.
- A wire change bumps `VERSION` in `wire/src/lib.rs` once per release, and the version byte in
  `status.hex` holds it.
- The fixtures in `tool/fixtures/frozen` are never edited: the installer and `flash` reach boards
  of every release through what they hold, as `VERSION` lists.
- C sets the tag of a `struct diag_detail`, a `struct report` or a `struct nuphy_msg` only to a
  generated `DIAG_DETAIL_*`, `REPORT_*` or `NUPHY_MSG_*` value: Rust reads any other tag as
  undefined behavior, and no check stands between them.
- `ffi`'s library exports only `diag_*`, `hidmap_*`, `hidkeys_*`, `report_*` and `nuphy_*`
  symbols; the firmware build localizes everything else, so an export under another name fails to
  link.

## Protocol docs

- Every supported protocol's page in `docs/` has the sections Features, Reliability, Security and
  On air, in that order and listed under its intro, so a reader finds the same thing in the same
  place on each page.
- Features, Reliability and Security compare SpareDongle with the protocol's original receiver, or
  the PC's own Bluetooth, as a user sees it; how the dongle gets there belongs in On air.
- On air opens with a short overview of the link, then holds only what the code does not show and
  names the files that hold the rest.
- The Features table has the same rows in the same order on every page, so the pages compare row
  for row. A feature a protocol lacks keeps its row and says so in the cells, and a feature that
  exists in only one protocol goes in that page's own group at the end of the table.
- A protocol the dongle carries inside another mode, as Logi Bolt inside Bluetooth, gets a page of
  its own in the same shape. Its On air holds only what differs from the host mode, and the host
  page mentions it only where its own comparison needs to, with a link to that page.

## Keys in the tool

- A key is written in lowercase wherever the tool or the docs show it, `enter`, `esc` and `home` as
  much as `k`, also where it starts a sentence.
- Every key the live view takes is drawn by `key_span` or `key_hint`, whatever box it stands in, so
  all of them look alike. A key pressed elsewhere, as `enter` on a keyboard being paired, is plain
  text.

## CHANGELOG.md

- An entry is a change a user can observe: in what the dongle does, in what the tool shows or
  accepts, or in what installing and flashing need. A change nothing observable shows gets none.
- Each entry is one plain sentence saying what changed for the user, not how: no timings, queues,
  thresholds or internal names the user never sees.
- A renamed or removed command, key or option names the old and the new, and a diagnostic protocol
  bump names the tool versions it leaves behind.
- Unreleased describes the state the next release ships: an entry a later change reverses or
  extends is rewritten, not followed by a second one.
- A release's section opens with the line `Carries firmware <version>.`, the version in
  `FIRMWARE_VERSION`, before its first heading; Unreleased has none.
- A release's entries go under the headings of Keep a Changelog that have any, in its order:
  Added, Changed, Deprecated, Removed, Fixed, Security.
- Under each heading a change that breaks compatibility comes first, then the rest by how many
  users notice it.
- Each version heading has a link at the end of the file: a release to its diff from the release
  before, Unreleased to its diff from the last release.
