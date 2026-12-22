#include "crash.h"

#define MARK 0x43525348u

static uint32_t check_of(uint32_t reason, uint32_t pc)
{
	return ~(MARK ^ reason ^ pc);
}

void crash_keep(volatile struct crash_trace *t, enum crash_reason reason, uint32_t pc)
{
	t->reason = reason;
	t->pc = pc;
	t->check = check_of(reason, pc);
}

bool crash_take(volatile struct crash_trace *t, struct crash *out)
{
	uint32_t reason = t->reason;
	uint32_t pc = t->pc;
	bool kept = t->check == check_of(reason, pc);

	t->check = 0;
	if (kept) {
		*out = (struct crash){.reason = (uint8_t)reason, .pc = pc};
	}
	return kept;
}
