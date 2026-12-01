#include <string.h>
#include "test.h"
#include "hidchan.h"

#define DEVICE 0xff
#define RETRY 1000
#define HOST_SW 0x0b

static struct hidpp_msg host_request(uint8_t feature, uint8_t function)
{
	return (struct hidpp_msg){.device = DEVICE, .feature = feature,
				  .function = (uint8_t)(function << 4 | HOST_SW), .is_long = true};
}

static struct hidpp_msg next(struct hidchan *c, uint64_t now)
{
	struct hidpp_msg m = {0};

	CHECK(hidchan_next(c, DEVICE, now, RETRY, &m));
	hidchan_taken(c, now);
	return m;
}

static bool is_host(const struct hidpp_msg *m)
{
	return (m->function & 0x0f) == HOST_SW;
}

static bool is_run(const struct hidpp_msg *m)
{
	return (m->function & 0x0f) == HIDPP_SOFTWARE_ID;
}

static void rx(struct hidchan *c, struct hidpp_msg m)
{
	struct device_battery b = DEVICE_BATTERY_UNKNOWN;
	uint16_t usage;

	hidchan_rx(c, &b, &m, &usage);
}

static void keyboard(struct hidchan *c)
{
	hidchan_init(c, DEVICE_KIND_KEYBOARD);
	hidpp_start(&c->run);
}

static void test_a_host_request_goes_out_when_the_run_has_nothing(void)
{
	struct hidchan c;
	struct hidpp_msg h = host_request(0x05, 1);
	struct hidpp_msg m;

	hidchan_init(&c, DEVICE_KIND_KEYBOARD);
	CHECK(hidchan_from_host(&c, &h, 0, RETRY));
	m = next(&c, 0);
	CHECK(is_host(&m));
	CHECK_EQ(m.feature, 0x05);
	CHECK(!hidchan_next(&c, DEVICE, 10, RETRY, &m));
}

static void test_nothing_goes_out_while_the_runs_request_is_out(void)
{
	struct hidchan c;
	struct hidpp_msg h = host_request(0x05, 1);
	struct hidpp_msg m;

	keyboard(&c);
	m = next(&c, 0);
	CHECK(is_run(&m));
	CHECK(hidchan_from_host(&c, &h, 0, RETRY));
	CHECK(!hidchan_next(&c, DEVICE, 10, RETRY, &m));
}

static void test_the_run_and_the_host_take_turns(void)
{
	struct hidchan c;
	struct hidpp_msg h = host_request(0x05, 1);
	struct hidpp_msg m;

	keyboard(&c);
	m = next(&c, 0);
	CHECK(is_run(&m));
	CHECK(hidchan_from_host(&c, &h, 0, RETRY));
	rx(&c, (struct hidpp_msg){.device = DEVICE, .feature = 0x00, .function = 0x01,
				  .params = {0x08}, .is_long = true});
	m = next(&c, 10);
	CHECK(is_host(&m));
	rx(&c, (struct hidpp_msg){.device = DEVICE, .feature = 0x05,
				  .function = (uint8_t)(1 << 4 | HOST_SW), .is_long = true});
	CHECK(hidchan_from_host(&c, &h, 0, RETRY));
	m = next(&c, 20);
	CHECK(is_run(&m));
}

static void test_an_untaken_request_is_given_again(void)
{
	struct hidchan c;
	struct hidpp_msg h = host_request(0x05, 1);
	struct hidpp_msg m;

	hidchan_init(&c, DEVICE_KIND_KEYBOARD);
	CHECK(hidchan_from_host(&c, &h, 0, RETRY));
	CHECK(hidchan_next(&c, DEVICE, 0, RETRY, &m));
	CHECK(is_host(&m));
	CHECK(hidchan_next(&c, DEVICE, 10, RETRY, &m));
	CHECK(is_host(&m));
}

