#include <string.h>
#include "test.h"
#include "crash.h"

static void a_kept_crash_is_taken_once(void)
{
	struct crash_trace t;
	struct crash c = {0};

	memset(&t, 0xa5, sizeof(t));
	crash_keep(&t, CRASH_REASON_STACK_OVERFLOW, 0x0003a1c4);
	CHECK(crash_take(&t, &c));
	CHECK_EQ(c.reason, CRASH_REASON_STACK_OVERFLOW);
	CHECK_EQ(c.pc, 0x0003a1c4);
	CHECK(!crash_take(&t, &c));
}

static void ram_no_crash_was_kept_in_gives_none(void)
{
	static const uint8_t fills[] = {0x00, 0xa5, 0xff};
	struct crash c;

	for (size_t i = 0; i < sizeof(fills); i++) {
		struct crash_trace t;

		memset(&t, fills[i], sizeof(t));
		CHECK(!crash_take(&t, &c));
	}
}

static void a_trace_changed_by_the_bootloader_gives_none(void)
{
	struct crash c;

	for (size_t byte = 0; byte < sizeof(struct crash_trace); byte++) {
		struct crash_trace t;

		crash_keep(&t, CRASH_REASON_OTHER, 0x00026010);
		((uint8_t *)&t)[byte] ^= 0x40;
		CHECK(!crash_take(&t, &c));
	}
}

int main(void)
{
	RUN(a_kept_crash_is_taken_once);
	RUN(ram_no_crash_was_kept_in_gives_none);
	RUN(a_trace_changed_by_the_bootloader_gives_none);
	return TEST_EXIT();
}
