#include <string.h>

#include "rcvtable.h"

static uint16_t wpid_of(const struct rcvtable_record *r)
{
	return (uint16_t)(r->wpid[0] | r->wpid[1] << 8);
}

uint8_t rcvtable_number(const struct rcvtable *t, const uint8_t addr[BTPOLICY_ADDR_LEN])
{
	for (uint8_t i = 0; i < RECEIVER_SLOTS; i++) {
		if (wpid_of(&t->records[i]) != 0 &&
		    memcmp(t->records[i].addr, addr, BTPOLICY_ADDR_LEN) == 0) {
			return i + 1;
		}
	}
	return 0;
}

const uint8_t *rcvtable_address(const struct rcvtable *t, uint8_t number)
{
	if (number == 0 || number > RECEIVER_SLOTS || wpid_of(&t->records[number - 1]) == 0) {
		return NULL;
	}
	return t->records[number - 1].addr;
}

bool rcvtable_learned(struct rcvtable *t, const struct btlist *l, const uint8_t addr[BTPOLICY_ADDR_LEN], uint16_t wpid,
		      const uint8_t unit_id[4])
{
	struct rcvtable_record r = {.wpid = {(uint8_t)wpid, (uint8_t)(wpid >> 8)}};
	uint8_t number = rcvtable_number(t, addr);

	if (wpid == 0 || !btlist_has(l, addr)) {
		return false;
	}
	for (uint8_t i = 0; number == 0 && i < RECEIVER_SLOTS; i++) {
		if (wpid_of(&t->records[i]) == 0) {
			number = i + 1;
		}
	}
	if (number == 0) {
		return false;
	}
	memcpy(r.addr, addr, BTPOLICY_ADDR_LEN);
	memcpy(r.unit_id, unit_id, sizeof(r.unit_id));
	if (memcmp(&t->records[number - 1], &r, sizeof(r)) == 0) {
		return false;
	}
	t->records[number - 1] = r;
	return true;
}

bool rcvtable_reconcile(struct rcvtable *t, const struct btlist *l)
{
	bool changed = false;

	for (uint8_t i = 0; i < RECEIVER_SLOTS; i++) {
		if (wpid_of(&t->records[i]) != 0 && !btlist_has(l, t->records[i].addr)) {
			t->records[i] = (struct rcvtable_record){0};
			changed = true;
		}
	}
	return changed;
}

/* Solaar decodes a name as ASCII, and one other byte fails its whole listing. */
static void copy_name(char *out, const char *name, size_t len)
{
	for (size_t n = 0; n < RECEIVER_NAME_MAX && n < len && name[n]; n++) {
		out[n] = name[n] >= ' ' && name[n] <= '~' ? name[n] : '?';
	}
}

void rcvtable_view(const struct rcvtable *t, const struct btlist *l,
		   const uint8_t *const connected[DEVICE_SLOTS], struct receiver_view *v)
{
	for (uint8_t i = 0; i < RECEIVER_SLOTS; i++) {
		const struct rcvtable_record *r = &t->records[i];
		const struct btlist_entry *e =
			wpid_of(r) != 0 ? btlist_entry(l, r->addr) : NULL;
		struct receiver_device *d = &v->devices[i];

		*d = (struct receiver_device){0};
		if (!e) {
			continue;
		}
		d->listed = true;
		d->kind = (enum device_kind)e->kind;
		d->wpid = wpid_of(r);
		memcpy(d->unit_id, r->unit_id, sizeof(d->unit_id));
		copy_name(d->name, e->name, BTLIST_NAME_LEN);
		d->online = btlist_slot(connected, r->addr) != DEVICE_NO_SLOT;
	}
}
