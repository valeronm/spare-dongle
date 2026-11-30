#include "radiogap.h"

/* Keyboards measured send on a 10 ms grid, so the moment after a frame is the farthest from the
 * next one. */
#define RADIOGAP_AFTER_FRAME_US 1000
/* Longer than any frame grid measured. */
#define RADIOGAP_QUIET_US 30000
/* Bounds a survey when frames are taken late, as behind a USB backlog. */
#define RADIOGAP_WAIT_MAX_US 50000

void radiogap_frame(struct radiogap *g, uint32_t received_us)
{
	g->heard = true;
	g->last_us = received_us;
}

bool radiogap_allows(struct radiogap *g, uint32_t now_us)
{
	uint32_t since = now_us - g->last_us;
	bool open = !g->heard || since < RADIOGAP_AFTER_FRAME_US || since >= RADIOGAP_QUIET_US;

	if (!open && !g->waiting) {
		g->waiting = true;
		g->waiting_since_us = now_us;
	}
	if (!open && now_us - g->waiting_since_us < RADIOGAP_WAIT_MAX_US) {
		return false;
	}
	g->forced += !open;
	g->waiting = false;
	return true;
}
