mod cli;
mod format;
mod platform;
mod style;
mod view;

use anyhow::Result;
use clap::{Parser, Subcommand};
use diagclient::{PRODUCT, TOOL, device, protocol};

use protocol::{Action, Protocol, ZephyrBoard};
use spare_dongle_host::{board, convert, dongle, flashing, images, seen, uf2};

#[derive(Parser)]
#[command(version, about)]
struct Args {
    /// Serial number of the board, when more than one is plugged in
    #[arg(long, global = true)]
    serial: Option<String>,
    #[command(subcommand)]
    command: Option<Cmd>,
}

#[derive(clap::Args)]
struct Confirm {
    /// Skip the confirmation
    #[arg(long)]
    yes: bool,
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum ProtocolName {
    Nuphy,
    Unifying,
    Bluetooth,
}

impl From<ProtocolName> for Protocol {
    fn from(name: ProtocolName) -> Self {
        match name {
            ProtocolName::Nuphy => Protocol::Nuphy,
            ProtocolName::Unifying => Protocol::Unifying,
            ProtocolName::Bluetooth => Protocol::Bluetooth,
        }
    }
}

#[derive(Subcommand)]
enum Cmd {
    /// Link, signal, USB state and counter totals
    Status,
    /// Per-minute counters and signal, oldest first
    History {
        /// The device's number in the list `devices` prints; without it, what the devices share
        place: Option<usize>,
        /// How many minutes back to show
        #[arg(long, default_value_t = 60)]
        minutes: u32,
    },
    /// The latest events, oldest first
    Events {
        /// How many events to show
        #[arg(long, default_value_t = 50)]
        count: u32,
    },
    /// Measure the radio noise on every channel
    Noise {
        /// Accepted and ignored, for scripts that pass it.
        #[arg(long = "yes", hide = true)]
        _yes: bool,
    },
    /// The noise on the link's channels that the dongle decides its moves from
    Moves,
    /// Set the three channels every pairing offers, or `auto` to pick them by survey
    Channels {
        #[arg(required = true, num_args = 1..=3, help = cli::channels_help())]
        channels: Vec<String>,
    },
    /// Show the protocol the dongle runs, or switch it; the dongle reboots into the new one
    Protocol {
        #[arg(value_enum)]
        name: Option<ProtocolName>,
    },
    /// Open pairing; under Bluetooth, list the devices in pairing mode to pick one
    Pair,
    /// List the devices the dongle stores in every protocol, those of the one it runs first; under
    /// Bluetooth the most recently connected first
    Devices,
    /// Remove a stored device, by its number in `devices`
    Forget {
        /// The device's number in the list `devices` prints
        place: usize,
        #[command(flatten)]
        confirm: Confirm,
    },
    /// Move the link to one of its channels until the dongle moves it again or reboots
    Move {
        /// One of the link's channels
        channel: u8,
    },
    /// Restart the dongle firmware
    Reboot(Confirm),
    /// Reboot into the UF2 bootloader for flashing
    Bootloader(Confirm),
    /// The name of the board, as the release's firmware image for it carries
    Board,
    /// Each board found that `--serial` can pick, as its serial and its name
    Boards,
    /// Write a firmware image (.uf2) to the board, restarting it into its bootloader first
    Flash {
        /// A firmware file, for example build/app/zephyr/zephyr.uf2, in place of the firmware
        /// this tool carries
        file: Option<std::path::PathBuf>,
        /// Install the SpareDongle bootloader this tool carries for the board before the firmware
        #[arg(long)]
        bootloader: bool,
        /// Which board it is, where its bootloader cannot tell
        #[arg(long, conflicts_with = "file", value_parser = board_name())]
        board: Option<ZephyrBoard>,
        #[command(flatten)]
        confirm: Confirm,
    },
    /// Install the udev rule that lets the tool reach a board without root, using sudo
    #[cfg(target_os = "linux")]
    Udev,
    /// Zero the counters, history and events
    Clear(Confirm),
    /// Erase every device, bond and setting the dongle stores, and reboot it as new
    Reset(Confirm),
}

const RENAMED_BOARD: &str = "supermini_nrf52840";

fn board_name() -> impl clap::builder::TypedValueParser<Value = ZephyrBoard> {
    use clap::builder::{PossibleValue, TypedValueParser as _};
    let known = board::known().map(|b| PossibleValue::new(b.as_str()));
    // Accepted here so that the refusal can offer both boards its owner could mean.
    let renamed = PossibleValue::new(RENAMED_BOARD).hide(true);
    clap::builder::PossibleValuesParser::new(known.chain([renamed])).try_map(|name| {
        if name == RENAMED_BOARD {
            return Err(
                "use super52840 for the board in the Seeed XIAO's format, which had this name up to \
                 0.16.0, or promicro_nrf52840 for a SuperMini",
            );
        }
        board::known()
            .find(|b| b.as_str() == name)
            .cloned()
            .ok_or("not a board this tool knows")
    })
}

fn main() -> Result<()> {
    platform::restore_sigpipe();
    let args = Args::parse();
    let Some(command) = args.command else {
        return view::run(args.serial);
    };
    let serial = args.serial.as_deref();
    match command {
        Cmd::Flash {
            file,
            bootloader,
            board,
            confirm,
        } => cli::flash(file.as_deref(), bootloader, board, serial, confirm.yes),
        Cmd::Board => cli::board(serial),
        Cmd::Boards => cli::boards(),
        #[cfg(target_os = "linux")]
        Cmd::Udev => platform::install_udev_rule(),
        Cmd::Status => {
            let (mut dev, s) = dongle::open(serial)?;
            cli::status(&mut dev, &s)
        }
        Cmd::History { place, minutes } => {
            let (mut dev, s) = dongle::open(serial)?;
            cli::history(&mut dev, &s, place, minutes)
        }
        Cmd::Events { count } => {
            let (mut dev, s) = dongle::open(serial)?;
            cli::events(&mut dev, &s, count)
        }
        Cmd::Noise { .. } => {
            let (mut dev, s) = dongle::open(serial)?;
            cli::noise(&mut dev, &s)
        }
        Cmd::Moves => {
            let (mut dev, s) = dongle::open(serial)?;
            cli::moves(&mut dev, &s)
        }
        Cmd::Channels { channels } => {
            let forced = cli::parse_channels(&channels)?;
            cli::channels(&mut cli::open_nuphy(serial, "forced channels")?.0, forced)
        }
        Cmd::Protocol { name } => cli::protocol(serial, name.map(Into::into)),
        Cmd::Pair => {
            let (mut dev, s) = dongle::open(serial)?;
            dev.pair()?;
            let opened = dev.status()?;
            println!(
                "{}",
                format::pairing_open(s.protocol(), &opened.pairing_window)
            );
            if s.protocol() == Protocol::Bluetooth {
                let stdout = std::io::stdout();
                let terminal = std::io::IsTerminal::is_terminal(&stdout);
                let picks = cli::typed_lines();
                cli::follow_pairing(
                    &mut dev,
                    s.events_total,
                    cli::PAIRING_POLL,
                    &mut stdout.lock(),
                    terminal,
                    style::color_on_stdout(),
                    &picks,
                )?;
            }
            Ok(())
        }
        Cmd::Devices => {
            let (mut dev, s) = dongle::open(serial)?;
            cli::devices(&mut dev, &s)
        }
        Cmd::Forget { place, confirm } => {
            let (mut dev, s) = dongle::open(serial)?;
            cli::forget(&mut dev, s.protocol(), place, confirm.yes)
        }
        Cmd::Move { channel } => {
            let (mut dev, s) = dongle::open(serial)?;
            println!("{}", cli::move_link(&mut dev, &s, channel)?);
            Ok(())
        }
        Cmd::Reboot(c) => cli::action(&mut dongle::open(serial)?.0, Action::Reboot, c.yes),
        Cmd::Bootloader(c) => cli::action(
            &mut dongle::open_unchecked(serial)?,
            Action::Bootloader,
            c.yes,
        ),
        Cmd::Clear(c) => cli::action(&mut dongle::open(serial)?.0, Action::Clear, c.yes),
        Cmd::Reset(c) => cli::action(&mut dongle::open(serial)?.0, Action::Reset, c.yes),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_messages_name_this_program() {
        assert_eq!(TOOL, env!("CARGO_BIN_NAME"));
    }

    #[test]
    fn the_stored_list_is_the_devices_command() {
        let parsed = |command: &str| Args::try_parse_from([TOOL, command]).is_ok();
        assert!(parsed("devices"));
        assert!(!parsed("keyboards"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn udev_is_a_command_on_linux() {
        assert!(Args::try_parse_from([TOOL, "udev"]).is_ok());
    }

    #[test]
    fn board_takes_only_a_board_the_tool_knows() {
        let flash = |board: &str| Args::try_parse_from([TOOL, "flash", "--board", board]);
        assert!(flash("super52840").is_ok());
        let err = flash("nrf_thing").err().unwrap().to_string();
        for known in ["promicro_nrf52840", "super52840", "holyiot_nrf52840_usb"] {
            assert!(err.contains(known), "{err}");
        }
    }

    #[test]
    fn the_name_a_supermini_owner_would_type_is_refused_with_both_boards() {
        let err = Args::try_parse_from([TOOL, "flash", "--board", "supermini_nrf52840"])
            .err()
            .unwrap()
            .to_string();
        assert!(
            err.contains("super52840 for") && err.contains("promicro_nrf52840 for a SuperMini"),
            "{err}"
        );
    }
}
