#include <string.h>

#include "btlist.h"

#define NOT_LISTED UINT8_MAX

static uint8_t find(const struct btlist *l, const uint8_t *addr)
{
	for (uint8_t i = 0; i < l->count; i++) {
		if (memcmp(l->entries[i].addr, addr, BTPOLICY_ADDR_LEN) == 0) {
			return i;
		}
	}
	return NOT_LISTED;
}

static void remove_at(struct btlist *l, uint8_t at)
{
	memmove(&l->entries[at], &l->entries[at + 1],
		(l->count - at - 1) * sizeof(l->entries[0]));
	l->count--;
}

/* Puts the device's entry first, creating it if there is room; NULL when there is not. */
static struct btlist_entry *to_front(struct btlist *l, const uint8_t *addr, bool *changed)
{
	struct btlist_entry e = {.kind = DEVICE_NO_KIND};
	uint8_t at = find(l, addr);

	if (at == NOT_LISTED) {
		if (l->count == BTPOLICY_STORED_MAX) {
			return NULL;
		}
		memcpy(e.addr, addr, BTPOLICY_ADDR_LEN);
		at = l->count++;
		*changed = true;
	} else {
		e = l->entries[at];
		*changed = at != 0;
	}
	memmove(&l->entries[1], &l->entries[0], at * sizeof(l->entries[0]));
	l->entries[0] = e;
	return &l->entries[0];
}

bool btlist_reconcile(struct btlist *l, const uint8_t addrs[][BTPOLICY_ADDR_LEN], size_t n)
{
	bool changed = false;

	for (uint8_t i = l->count; i-- > 0;) {
		bool bonded = false;

		for (size_t j = 0; j < n; j++) {
			bonded |= memcmp(l->entries[i].addr, addrs[j], BTPOLICY_ADDR_LEN) == 0;
		}
		if (!bonded) {
			remove_at(l, i);
			changed = true;
		}
	}
	for (size_t j = 0; j < n && l->count < BTPOLICY_STORED_MAX; j++) {
		if (find(l, addrs[j]) == NOT_LISTED) {
			l->entries[l->count] = (struct btlist_entry){.kind = DEVICE_NO_KIND};
			memcpy(l->entries[l->count++].addr, addrs[j], BTPOLICY_ADDR_LEN);
			changed = true;
		}
	}
	return changed;
}

static bool set_name(struct btlist_entry *e, const char *name)
{
	char padded[BTLIST_NAME_LEN] = {0};

	strncpy(padded, name, sizeof(padded));
	if (memcmp(e->name, padded, sizeof(padded)) == 0) {
		return false;
	}
	memcpy(e->name, padded, sizeof(padded));
	return true;
}

bool btlist_connected(struct btlist *l, const uint8_t *addr, const char *name)
{
	bool changed = false;
	struct btlist_entry *e = to_front(l, addr, &changed);

	if (!e) {
		return false;
	}
	return set_name(e, name) || changed;
}

bool btlist_paired(struct btlist *l, const uint8_t *addr, enum device_kind kind, bool passkey_used,
		   bool bolt_mode, const char *name)
{
	uint8_t flags = (passkey_used ? 0 : BTLIST_NO_PASSKEY) | (bolt_mode ? BTLIST_BOLT : 0);
	bool changed = false;
	struct btlist_entry *e = to_front(l, addr, &changed);

	if (!e) {
		return false;
	}
	if (e->flags != flags || e->kind != kind) {
		e->flags = flags;
		e->kind = kind;
		changed = true;
	}
	if (name[0] != '\0' && set_name(e, name)) {
		changed = true;
	}
	return changed;
}

bool btlist_learned_kind(struct btlist *l, const uint8_t *addr, enum device_kind kind)
{
	uint8_t at = find(l, addr);
	struct btlist_entry *e;
	uint8_t flags;

	if (at == NOT_LISTED) {
		return false;
	}
	e = &l->entries[at];
	flags = kind == DEVICE_NO_KIND ? e->flags | BTLIST_KINDLESS : e->flags & ~BTLIST_KINDLESS;
	if (e->kind == kind && e->flags == flags) {
		return false;
	}
	e->kind = kind;
	e->flags = flags;
	return true;
}

