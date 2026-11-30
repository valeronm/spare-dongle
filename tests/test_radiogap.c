#include <stdint.h>
#include "test.h"
#include "radiogap.h"

static void test_allows_with_nothing_heard_since_boot(void)
{
	struct radiogap g = {0};

	CHECK(radiogap_allows(&g, 5));
}

static void test_allows_right_after_a_frame(void)
{
	struct radiogap g = {0};

	radiogap_frame(&g, 10000);
	CHECK(radiogap_allows(&g, 10000));
	CHECK(radiogap_allows(&g, 10999));
}

static void test_refuses_between_frames(void)
{
	struct radiogap g = {0};

	radiogap_frame(&g, 10000);
	CHECK(!radiogap_allows(&g, 11000));
	CHECK(!radiogap_allows(&g, 12000));
	CHECK(!radiogap_allows(&g, 35000));
}

static void test_allows_once_the_air_is_quiet(void)
{
	struct radiogap g = {0};

	radiogap_frame(&g, 10000);
	CHECK(!radiogap_allows(&g, 39999));
	CHECK(radiogap_allows(&g, 40000));
	CHECK_EQ(g.forced, 0);
}

static void test_a_new_frame_opens_the_next_gap(void)
{
	struct radiogap g = {0};

	radiogap_frame(&g, 10000);
	CHECK(!radiogap_allows(&g, 15000));
	radiogap_frame(&g, 20000);
	CHECK(radiogap_allows(&g, 20400));
	CHECK_EQ(g.forced, 0);
}

static void test_a_refused_period_runs_after_waiting_50_ms(void)
{
	struct radiogap g = {0};
	uint32_t t = 100000;

	/* Frames every 10 ms, each taken 2 ms late. */
	for (int i = 0; i < 5; i++, t += 10000) {
		radiogap_frame(&g, t);
		CHECK(!radiogap_allows(&g, t + 2000));
	}
	radiogap_frame(&g, t);
	CHECK(radiogap_allows(&g, t + 2000));
	CHECK_EQ(g.forced, 1);
}

static void test_an_allowed_period_ends_the_wait(void)
{
	struct radiogap g = {0};

	radiogap_frame(&g, 10000);
	CHECK(!radiogap_allows(&g, 12000));
	radiogap_frame(&g, 20000);
	CHECK(radiogap_allows(&g, 20100));
	radiogap_frame(&g, 60000);
	CHECK(!radiogap_allows(&g, 62100));
	CHECK_EQ(g.forced, 0);
}

static void test_the_rule_holds_across_the_clock_wrap(void)
{
	struct radiogap g = {0};

	radiogap_frame(&g, UINT32_MAX - 200);
	CHECK(radiogap_allows(&g, 300));
	CHECK(!radiogap_allows(&g, 5000));
}

int main(void)
{
	RUN(test_allows_with_nothing_heard_since_boot);
	RUN(test_allows_right_after_a_frame);
	RUN(test_refuses_between_frames);
	RUN(test_allows_once_the_air_is_quiet);
	RUN(test_a_new_frame_opens_the_next_gap);
	RUN(test_a_refused_period_runs_after_waiting_50_ms);
	RUN(test_an_allowed_period_ends_the_wait);
	RUN(test_the_rule_holds_across_the_clock_wrap);
	return TEST_EXIT();
}
