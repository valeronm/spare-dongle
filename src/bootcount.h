#ifndef BOOTCOUNT_H
#define BOOTCOUNT_H

#include <stdbool.h>
#include <stdint.h>

/* The boots in a row that end in the bootloader instead of the firmware. */
#define BOOTCOUNT_LIMIT 3

struct bootcount {
	uint32_t kept;
	bool give_up;
};

#define BOOTCOUNT_CLEARED 0x00000000u

/* Counts this boot from the word the last one kept; a word it did not write is a first boot. */
struct bootcount bootcount_next(uint32_t kept);

#endif
