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
			return receiver_number_of(i);
		}
	}
	return 0;
}

const uint8_t *rcvtable_address(const struct rcvtable *t, uint8_t number)
{
	const struct rcvtable_record *r;
	uint8_t index;

	if (!receiver_index_of(number, &index)) {
		return NULL;
	}
	r = &t->records[index];
	return wpid_of(r) == 0 ? NULL : r->addr;
}

bool rcvtable_learned(struct rcvtable *t, const struct btlist *l, const uint8_t addr[BTPOLICY_ADDR_LEN], uint16_t wpid,
		      const uint8_t unit_id[4])
{
	struct rcvtable_record r = {.wpid = {(uint8_t)wpid, (uint8_t)(wpid >> 8)}};
	struct rcvtable_record *slot;
	uint8_t number = rcvtable_number(t, addr);
	uint8_t index;

	if (wpid == 0 || !btlist_has(l, addr)) {
		return false;
	}
	for (uint8_t i = 0; number == 0 && i < RECEIVER_SLOTS; i++) {
		if (wpid_of(&t->records[i]) == 0) {
			number = receiver_number_of(i);
		}
	}
	if (!receiver_index_of(number, &index)) {
		return false;
	}
	memcpy(r.addr, addr, BTPOLICY_ADDR_LEN);
	memcpy(r.unit_id, unit_id, sizeof(r.unit_id));
	slot = &t->records[index];
	if (memcmp(slot, &r, sizeof(r)) == 0) {
		return false;
	}
	*slot = r;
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
		receiver_copy_name(d->name, e->name, BTLIST_NAME_LEN);
		d->online = btlist_slot(connected, r->addr) != DEVICE_NO_SLOT;
	}
}
