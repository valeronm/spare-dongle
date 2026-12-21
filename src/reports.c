#include <string.h>
#include "reports.h"

#define MODIFIERS_BYTE (REPORT_MODIFIER_FIRST / 8)
#define BOOT_FIRST_SLOT 2

void reports_init(struct reports *r)
{
	memset(r, 0, sizeof(*r));
	for (int kind = 0; kind < REPORT_KINDS; kind++) {
		r->current[kind].tag = kind;
	}
	r->boot.kind = REPORT_USB_BOOT;
	r->nkro.kind = REPORT_USB_NKRO;
}

enum report_iface reports_iface(enum report_usb_kind kind)
{
	switch (kind) {
	case REPORT_USB_BOOT:
		return REPORT_IFACE_KEYBOARD;
	case REPORT_USB_MOUSE:
		return REPORT_IFACE_MOUSE;
	default:
		return REPORT_IFACE_EXTRA;
	}
}

static int clamp(int value, int min, int max)
{
	return value < min ? min : value > max ? max : value;
}

/* The usage a consumer or system report holds; 0 for another kind. */
static uint16_t usage_of(const struct report *r)
{
	switch (r->tag) {
	case REPORT_CONSUMER:
		return r->consumer;
	case REPORT_SYSTEM:
		return r->system;
	default:
		return 0;
	}
}

static bool has_key(const uint8_t keys[REPORT_KEYS_LEN], unsigned usage)
{
	return keys[usage / 8] & (1u << (usage % 8));
}

bool reports_key_held(const struct report *r, uint8_t usage)
{
	return has_key(r->keyboard, usage);
}

static void hold(uint8_t keys[REPORT_KEYS_LEN], unsigned usage)
{
	keys[usage / 8] |= 1u << (usage % 8);
}

struct report reports_held_keys(uint8_t modifiers, const uint8_t slots[REPORT_KEY_SLOTS])
{
	struct report r = {.tag = REPORT_KEYBOARD};

	r.keyboard[MODIFIERS_BYTE] = modifiers;
	for (int i = 0; i < REPORT_KEY_SLOTS; i++) {
		if (slots[i] >= REPORT_KEY_FIRST) {
			hold(r.keyboard, slots[i]);
		}
	}
	return r;
}

bool reports_keys_empty(const struct report *r)
{
	for (size_t i = 0; i < sizeof(r->keyboard); i++) {
		if (r->keyboard[i] != 0) {
			return false;
		}
	}
	return true;
}

bool reports_pressed(const struct report *r, size_t n)
{
	for (size_t i = 0; i < n; i++) {
		switch (r[i].tag) {
		case REPORT_KEYBOARD:
			if (!reports_keys_empty(&r[i])) {
				return true;
			}
			break;
		case REPORT_MOUSE:
			if (r[i].mouse.buttons || r[i].mouse.x || r[i].mouse.y || r[i].mouse.wheel ||
			    r[i].mouse.pan) {
				return true;
			}
			break;
		default:
			if (usage_of(&r[i]) != 0) {
				return true;
			}
			break;
		}
	}
	return false;
}

static struct report_usb to_usb(const struct report *r)
{
	switch (r->tag) {
	case REPORT_CONSUMER:
		return (struct report_usb){.kind = REPORT_USB_CONSUMER, .usage = r->consumer};
	case REPORT_SYSTEM:
		return (struct report_usb){.kind = REPORT_USB_SYSTEM, .usage = r->system};
	default:
		return (struct report_usb){.kind = REPORT_USB_MOUSE, .mouse = r->mouse};
	}
}

static bool has_motion(const struct report *r)
{
	const struct report_mouse *m = &r->mouse;

	return r->tag == REPORT_MOUSE && (m->x || m->y || m->wheel || m->pan);
}

/* The sender takes a report off the queue before sending it, so the last queued report is unsent
 * and a mouse report with the same buttons can still add its motion to it. */
