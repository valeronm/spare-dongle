#include <string.h>
#include "nuphy.h"

#define DESCRIPTOR_STRING 3

static uint16_t le16(const uint8_t *p)
{
	return (uint16_t)(p[0] | (p[1] << 8));
}

_Static_assert(NUPHY_KEYBOARD_LEN == REPORT_KEYBOARD_LEN,
	       "a NuPhy keyboard frame is a boot report");

static void held_keys(const struct nuphy_keys *k, struct report *out)
{
	*out = reports_held_keys(k->boot[0], &k->boot[2]);
	out->keyboard[REPORT_MODIFIER_FIRST / 8] |= k->nkro.modifiers;
	for (size_t i = 0; i < NUPHY_NKRO_LEN; i++) {
		out->keyboard[i] |= k->nkro.keys[i];
	}
	out->keyboard[0] &= (uint8_t)~((1u << REPORT_KEY_FIRST) - 1);
}

bool nuphy_report(struct nuphy_keys *k, const struct nuphy_msg *m, struct report *out)
{
	switch (m->tag) {
	case NUPHY_MSG_KEYBOARD:
		memcpy(k->boot, m->keyboard, sizeof(k->boot));
		held_keys(k, out);
		return true;
	case NUPHY_MSG_NKRO:
		k->nkro = m->nkro;
		held_keys(k, out);
		return true;
	case NUPHY_MSG_MOUSE:
		*out = (struct report){.tag = REPORT_MOUSE, .mouse = m->mouse};
		return true;
	case NUPHY_MSG_CONSUMER:
		*out = (struct report){.tag = REPORT_CONSUMER, .consumer = m->consumer};
		return true;
	case NUPHY_MSG_SYSTEM:
		*out = (struct report){.tag = REPORT_SYSTEM, .system = m->system};
		return true;
	default:
		return false;
	}
}

static bool starts_descriptor(const uint8_t *chunk)
{
	return chunk[1] == DESCRIPTOR_STRING && chunk[0] >= NUPHY_NAME_HEADER &&
	       chunk[0] <= NUPHY_NAME_BLOCK_MAX && chunk[0] % 2 == 0;
}

/* The keyboard sends the name its dongle shows on USB. */
static void trim_dongle(uint8_t *name, size_t len)
{
	static const char suffix[] = " Dongle";
	size_t n = sizeof(suffix) - 1;

	if (len >= n && memcmp(&name[len - n], suffix, n) == 0) {
		memset(&name[len - n], 0, n);
	}
}

bool nuphy_name_add(struct nuphy_name *n, const uint8_t chunk[NUPHY_NAME_CHUNK])
{
	uint8_t name[NUPHY_NAME_MAX] = {0};
	uint8_t *out = name;

	if (starts_descriptor(chunk)) {
		n->held = 0;
	} else if (n->held == 0) {
		return false;
	}
	memcpy(&n->block[n->held], chunk, NUPHY_NAME_CHUNK);
	n->held += NUPHY_NAME_CHUNK;
	if (n->held < n->block[0]) {
		return false;
	}

	for (size_t i = NUPHY_NAME_HEADER; i < n->block[0]; i += 2) {
		uint16_t unit = le16(&n->block[i]);

		*out++ = unit >= 0x20 && unit <= 0x7e ? (uint8_t)unit : '?';
	}
	trim_dongle(name, (size_t)(out - name));
	n->held = 0;
	if (memcmp(name, n->name, sizeof(name)) == 0) {
		return false;
	}
	memcpy(n->name, name, sizeof(name));
	return true;
}
