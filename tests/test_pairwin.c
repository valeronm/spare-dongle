#include "test.h"
#include "pairwin.h"

static void test_a_window_is_closed_until_opened(void)
{
	struct pairwin w = {0};

	CHECK(!pairwin_is_open(&w, false, 0));
	CHECK(!pairwin_is_open(&w, false, 100000));
}

static void test_a_window_runs_for_30_s(void)
{
	struct pairwin w = {0};

	pairwin_open(&w, DIAG_PAIR_WINDOW_MS, 5000);
	CHECK(pairwin_is_open(&w, false, 5000));
	CHECK(pairwin_is_open(&w, false, 5000 + DIAG_PAIR_WINDOW_MS - 1));
	CHECK(!pairwin_is_open(&w, false, 5000 + DIAG_PAIR_WINDOW_MS));
}

static void test_an_open_window_counts_its_seconds_left_rounded_up(void)
{
	struct pairwin w = {0};

	pairwin_open(&w, DIAG_PAIR_WINDOW_MS, 5000);
	CHECK_EQ(pairwin_left_s(&w, false, 5000), DIAG_PAIR_WINDOW_MS / 1000);
	CHECK_EQ(pairwin_left_s(&w, false, 5001), DIAG_PAIR_WINDOW_MS / 1000);
	CHECK_EQ(pairwin_left_s(&w, false, 6000), DIAG_PAIR_WINDOW_MS / 1000 - 1);
	CHECK_EQ(pairwin_left_s(&w, false, 5000 + DIAG_PAIR_WINDOW_MS - 1), 1);
	CHECK_EQ(pairwin_left_s(&w, false, 5000 + DIAG_PAIR_WINDOW_MS), 0);
}

static void test_a_window_runs_across_a_clock_wrap(void)
{
	struct pairwin w = {0};

	pairwin_open(&w, DIAG_PAIR_WINDOW_MS, UINT64_MAX - 1000);
	CHECK(pairwin_is_open(&w, false, 1000));
	CHECK(!pairwin_is_open(&w, false, DIAG_PAIR_WINDOW_MS));
}

static void test_opening_again_restarts_the_30_s(void)
{
	struct pairwin w = {0};

	pairwin_open(&w, DIAG_PAIR_WINDOW_MS, 0);
	pairwin_open(&w, DIAG_PAIR_WINDOW_MS, 20000);
	CHECK(pairwin_is_open(&w, false, 20000 + DIAG_PAIR_WINDOW_MS - 1));
}

static void test_a_pairing_closes_a_timed_window(void)
{
	struct pairwin w = {0};

	pairwin_open(&w, DIAG_PAIR_WINDOW_MS, 0);
	pairwin_close(&w);
	CHECK(!pairwin_is_open(&w, false, 1));
}

static void test_a_timed_window_running_out_is_reported_once(void)
{
	struct pairwin w = {0};

	pairwin_open(&w, DIAG_PAIR_WINDOW_MS, 0);
	CHECK(!pairwin_ran_out(&w, false, DIAG_PAIR_WINDOW_MS - 1));
	CHECK(pairwin_ran_out(&w, false, DIAG_PAIR_WINDOW_MS));
	CHECK(!pairwin_ran_out(&w, false, DIAG_PAIR_WINDOW_MS + 1));
}

static void test_a_window_closed_early_does_not_run_out(void)
{
	struct pairwin w = {0};

	pairwin_open(&w, DIAG_PAIR_WINDOW_MS, 0);
	pairwin_close(&w);
	CHECK(!pairwin_ran_out(&w, false, DIAG_PAIR_WINDOW_MS));
}

static void test_a_window_opened_for_a_length_runs_that_long(void)
{
	struct pairwin w = {0};

	pairwin_open(&w, 60000, 1000);
	CHECK(pairwin_is_open(&w, false, 60999));
	CHECK(!pairwin_is_open(&w, false, 61000));
}

static void test_a_window_stays_open_past_its_30_s_while_a_device_pairs(void)
{
	struct pairwin w = {0};

	pairwin_open(&w, DIAG_PAIR_WINDOW_MS, 0);
	CHECK(pairwin_is_open(&w, true, 10 * DIAG_PAIR_WINDOW_MS));
	CHECK(!pairwin_ran_out(&w, true, 10 * DIAG_PAIR_WINDOW_MS));
	CHECK_EQ(pairwin_window(&w, true, 10 * DIAG_PAIR_WINDOW_MS), DIAG_WINDOW_PAIRING);
}

static void test_a_closed_window_stays_closed_while_a_device_pairs(void)
{
	struct pairwin w = {0};

	CHECK(!pairwin_is_open(&w, true, 0));
	CHECK_EQ(pairwin_window(&w, true, 0), DIAG_WINDOW_CLOSED);
	CHECK(!pairwin_ran_out(&w, true, 0));
}

static void test_closing_tells_whether_the_window_was_open(void)
{
	struct pairwin w = {0};

	CHECK(!pairwin_close(&w));
	pairwin_open(&w, DIAG_PAIR_WINDOW_MS, 0);
	CHECK(pairwin_close(&w));
	CHECK(!pairwin_close(&w));
}

static void test_a_window_counts_nothing_closed_or_while_a_device_pairs(void)
{
	struct pairwin w = {0};

	CHECK_EQ(pairwin_left_s(&w, false, 0), 0);
	pairwin_open(&w, DIAG_PAIR_WINDOW_MS, 0);
	CHECK_EQ(pairwin_left_s(&w, true, 1000), 0);
	pairwin_close(&w);
	CHECK_EQ(pairwin_left_s(&w, false, 1000), 0);
}

int main(void)
{
	RUN(test_a_window_opened_for_a_length_runs_that_long);
	RUN(test_a_window_is_closed_until_opened);
	RUN(test_a_window_runs_for_30_s);
	RUN(test_an_open_window_counts_its_seconds_left_rounded_up);
	RUN(test_a_window_runs_across_a_clock_wrap);
	RUN(test_opening_again_restarts_the_30_s);
	RUN(test_a_pairing_closes_a_timed_window);
	RUN(test_a_timed_window_running_out_is_reported_once);
	RUN(test_a_window_closed_early_does_not_run_out);
	RUN(test_a_window_stays_open_past_its_30_s_while_a_device_pairs);
	RUN(test_a_closed_window_stays_closed_while_a_device_pairs);
	RUN(test_closing_tells_whether_the_window_was_open);
	RUN(test_a_window_counts_nothing_closed_or_while_a_device_pairs);
	return TEST_EXIT();
}