bool btlist_learned_security(struct btlist *l,
			     bool (*secure)(const uint8_t addr[BTPOLICY_ADDR_LEN]))
{
	bool changed = false;

	for (uint8_t i = 0; i < l->count; i++) {
		struct btlist_entry *e = &l->entries[i];
		uint8_t flags = (e->flags & ~BTLIST_SECURE) | BTLIST_SECURITY_KNOWN |
				(secure(e->addr) ? BTLIST_SECURE : 0);

		changed |= e->flags != flags;
		e->flags = flags;
	}
	return changed;
}

bool btlist_remove(struct btlist *l, const uint8_t *addr)
{
	uint8_t at = find(l, addr);

	if (at == NOT_LISTED) {
		return false;
	}
	remove_at(l, at);
	return true;
}

const struct btlist_entry *btlist_entry(const struct btlist *l, const uint8_t *addr)
{
	uint8_t at = addr ? find(l, addr) : NOT_LISTED;

	return at == NOT_LISTED ? NULL : &l->entries[at];
}

bool btlist_has(const struct btlist *l, const uint8_t *addr)
{
	return btlist_entry(l, addr) != NULL;
}

enum device_kind btlist_kind(const struct btlist *l, const uint8_t *addr)
{
	const struct btlist_entry *e = btlist_entry(l, addr);

	return e ? e->kind : DEVICE_NO_KIND;
}

uint8_t btlist_slot(const uint8_t *const connected[BT_LINKS], const uint8_t *addr)
{
	for (uint8_t s = 0; s < BT_LINKS; s++) {
		if (connected[s] && memcmp(addr, connected[s], BTPOLICY_ADDR_LEN) == 0) {
			return s;
		}
	}
	return DEVICE_NO_SLOT;
}

_Static_assert(BTPOLICY_ADDR_LEN == DIAG_ADDR_LEN, "a device list carries the whole address");
_Static_assert(BTPOLICY_STORED_MAX <= DIAG_STORED_MAX, "a device list carries every device");

uint8_t btlist_pairing(const struct btlist_entry *e)
{
	return diag_pairing(e->flags & BTLIST_SECURITY_KNOWN, e->flags & BTLIST_SECURE,
			    !(e->flags & BTLIST_NO_PASSKEY), e->flags & BTLIST_BOLT);
}

size_t btlist_devices(const struct btlist *l, const uint8_t *const connected[BT_LINKS],
		      struct diag_device out[BTPOLICY_STORED_MAX])
{
	for (uint8_t i = 0; i < l->count; i++) {
		const struct btlist_entry *e = &l->entries[i];

		out[i] = (struct diag_device){
			.kind = device_kind_told((enum device_kind)e->kind),
			.pairing = btlist_pairing(e),
			.slot = btlist_slot(connected, e->addr),
		};
		memcpy(out[i].addr, e->addr, sizeof(out[i].addr));
		memcpy(out[i].name, e->name, sizeof(out[i].name));
	}
	return l->count;
}

static bool same_device(const struct btlist_entry *a, const struct btlist_entry *b)
{
	uint8_t same = 0;

	if (a->kind != b->kind || a->name[0] == '\0' ||
	    memcmp(a->name, b->name, BTLIST_NAME_LEN) != 0 || a->addr[0] != b->addr[0]) {
		return false;
	}
	for (uint8_t i = 1; i < BTPOLICY_ADDR_LEN; i++) {
		same += a->addr[i] == b->addr[i];
	}
	return same >= BTLIST_SAME_DEVICE_BYTES;
}

size_t btlist_earlier_pairings(const struct btlist *l, const uint8_t addr[BTPOLICY_ADDR_LEN],
			       uint8_t out[BTPOLICY_STORED_MAX][BTPOLICY_ADDR_LEN])
{
	const struct btlist_entry *now = btlist_entry(l, addr);
	size_t n = 0;

	for (uint8_t i = 0; now && i < l->count; i++) {
		const struct btlist_entry *e = &l->entries[i];

		if (e != now && same_device(e, now)) {
			memcpy(out[n++], e->addr, BTPOLICY_ADDR_LEN);
		}
	}
	return n;
}
