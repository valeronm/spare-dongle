#ifndef NUPHY_H
#define NUPHY_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include "diagwire.h"
#include "reports.h"

/* The keyboard splits its held keys between its 0x61 report and the 0x62 overflow. */
struct nuphy_keys {
	uint8_t boot[NUPHY_KEYBOARD_LEN];
	struct nuphy_nkro nkro;
};

/* Returns false for a message that carries no report. A keyboard or overflow frame updates k, which the caller zeroes when the host's keys are released. */
bool nuphy_report(struct nuphy_keys *k, const struct nuphy_msg *m, struct report *out);

#endif
