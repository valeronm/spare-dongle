#include "test.h"
#include "wheelres.h"

static struct wheelres in_hires(void)
{
	struct wheelres w = {0};

	wheelres_event(&w, WHEELRES_BUS_RESET, 0);
	CHECK(wheelres_event(&w, WHEELRES_SET_HIRES, 100));
	return w;
}

static void test_a_dongle_starts_in_notches_until_the_host_sets_the_resolution(void)
{
	struct wheelres w = {0};

	CHECK(!wheelres_event(&w, WHEELRES_BUS_RESET, 0));
	CHECK(wheelres_event(&w, WHEELRES_SET_HIRES, 100));
	CHECK(!wheelres_event(&w, WHEELRES_SET_NOTCHES, 200));
}

static void test_an_error_reset_keeps_it(void)
{
	struct wheelres w = in_hires();

	CHECK(wheelres_event(&w, WHEELRES_BUS_RESET, 5000));
}

static void test_resets_in_a_row_keep_it(void)
{
	struct wheelres w = in_hires();

	for (uint64_t now = 5000; now < 5100; now += 20) {
		CHECK(wheelres_event(&w, WHEELRES_BUS_RESET, now));
	}
}

static void test_an_error_reset_keeps_notches(void)
{
	struct wheelres w = in_hires();

	wheelres_event(&w, WHEELRES_SET_NOTCHES, 4000);
	CHECK(!wheelres_event(&w, WHEELRES_BUS_RESET, 5000));
}

static void test_a_reset_after_a_suspend_clears_it(void)
{
	struct wheelres w = in_hires();

	CHECK(wheelres_event(&w, WHEELRES_BUS_SUSPENDED, 5000));
	CHECK(!wheelres_event(&w, WHEELRES_BUS_RESET, 60000));
	CHECK(!wheelres_event(&w, WHEELRES_BUS_RESET, 60050));
}

static void test_a_monitor_switch_that_shows_a_resume_before_the_reset_clears_it(void)
{
	struct wheelres w = in_hires();

	wheelres_event(&w, WHEELRES_BUS_SUSPENDED, 5000);
	CHECK(wheelres_event(&w, WHEELRES_BUS_RESUMED, 8000));
	CHECK(!wheelres_event(&w, WHEELRES_BUS_RESET, 8000));
}

static void test_a_monitor_switch_that_shows_a_resume_after_the_reset_clears_it(void)
{
	struct wheelres w = in_hires();

	wheelres_event(&w, WHEELRES_BUS_SUSPENDED, 5000);
	CHECK(!wheelres_event(&w, WHEELRES_BUS_RESET, 8000));
	CHECK(!wheelres_event(&w, WHEELRES_BUS_RESUMED, 8000));
}

static void test_a_resume_after_the_reset_does_not_count_against_the_next_one(void)
{
	struct wheelres w = in_hires();

	wheelres_event(&w, WHEELRES_BUS_SUSPENDED, 5000);
	wheelres_event(&w, WHEELRES_BUS_RESET, 8000);
	wheelres_event(&w, WHEELRES_BUS_RESUMED, 8000);
	wheelres_event(&w, WHEELRES_SET_HIRES, 8200);
	CHECK(wheelres_event(&w, WHEELRES_BUS_RESET, 8300));
}

static void test_a_suspend_and_resume_keep_it(void)
{
	struct wheelres w = in_hires();

	CHECK(wheelres_event(&w, WHEELRES_BUS_SUSPENDED, 5000));
	CHECK(wheelres_event(&w, WHEELRES_BUS_RESUMED, 9000));
}