static bool merged_into_last(struct report_queue *q, const struct report_usb *next)
{
	struct report_mouse *last;

	if (next->kind != REPORT_USB_MOUSE || q->count == 0) {
		return false;
	}
	last = &q->items[(q->head + q->count - 1) % REPORTS_QUEUE_LEN].report.mouse;
	if (last->buttons != next->mouse.buttons) {
		return false;
	}
	last->x = (int16_t)clamp(last->x + next->mouse.x, INT16_MIN, INT16_MAX);
	last->y = (int16_t)clamp(last->y + next->mouse.y, INT16_MIN, INT16_MAX);
	last->wheel = (int8_t)clamp(last->wheel + next->mouse.wheel, INT8_MIN, INT8_MAX);
	last->pan = (int8_t)clamp(last->pan + next->mouse.pan, INT8_MIN, INT8_MAX);
	return true;
}

static void push(struct reports *r, const struct report_usb *item, struct report_stamp stamp)
{
	struct report_queue *q = &r->queues[reports_iface(item->kind)];

	if (merged_into_last(q, item)) {
		return;
	}
	if (q->count == REPORTS_QUEUE_LEN) {
		/* The host skips the oldest intermediate state. */
		q->head = (q->head + 1) % REPORTS_QUEUE_LEN;
		q->count--;
		r->merges++;
	}
	q->items[(q->head + q->count) % REPORTS_QUEUE_LEN] =
		(struct report_entry){.report = *item, .stamp = stamp};
	q->count++;
}

static bool same_state(const struct report *a, const struct report *b)
{
	if (a->tag == REPORT_KEYBOARD) {
		return memcmp(a->keyboard, b->keyboard, sizeof(a->keyboard)) == 0;
	}
	if (a->tag == REPORT_MOUSE) {
		return a->mouse.buttons == b->mouse.buttons;
	}
	return usage_of(a) == usage_of(b);
}

static unsigned queue(struct reports *r, const struct report_usb *item, struct report_stamp stamp)
{
	if (r->live) {
		push(r, item, stamp);
	}
	return 1u << reports_iface(item->kind);
}

static void place_boot(const uint8_t was[REPORT_KEYS_LEN], const uint8_t keys[REPORT_KEYS_LEN],
		       const uint8_t old_boot[REPORT_KEYBOARD_LEN], uint8_t boot[REPORT_KEYBOARD_LEN])
{
	int slot = BOOT_FIRST_SLOT;

	memset(boot, 0, REPORT_KEYBOARD_LEN);
	boot[0] = keys[MODIFIERS_BYTE];
	for (int i = BOOT_FIRST_SLOT; i < REPORT_KEYBOARD_LEN; i++) {
		if (old_boot[i] != 0 && has_key(keys, old_boot[i])) {
			boot[i] = old_boot[i];
		}
	}
	for (unsigned byte = 0; byte < REPORT_KEYS_LEN; byte++) {
		unsigned fresh = byte == MODIFIERS_BYTE ? 0 : keys[byte] & ~was[byte] & 0xffu;

		for (unsigned usage = byte * 8; fresh != 0; usage++, fresh >>= 1) {
			if (!(fresh & 1)) {
				continue;
			}
			while (slot < REPORT_KEYBOARD_LEN && boot[slot] != 0) {
				slot++;
			}
			if (slot == REPORT_KEYBOARD_LEN) {
				return;
			}
			boot[slot] = (uint8_t)usage;
		}
	}
}

static void nkro_of(const uint8_t keys[REPORT_KEYS_LEN], const uint8_t boot[REPORT_KEYBOARD_LEN],
		    uint8_t nkro[REPORT_NKRO_LEN])
{
	memcpy(nkro, keys, REPORT_NKRO_LEN);
	for (int i = BOOT_FIRST_SLOT; i < REPORT_KEYBOARD_LEN; i++) {
		if (boot[i] < REPORT_NKRO_KEYS) {
			nkro[boot[i] / 8] &= (uint8_t)~(1u << (boot[i] % 8));
		}
	}
}