static void test_a_host_request_out_frees_the_channel_at_its_retry_time_and_is_not_sent_again(void)
{
	struct hidchan c;
	struct hidpp_msg h = host_request(0x05, 1);
	struct hidpp_msg m;

	hidchan_init(&c, DEVICE_KIND_KEYBOARD);
	CHECK(hidchan_from_host(&c, &h, 0, RETRY));
	next(&c, 0);
	CHECK(!hidchan_next(&c, DEVICE, RETRY - 1, RETRY, &m));
	CHECK(!hidchan_next(&c, DEVICE, RETRY, RETRY, &m));
	CHECK(hidchan_from_host(&c, &h, 0, RETRY));
	m = next(&c, RETRY + 1);
	CHECK(is_host(&m));
}

static void test_an_error_for_the_host_request_frees_the_channel(void)
{
	struct hidchan c;
	struct hidpp_msg h = host_request(0x05, 1);
	struct hidpp_msg m;

	hidchan_init(&c, DEVICE_KIND_KEYBOARD);
	CHECK(hidchan_from_host(&c, &h, 0, RETRY));
	next(&c, 0);
	rx(&c, (struct hidpp_msg){.device = DEVICE, .feature = 0xff, .function = 0x05,
				  .params = {(uint8_t)(1 << 4 | HOST_SW), 0x02}, .is_long = true});
	CHECK(hidchan_from_host(&c, &h, 0, RETRY));
	m = next(&c, 10);
	CHECK(is_host(&m));
}

static void test_an_event_does_not_free_the_channel(void)
{
	struct hidchan c;
	struct hidpp_msg h = host_request(0x05, 1);
	struct hidpp_msg m;

	hidchan_init(&c, DEVICE_KIND_KEYBOARD);
	CHECK(hidchan_from_host(&c, &h, 0, RETRY));
	next(&c, 0);
	rx(&c, (struct hidpp_msg){.device = DEVICE, .feature = 0x05, .function = 0x00,
				  .is_long = true});
	CHECK(!hidchan_from_host(&c, &h, 10, RETRY));
	CHECK(!hidchan_next(&c, DEVICE, 10, RETRY, &m));
}

static void test_a_host_request_after_the_one_out_ran_out_of_time_is_taken(void)
{
	struct hidchan c;
	struct hidpp_msg h = host_request(0x05, 1);
	struct hidpp_msg m;

	hidchan_init(&c, DEVICE_KIND_KEYBOARD);
	CHECK(hidchan_from_host(&c, &h, 0, RETRY));
	next(&c, 0);
	CHECK(!hidchan_from_host(&c, &h, RETRY - 1, RETRY));
	CHECK(hidchan_from_host(&c, &h, RETRY, RETRY));
	m = next(&c, RETRY);
	CHECK(is_host(&m));
}

static void test_a_second_host_request_waits_behind_one_not_yet_sent(void)
{
	struct hidchan c;
	struct hidpp_msg h = host_request(0x05, 1);

	keyboard(&c);
	next(&c, 0);
	CHECK(hidchan_from_host(&c, &h, 0, RETRY));
	CHECK(!hidchan_from_host(&c, &h, 0, RETRY));
}

static void test_replies_to_the_dongle_stay_in_it_and_the_rest_reach_the_host(void)
{
	struct hidpp_msg own = {.feature = 0x00, .function = 0x01};
	struct hidpp_msg own_error = {.feature = 0xff, .function = 0x00, .params = {0x01}};
	struct hidpp_msg host = {.feature = 0x05, .function = 0x1b};
	struct hidpp_msg event = {.feature = 0x05, .function = 0x00};

	CHECK(!hidchan_for_host(&own));
	CHECK(!hidchan_for_host(&own_error));
	CHECK(hidchan_for_host(&host));
	CHECK(hidchan_for_host(&event));
}

static void test_a_drop_returns_a_waiting_host_request(void)
{
	struct hidchan c;
	struct hidpp_msg h = host_request(0x05, 1);
	struct hidpp_msg unanswered;

	keyboard(&c);
	next(&c, 0);
	CHECK(hidchan_from_host(&c, &h, 0, RETRY));
	CHECK(hidchan_drop(&c, &unanswered));
	CHECK_EQ(unanswered.feature, 0x05);
	CHECK(!hidchan_drop(&c, &unanswered));
}

