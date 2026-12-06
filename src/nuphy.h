#ifndef NUPHY_H
#define NUPHY_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include "diagwire.h"
#include "reports.h"

#define NUPHY_NAME_MAX 24
/* A USB string descriptor is a header, then UTF-16. */
#define NUPHY_NAME_HEADER 2
#define NUPHY_NAME_BLOCK_MAX (NUPHY_NAME_HEADER + 2 * NUPHY_NAME_MAX)

/* The keyboard splits its held keys between its 0x61 report and the 0x62 overflow. */
struct nuphy_keys {
	uint8_t boot[NUPHY_KEYBOARD_LEN];
	struct nuphy_nkro nkro;
};

/* Returns false for a message that carries no report. A keyboard or overflow frame updates k, which the caller zeroes when the host's keys are released. */
bool nuphy_report(struct nuphy_keys *k, const struct nuphy_msg *m, struct report *out);

/* The keyboard sends its name as a USB string descriptor cut into chunks that carry no position. */
struct nuphy_name {
	/* ASCII padded with zeros; zeros until a whole descriptor has arrived. */
	uint8_t name[NUPHY_NAME_MAX];
	uint8_t block[(NUPHY_NAME_BLOCK_MAX + NUPHY_NAME_CHUNK - 1) / NUPHY_NAME_CHUNK *
		      NUPHY_NAME_CHUNK];
	uint8_t held;
};

/* True when a whole name arrived that differs from the one held. */
bool nuphy_name_add(struct nuphy_name *n, const uint8_t chunk[NUPHY_NAME_CHUNK]);

#endif