static unsigned update_keys(struct reports *r, const struct report *next, struct report_stamp stamp)
{
	struct report *current = &r->current[REPORT_KEYBOARD];
	uint8_t boot[REPORT_KEYBOARD_LEN];
	uint8_t nkro[REPORT_NKRO_LEN];
	unsigned changed = 0;

	place_boot(current->keyboard, next->keyboard, r->boot.boot, boot);
	nkro_of(next->keyboard, boot, nkro);
	*current = *next;
	if (memcmp(boot, r->boot.boot, sizeof(boot)) != 0) {
		memcpy(r->boot.boot, boot, sizeof(boot));
		changed |= queue(r, &r->boot, stamp);
	}
	if (memcmp(nkro, r->nkro.nkro, sizeof(nkro)) != 0) {
		memcpy(r->nkro.nkro, nkro, sizeof(nkro));
		changed |= queue(r, &r->nkro, stamp);
	}
	return changed;
}

static struct report keys_held_anywhere(const struct reports *r)
{
	struct report all = {.tag = REPORT_KEYBOARD};

	for (int slot = 0; slot < DEVICE_SLOTS; slot++) {
		for (size_t i = 0; i < sizeof(all.keyboard); i++) {
			all.keyboard[i] |= r->held[slot].keys[i];
		}
	}
	return all;
}

static struct report buttons_held_anywhere(const struct reports *r)
{
	struct report all = {.tag = REPORT_MOUSE};

	for (int slot = 0; slot < DEVICE_SLOTS; slot++) {
		all.mouse.buttons |= r->held[slot].buttons;
	}
	return all;
}

static struct report usage_report(report_Tag kind, uint16_t usage)
{
	if (kind == REPORT_CONSUMER) {
		return (struct report){.tag = REPORT_CONSUMER, .consumer = usage};
	}
	return (struct report){.tag = REPORT_SYSTEM, .system = usage};
}

static void prefer(uint16_t *best, uint16_t usage, uint16_t shown)
{
	if (usage != 0 && (*best == 0 || usage == shown)) {
		*best = usage;
	}
}

/* A report holds one usage: the one just pressed, or else the one shown while a source still holds
 * it, or else any source's. */
static struct report usage_shown(const struct reports *r, report_Tag kind, uint16_t pressed)
{
	uint16_t shown;
	uint16_t best = 0;

	if (pressed != 0) {
		return usage_report(kind, pressed);
	}
	shown = usage_of(&r->current[kind]);
	for (int slot = 0; slot < DEVICE_SLOTS; slot++) {
		const struct report_held *h = &r->held[slot];

		if (kind == REPORT_CONSUMER) {
			prefer(&best, h->consumer, shown);
			prefer(&best, h->diverted, shown);
		} else {
			prefer(&best, h->system, shown);
		}
	}
	return usage_report(kind, best);
}

static unsigned send(struct reports *r, const struct report *merged, struct report_stamp stamp)
{
	struct report_usb out = to_usb(merged);

	if (same_state(&r->current[merged->tag], merged)) {
		return 0;
	}
	r->current[merged->tag] = *merged;
	return queue(r, &out, stamp);
}

static unsigned send_held(struct reports *r, report_Tag kind, struct report_stamp stamp)
{
	struct report merged;

	switch (kind) {
	case REPORT_KEYBOARD:
		merged = keys_held_anywhere(r);
		return update_keys(r, &merged, stamp);
	case REPORT_MOUSE:
		merged = buttons_held_anywhere(r);
		break;
	default:
		merged = usage_shown(r, kind, 0);
		break;
	}
	return send(r, &merged, stamp);
}

