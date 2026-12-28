# Building from source

- [What you need](#what-you-need)
- [Tests and checks](#tests-and-checks)
- [Releases](#releases)

## What you need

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

On Linux, install the [udev rule](tool.md#access-on-linux) from `tools/udev` before flashing.

```
mise run build
mise run flash [serial]
mise run install
```

`mise run build` first applies the fixes in `patches` to the SDK, those not already in it, and stops
when one no longer applies. `mise run flash` flashes the image it wrote. Both take
`--board super52840` or `--board holyiot_nrf52840_usb` for those boards.

`mise run install` installs the tool with every released board's firmware and the pinned bootloader
files inside it, as a release ships it, so `flash` and the board list need no file; `mise run tool`
builds the same tool into `target/release` without installing it. `mise run install-app` installs the
Linux app the same way, without a menu entry, so start it with `spare-dongle-app`; it needs the
[development packages](#tests-and-checks) of GTK 4 and libadwaita.

The Windows app is built on Windows, with Rust and the Visual Studio C++ build tools:

```
cargo build --release -p spare-dongle-app-windows
```

The first build downloads Microsoft's Windows App SDK. The program needs the files the build puts
beside it in `target/release`, so a copy of the program alone does not run. It can set up or update a
board only when `SPARE_DONGLE_IMAGES` gives the build the full path of the `images.tar.xz` that
`mise run bundle` makes.

## Tests and checks

`mise run test` runs the firmware modules' tests on the host and the Rust crates' tests. It does not
need the SDKs. `mise run lint` runs rustfmt, clippy and shellcheck. CI runs both on `main` and on pull
requests.

`mise run app` builds and starts the Linux app, with the firmware inside once `mise run bundle` has
built it. `mise run test-app` and `mise run lint-app` check the app, also in CI. They need the
development packages of GTK 4 and libadwaita, on Ubuntu `libgtk-4-dev` and `libadwaita-1-dev`, and
`lint-app` also `desktop-file-utils`. `mise run screens <folder> [page]...` draws the app's
pages into PNG files without opening a window, which takes `gtk4-broadwayd`, on Ubuntu in
`libgtk-4-bin`.

`mise run lint` type-checks the Windows app on any system. CI builds it on Windows, takes a picture of
every page and tries the packed app.

## Releases

A release is built when a `v<version>` tag is pushed. In one commit, set the version of the tool and the
apps in `Cargo.toml`, set `FIRMWARE_VERSION` to the same version if the firmware changed since the last
release, and add the release's section to `CHANGELOG.md`, starting with the line
`Carries firmware <firmware version>.` Then push the tag.

When the firmware did not change, the release ships the files already published under its version, so
one firmware version is always one exact file. To tell, the release builds the firmware as the last
published one, with that one's version and commit, and compares the files. An edited comment or another
compiler version can count as a change too.

The release fails when the tag, the versions and the changelog disagree, when the firmware changed and
`FIRMWARE_VERSION` was not raised, and when it was raised for unchanged firmware. To find out before
the tag, push the commit and start the release workflow by hand: it does everything but publish.
