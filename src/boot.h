#ifndef BOOT_H
#define BOOT_H

#include <stdint.h>
#include <zephyr/toolchain.h>

#include "diagwire.h"

/* A watchdog already running keeps its timeout when the driver starts it. */
#define WATCHDOG_TIMEOUT_MS 3000

/* What the bootloader left behind. */
void boot_read(struct bootinfo *out, uint32_t reset_cause);

/* Restarts the firmware on purpose, which the boot count does not hold against it. */
FUNC_NORETURN void boot_restart(void);

/* Restarts into the bootloader, which then waits for an upload. */
FUNC_NORETURN void boot_to_bootloader(void);

#endif
