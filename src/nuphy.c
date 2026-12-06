#include <string.h>
#include "nuphy.h"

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
