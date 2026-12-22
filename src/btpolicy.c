#include <string.h>

#include "btlist.h"
#include "btpolicy.h"

enum device_kind btpolicy_kind_of(uint16_t appearance)
{
	switch (appearance) {
	case BTPOLICY_APPEARANCE_KEYBOARD:
		return DEVICE_KIND_KEYBOARD;
	case BTPOLICY_APPEARANCE_MOUSE:
		return DEVICE_KIND_MOUSE;
	default:
		return DEVICE_NO_KIND;
	}
}

void btpolicy_init(struct btpolicy *p)
{
	*p = (struct btpolicy){0};
	p->events = BT_LINKS;
}

/* A device whose kind is not known yet reconnects to be asked for it. */
static bool can_reconnect(const struct btlist_entry *e)
{
	return !(e->flags & BTLIST_KINDLESS);
}

static bool setting_up(const struct btpolicy *p)
{
	for (int s = 0; s < BT_LINKS; s++) {
		if (p->slots[s].state == BTPOLICY_CONNECTING ||
		    p->slots[s].state == BTPOLICY_CONNECTED) {
			return true;
		}
	}
	return false;
}

static bool dropping(const struct btpolicy *p)
{
	for (int s = 0; s < BT_LINKS; s++) {
		if (p->slots[s].state == BTPOLICY_DROPPING) {
			return true;
		}
	}
	return false;
}

static bool waited(const struct btpolicy_slot *s, uint64_t now_ms)
{
	return !s->retry_pending || now_ms - s->failed_at_ms >= BTPOLICY_RETRY_MS;
}

uint8_t btpolicy_slot_of(const struct btpolicy *p, const uint8_t addr[BTPOLICY_ADDR_LEN])
{
	for (uint8_t s = 0; s < BT_LINKS; s++) {
		if (p->slots[s].state != BTPOLICY_UNUSED &&
		    memcmp(p->slots[s].peer, addr, BTPOLICY_ADDR_LEN) == 0) {
			return s;
		}
	}
	return DEVICE_NO_SLOT;
}

/* A slot whose device waits out a retry stays that device's. */
static uint8_t free_slot(const struct btpolicy *p, uint64_t now_ms)
{
	uint8_t best = DEVICE_NO_SLOT;

	for (uint8_t s = 0; s < BT_LINKS; s++) {
		const struct btpolicy_slot *x = &p->slots[s];

		if (x->state == BTPOLICY_UNUSED) {
			return s;
		}
		if (x->state != BTPOLICY_IDLE || !waited(x, now_ms)) {
			continue;
		}
		if (best == DEVICE_NO_SLOT || x->order < p->slots[best].order) {
			best = s;
		}
	}
	return best;
}

static uint8_t oldest_to_drop(const struct btpolicy *p)
{
	uint8_t best = DEVICE_NO_SLOT;

	for (uint8_t s = 0; s < BT_LINKS; s++) {
		const struct btpolicy_slot *x = &p->slots[s];

		if (x->state != BTPOLICY_READY || btpolicy_used_last(p, s)) {
			continue;
		}
		if (best == DEVICE_NO_SLOT || x->order < p->slots[best].order) {
			best = s;
		}
	}
	return best;
}

static struct btpolicy_choice choice(enum btpolicy_want want, uint8_t slot)
{
	if (slot == DEVICE_NO_SLOT) {
		return BTPOLICY_CHOICE_IGNORE;
	}
	return (struct btpolicy_choice){.want = want, .slot = slot};
}

bool btpolicy_interesting(const struct btpolicy_advert *a)
{
	return a->connectable && (a->stored || (a->hid_service && a->kind != DEVICE_NO_KIND));
}

bool btpolicy_awaits_response(const struct btpolicy_advert *a)
{
	return a->connectable && !a->directed && !a->stored &&
	       (a->name[0] == '\0' || !btpolicy_interesting(a));
}

static uint8_t stored_slot(const struct btpolicy *p, const uint8_t addr[BTPOLICY_ADDR_LEN],
			   uint64_t now_ms)
{
	uint8_t own = btpolicy_slot_of(p, addr);

	if (own != DEVICE_NO_SLOT) {
		const struct btpolicy_slot *s = &p->slots[own];

		return s->state == BTPOLICY_IDLE && waited(s, now_ms) ? own : DEVICE_NO_SLOT;
	}
	return free_slot(p, now_ms);
}

