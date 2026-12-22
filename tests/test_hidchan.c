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

static struct hidpp_msg error_for(struct hidpp_msg request)
{
	return (struct hidpp_msg){.device = DEVICE, .feature = HIDPP_ERROR,
				  .function = request.feature, .params = {request.function, 0x02},
				  .is_long = true};
}

static struct hidpp_msg next(struct hidchan *c, uint64_t now)
{
	struct hidpp_msg m = {0};

	CHECK(hidchan_next(c, DEVICE, now, &m));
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

static enum hidchan_host_result from_host(struct hidchan *c, const struct hidpp_msg *h,
					  uint64_t now)
{
	struct hidpp_msg reply;

	return hidchan_from_host(c, h, now, &reply);
}

static struct hidchan_rx rx(struct hidchan *c, struct hidpp_msg m)
{
	struct device_battery b = DEVICE_BATTERY_UNKNOWN;
	struct hidchan_rx out;

	hidchan_rx(c, &b, &m, &out);
	return out;
}

static void keyboard(struct hidchan *c)
{
	hidchan_init(c, DEVICE_KIND_KEYBOARD, RETRY);
	hidpp_start(&c->run);
}

static void test_a_host_request_goes_out_when_the_run_has_nothing(void)
{
	struct hidchan c;
	struct hidpp_msg h = host_request(0x05, 1);
	struct hidpp_msg m;

	hidchan_init(&c, DEVICE_KIND_KEYBOARD, RETRY);
	CHECK_EQ(from_host(&c, &h, 0), HIDCHAN_ACCEPTED);
	m = next(&c, 0);
	CHECK(is_host(&m));
	CHECK_EQ(m.feature, 0x05);
	CHECK(!hidchan_next(&c, DEVICE, 10, &m));
}

static void test_the_run_and_the_host_take_turns(void)
{
	struct hidchan c;
	struct hidpp_msg h = host_request(0x05, 1);
	struct hidpp_msg m;

	keyboard(&c);
	m = next(&c, 0);
	CHECK(is_run(&m));
	CHECK_EQ(from_host(&c, &h, 0), HIDCHAN_ACCEPTED);
	rx(&c, (struct hidpp_msg){.device = DEVICE, .feature = 0x00, .function = 0x01,
				  .params = {0x08}, .is_long = true});
	m = next(&c, 10);
	CHECK(is_host(&m));
	rx(&c, (struct hidpp_msg){.device = DEVICE, .feature = 0x05,
				  .function = (uint8_t)(1 << 4 | HOST_SW), .is_long = true});
	CHECK_EQ(from_host(&c, &h, 0), HIDCHAN_ACCEPTED);
	m = next(&c, 20);
	CHECK(is_run(&m));
}

static void test_nothing_more_is_given_while_a_request_waits_to_be_taken(void)
{
	struct hidchan c;
	struct hidpp_msg h = host_request(0x05, 1);
	struct hidpp_msg m;

	keyboard(&c);
	CHECK_EQ(from_host(&c, &h, 0), HIDCHAN_ACCEPTED);
	CHECK(hidchan_next(&c, DEVICE, 0, &m));
	CHECK(is_run(&m));
	CHECK(!hidchan_next(&c, DEVICE, 10, &m));
	hidchan_taken(&c, 10);
	CHECK(!hidchan_next(&c, DEVICE, 20, &m));
}

static void test_an_untaken_request_is_given_again(void)
{
	struct hidchan c;
	struct hidpp_msg h = host_request(0x05, 1);
	struct hidpp_msg m;

	hidchan_init(&c, DEVICE_KIND_KEYBOARD, RETRY);
	CHECK_EQ(from_host(&c, &h, 0), HIDCHAN_ACCEPTED);
	CHECK(hidchan_next(&c, DEVICE, 0, &m));
	CHECK(is_host(&m));
	hidchan_untaken(&c);
	CHECK(hidchan_next(&c, DEVICE, 10, &m));
	CHECK(is_host(&m));
}

static void test_a_host_request_out_frees_the_channel_at_its_retry_time_and_is_not_sent_again(void)
{
	struct hidchan c;
	struct hidpp_msg h = host_request(0x05, 1);
	struct hidpp_msg m;

	hidchan_init(&c, DEVICE_KIND_KEYBOARD, RETRY);
	CHECK_EQ(from_host(&c, &h, 0), HIDCHAN_ACCEPTED);
	next(&c, 0);
	CHECK(!hidchan_next(&c, DEVICE, RETRY - 1, &m));
	CHECK(!hidchan_next(&c, DEVICE, RETRY, &m));
	CHECK_EQ(from_host(&c, &h, 0), HIDCHAN_ACCEPTED);
	m = next(&c, RETRY + 1);
	CHECK(is_host(&m));
}

static void test_an_error_for_the_host_request_frees_the_channel(void)
{
	struct hidchan c;
	struct hidpp_msg h = host_request(0x05, 1);
	struct hidpp_msg m;

	hidchan_init(&c, DEVICE_KIND_KEYBOARD, RETRY);
	CHECK_EQ(from_host(&c, &h, 0), HIDCHAN_ACCEPTED);
	next(&c, 0);
	rx(&c, error_for(h));
	CHECK_EQ(from_host(&c, &h, 0), HIDCHAN_ACCEPTED);
	m = next(&c, 10);
	CHECK(is_host(&m));
}

static void test_an_event_does_not_free_the_channel(void)
{
	struct hidchan c;
	struct hidpp_msg h = host_request(0x05, 1);
	struct hidpp_msg m;

	hidchan_init(&c, DEVICE_KIND_KEYBOARD, RETRY);
	CHECK_EQ(from_host(&c, &h, 0), HIDCHAN_ACCEPTED);
	next(&c, 0);
	rx(&c, (struct hidpp_msg){.device = DEVICE, .feature = 0x05, .function = 0x00,
				  .is_long = true});
	CHECK_EQ(from_host(&c, &h, 10), HIDCHAN_REFUSED);
	CHECK(!hidchan_next(&c, DEVICE, 10, &m));
}

static void test_a_host_request_after_the_one_out_ran_out_of_time_is_taken(void)
{
	struct hidchan c;
	struct hidpp_msg h = host_request(0x05, 1);
	struct hidpp_msg m;

	hidchan_init(&c, DEVICE_KIND_KEYBOARD, RETRY);
	CHECK_EQ(from_host(&c, &h, 0), HIDCHAN_ACCEPTED);
	next(&c, 0);
	CHECK_EQ(from_host(&c, &h, RETRY - 1), HIDCHAN_REFUSED);
	CHECK_EQ(from_host(&c, &h, RETRY), HIDCHAN_ACCEPTED);
	m = next(&c, RETRY);
	CHECK(is_host(&m));
}

static void test_a_second_host_request_waits_behind_one_not_yet_sent(void)
{
	struct hidchan c;
	struct hidpp_msg h = host_request(0x05, 1);

	keyboard(&c);
	next(&c, 0);
	CHECK_EQ(from_host(&c, &h, 0), HIDCHAN_ACCEPTED);
	CHECK_EQ(from_host(&c, &h, 0), HIDCHAN_REFUSED);
}

static void test_a_drop_returns_a_waiting_host_request(void)
{
	struct hidchan c;
	struct hidpp_msg h = host_request(0x05, 1);
	struct hidpp_msg unanswered;

	keyboard(&c);
	next(&c, 0);
	CHECK_EQ(from_host(&c, &h, 0), HIDCHAN_ACCEPTED);
	CHECK(hidchan_drop(&c, &unanswered));
	CHECK_EQ(unanswered.feature, 0x05);
	CHECK(!hidchan_drop(&c, &unanswered));
}

static void test_a_drop_returns_a_host_request_out(void)
{
	struct hidchan c;
	struct hidpp_msg h = host_request(0x05, 1);
	struct hidpp_msg unanswered;

	hidchan_init(&c, DEVICE_KIND_KEYBOARD, RETRY);
	CHECK_EQ(from_host(&c, &h, 0), HIDCHAN_ACCEPTED);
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
	CHECK_EQ(from_host(&c, &h, 0), HIDCHAN_ACCEPTED);
	CHECK(!hidchan_next(&c, DEVICE, 10, &m));
	m = next(&c, RETRY);
	CHECK(is_host(&m));
}

#define WHEEL_AT 0x0d

static void mouse_before_its_set(struct hidchan *c)
{
	hidchan_init(c, DEVICE_KIND_MOUSE, RETRY);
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
	CHECK_EQ(from_host(&c, &h, 0), HIDCHAN_ACCEPTED);
	m = next(&c, 40);
	CHECK(is_host(&m));
	rx(&c, (struct hidpp_msg){.device = DEVICE, .feature = WHEEL_AT,
				  .function = (uint8_t)(2 << 4 | HOST_SW), .params = {0x02},
				  .is_long = true});
	CHECK(!hidchan_next(&c, DEVICE, 50, &m));
	CHECK_EQ(hidpp_wheel_steps(&c.run), 8);
}

static void test_a_changed_retry_time_applies_to_the_request_out(void)
{
	struct hidchan c;
	struct hidpp_msg m;

	keyboard(&c);
	next(&c, 0);
	hidchan_set_retry(&c, 2 * RETRY);
	CHECK(!hidchan_next(&c, DEVICE, RETRY, &m));
	CHECK(hidchan_next(&c, DEVICE, 2 * RETRY, &m));
}

#define CONTROLS_AT 0x08

static void keyboard_with_controls(struct hidchan *c)
{
	keyboard(c);
	next(c, 0);
	rx(c, (struct hidpp_msg){.device = DEVICE, .feature = 0x00, .function = 0x01,
				 .params = {CONTROLS_AT}, .is_long = true});
}

static void test_an_undivert_of_a_diverted_key_is_answered_in_the_devices_place(void)
{
	struct hidchan c;
	struct hidpp_msg reply;
	struct hidpp_msg h = host_request(0x05, 1);
	/* setCidReporting for the brightness up key with only the divert-valid bit set. */
	struct hidpp_msg undivert = {.device = DEVICE, .feature = CONTROLS_AT,
				     .function = (uint8_t)(3 << 4 | HOST_SW),
				     .params = {0x00, 0xc8, 0x02}, .is_long = true};

	keyboard_with_controls(&c);
	CHECK_EQ(hidchan_from_host(&c, &undivert, 10, &reply), HIDCHAN_ANSWERED);
	CHECK_EQ(reply.feature, CONTROLS_AT);
	CHECK_EQ(reply.function, undivert.function);
	CHECK_EQ(from_host(&c, &h, 10), HIDCHAN_ACCEPTED);
}

static void test_a_device_notice_is_given_for_the_host(void)
{
	struct hidchan c;
	struct hidchan_rx out;
	struct device_battery b = DEVICE_BATTERY_UNKNOWN;
	struct hidpp_msg notice = {.device = DEVICE, .feature = 0x07, .function = 0x00,
				   .params = {0x64}, .is_long = true};

	keyboard(&c);
	hidchan_rx(&c, &b, &notice, &out);
	CHECK(out.for_host);
	CHECK_EQ(out.host.feature, 0x07);
	CHECK_EQ(out.host.params[0], 0x64);
}

static void drop_out(struct hidchan *c, const struct hidpp_msg *h)
{
	struct hidpp_msg unanswered;

	hidchan_init(c, DEVICE_KIND_KEYBOARD, RETRY);
	CHECK_EQ(from_host(c, h, 0), HIDCHAN_ACCEPTED);
	next(c, 0);
	CHECK(hidchan_drop(c, &unanswered));
}

static void test_a_late_answer_to_a_dropped_host_request_is_kept_from_the_host(void)
{
	struct hidchan c;
	struct hidpp_msg h = host_request(0x05, 1);

	drop_out(&c, &h);
	CHECK(!rx(&c, host_request(0x05, 1)).for_host);
}

static void test_a_late_error_for_a_dropped_host_request_is_kept_from_the_host(void)
{
	struct hidchan c;
	struct hidpp_msg h = host_request(0x05, 1);

	drop_out(&c, &h);
	CHECK(!rx(&c, error_for(host_request(0x05, 1))).for_host);
}

static void test_only_the_dropped_requests_answer_is_kept_from_the_host(void)
{
	struct hidchan c;
	struct hidpp_msg h = host_request(0x05, 1);

	drop_out(&c, &h);
	CHECK(rx(&c, host_request(0x06, 1)).for_host);
	CHECK(rx(&c, (struct hidpp_msg){.device = DEVICE, .feature = 0x05, .function = 0x00,
					    .is_long = true})
		      .for_host);
	CHECK(!rx(&c, host_request(0x05, 1)).for_host);
	CHECK(rx(&c, host_request(0x05, 1)).for_host);
}

static void test_an_answer_to_the_same_request_sent_again_reaches_the_host(void)
{
	struct hidchan c;
	struct hidpp_msg h = host_request(0x05, 1);

	drop_out(&c, &h);
	CHECK_EQ(from_host(&c, &h, 10), HIDCHAN_ACCEPTED);
	next(&c, 10);
	CHECK(rx(&c, host_request(0x05, 1)).for_host);
}

static void test_a_drop_before_the_request_went_out_keeps_nothing_from_the_host(void)
{
	struct hidchan c;
	struct hidpp_msg h = host_request(0x05, 1);
	struct hidpp_msg unanswered;

	keyboard(&c);
	next(&c, 0);
	CHECK_EQ(from_host(&c, &h, 0), HIDCHAN_ACCEPTED);
	CHECK(hidchan_drop(&c, &unanswered));
	CHECK(rx(&c, host_request(0x05, 1)).for_host);
}

static void test_a_drop_of_a_host_request_handed_over_keeps_its_answer_from_the_host(void)
{
	struct hidchan c;
	struct hidpp_msg h = host_request(0x05, 1);
	struct hidpp_msg m;
	struct hidpp_msg unanswered;

	hidchan_init(&c, DEVICE_KIND_KEYBOARD, RETRY);
	CHECK_EQ(from_host(&c, &h, 0), HIDCHAN_ACCEPTED);
	CHECK(hidchan_next(&c, DEVICE, 0, &m));
	CHECK(hidchan_drop(&c, &unanswered));
	hidchan_taken(&c, 10);
	CHECK(!rx(&c, host_request(0x05, 1)).for_host);
}

static void test_a_late_answer_does_not_free_the_channel_for_another_request_out(void)
{
	struct hidchan c;
	struct hidpp_msg a = host_request(0x05, 1);
	struct hidpp_msg b = host_request(0x06, 1);
	struct hidpp_msg m;

	drop_out(&c, &a);
	CHECK_EQ(from_host(&c, &b, 10), HIDCHAN_ACCEPTED);
	next(&c, 10);
	CHECK(!rx(&c, host_request(0x05, 1)).for_host);
	CHECK_EQ(from_host(&c, &a, 20), HIDCHAN_REFUSED);
	CHECK(!hidchan_next(&c, DEVICE, 20, &m));
	CHECK(rx(&c, host_request(0x06, 1)).for_host);
	CHECK_EQ(from_host(&c, &a, 30), HIDCHAN_ACCEPTED);
}

static void test_replies_to_the_dongles_own_requests_stay_in_it(void)
{
	struct hidchan c;

	keyboard(&c);
	next(&c, 0);
	CHECK(!rx(&c, (struct hidpp_msg){.device = DEVICE, .feature = 0x00,
					     .function = HIDPP_SOFTWARE_ID, .params = {0x08},
					     .is_long = true})
		       .for_host);
	CHECK(!rx(&c, error_for((struct hidpp_msg){.feature = 0x05,
						       .function = 0x10 | HIDPP_SOFTWARE_ID}))
		       .for_host);
}

int main(void)
{
	RUN(test_a_host_request_goes_out_when_the_run_has_nothing);
	RUN(test_the_run_and_the_host_take_turns);
	RUN(test_nothing_more_is_given_while_a_request_waits_to_be_taken);
	RUN(test_an_untaken_request_is_given_again);
	RUN(test_a_host_request_out_frees_the_channel_at_its_retry_time_and_is_not_sent_again);
	RUN(test_an_error_for_the_host_request_frees_the_channel);
	RUN(test_an_event_does_not_free_the_channel);
	RUN(test_a_host_request_after_the_one_out_ran_out_of_time_is_taken);
	RUN(test_a_second_host_request_waits_behind_one_not_yet_sent);
	RUN(test_a_drop_returns_a_waiting_host_request);
	RUN(test_a_drop_returns_a_host_request_out);
	RUN(test_a_drop_with_no_host_request_returns_nothing);
	RUN(test_a_host_request_is_taken_while_the_run_is_mid_setup);
	RUN(test_a_host_wheel_set_taken_before_the_runs_turn_means_no_run_set);
	RUN(test_a_changed_retry_time_applies_to_the_request_out);
	RUN(test_an_undivert_of_a_diverted_key_is_answered_in_the_devices_place);
	RUN(test_a_device_notice_is_given_for_the_host);
	RUN(test_a_late_answer_to_a_dropped_host_request_is_kept_from_the_host);
	RUN(test_a_late_error_for_a_dropped_host_request_is_kept_from_the_host);
	RUN(test_only_the_dropped_requests_answer_is_kept_from_the_host);
	RUN(test_an_answer_to_the_same_request_sent_again_reaches_the_host);
	RUN(test_a_drop_before_the_request_went_out_keeps_nothing_from_the_host);
	RUN(test_a_drop_of_a_host_request_handed_over_keeps_its_answer_from_the_host);
	RUN(test_a_late_answer_does_not_free_the_channel_for_another_request_out);
	RUN(test_replies_to_the_dongles_own_requests_stay_in_it);
	return TEST_EXIT();
}
