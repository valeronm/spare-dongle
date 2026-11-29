#ifndef RCVTABLE_H
#define RCVTABLE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include "btlist.h"
#include "receiver.h"

struct rcvtable_record {
	uint8_t addr[BTPOLICY_ADDR_LEN];
	uint8_t unit_id[4];
	/* Little-endian; 0 marks a free number. */
	uint8_t wpid[2];
};

_Static_assert(sizeof(struct rcvtable_record) == BTPOLICY_ADDR_LEN + 6,
	       "a stored record keeps its layout");

/* records[n] holds number n + 1 until its device is forgotten. */
struct rcvtable {
	struct rcvtable_record records[RECEIVER_SLOTS];
};

/* Records the IDs of a device the list holds under its number, or the first free one. Returns true
 * on a change. */
bool rcvtable_learned(struct rcvtable *t, const struct btlist *l, const uint8_t addr[BTPOLICY_ADDR_LEN], uint16_t wpid,
		      const uint8_t unit_id[4]);
/* 0 for a device without a number. */
uint8_t rcvtable_number(const struct rcvtable *t, const uint8_t addr[BTPOLICY_ADDR_LEN]);
/* NULL for a free number or one out of range. */
const uint8_t *rcvtable_address(const struct rcvtable *t, uint8_t number);
/* Frees the numbers of devices the list no longer holds. Returns true on a change. */
bool rcvtable_reconcile(struct rcvtable *t, const struct btlist *l);
/* Fills the view's devices; connected[s] is the address of the device ready in slot s, or NULL. */
void rcvtable_view(const struct rcvtable *t, const struct btlist *l,
		   const uint8_t *const connected[DEVICE_SLOTS], struct receiver_view *v);

#endif
