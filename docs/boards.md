# Boards

SpareDongle runs on three nRF52840 boards, each with its own firmware image. The Pro Micro is
a nice!nano clone, also sold as SuperMini. The Super52840 is a board in the Seeed XIAO's format with
the nice!nano's bootloader. Each runs the other's image, and only the LED tells which image a board
needs. A nice!nano or another clone with the same bootloader should work with the Pro Micro's image.
Other nRF52840 boards need their own Zephyr board target.

|                               | Pro Micro nRF52840                 | Super52840                      | HOLYIOT nRF52840 USB                                  |
| ----------------------------- | ---------------------------------- | ------------------------------- | ----------------------------------------------------- |
| Plugs into the PC             | by a USB-C cable                   | by a USB-C cable                | straight into a USB-A port                            |
| Image                         | `promicro_nrf52840`                | `super52840`                    | `holyiot_nrf52840_usb`                                |
| Bootloader                    | Adafruit UF2, on SoftDevice S140 6.x | Adafruit UF2, on SoftDevice S140 6.x | SpareDongle's fork of Adafruit UF2, on S140 6.1.1 |
| Out of the box                | a factory program, which `flash` replaces | the bootloader               | Nordic's USB DFU bootloader, replaced once           |
| Into the bootloader by hand   | short RST to GND twice quickly     | press its reset button twice quickly | no way: the bootloader keeps it after the firmware fails to start three times in a row |
| Status LED                    | its one LED                        | its RGB LED, in green           | its one LED                                           |
| Antenna                       | chip antenna                       | chip antenna, the same part     | chip antenna                                          |
| Case                          | the [printed case](../enclosure/README.md) | none made                | its own                                               |

## The bootloader

SpareDongle has its own build of the Adafruit bootloader for each board. It names the board over
USB, and it lets a board whose firmware keeps failing wait for a new one. Setting up a board
installs it.

## Pro Micro or Super52840

In their stock bootloader the two look the same over USB, so `spare-dongle boards` lists a board in
it as `promicro_nrf52840,super52840`, and the tool asks which of the two it is. SpareDongle's fork
of the bootloader names each board in its USB product name, so a board in it is listed by its own
name. A board running SpareDongle reports the image it runs, and `spare-dongle
flash` puts either image on either board, saying so when the board runs the other one. With the
other board's image, a board works but its LED stays dark, because the two boards have their LEDs on
different pins.

Up to version 0.16.0, SpareDongle's name for the Super52840 was SuperMini, or `supermini_nrf52840` in
commands and file names. A board set up then is still recognized, and an update gives it the new
name.

To correct a board set up as the other one, run
`spare-dongle flash --board super52840 --bootloader`, or `--board promicro_nrf52840` for a
Pro Micro.

## HOLYIOT

The HOLYIOT dongle ships with Nordic's USB DFU bootloader from the nRF5 SDK, and SpareDongle runs
under SpareDongle's fork of the Adafruit UF2 bootloader. The tool carries the fork's
[installer](https://github.com/valeronm/Adafruit_nRF52_Bootloader/blob/spare-dongle/installer/README.md),
from the [fork's
release](https://github.com/valeronm/Adafruit_nRF52_Bootloader/releases/tag/0.11.0-spare.1), and
runs it once: open the dongle in the board list and press `enter`, or run `spare-dongle flash`. The
desktop app does the same when it sets the dongle up. Keep the dongle plugged in while it converts.
After about 20 seconds it comes back in the fork's bootloader, ready to set up like the other
boards.

The dongle has no button and no reset pin to reach, so a board whose firmware never starts stays
reachable only because the bootloader counts its failed starts and keeps the board after the
third. Its regulators run as LDOs, since the board fits neither of the inductors the nRF52840's
DC-DC converters need.
