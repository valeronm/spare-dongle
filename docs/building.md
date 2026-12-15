# Building from source

- [What you need](#what-you-need)
- [Tests and checks](#tests-and-checks)
- [The Android app](#the-android-app)
- [Releases](#releases)

## What you need

- [mise](https://mise.jdx.dev), which installs Rust, CMake, Ninja, Python and uv at the versions in
  `mise.toml`, and with `-E android` the JDK, cargo-ndk and Rust target the
  [Android app](#the-android-app) needs.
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
desktop app the same way, without a menu entry, so start it with `spare-dongle-app`; it needs the
[development packages](#tests-and-checks) of GTK 4 and libadwaita.

## Tests and checks

`mise run test` runs the firmware modules' tests on the host and the Rust crates' tests. It does not
need the SDKs. `mise run lint` runs rustfmt, clippy and shellcheck. CI runs both on `main` and on pull
requests, and `mise -E android run android-app` as well, so a change to the shared crates that breaks
the Android app fails there too.

`mise run app` builds and starts the desktop app, with the firmware inside once `mise run bundle` has
built it. `mise run test-app` and `mise run lint-app` check the app, also in CI. They need the
development packages of GTK 4 and libadwaita, on Ubuntu `libgtk-4-dev` and `libadwaita-1-dev`, and
`lint-app` also `desktop-file-utils`.

## The Android app

The app talks to the dongle through `android/rust`, a native library on top of the client crate the
tool and the desktop app use: it reads the status, switches the protocol and writes the report the
app shares, with the rules the tool applies. Gradle compiles that library for the phone before
packaging it, so the build needs the Android SDK, found through `ANDROID_HOME`, with the NDK version
set in `android/app/build.gradle.kts`, on top of the tools `mise -E android install` provides.

`mise -E android run android-app` runs the app's unit tests and Android lint and builds the debug APK,
which `adb install` puts on a phone with USB debugging on.

## Releases

A release is built when a `v<version>` tag is pushed. Set the version in `Cargo.toml`, which
the firmware reads too, add its section to `CHANGELOG.md`, commit, and push the tag. The release
fails when the tag, the version and the changelog disagree.
