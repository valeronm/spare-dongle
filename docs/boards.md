# Boards

SpareDongle runs on three nRF52840 boards, each with its own firmware image. The Pro Micro and the
SuperMini are both nice!nano clones with the same bootloader, so each runs the other's image, and
only the LED tells which image a board needs.

|                               | Pro Micro nRF52840                 | SuperMini nRF52840              | HOLYIOT nRF52840 USB                                  |
| ----------------------------- | ---------------------------------- | ------------------------------- | ----------------------------------------------------- |
| Plugs into the PC             | by a USB-C cable                   | by a USB-C cable                | straight into a USB-A port                            |
| Image                         | `promicro_nrf52840`                | `supermini_nrf52840`            | `holyiot_nrf52840_usb`                                |
| Bootloader                    | Adafruit UF2, on SoftDevice S140 6.x | Adafruit UF2, on SoftDevice S140 6.x | Nordic's USB DFU from the nRF5 SDK               |
| Out of the box                | a factory program, which `flash` replaces | the bootloader               | the bootloader                                        |
| Into the bootloader by hand   | short RST to GND twice quickly     | press its reset button twice quickly | no way: the firmware returns to it after failing to start three times in a row |
| Status LED                    | its one LED                        | its RGB LED, in green           | its one LED                                           |
| Antenna                       | chip antenna                       | chip antenna, the same part     | chip antenna                                          |
| Case                          | the [printed case](../enclosure/README.md) | none made                | its own                                               |

## Pro Micro or SuperMini

In their bootloader the two look the same over USB, so `spare-dongle boards` lists a board in it as
`promicro_nrf52840,supermini_nrf52840`, and the installer asks which of the two it is. A board
running SpareDongle reports the image it runs, and `spare-dongle flash` puts either image on either
board, saying so when the board runs the other one. With the other board's image, a board works
but its LED stays dark, because the two boards have their LEDs on different pins.

## HOLYIOT

The HOLYIOT dongle has no button and no reset pin to reach, so a board whose firmware never starts
stays reachable only because the firmware counts its failed starts and hands over to the bootloader
after the third. Its regulators run as LDOs, since the board fits neither of the inductors the
nRF52840's DC-DC converters need.