static unsigned update_usage(struct reports *r, uint16_t *held, report_Tag kind, uint16_t usage,
			     struct report_stamp stamp)
{
	struct report next = usage_report(kind, usage);
	struct report merged;

	*held = report_usage_declared(&next) ? usage : 0;
	merged = usage_shown(r, kind, *held);
	return send(r, &merged, stamp);
}

unsigned reports_update(struct reports *r, uint8_t slot, const struct report *next,
			struct report_stamp stamp)
{
	struct report_held *h = &r->held[slot];
	struct report merged;
	struct report_usb out;

	switch (next->tag) {
	case REPORT_KEYBOARD:
		memcpy(h->keys, next->keyboard, sizeof(h->keys));
		return send_held(r, REPORT_KEYBOARD, stamp);
	case REPORT_MOUSE:
		h->buttons = next->mouse.buttons;
		merged = buttons_held_anywhere(r);
		if (same_state(&r->current[REPORT_MOUSE], &merged) && !has_motion(next)) {
			return 0;
		}
		r->current[REPORT_MOUSE] = merged;
		out = to_usb(next);
		out.mouse.buttons = merged.mouse.buttons;
		return queue(r, &out, stamp);
	case REPORT_CONSUMER:
		return update_usage(r, &h->consumer, REPORT_CONSUMER, next->consumer, stamp);
	default:
		return update_usage(r, &h->system, REPORT_SYSTEM, next->system, stamp);
	}
}

unsigned reports_update_diverted(struct reports *r, uint8_t slot, uint16_t usage,
				 struct report_stamp stamp)
{
	return update_usage(r, &r->held[slot].diverted, REPORT_CONSUMER, usage, stamp);
}

static unsigned send_all_held(struct reports *r)
{
	unsigned changed = 0;

	for (int kind = 0; kind < REPORT_KINDS; kind++) {
		changed |= send_held(r, kind, REPORT_UNSTAMPED);
	}
	return changed;
}

unsigned reports_release_device(struct reports *r, uint8_t slot)
{
	r->held[slot] = (struct report_held){0};
	return send_all_held(r);
}

unsigned reports_release_device_keys(struct reports *r, uint8_t slot)
{
	r->held[slot] = (struct report_held){.buttons = r->held[slot].buttons};
	return send_all_held(r);
}

void reports_release_all(struct reports *r)
{
	memset(r->held, 0, sizeof(r->held));
	send_all_held(r);
}

bool reports_any_held(const struct reports *r)
{
	for (int kind = 0; kind < REPORT_KINDS; kind++) {
		struct report released = {.tag = kind};

		if (!same_state(&r->current[kind], &released)) {
			return true;
		}
	}
	return false;
}

void reports_set_live(struct reports *r, bool live)
{
	if (live == r->live) {
		return;
	}
	r->live = live;
	for (int iface = 0; iface < REPORT_IFACES; iface++) {
		r->queues[iface].head = 0;
		r->queues[iface].count = 0;
	}
	if (live) {
		push(r, &r->boot, REPORT_UNSTAMPED);
		for (int kind = 0; kind < REPORT_KINDS; kind++) {
			struct report_usb out;

			if (kind == REPORT_KEYBOARD) {
				continue;
			}
			out = to_usb(&r->current[kind]);
			push(r, &out, REPORT_UNSTAMPED);
		}
		push(r, &r->nkro, REPORT_UNSTAMPED);
	}
}

bool reports_peek(const struct reports *r, enum report_iface iface, struct report_entry *out)
{
	const struct report_queue *q = &r->queues[iface];

	if (q->count == 0) {
		return false;
	}
	*out = q->items[q->head];
	return true;
}

void reports_pop(struct reports *r, enum report_iface iface)
{
	struct report_queue *q = &r->queues[iface];

	if (q->count > 0) {
		q->head = (q->head + 1) % REPORTS_QUEUE_LEN;
		q->count--;
	}
}

