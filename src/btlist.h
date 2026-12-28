#ifndef BTLIST_H
#define BTLIST_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include "btpolicy.h"
#include "device.h"

#define BTLIST_NAME_LEN DIAG_NAME_MAX

struct btlist_entry {
	uint8_t addr[BTPOLICY_ADDR_LEN];
	/* Padded with zeros; not terminated when it fills the field. */
	char name[BTLIST_NAME_LEN];
	uint8_t flags;
	/* An enum device_kind; DEVICE_NO_KIND until a pairing records one or the device tells one. */
	uint8_t kind;
};

/* A bool stored by earlier firmware reads as this bit. */
#define BTLIST_NO_PASSKEY 0x01
#define BTLIST_BOLT 0x02
/* The device was asked for its kind and has none the dongle knows. */
#define BTLIST_KINDLESS 0x04
#define BTLIST_SECURITY_KNOWN 0x08
#define BTLIST_SECURE 0x10

/* The list is loaded from flash only when its size is unchanged. */
_Static_assert(sizeof(struct btlist_entry) == BTPOLICY_ADDR_LEN + BTLIST_NAME_LEN + 2,
	       "a stored entry keeps its layout");

/* The stored devices, the most recently connected first. */
struct btlist {
	struct btlist_entry entries[BTPOLICY_STORED_MAX];
	uint8_t count;
};

/* Each of these returns true when it changed the list. */

/* Drops the entries no bond backs and adds an entry without a name or a kind, last, for each bond
 * that has no entry. */
bool btlist_reconcile(struct btlist *l, const uint8_t addrs[][BTPOLICY_ADDR_LEN], size_t n);
/* Moves the device to the front and records its name. */
bool btlist_connected(struct btlist *l, const uint8_t *addr, const char *name);
/* Moves the device to the front and records its kind, how it paired and, unless empty, its name. */
bool btlist_paired(struct btlist *l, const uint8_t *addr, enum device_kind kind, bool passkey_used,
		   bool bolt_mode, const char *name);
/* Records the kind a device without one told, or with DEVICE_NO_KIND that it has none. */
bool btlist_learned_kind(struct btlist *l, const uint8_t *addr, enum device_kind kind);
/* Another protocol runs without the bonds, so each entry records whether its device paired with LE
 * Secure Connections, as secure tells from its bond. A pairing makes it unknown. */
bool btlist_learned_security(struct btlist *l,
			     bool (*secure)(const uint8_t addr[BTPOLICY_ADDR_LEN]));
bool btlist_remove(struct btlist *l, const uint8_t *addr);

/* The fewest address bytes every device tried kept across its pairings; docs/bluetooth.md lists
 * which bytes each one changed. */
#define BTLIST_SAME_DEVICE_BYTES 4

/* Writes the addresses of the entries that hold the device at addr from an earlier pairing, in
 * list order, and returns how many: those of its kind and name, with a name, whose address has
 * the same type and at least BTLIST_SAME_DEVICE_BYTES of its other bytes in place. */
size_t btlist_earlier_pairings(const struct btlist *l, const uint8_t addr[BTPOLICY_ADDR_LEN],
			       uint8_t out[BTPOLICY_STORED_MAX][BTPOLICY_ADDR_LEN]);

/* NULL for an address not in the list, or a NULL address. */
const struct btlist_entry *btlist_entry(const struct btlist *l, const uint8_t *addr);
bool btlist_has(const struct btlist *l, const uint8_t *addr);
/* DEVICE_NO_KIND for an address not in the list. */
enum device_kind btlist_kind(const struct btlist *l, const uint8_t *addr);

/* The slot whose connected address is addr, or DEVICE_NO_SLOT. */
uint8_t btlist_slot(const uint8_t *const connected[BT_LINKS], const uint8_t *addr);

uint8_t btlist_pairing(const struct btlist_entry *e);

/* connected[s] is the address of the device ready in slot s, or NULL. Returns the number
 * of devices written. */
size_t btlist_devices(const struct btlist *l, const uint8_t *const connected[BT_LINKS],
		      struct diag_device out[BTPOLICY_STORED_MAX]);

#endif
