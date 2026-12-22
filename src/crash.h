#ifndef CRASH_H
#define CRASH_H

#include <stdbool.h>
#include <stdint.h>

#include "diagwire.h"

/* Kept in RAM through a restart, where a bootloader or a power loss can leave anything. */
struct crash_trace {
	uint32_t reason;
	uint32_t pc;
	uint32_t check;
};

struct crash {
	/* An enum crash_reason. */
	uint8_t reason;
	uint32_t pc;
};

void crash_keep(volatile struct crash_trace *t, enum crash_reason reason, uint32_t pc);
/* Moves the kept crash to out; false when there is none. */
bool crash_take(volatile struct crash_trace *t, struct crash *out);

#endif
