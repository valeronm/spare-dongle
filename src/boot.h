#ifndef BOOT_H
#define BOOT_H

#include <stdbool.h>
#include <stdint.h>
#include <zephyr/toolchain.h>

#include "crash.h"
#include "diagwire.h"

/* What the bootloader left behind. */
void boot_read(struct bootinfo *out);

enum boot_part {
	BOOT_USB,
	BOOT_RADIO,
};

/* While any part has failed, the boot count keeps this start, and the board restarts when the count
 * would have been cleared. */
void boot_set_failed(enum boot_part part, bool has_failed);

/* Moves the crash that ended the last run to out; false when there was none. */
bool boot_take_crash(struct crash *out);

/* Restarts the firmware on purpose, which the boot count does not hold against it. */
FUNC_NORETURN void boot_restart(void);

/* Restarts into the bootloader, which then waits for an upload. */
FUNC_NORETURN void boot_to_bootloader(enum diag_entry entry);

#endif
