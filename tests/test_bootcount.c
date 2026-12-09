#include "test.h"
#include "bootcount.h"

static int boots_until_giving_up(uint32_t kept)
{
	for (int boot = 1; boot <= 2 * BOOTCOUNT_LIMIT; boot++) {
		struct bootcount b = bootcount_next(kept);

		if (b.give_up) {
			return boot;
		}
		kept = b.kept;
	}
	return 0;
}

static void test_the_limits_boot_gives_up(void)
{
	CHECK_EQ(boots_until_giving_up(BOOTCOUNT_CLEARED), BOOTCOUNT_LIMIT);
}

static void test_a_word_counted_by_nothing_else_is_a_first_boot(void)
{
	/* RAM holds anything after a power-on. */
	const uint32_t words[] = {0x00000000u, 0xffffffffu, 0xdeadbeefu,
				  bootcount_next(bootcount_next(0).kept).kept & 0xffu};

	for (size_t i = 0; i < sizeof(words) / sizeof(words[0]); i++) {
		CHECK(!bootcount_next(words[i]).give_up);
		CHECK_EQ(boots_until_giving_up(words[i]), BOOTCOUNT_LIMIT);
	}
}

int main(void)
{
	RUN(test_the_limits_boot_gives_up);
	RUN(test_a_word_counted_by_nothing_else_is_a_first_boot);
	return TEST_EXIT();
}