static void test_only_a_reset_within_a_second_of_a_resume_clears_it(void)
{
	struct wheelres inside = in_hires();
	struct wheelres past = in_hires();

	wheelres_event(&inside, WHEELRES_BUS_SUSPENDED, 5000);
	wheelres_event(&inside, WHEELRES_BUS_RESUMED, 9000);
	CHECK(!wheelres_event(&inside, WHEELRES_BUS_RESET, 9999));

	wheelres_event(&past, WHEELRES_BUS_SUSPENDED, 5000);
	wheelres_event(&past, WHEELRES_BUS_RESUMED, 9000);
	CHECK(wheelres_event(&past, WHEELRES_BUS_RESET, 10000));
	CHECK(wheelres_event(&past, WHEELRES_BUS_RESET, 10050));
}

static void test_a_bus_that_suspends_again_after_a_resume_is_still_suspended(void)
{
	struct wheelres w = in_hires();

	wheelres_event(&w, WHEELRES_BUS_SUSPENDED, 5000);
	wheelres_event(&w, WHEELRES_BUS_RESUMED, 9000);
	wheelres_event(&w, WHEELRES_BUS_SUSPENDED, 9003);
	CHECK(!wheelres_event(&w, WHEELRES_BUS_RESET, 60000));
}

static void test_a_restart_that_suspends_and_resumes_the_bus_several_times_clears_it(void)
{
	struct wheelres w = in_hires();

	wheelres_event(&w, WHEELRES_BUS_SUSPENDED, 5000);
	wheelres_event(&w, WHEELRES_BUS_RESUMED, 198562);
	wheelres_event(&w, WHEELRES_BUS_SUSPENDED, 198625);
	wheelres_event(&w, WHEELRES_BUS_RESUMED, 198854);
	wheelres_event(&w, WHEELRES_BUS_SUSPENDED, 198916);
	CHECK(wheelres_event(&w, WHEELRES_BUS_RESUMED, 199962));
	CHECK(!wheelres_event(&w, WHEELRES_BUS_RESET, 199970));
	CHECK(wheelres_event(&w, WHEELRES_SET_HIRES, 200200));
	CHECK(wheelres_event(&w, WHEELRES_BUS_RESET, 330573));
}

static void test_the_host_that_sets_it_after_a_reset_wins(void)
{
	struct wheelres w = in_hires();

	wheelres_event(&w, WHEELRES_BUS_SUSPENDED, 5000);
	wheelres_event(&w, WHEELRES_BUS_RESET, 8000);
	CHECK(wheelres_event(&w, WHEELRES_SET_HIRES, 8200));
	CHECK(wheelres_event(&w, WHEELRES_BUS_RESET, 20000));
	CHECK(!wheelres_event(&w, WHEELRES_SET_NOTCHES, 20200));
}

static void test_configuration_0_clears_it(void)
{
	struct wheelres w = in_hires();

	CHECK(!wheelres_event(&w, WHEELRES_DECONFIGURED, 5000));
	CHECK(wheelres_event(&w, WHEELRES_SET_HIRES, 5200));
}

int main(void)
{
	RUN(test_a_dongle_starts_in_notches_until_the_host_sets_the_resolution);
	RUN(test_an_error_reset_keeps_it);
	RUN(test_resets_in_a_row_keep_it);
	RUN(test_an_error_reset_keeps_notches);
	RUN(test_a_reset_after_a_suspend_clears_it);
	RUN(test_a_monitor_switch_that_shows_a_resume_before_the_reset_clears_it);
	RUN(test_a_monitor_switch_that_shows_a_resume_after_the_reset_clears_it);
	RUN(test_a_resume_after_the_reset_does_not_count_against_the_next_one);
	RUN(test_a_suspend_and_resume_keep_it);
	RUN(test_only_a_reset_within_a_second_of_a_resume_clears_it);
	RUN(test_a_bus_that_suspends_again_after_a_resume_is_still_suspended);
	RUN(test_a_restart_that_suspends_and_resumes_the_bus_several_times_clears_it);
	RUN(test_the_host_that_sets_it_after_a_reset_wins);
	RUN(test_configuration_0_clears_it);
	return TEST_EXIT();
}