struct btpolicy_choice btpolicy_wants(const struct btpolicy *p, const struct btpolicy_advert *a,
				      bool window_open, uint64_t now_ms)
{
	uint8_t slot;

	if (!btpolicy_interesting(a) || a->kind == DEVICE_NO_KIND || setting_up(p) || dropping(p)) {
		return BTPOLICY_CHOICE_IGNORE;
	}
	if (a->stored ? window_open : (!window_open || a->directed)) {
		return BTPOLICY_CHOICE_IGNORE;
	}
	slot = stored_slot(p, a->addr, now_ms);
	if (slot != DEVICE_NO_SLOT || a->stored || btpolicy_slot_of(p, a->addr) != DEVICE_NO_SLOT) {
		return choice(BTPOLICY_CONNECT, slot);
	}
	return choice(BTPOLICY_REPLACE, oldest_to_drop(p));
}

void btpolicy_connecting(struct btpolicy *p, uint8_t slot, const struct btpolicy_advert *a)
{
	struct btpolicy_slot *s = &p->slots[slot];

	if (s->state == BTPOLICY_UNUSED || memcmp(s->peer, a->addr, BTPOLICY_ADDR_LEN) != 0) {
		s->quick_retries = 0;
		s->retry_pending = false;
		s->pressed_order = 0;
	}
	s->state = BTPOLICY_CONNECTING;
	s->kind = a->kind;
	memcpy(s->peer, a->addr, BTPOLICY_ADDR_LEN);
	s->peer_stored = a->stored;
}

void btpolicy_dropping(struct btpolicy *p, uint8_t slot)
{
	p->slots[slot].state = BTPOLICY_DROPPING;
}

void btpolicy_connected(struct btpolicy *p, uint8_t slot)
{
	p->slots[slot].state = BTPOLICY_CONNECTED;
}

void btpolicy_reconnected(struct btpolicy *p, uint8_t slot,
			  const uint8_t addr[BTPOLICY_ADDR_LEN], enum device_kind kind)
{
	struct btpolicy_advert a = {.stored = true, .kind = kind};

	memcpy(a.addr, addr, BTPOLICY_ADDR_LEN);
	btpolicy_connecting(p, slot, &a);
	btpolicy_connected(p, slot);
}

void btpolicy_learned_kind(struct btpolicy *p, uint8_t slot, enum device_kind kind)
{
	p->slots[slot].kind = kind;
}

const uint8_t *btpolicy_peer(const struct btpolicy *p, uint8_t slot)
{
	enum btpolicy_state state = p->slots[slot].state;

	return state == BTPOLICY_UNUSED || state == BTPOLICY_IDLE ? NULL : p->slots[slot].peer;
}

const uint8_t *btpolicy_last_peer(const struct btpolicy *p, uint8_t slot)
{
	return p->slots[slot].state != BTPOLICY_UNUSED ? p->slots[slot].peer : NULL;
}

enum device_kind btpolicy_slot_kind(const struct btpolicy *p, uint8_t slot)
{
	return p->slots[slot].state != BTPOLICY_UNUSED ? p->slots[slot].kind : DEVICE_NO_KIND;
}

void btpolicy_paired(struct btpolicy *p, uint8_t slot)
{
	p->slots[slot].peer_stored = true;
}

void btpolicy_ready(struct btpolicy *p, uint8_t slot)
{
	struct btpolicy_slot *s = &p->slots[slot];

	s->state = BTPOLICY_READY;
	s->order = ++p->events;
}

bool btpolicy_is_ready(const struct btpolicy *p, uint8_t slot)
{
	return p->slots[slot].state == BTPOLICY_READY;
}

static bool pressed_later(const struct btpolicy_slot *a, const struct btpolicy_slot *b)
{
	if (a->pressed_order != b->pressed_order) {
		return a->pressed_order > b->pressed_order;
	}
	return a->order > b->order;
}

bool btpolicy_used_last(const struct btpolicy *p, uint8_t slot)
{
	const struct btpolicy_slot *x = &p->slots[slot];

	if (x->state != BTPOLICY_READY) {
		return false;
	}
	for (uint8_t s = 0; s < BT_LINKS; s++) {
		const struct btpolicy_slot *other = &p->slots[s];

		if (s != slot && other->state == BTPOLICY_READY && other->kind == x->kind &&
		    pressed_later(other, x)) {
			return false;
		}
	}
	return true;
}

