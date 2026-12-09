#ifndef BOOTINFO_H
#define BOOTINFO_H

#include <stdint.h>

#include "diagwire.h"

/* The SoftDevice information structure's fields up to and including its version. */
#define BOOTINFO_SD_INFO_LEN 0x18

/* version_register is TIMER2's CC[0] as the Adafruit bootloader leaves it; sd_info is the flash at
 * the SoftDevice's information structure. */
void bootinfo_read(struct bootinfo *out, uint32_t reset_cause, uint32_t version_register,
		   const uint8_t sd_info[BOOTINFO_SD_INFO_LEN]);

/* The USB serial Nordic's nRF5 SDK bootloader shows, from FICR DEVICEADDR[0] and [1]. */
#define BOOTINFO_NORDIC_SERIAL_LEN 12

void bootinfo_nordic_serial(char out[BOOTINFO_NORDIC_SERIAL_LEN], uint32_t deviceaddr0,
			    uint32_t deviceaddr1);

#endif
