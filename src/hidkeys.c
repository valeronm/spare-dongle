#include <string.h>

#include "hidkeys.h"

#define NO_USAGE (-1)

void hidkeys_reset(struct hidkeys *k)
{
	*k = (struct hidkeys){0};
}

static uint32_t bits_at(const uint8_t *data, uint32_t offset, uint8_t size)
{
	uint32_t v = 0;

	for (uint8_t i = 0; i < size; i++) {
		uint32_t bit = offset + i;

		if (data[bit / 8] & (1u << (bit % 8))) {
			v |= 1u << i;
		}
	}
	return v;
}

static bool fits(const struct hidmap_field *f, size_t len)
{
	return (size_t)f->bit_offset + (size_t)f->size * f->count <= len * 8;
}

static uint8_t *source_for(struct hidkeys *k, uint8_t report_id)
{
	for (uint8_t i = 0; i < k->count; i++) {
		if (k->sources[i].report_id == report_id) {
			return k->sources[i].down;
		}
	}
	if (k->count == HIDKEYS_SOURCES) {
		return NULL;
	}
	k->sources[k->count].report_id = report_id;
	return k->sources[k->count++].down;
}

/* The usage the field's value i reports as down, or NO_USAGE. */
static int32_t usage_at(const struct hidmap_field *f, const uint8_t *data, uint8_t i)
{
	uint32_t v = bits_at(data, f->bit_offset + (uint32_t)i * f->size, f->size);

	if (f->shape == HIDMAP_SHAPE_BITS) {
		return v ? (int32_t)f->usage_min + i : NO_USAGE;
	}
	if (v < f->logical_min || v > f->logical_max) {
		return NO_USAGE;
	}
	return (int32_t)(f->usage_min + v - f->logical_min);
}

static void keys_down(const struct hidmap_field *f, const uint8_t *data, uint8_t *down)
{
	for (uint8_t i = 0; i < f->count; i++) {
		int32_t usage = usage_at(f, data, i);

		if (usage >= REPORT_KEY_FIRST && usage <= UINT8_MAX) {
			down[usage / 8] |= 1u << (usage % 8);
		}
	}
}

static uint16_t first_usage(const struct hidmap_field *f, const uint8_t *data,
			    enum report_kind kind)
{
	for (uint8_t i = 0; i < f->count; i++) {
		int32_t usage = usage_at(f, data, i);

		if (usage > 0 && usage <= UINT16_MAX &&
		    reports_usage_declared(kind, (uint16_t)usage)) {
			return (uint16_t)usage;
		}
	}
	return 0;
}

static void keyboard_report(const struct hidkeys *k, struct report *out)
{
	*out = (struct report){.kind = REPORT_KEYBOARD};
	for (uint8_t i = 0; i < k->count; i++) {
		for (size_t byte = 0; byte < REPORT_KEYS_LEN; byte++) {
			out->keys[byte] |= k->sources[i].down[byte];
		}
	}
}

size_t hidkeys_translate(struct hidkeys *k, const struct hidmap *m, uint8_t report_id,
			 const uint8_t *data, size_t len, struct report out[REPORT_KINDS])
{
	bool carries[REPORT_KINDS] = {false};
	uint16_t usage[REPORT_KINDS] = {0};
	uint8_t *down = NULL;
	size_t n = 0;

	for (uint8_t i = 0; i < m->count; i++) {
		if (m->fields[i].report_id == report_id && !fits(&m->fields[i], len)) {
			return 0;
		}
	}
	for (uint8_t i = 0; i < m->count; i++) {
		const struct hidmap_field *f = &m->fields[i];
		enum report_kind kind = f->target == HIDMAP_TARGET_KEYBOARD   ? REPORT_KEYBOARD
					: f->target == HIDMAP_TARGET_CONSUMER ? REPORT_CONSUMER
								       : REPORT_SYSTEM;

		if (f->report_id != report_id) {
			continue;
		}
		if (kind != REPORT_KEYBOARD) {
			if (usage[kind] == 0) {
				usage[kind] = first_usage(f, data, kind);
			}
		} else {
			if (!down) {
				down = source_for(k, report_id);
				if (!down) {
					return 0;
				}
				memset(down, 0, sizeof(k->sources[0].down));
			}
			keys_down(f, data, down);
		}
		carries[kind] = true;
	}
	if (carries[REPORT_KEYBOARD]) {
		keyboard_report(k, &out[n++]);
	}
	if (carries[REPORT_CONSUMER]) {
		out[n++] = (struct report){
			.kind = REPORT_CONSUMER,
			.usage = usage[REPORT_CONSUMER],
		};
	}
	if (carries[REPORT_SYSTEM]) {
		out[n++] = (struct report){
			.kind = REPORT_SYSTEM,
			.usage = usage[REPORT_SYSTEM],
		};
	}
	return n;
}

static bool value_fits(const struct hidmap_value *v, size_t len)
{
	return (size_t)v->bit_offset + v->size <= len * 8;
}

static int32_t value_at(const struct hidmap_value *v, const uint8_t *data)
{
	uint32_t raw;

	if (v->size == 0) {
		return 0;
	}
	raw = bits_at(data, v->bit_offset, v->size);
	if (v->is_signed && (raw & (1u << (v->size - 1)))) {
		return (int32_t)raw - (int32_t)(1u << v->size);
	}
	return (int32_t)raw;
}

bool hidkeys_pointer(const struct hidmap_pointer *p, uint8_t report_id, const uint8_t *data,
		     size_t len, struct report *out)
{
	if (report_id != p->report_id || !value_fits(&p->buttons, len) || !value_fits(&p->x, len) ||
	    !value_fits(&p->y, len) || !value_fits(&p->wheel, len) || !value_fits(&p->pan, len)) {
		return false;
	}
	*out = (struct report){
		.kind = REPORT_MOUSE,
		.mouse = {
			.buttons = (uint16_t)value_at(&p->buttons, data),
			.x = (int16_t)reports_clamp(value_at(&p->x, data), -INT16_MAX, INT16_MAX),
			.y = (int16_t)reports_clamp(value_at(&p->y, data), -INT16_MAX, INT16_MAX),
			.wheel = (int8_t)reports_clamp(value_at(&p->wheel, data), -INT8_MAX,
							 INT8_MAX),
			.pan = (int8_t)reports_clamp(value_at(&p->pan, data), -INT8_MAX, INT8_MAX),
		},
	};
	return true;
}
