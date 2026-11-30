#ifndef RADIOGAP_H
#define RADIOGAP_H

#include <stdbool.h>
#include <stdint.h>

struct radiogap {
	bool heard;
	uint32_t last_us;
	bool waiting;
	uint32_t waiting_since_us;
	/* Off periods the wait bound let through, which neither a frame nor quiet allowed. */
	uint32_t forced;
};

/* received_us is when the frame arrived, from clock_now_us. */
void radiogap_frame(struct radiogap *g, uint32_t received_us);
/* Whether the receiver may go off now; the caller turns it off when this returns true. */
bool radiogap_allows(struct radiogap *g, uint32_t now_us);

#endif