void btpolicy_disconnected(struct btpolicy *p, uint8_t slot, uint64_t now_ms, bool never_joined)
{
	struct btpolicy_slot *s = &p->slots[slot];
	bool failed = s->state != BTPOLICY_READY && s->state != BTPOLICY_DROPPING && s->peer_stored;
	bool quick = failed && never_joined && s->quick_retries < BTPOLICY_QUICK_RETRIES;

	s->quick_retries = quick ? s->quick_retries + 1 : 0;
	s->retry_pending = failed && !quick;
	s->failed_at_ms = now_ms;
	s->order = ++p->events;
	s->state = s->peer_stored ? BTPOLICY_IDLE : BTPOLICY_UNUSED;
}

enum btpolicy_security btpolicy_security_failed(struct btpolicy *p, uint8_t slot,
						enum btpolicy_failure why)
{
	struct btpolicy_slot *s = &p->slots[slot];

	if (s->peer_stored) {
		return why == BTPOLICY_FAILURE_KEY_MISSING ? BTPOLICY_BOND_LOST
							   : BTPOLICY_SECURITY_FAILED;
	}
	return why == BTPOLICY_FAILURE_REFUSAL ? BTPOLICY_PAIRING_REFUSED : BTPOLICY_SECURITY_FAILED;
}

bool btpolicy_scan(const struct btpolicy *p, bool window_open)
{
	return window_open && !setting_up(p);
}

size_t btpolicy_reconnect_targets(const struct btpolicy *p, bool window_open,
				  const struct btlist *l, uint64_t now_ms,
				  struct btpolicy_target out[BTPOLICY_STORED_MAX])
{
	size_t n = 0;

	if (window_open || setting_up(p) || dropping(p)) {
		return 0;
	}
	for (uint8_t i = 0; i < l->count; i++) {
		const struct btlist_entry *e = &l->entries[i];
		uint8_t slot;

		if (!can_reconnect(e)) {
			continue;
		}
		slot = stored_slot(p, e->addr, now_ms);
		if (slot != DEVICE_NO_SLOT) {
			memcpy(out[n].addr, e->addr, BTPOLICY_ADDR_LEN);
			out[n].slot = slot;
			n++;
		}
	}
	return n;
}

bool btpolicy_pairs_by_clicks(enum device_kind kind, bool bolt)
{
	return bolt && kind == DEVICE_KIND_MOUSE;
}

uint32_t btpolicy_click_passkey(uint32_t passkey)
{
	return passkey % (1u << DIAG_CLICK_PASSKEY_BITS);
}

uint8_t btpolicy_seed(struct btpolicy *p, const uint8_t addr[BTPOLICY_ADDR_LEN],
		      enum device_kind kind)
{
	for (uint8_t slot = 0; slot < BT_LINKS; slot++) {
		struct btpolicy_slot *s = &p->slots[slot];

		if (s->state == BTPOLICY_UNUSED) {
			s->state = BTPOLICY_IDLE;
			s->kind = kind;
			s->order = BT_LINKS - slot;
			memcpy(s->peer, addr, BTPOLICY_ADDR_LEN);
			return slot;
		}
	}
	return DEVICE_NO_SLOT;
}

void btpolicy_forgotten(struct btpolicy *p, const uint8_t addr[BTPOLICY_ADDR_LEN])
{
	uint8_t slot = btpolicy_slot_of(p, addr);
	struct btpolicy_slot *s;

	if (slot == DEVICE_NO_SLOT) {
		return;
	}
	s = &p->slots[slot];
	s->peer_stored = false;
	if (s->state == BTPOLICY_IDLE) {
		s->state = BTPOLICY_UNUSED;
	}
}

void btpolicy_seed_all(struct btpolicy *p, const struct btlist *l)
{
	for (uint8_t i = 0; i < l->count; i++) {
		const struct btlist_entry *e = &l->entries[i];

		if (can_reconnect(e) &&
		    btpolicy_seed(p, e->addr, (enum device_kind)e->kind) == DEVICE_NO_SLOT) {
			return;
		}
	}
}

void btpolicy_pressed(struct btpolicy *p, uint8_t slot)
{
	struct btpolicy_slot *s = &p->slots[slot];

	if (s->state == BTPOLICY_READY) {
		s->order = ++p->events;
		s->pressed_order = s->order;
	}
}