static void test_a_drop_returns_a_host_request_out(void)
{
	struct hidchan c;
	struct hidpp_msg h = host_request(0x05, 1);
	struct hidpp_msg unanswered;

	hidchan_init(&c, DEVICE_KIND_KEYBOARD);
	CHECK(hidchan_from_host(&c, &h, 0, RETRY));
	next(&c, 0);
	CHECK(hidchan_drop(&c, &unanswered));
	CHECK_EQ(unanswered.feature, 0x05);
}

static void test_a_drop_with_no_host_request_returns_nothing(void)
{
	struct hidchan c;
	struct hidpp_msg unanswered;

	keyboard(&c);
	next(&c, 0);
	CHECK(!hidchan_drop(&c, &unanswered));
}

static void test_a_host_request_is_taken_while_the_run_is_mid_setup(void)
{
	struct hidchan c;
	struct hidpp_msg h = host_request(0x05, 1);
	struct hidpp_msg m;

	keyboard(&c);
	next(&c, 0);
	CHECK(hidchan_from_host(&c, &h, 0, RETRY));
	CHECK(!hidchan_next(&c, DEVICE, 10, RETRY, &m));
	m = next(&c, RETRY);
	CHECK(is_host(&m));
}

#define WHEEL_AT 0x0d

static void mouse_before_its_set(struct hidchan *c)
{
	hidchan_init(c, DEVICE_KIND_MOUSE);
	hidpp_start(&c->run);
	next(c, 0);
	rx(c, (struct hidpp_msg){.device = DEVICE, .function = 0x01, .is_long = true});
	next(c, 10);
	rx(c, (struct hidpp_msg){.device = DEVICE, .function = 0x01, .is_long = true});
	next(c, 20);
	rx(c, (struct hidpp_msg){.device = DEVICE, .function = 0x01, .params = {WHEEL_AT},
				 .is_long = true});
	next(c, 30);
	rx(c, (struct hidpp_msg){.device = DEVICE, .feature = WHEEL_AT, .function = 0x01,
				 .params = {8}, .is_long = true});
}

static void test_a_host_wheel_set_taken_before_the_runs_turn_means_no_run_set(void)
{
	struct hidchan c;
	struct hidpp_msg h = host_request(WHEEL_AT, 2);
	struct hidpp_msg m;

	mouse_before_its_set(&c);
	h.params[0] = 0x02;
	CHECK(hidchan_from_host(&c, &h, 0, RETRY));
	m = next(&c, 40);
	CHECK(is_host(&m));
	rx(&c, (struct hidpp_msg){.device = DEVICE, .feature = WHEEL_AT,
				  .function = (uint8_t)(2 << 4 | HOST_SW), .params = {0x02},
				  .is_long = true});
	CHECK(!hidchan_next(&c, DEVICE, 50, RETRY, &m));
	CHECK_EQ(hidpp_wheel_steps(&c.run), 8);
}

int main(void)
{
	RUN(test_a_host_request_goes_out_when_the_run_has_nothing);
	RUN(test_nothing_goes_out_while_the_runs_request_is_out);
	RUN(test_the_run_and_the_host_take_turns);
	RUN(test_an_untaken_request_is_given_again);
	RUN(test_a_host_request_out_frees_the_channel_at_its_retry_time_and_is_not_sent_again);
	RUN(test_an_error_for_the_host_request_frees_the_channel);
	RUN(test_an_event_does_not_free_the_channel);
	RUN(test_a_host_request_after_the_one_out_ran_out_of_time_is_taken);
	RUN(test_a_second_host_request_waits_behind_one_not_yet_sent);
	RUN(test_replies_to_the_dongle_stay_in_it_and_the_rest_reach_the_host);
	RUN(test_a_drop_returns_a_waiting_host_request);
	RUN(test_a_drop_returns_a_host_request_out);
	RUN(test_a_drop_with_no_host_request_returns_nothing);
	RUN(test_a_host_request_is_taken_while_the_run_is_mid_setup);
	RUN(test_a_host_wheel_set_taken_before_the_runs_turn_means_no_run_set);
	return TEST_EXIT();
}