void reports_delivered(struct reports *r, const struct report_entry *sent, uint32_t now_us)
{
	struct report_latency *l;
	uint32_t delay_us;

	if (sent->stamp.slot >= DEVICE_SLOTS) {
		return;
	}
	l = &r->latency[sent->stamp.slot];
	delay_us = now_us - sent->stamp.received_us;
	l->count++;
	l->sum_us += delay_us;
	if (delay_us > l->max_us) {
		l->max_us = delay_us;
	}
	if (delay_us > l->untaken_max_us) {
		l->untaken_max_us = delay_us;
	}
}

uint32_t reports_take_latency_max_us(struct reports *r, uint8_t slot)
{
	uint32_t max_us = r->latency[slot].untaken_max_us;

	r->latency[slot].untaken_max_us = 0;
	return max_us;
}

uint32_t reports_latency_average_us(const struct report_latency *l)
{
	return l->count == 0 ? UINT32_MAX : (uint32_t)(l->sum_us / l->count);
}

static size_t encode_mouse(const struct report_mouse *m, bool boot, uint8_t out[REPORT_MOUSE_LEN])
{
	int max = boot ? INT8_MAX : INT16_MAX;
	int x = clamp(m->x, -max, max);
	int y = clamp(m->y, -max, max);

	out[0] = (uint8_t)m->buttons;
	if (boot) {
		out[1] = (uint8_t)x;
		out[2] = (uint8_t)y;
		return REPORT_MOUSE_BOOT_LEN;
	}
	out[1] = (uint8_t)(m->buttons >> 8);
	out[2] = (uint8_t)x;
	out[3] = (uint8_t)((uint16_t)x >> 8);
	out[4] = (uint8_t)y;
	out[5] = (uint8_t)((uint16_t)y >> 8);
	out[6] = (uint8_t)clamp(m->wheel, -INT8_MAX, INT8_MAX);
	out[7] = (uint8_t)clamp(m->pan, -INT8_MAX, INT8_MAX);
	return REPORT_MOUSE_LEN;
}

_Static_assert(REPORT_KEYBOARD_LEN <= REPORT_USB_MAX_LEN && REPORT_MOUSE_LEN <= REPORT_USB_MAX_LEN,
	       "REPORT_USB_MAX_LEN is not the longest report");

size_t reports_encode(const struct report_usb *r, bool mouse_boot,
		      uint8_t out[REPORT_USB_MAX_LEN])
{
	switch (r->kind) {
	case REPORT_USB_BOOT:
		memcpy(out, r->boot, REPORT_KEYBOARD_LEN);
		return REPORT_KEYBOARD_LEN;
	case REPORT_USB_MOUSE:
		return encode_mouse(&r->mouse, mouse_boot, out);
	case REPORT_USB_NKRO:
		out[0] = REPORT_EXTRA_ID_KEYS;
		memcpy(&out[1], r->nkro, REPORT_NKRO_LEN);
		return REPORT_EXTRA_LEN;
	case REPORT_USB_CONSUMER:
	case REPORT_USB_SYSTEM:
		out[0] = r->kind == REPORT_USB_CONSUMER ? REPORT_EXTRA_ID_CONSUMER
							: REPORT_EXTRA_ID_SYSTEM;
		out[1] = r->usage & 0xff;
		out[2] = r->usage >> 8;
		return REPORT_EXTRA_USAGE_LEN;
	}
	return 0;
}

int8_t reports_scale_wheel(int *carry, int value, int from_steps, int to_steps)
{
	int total = *carry + value * to_steps;
	int out = total / from_steps;

	*carry = total - out * from_steps;
	return (int8_t)clamp(out, -INT8_MAX, INT8_MAX);
}

void reports_mute_buttons(bool *muted, struct report *r)
{
	if (r->tag != REPORT_MOUSE || !*muted) {
		return;
	}
	if (r->mouse.buttons == 0) {
		*muted = false;
	}
	r->mouse.buttons = 0;
}
