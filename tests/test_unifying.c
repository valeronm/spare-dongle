#include <string.h>
#include "test.h"
#include "unifying.h"

#define PIPE_0 unifying_place_pipe(0)

static const struct unifying_receiver receiver = {
	.base = {0xa1, 0xb2, 0xc3, 0xd4},
	.wpid = {0x88, 0x02},
};
static const uint8_t nonce[4] = {0x11, 0x22, 0x33, 0x44};
static const uint8_t other_nonce[4] = {0x99, 0x99, 0x99, 0x99};
static const uint8_t mx_keys[UNIFYING_NAME_MAX] = "MX Keys";

static void seal(uint8_t *frame, size_t len)
{
	uint8_t sum = 0;

	for (size_t i = 0; i + 1 < len; i++) {
		sum += frame[i];
	}
	frame[len - 1] = (uint8_t)(0 - sum);
}

static const struct unifying_frame *checked(const uint8_t *bytes, size_t len)
{
	static struct unifying_frame f;

	CHECK(unifying_frame_checked(bytes, len, &f));
	return &f;
}

static void request_1(uint8_t *f, uint8_t id, uint8_t caps)
{
	static const uint8_t head[] = {0x00, 0x5f, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00,
				       0x08, 0x40, 0x8b, 0x04, 0x00, 0x01};

	memset(f, 0, UNIFYING_FRAME_MAX);
	memcpy(f, head, sizeof(head));
	f[0] = id;
	f[14] = caps;
	seal(f, UNIFYING_FRAME_MAX);
}

static void request_1_of_type(uint8_t *f, uint8_t type)
{
	request_1(f, 0xe1, 0x05);
	f[13] = type;
	seal(f, UNIFYING_FRAME_MAX);
}

static void request_2(uint8_t *f, uint8_t id)
{
	static const uint8_t head[] = {0x00, 0x5f, 0x02, 0xd1, 0xd2, 0xd3, 0xd4,
				       0x51, 0x52, 0x53, 0x54, 0x1e, 0x40, 0x00, 0x00, 0x01};

	memset(f, 0, UNIFYING_FRAME_MAX);
	memcpy(f, head, sizeof(head));
	f[0] = id;
	seal(f, UNIFYING_FRAME_MAX);
}

static void request_3(uint8_t *f, uint8_t id)
{
	memset(f, 0, UNIFYING_FRAME_MAX);
	f[0] = id;
	f[1] = 0x5f;
	f[2] = 0x03;
	f[3] = 0x01;
	f[4] = 7;
	memcpy(&f[5], mx_keys, 7);
	seal(f, UNIFYING_FRAME_MAX);
}

static size_t feed_ev(struct unifying_pairing *p, const uint8_t *f, size_t len, uint64_t now,
		      uint8_t *reply, enum unifying_rx_event *ev)
{
	return unifying_pairing_rx(p, &receiver, nonce, checked(f, len), now, reply, ev);
}

static size_t feed(struct unifying_pairing *p, const uint8_t *f, size_t len, uint64_t now,
		   uint8_t *reply)
{
	enum unifying_rx_event ev;

	return feed_ev(p, f, len, now, reply, &ev);
}

static struct unifying_pairing open_pairing(void)
{
	struct unifying_pairing p = {0};

	unifying_pairing_open(&p, 0);
	return p;
}

static struct unifying_pairing open_pairing_with_device(void)
{
	static const struct unifying_device d = {0};
	struct unifying_pairing p = {0};

	unifying_pairing_restore(&p, 0, &d);
	unifying_pairing_open(&p, 0);
	return p;
}

static void pair_through_request_2(struct unifying_pairing *p)
{
	uint8_t f[UNIFYING_FRAME_MAX], reply[UNIFYING_FRAME_MAX];

	request_1(f, 0xe1, 0x05);
	feed(p, f, sizeof(f), 0, reply);
	request_2(f, 0xe1);
	feed(p, f, sizeof(f), 10, reply);
}

static void pair_fully(struct unifying_pairing *p)
{
	uint8_t f[UNIFYING_FRAME_MAX], reply[UNIFYING_FRAME_MAX];

	pair_through_request_2(p);
	request_3(f, 0x00);
	feed(p, f, sizeof(f), 20, reply);
}

static void restore_paired(struct unifying_pairing *p, struct unifying_device *d)
{
	struct unifying_pairing done = open_pairing();

	pair_fully(&done);
	*p = (struct unifying_pairing){0};
	*d = done.devices[0];
	unifying_pairing_restore(p, 0, d);
	unifying_pairing_open(p, 0);
}

static void start_second_attempt(struct unifying_pairing *p)
{
	uint8_t f[UNIFYING_FRAME_MAX], reply[UNIFYING_FRAME_MAX];
	enum unifying_rx_event ev;

	request_1(f, 0xe7, 0x05);
	unifying_pairing_rx(p, &receiver, other_nonce, checked(f, sizeof(f)), 1000, reply, &ev);
	request_2(f, 0xe7);
	feed(p, f, sizeof(f), 1010, reply);
}

static void test_checksum_is_the_negated_sum(void)
{
	static const uint8_t bytes[] = {0x01, 0x02, 0x03};

	CHECK_EQ(unifying_checksum(bytes, sizeof(bytes)), 0xfa);
}

static void test_checksum_check_tolerates_a_wrong_low_bit(void)
{
	uint8_t f[UNIFYING_FRAME_MAX];
	struct unifying_frame c;

	request_1(f, 0xe1, 0x05);
	CHECK(unifying_frame_checked(f, sizeof(f), &c));
	f[21] ^= 0x01;
	CHECK(unifying_frame_checked(f, sizeof(f), &c));
	f[21] ^= 0x02;
	CHECK(!unifying_frame_checked(f, sizeof(f), &c));
}

static void test_key_permutes_and_masks_the_key_data(void)
{
	static const uint8_t base[4] = {0, 1, 2, 3};
	static const uint8_t device_wpid[2] = {4, 5};
	static const uint8_t dongle_wpid[2] = {6, 7};
	static const uint8_t device_nonce[4] = {8, 9, 10, 11};
	static const uint8_t dongle_nonce[4] = {12, 13, 14, 15};
	static const uint8_t expected[16] = {0x07, 0xfe, 0x00, 0x03, 0x0a, 0xfd, 0x5c, 0x0e,
					     0x08, 0x06, 0xf3, 0x05, 0x0d, 0x5a, 0x04, 0x0b};
	uint8_t key[16];

	unifying_derive_key(key, base, device_wpid, dongle_wpid, device_nonce, dongle_nonce);
	CHECK_MEM(key, expected, 16);
}

static void test_request_1_is_answered_with_the_assigned_address(void)
{
	static const uint8_t expected[UNIFYING_FRAME_MAX] = {
		0xe1, 0x1f, 0x01, 0xa1, 0xb2, 0xc3, 0xd4, 0x07, 0x08, 0x88, 0x02,
		0x00, 0x00, 0x01, 0x05, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00};
	struct unifying_pairing p = open_pairing();
	uint8_t f[UNIFYING_FRAME_MAX], reply[UNIFYING_FRAME_MAX], want[UNIFYING_FRAME_MAX];
	size_t n;

	memcpy(want, expected, sizeof(want));
	seal(want, sizeof(want));
	request_1(f, 0xe1, 0x05);
	n = feed(&p, f, sizeof(f), 0, reply);
	CHECK_EQ(n, UNIFYING_FRAME_MAX);
	CHECK_EQ(p.attempt.state, UNIFYING_ANSWERED_1);
	CHECK_MEM(reply, want, UNIFYING_FRAME_MAX);
	CHECK_EQ(p.attempt.caps, 0x05);
	CHECK_EQ(p.attempt.dev.wpid[0], 0x40);
	CHECK_EQ(p.attempt.dev.wpid[1], 0x8b);
}

static void check_refused(struct unifying_pairing *p, const uint8_t *f, uint64_t now,
			  enum history_unifying_refused why)
{
	uint8_t reply[UNIFYING_FRAME_MAX];
	enum unifying_rx_event ev;
	const struct unifying_refusal *r;

	CHECK_EQ(feed_ev(p, f, UNIFYING_FRAME_MAX, now, reply, &ev), 0);
	CHECK_EQ(ev, UNIFYING_RX_REFUSED);
	r = unifying_last_refusal(p);
	CHECK_EQ(r->why, why);
	CHECK_EQ(r->type, f[13]);
	CHECK_EQ(r->wpid[0], f[9]);
	CHECK_EQ(r->wpid[1], f[10]);
}

static void test_request_1_without_the_unifying_bit_is_refused(void)
{
	struct unifying_pairing p = open_pairing();
	uint8_t f[UNIFYING_FRAME_MAX];

	request_1(f, 0xe1, 0x01);
	check_refused(&p, f, 0, HISTORY_UNIFYING_REFUSED_NOT_UNIFYING);
	CHECK_EQ(p.attempt.state, UNIFYING_IDLE);
}

static void test_request_1_from_a_pointing_device_is_answered(void)
{
	static const uint8_t pointing[] = {0x02, 0x08, 0x09};

	for (size_t i = 0; i < sizeof(pointing); i++) {
		struct unifying_pairing p = open_pairing();
		uint8_t f[UNIFYING_FRAME_MAX], reply[UNIFYING_FRAME_MAX];
		enum unifying_rx_event ev;

		request_1_of_type(f, pointing[i]);
		CHECK_EQ(feed_ev(&p, f, sizeof(f), 0, reply, &ev), UNIFYING_FRAME_MAX);
		CHECK_EQ(ev, UNIFYING_RX_ANSWERED_1);
		CHECK_EQ(reply[13], pointing[i]);
	}
}

static void test_the_m720s_captured_requests_pair_it_as_a_mouse(void)
{
	static const uint8_t requests[][UNIFYING_FRAME_MAX] = {
		{0x93, 0x5f, 0x01, 0x52, 0x77, 0x97, 0x58, 0x96, 0x08, 0x40, 0x5e,
		 0x04, 0x03, 0x02, 0x07, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x09},
		{0x93, 0x5f, 0x02, 0xea, 0x5b, 0x69, 0x23, 0x3b, 0x34, 0xee, 0x10,
		 0x1e, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0xaf},
		{0x00, 0x5f, 0x03, 0x01, 0x0e, 0x4d, 0x37, 0x32, 0x30, 0x20, 0x54,
		 0x72, 0x69, 0x61, 0x74, 0x68, 0x6c, 0x6f, 0x6e, 0x00, 0x00, 0xd4}};
	static const uint8_t serial[UNIFYING_SERIAL_LEN] = {0x3b, 0x34, 0xee, 0x10};
	struct unifying_pairing p = open_pairing();
	uint8_t reply[UNIFYING_FRAME_MAX];

	for (size_t i = 0; i < sizeof(requests) / sizeof(requests[0]); i++) {
		feed(&p, requests[i], sizeof(requests[i]), 10 * i, reply);
	}
	CHECK(p.stored[0]);
	CHECK_EQ(p.devices[0].type, 0x02);
	CHECK_EQ(p.devices[0].wpid[0], 0x40);
	CHECK_EQ(p.devices[0].wpid[1], 0x5e);
	CHECK_MEM(p.devices[0].serial, serial, sizeof(serial));
	CHECK_MEM(p.devices[0].name, "M720 Triathlon\0", UNIFYING_NAME_MAX);
	CHECK(unifying_device_points(&p.devices[0]));
}

static void test_request_1_from_a_numpad_is_refused(void)
{
	struct unifying_pairing p = open_pairing();
	uint8_t f[UNIFYING_FRAME_MAX];

	request_1_of_type(f, 0x03);
	check_refused(&p, f, 0, HISTORY_UNIFYING_REFUSED_DEVICE_TYPE);
	CHECK_EQ(p.attempt.state, UNIFYING_IDLE);
}

static void request_1_from_model(uint8_t *f, uint8_t id, uint8_t model)
{
	request_1(f, id, 0x01);
	f[10] = model;
	seal(f, UNIFYING_FRAME_MAX);
}

static void test_a_missing_unifying_bit_is_the_reason_before_the_device_type(void)
{
	struct unifying_pairing p = open_pairing();
	uint8_t f[UNIFYING_FRAME_MAX];

	request_1_of_type(f, 0x03);
	f[14] = 0x01;
	seal(f, sizeof(f));
	check_refused(&p, f, 0, HISTORY_UNIFYING_REFUSED_NOT_UNIFYING);
}

static void test_a_device_repeating_its_request_is_refused_once_a_window(void)
{
	struct unifying_pairing p = open_pairing();
	uint8_t f[UNIFYING_FRAME_MAX], reply[UNIFYING_FRAME_MAX];
	enum unifying_rx_event ev;

	request_1_from_model(f, 0xe1, 0x01);
	check_refused(&p, f, 0, HISTORY_UNIFYING_REFUSED_NOT_UNIFYING);
	request_1_from_model(f, 0xe2, 0x02);
	check_refused(&p, f, 10, HISTORY_UNIFYING_REFUSED_NOT_UNIFYING);
	for (uint8_t i = 0; i < 20; i++) {
		request_1_from_model(f, 0xa0 + i, 0x01 + i % 2);
		CHECK_EQ(feed_ev(&p, f, sizeof(f), 20 + i, reply, &ev), 0);
		CHECK_EQ(ev, UNIFYING_RX_NONE);
	}
	unifying_pairing_open(&p, 1000);
	check_refused(&p, f, 1010, HISTORY_UNIFYING_REFUSED_NOT_UNIFYING);
}

static void test_a_window_reports_only_so_many_refused_devices(void)
{
	struct unifying_pairing p = open_pairing();
	uint8_t f[UNIFYING_FRAME_MAX], reply[UNIFYING_FRAME_MAX];
	enum unifying_rx_event ev;

	for (uint8_t i = 0; i < UNIFYING_REFUSALS_MAX; i++) {
		request_1_from_model(f, i, i);
		check_refused(&p, f, i, HISTORY_UNIFYING_REFUSED_NOT_UNIFYING);
	}
	request_1_from_model(f, 0xe1, UNIFYING_REFUSALS_MAX);
	CHECK_EQ(feed_ev(&p, f, sizeof(f), 100, reply, &ev), 0);
	CHECK_EQ(ev, UNIFYING_RX_NONE);
	request_1(f, 0xe2, 0x05);
	CHECK_EQ(feed_ev(&p, f, sizeof(f), 110, reply, &ev), UNIFYING_FRAME_MAX);
	CHECK_EQ(ev, UNIFYING_RX_ANSWERED_1);
}

static void test_request_2_is_answered_with_the_nonce_and_derives_the_key(void)
{
	static const uint8_t expected[UNIFYING_FRAME_MAX] = {
		0xe1, 0x1f, 0x02, 0x11, 0x22, 0x33, 0x44, 0x51, 0x52, 0x53, 0x54,
		0x1e, 0x40, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00};
	static const uint8_t device_wpid[2] = {0x40, 0x8b};
	static const uint8_t device_nonce[4] = {0xd1, 0xd2, 0xd3, 0xd4};
	struct unifying_pairing p = open_pairing();
	uint8_t f[UNIFYING_FRAME_MAX], reply[UNIFYING_FRAME_MAX], want[UNIFYING_FRAME_MAX];
	uint8_t key[16];
	enum unifying_rx_event ev;

	memcpy(want, expected, sizeof(want));
	seal(want, sizeof(want));
	request_1(f, 0xe1, 0x05);
	feed_ev(&p, f, sizeof(f), 0, reply, &ev);
	request_2(f, 0xe1);
	CHECK_EQ(feed_ev(&p, f, sizeof(f), 10, reply, &ev), UNIFYING_FRAME_MAX);
	CHECK_EQ(ev, UNIFYING_RX_ANSWERED_2);
	CHECK_EQ(p.attempt.state, UNIFYING_ANSWERED_2);
	CHECK_MEM(reply, want, UNIFYING_FRAME_MAX);
	unifying_derive_key(key, receiver.base, device_wpid, receiver.wpid, device_nonce, nonce);
	CHECK_MEM(p.attempt.dev.key, key, 16);
}

static void test_request_3_gets_the_final_response_and_completes(void)
{
	static const uint8_t expected[10] = {0xe1, 0x0f, 0x06, 0xd1, 0xd2, 0xd3,
					     0xd4, 0x11, 0x22, 0x00};
	struct unifying_pairing p = open_pairing();
	uint8_t f[UNIFYING_FRAME_MAX], reply[UNIFYING_FRAME_MAX], want[10];
	enum unifying_rx_event ev;

	memcpy(want, expected, sizeof(want));
	seal(want, sizeof(want));
	pair_through_request_2(&p);
	request_3(f, 0xe1);
	CHECK_EQ(feed_ev(&p, f, sizeof(f), 20, reply, &ev), 10);
	CHECK_EQ(ev, UNIFYING_RX_PAIRED);
	CHECK_MEM(reply, want, 10);
	CHECK(unifying_has_device(&p));
	CHECK_MEM(p.devices[0].key, p.attempt.dev.key, UNIFYING_KEY_LEN);
	CHECK_EQ(p.attempt.state, UNIFYING_IDLE);
}

static void test_a_paired_device_holds_what_the_keyboard_reported_about_itself(void)
{
	static const uint8_t serial[UNIFYING_SERIAL_LEN] = {0x51, 0x52, 0x53, 0x54};
	struct unifying_pairing p = open_pairing();

	pair_fully(&p);
	CHECK_MEM(p.devices[0].serial, serial, sizeof(serial));
	CHECK_EQ(p.devices[0].type, 0x01);
	CHECK_MEM(p.devices[0].name, mx_keys, sizeof(mx_keys));
}

static void test_a_name_longer_than_the_frame_holds_is_cut(void)
{
	struct unifying_pairing p = open_pairing();
	uint8_t f[UNIFYING_FRAME_MAX], reply[UNIFYING_FRAME_MAX];

	pair_through_request_2(&p);
	request_3(f, 0x00);
	f[4] = 200;
	memset(&f[5], 'A', UNIFYING_NAME_MAX);
	seal(f, UNIFYING_FRAME_MAX);
	feed(&p, f, sizeof(f), 20, reply);
	CHECK_MEM(p.devices[0].name, "AAAAAAAAAAAAAAAA", UNIFYING_NAME_MAX);
}

static void test_request_3_is_accepted_though_its_id_byte_is_zero(void)
{
	struct unifying_pairing p = open_pairing();
	uint8_t f[UNIFYING_FRAME_MAX], reply[UNIFYING_FRAME_MAX];

	pair_through_request_2(&p);
	request_3(f, 0x00);
	CHECK_EQ(feed(&p, f, sizeof(f), 20, reply), 10);
	CHECK(unifying_has_device(&p));
}

static void test_a_repeated_request_gets_no_second_reply(void)
{
	struct unifying_pairing p = open_pairing();
	uint8_t f[UNIFYING_FRAME_MAX], reply[UNIFYING_FRAME_MAX];
	enum unifying_rx_event ev;

	request_1(f, 0xe1, 0x05);
	feed_ev(&p, f, sizeof(f), 0, reply, &ev);
	CHECK_EQ(ev, UNIFYING_RX_ANSWERED_1);
	CHECK_EQ(feed_ev(&p, f, sizeof(f), 5, reply, &ev), 0);
	CHECK_EQ(p.attempt.state, UNIFYING_ANSWERED_1);
}

static void test_a_request_out_of_order_or_with_another_id_is_ignored(void)
{
	struct unifying_pairing p = open_pairing();
	uint8_t f[UNIFYING_FRAME_MAX], reply[UNIFYING_FRAME_MAX];

	request_2(f, 0xe1);
	CHECK_EQ(feed(&p, f, sizeof(f), 0, reply), 0);
	request_1(f, 0xe1, 0x05);
	feed(&p, f, sizeof(f), 0, reply);
	request_2(f, 0xe2);
	CHECK_EQ(feed(&p, f, sizeof(f), 5, reply), 0);
	request_3(f, 0xe1);
	CHECK_EQ(feed(&p, f, sizeof(f), 5, reply), 0);
	CHECK_EQ(p.attempt.state, UNIFYING_ANSWERED_1);
}

static void test_request_1_with_a_new_id_restarts_with_a_fresh_nonce(void)
{
	struct unifying_pairing p = open_pairing();
	uint8_t f[UNIFYING_FRAME_MAX], reply[UNIFYING_FRAME_MAX];
	enum unifying_rx_event ev;

	pair_through_request_2(&p);
	request_1(f, 0xe7, 0x05);
	CHECK_EQ(unifying_pairing_rx(&p, &receiver, other_nonce, checked(f, sizeof(f)), 30, reply, &ev),
		 UNIFYING_FRAME_MAX);
	CHECK_EQ(reply[0], 0xe7);
	CHECK_EQ(p.attempt.state, UNIFYING_ANSWERED_1);
	request_2(f, 0xe7);
	unifying_pairing_rx(&p, &receiver, nonce, checked(f, sizeof(f)), 40, reply, &ev);
	CHECK_MEM(&reply[3], other_nonce, 4);
}

static void test_an_attempt_silent_for_the_timeout_returns_to_idle(void)
{
	struct unifying_pairing p = open_pairing();

	pair_through_request_2(&p);
	CHECK(!unifying_pairing_expired(&p, 10 + UNIFYING_PAIRING_TIMEOUT_MS));
	CHECK_EQ(p.attempt.state, UNIFYING_ANSWERED_2);
	CHECK(unifying_pairing_expired(&p, 11 + UNIFYING_PAIRING_TIMEOUT_MS));
	CHECK_EQ(p.attempt.state, UNIFYING_IDLE);
	CHECK(!unifying_pairing_window_open(&p, 11 + UNIFYING_PAIRING_TIMEOUT_MS));
	CHECK(!unifying_pairing_expired(&p, 20000));
}

static void test_a_completed_pairing_does_not_time_out(void)
{
	struct unifying_pairing p = open_pairing();

	pair_fully(&p);
	CHECK(!unifying_pairing_expired(&p, 60000));
	CHECK(unifying_has_device(&p));
}

static void test_encrypted_keyboard_frame_is_recognized(void)
{
	uint8_t f[UNIFYING_FRAME_MAX] = {0x07, 0xd3};

	seal(f, sizeof(f));
	CHECK(unifying_is_encrypted_keyboard(checked(f, sizeof(f))));
	f[1] = 0x93;
	seal(f, sizeof(f));
	CHECK(unifying_is_encrypted_keyboard(checked(f, sizeof(f))));
	f[1] = 0xc1;
	seal(f, sizeof(f));
	CHECK(!unifying_is_encrypted_keyboard(checked(f, sizeof(f))));
	f[1] = 0xd3;
	seal(f, 10);
	CHECK(!unifying_is_encrypted_keyboard(checked(f, 10)));
}

static void test_pairing_address_and_channels_are_the_fixed_ones(void)
{
	static const uint8_t address[5] = {0xbb, 0x0a, 0xdc, 0xa5, 0x75};
	static const uint8_t channels[] = {5, 8, 17, 35, 41, 44, 62, 65, 71, 74};

	CHECK_MEM(unifying_pairing_address, address, 5);
	CHECK_EQ(UNIFYING_PAIRING_CHANNELS, sizeof(channels));
	CHECK_MEM(diag_unifying_channels, channels, sizeof(channels));
}

static void test_idle_sweep_steps_through_the_pairing_channels(void)
{
	struct unifying_sweep s = {0};
	struct unifying_pairing p = open_pairing();
	uint64_t now = 1000;
	uint8_t at = unifying_sweep_channel(&s, &p, diag_unifying_channels[0], now);

	CHECK_EQ(at, diag_unifying_channels[1]);
	CHECK_EQ(unifying_sweep_channel(&s, &p, at, now + UNIFYING_SWEEP_DWELL_MS - 1), at);
	for (int i = 2; i <= UNIFYING_PAIRING_CHANNELS; i++) {
		now += UNIFYING_SWEEP_DWELL_MS;
		at = unifying_sweep_channel(&s, &p, at, now);
		CHECK_EQ(at, diag_unifying_channels[i % UNIFYING_PAIRING_CHANNELS]);
	}
}

static void test_sweep_holds_the_channel_from_the_first_request(void)
{
	struct unifying_sweep s = {0};
	struct unifying_pairing p = open_pairing();
	uint8_t f[UNIFYING_FRAME_MAX], reply[UNIFYING_FRAME_MAX];
	uint8_t held;

	held = unifying_sweep_channel(&s, &p, diag_unifying_channels[0], 1000);
	CHECK_EQ(held, diag_unifying_channels[1]);
	request_1(f, 0xe1, 0x05);
	feed(&p, f, sizeof(f), 1005, reply);
	CHECK_EQ(unifying_sweep_channel(&s, &p, held, 1100), held);
	request_2(f, 0xe1);
	feed(&p, f, sizeof(f), 1110, reply);
	request_3(f, 0x00);
	feed(&p, f, sizeof(f), 1120, reply);
	CHECK_EQ(unifying_sweep_channel(&s, &p, held, 90000), held);
}

static void test_sweep_resumes_once_an_attempt_expires(void)
{
	struct unifying_sweep s = {0};
	struct unifying_pairing p = open_pairing();
	uint8_t f[UNIFYING_FRAME_MAX], reply[UNIFYING_FRAME_MAX];
	uint8_t held;

	held = unifying_sweep_channel(&s, &p, diag_unifying_channels[0], 1000);
	request_1(f, 0xe1, 0x05);
	feed(&p, f, sizeof(f), 1005, reply);
	CHECK(unifying_pairing_expired(&p, 1006 + UNIFYING_PAIRING_TIMEOUT_MS));
	CHECK(unifying_sweep_channel(&s, &p, held, 1006 + UNIFYING_PAIRING_TIMEOUT_MS) == held);
	unifying_pairing_open(&p, 1007 + UNIFYING_PAIRING_TIMEOUT_MS);
	CHECK(unifying_sweep_channel(&s, &p, held, 1007 + UNIFYING_PAIRING_TIMEOUT_MS) != held);
}

static void test_request_1_after_the_window_is_ignored(void)
{
	struct unifying_pairing p = open_pairing_with_device();
	uint8_t f[UNIFYING_FRAME_MAX], reply[UNIFYING_FRAME_MAX];
	enum unifying_rx_event ev;

	request_1(f, 0xe1, 0x05);
	CHECK_EQ(feed_ev(&p, f, sizeof(f), DIAG_PAIR_WINDOW_MS, reply, &ev), 0);
	CHECK_EQ(ev, UNIFYING_RX_NONE);
	CHECK_EQ(p.attempt.state, UNIFYING_IDLE);
}

static void test_an_attempt_started_in_the_window_finishes_after_it(void)
{
	struct unifying_pairing p = open_pairing();
	uint8_t f[UNIFYING_FRAME_MAX], reply[UNIFYING_FRAME_MAX];
	uint64_t t = DIAG_PAIR_WINDOW_MS - 10;

	request_1(f, 0xe1, 0x05);
	CHECK_EQ(feed(&p, f, sizeof(f), t, reply), UNIFYING_FRAME_MAX);
	request_2(f, 0xe1);
	CHECK_EQ(feed(&p, f, sizeof(f), t + 20, reply), UNIFYING_FRAME_MAX);
	request_3(f, 0x00);
	CHECK_EQ(feed(&p, f, sizeof(f), t + 30, reply), 10);
	CHECK(unifying_has_device(&p));
}

static struct diag_status window_of(const struct unifying_pairing *p, uint64_t now)
{
	struct diag_status st = {0};

	unifying_pairing_status(p, now, &st);
	return st;
}

static void test_the_window_reads_pairing_while_a_keyboard_pairs(void)
{
	struct unifying_pairing p = {0};
	uint8_t f[UNIFYING_FRAME_MAX], reply[UNIFYING_FRAME_MAX];
	uint64_t t = DIAG_PAIR_WINDOW_MS - 10;

	CHECK_EQ(window_of(&p, 0).pairing_window, DIAG_WINDOW_CLOSED);
	p = open_pairing();
	CHECK_EQ(window_of(&p, 0).pairing_window, DIAG_WINDOW_OPEN);
	CHECK_EQ(window_of(&p, 0).pairing_left_s, DIAG_PAIR_WINDOW_MS / 1000);
	request_1(f, 0xe1, 0x05);
	CHECK_EQ(feed(&p, f, sizeof(f), t, reply), UNIFYING_FRAME_MAX);
	CHECK_EQ(window_of(&p, t + 20).pairing_window, DIAG_WINDOW_PAIRING);
	CHECK_EQ(window_of(&p, t + 20).pairing_left_s, 0);
}

static void test_request_1_before_pairing_opens_is_ignored(void)
{
	struct unifying_pairing p = {0};
	uint8_t f[UNIFYING_FRAME_MAX], reply[UNIFYING_FRAME_MAX];
	enum unifying_rx_event ev;

	request_1(f, 0xe1, 0x05);
	CHECK_EQ(feed_ev(&p, f, sizeof(f), 100, reply, &ev), 0);
	CHECK_EQ(ev, UNIFYING_RX_NONE);
}

static void test_the_window_runs_30_s_from_opening(void)
{
	struct unifying_pairing p = open_pairing_with_device();

	unifying_pairing_open(&p, 5000);
	CHECK(unifying_pairing_window_open(&p, 5000));
	CHECK(unifying_pairing_window_open(&p, 5000 + 29999));
	CHECK(!unifying_pairing_window_open(&p, 5000 + 30000));
}

static void test_the_window_stays_open_while_an_attempt_outlasts_it(void)
{
	struct unifying_pairing p = open_pairing_with_device();
	uint8_t f[UNIFYING_FRAME_MAX], reply[UNIFYING_FRAME_MAX];

	CHECK(unifying_pairing_window_open(&p, 0));
	request_1(f, 0xe1, 0x05);
	feed(&p, f, sizeof(f), 29990, reply);
	CHECK_EQ(window_of(&p, 30000).pairing_window, DIAG_WINDOW_PAIRING);
	CHECK(unifying_pairing_window_open(&p, 30000));
	CHECK(unifying_pairing_expired(&p, 29990 + UNIFYING_PAIRING_TIMEOUT_MS + 1));
	CHECK(!unifying_pairing_window_open(&p, 29990 + UNIFYING_PAIRING_TIMEOUT_MS + 1));
}

static void test_a_refused_request_leaves_the_attempt_and_its_window(void)
{
	struct unifying_pairing p = open_pairing();
	uint8_t f[UNIFYING_FRAME_MAX], reply[UNIFYING_FRAME_MAX];
	enum unifying_rx_event ev;

	request_1(f, 0xe1, 0x05);
	feed(&p, f, sizeof(f), 0, reply);
	request_1(f, 0xe8, 0x01);
	CHECK_EQ(feed_ev(&p, f, sizeof(f), 10, reply, &ev), 0);
	CHECK_EQ(ev, UNIFYING_RX_REFUSED);
	CHECK_EQ(window_of(&p, 10).pairing_window, DIAG_WINDOW_PAIRING);
	CHECK(unifying_pairing_expired(&p, UNIFYING_PAIRING_TIMEOUT_MS + 1));
	CHECK(!unifying_pairing_window_open(&p, UNIFYING_PAIRING_TIMEOUT_MS + 1));
}

static void test_a_closed_window_ends_the_attempt_it_held(void)
{
	struct unifying_pairing p = open_pairing();
	uint8_t f[UNIFYING_FRAME_MAX], reply[UNIFYING_FRAME_MAX];

	request_1(f, 0xe1, 0x05);
	feed(&p, f, sizeof(f), 0, reply);
	unifying_pairing_close(&p);
	CHECK(!unifying_pairing_window_open(&p, 10));
	CHECK_EQ(window_of(&p, 10).pairing_window, DIAG_WINDOW_CLOSED);
	request_2(f, 0xe1);
	CHECK_EQ(feed(&p, f, sizeof(f), 20, reply), 0);
}

static void test_pairing_closes_the_window(void)
{
	struct unifying_pairing p = open_pairing();

	pair_fully(&p);
	CHECK(unifying_has_device(&p));
	CHECK(!unifying_pairing_window_open(&p, 30));
}

static void test_a_paired_dongle_holds_its_channel_with_pairing_closed_or_open(void)
{
	static const struct unifying_device d = {0};
	struct unifying_sweep s = {0};
	struct unifying_pairing p = {0};

	unifying_pairing_restore(&p, 0, &d);
	CHECK_EQ(unifying_sweep_channel(&s, &p, 41, 1000), 41);
	unifying_pairing_open(&p, 1000);
	CHECK_EQ(unifying_sweep_channel(&s, &p, 41, 1000 + 5 * UNIFYING_SWEEP_DWELL_MS), 41);
}

static void test_a_restored_device_is_paired_and_a_new_request_still_starts_an_attempt(void)
{
	struct unifying_pairing q;
	struct unifying_device d;
	uint8_t f[UNIFYING_FRAME_MAX], reply[UNIFYING_FRAME_MAX];

	restore_paired(&q, &d);
	CHECK(unifying_has_device(&q));
	CHECK_MEM(&q.devices[0], &d, sizeof(d));
	request_1(f, 0xe7, 0x05);
	CHECK_EQ(feed(&q, f, sizeof(f), 1000, reply), UNIFYING_FRAME_MAX);
	CHECK_EQ(q.attempt.state, UNIFYING_ANSWERED_1);
}

static void test_a_refused_request_keeps_the_restored_device_paired(void)
{
	struct unifying_pairing p;
	struct unifying_device d;
	uint8_t f[UNIFYING_FRAME_MAX], reply[UNIFYING_FRAME_MAX];
	enum unifying_rx_event ev;

	restore_paired(&p, &d);
	request_1(f, 0xe7, 0x01);
	CHECK_EQ(feed_ev(&p, f, sizeof(f), 1000, reply, &ev), 0);
	CHECK_EQ(ev, UNIFYING_RX_REFUSED);
	CHECK(unifying_has_device(&p));
	CHECK_MEM(&p.devices[0], &d, sizeof(d));
}

static void test_an_expired_attempt_returns_to_the_restored_device(void)
{
	struct unifying_pairing p;
	struct unifying_device d;

	restore_paired(&p, &d);
	start_second_attempt(&p);
	CHECK(unifying_pairing_expired(&p, 1011 + UNIFYING_PAIRING_TIMEOUT_MS));
	CHECK(unifying_has_device(&p));
	CHECK_MEM(&p.devices[0], &d, sizeof(d));
}

static void test_an_expired_attempt_can_be_retried_with_its_id(void)
{
	struct unifying_pairing p;
	struct unifying_device d;
	uint8_t f[UNIFYING_FRAME_MAX], reply[UNIFYING_FRAME_MAX];

	restore_paired(&p, &d);
	request_1(f, 0xe7, 0x05);
	feed(&p, f, sizeof(f), 1000, reply);
	CHECK(unifying_pairing_expired(&p, 1001 + UNIFYING_PAIRING_TIMEOUT_MS));
	unifying_pairing_open(&p, 6500);
	CHECK_EQ(feed(&p, f, sizeof(f), 7000, reply), UNIFYING_FRAME_MAX);
	CHECK_EQ(p.attempt.state, UNIFYING_ANSWERED_1);
}

static void test_the_paired_device_is_kept_while_an_attempt_runs(void)
{
	struct unifying_pairing p;
	struct unifying_device d;

	restore_paired(&p, &d);
	start_second_attempt(&p);
	CHECK_EQ(p.attempt.state, UNIFYING_ANSWERED_2);
	CHECK(unifying_has_device(&p));
	CHECK_MEM(&p.devices[0], &d, sizeof(d));
}

static void test_a_refused_request_during_an_attempt_keeps_the_paired_device(void)
{
	struct unifying_pairing p;
	struct unifying_device d;
	uint8_t f[UNIFYING_FRAME_MAX], reply[UNIFYING_FRAME_MAX];
	enum unifying_rx_event ev;

	restore_paired(&p, &d);
	start_second_attempt(&p);
	request_1(f, 0xe8, 0x01);
	CHECK_EQ(feed_ev(&p, f, sizeof(f), 1020, reply, &ev), 0);
	CHECK_EQ(ev, UNIFYING_RX_REFUSED);
	CHECK(unifying_has_device(&p));
	CHECK_MEM(&p.devices[0], &d, sizeof(d));
	request_3(f, 0x00);
	CHECK_EQ(feed_ev(&p, f, sizeof(f), 1030, reply, &ev), 10);
	CHECK_EQ(ev, UNIFYING_RX_PAIRED);
	CHECK(p.stored[1]);
	CHECK_MEM(&p.devices[0], &d, sizeof(d));
}

static void test_request_1_with_the_id_of_a_completed_attempt_starts_a_new_one(void)
{
	struct unifying_pairing p = open_pairing();
	uint8_t f[UNIFYING_FRAME_MAX], reply[UNIFYING_FRAME_MAX];
	enum unifying_rx_event ev;

	pair_fully(&p);
	unifying_pairing_open(&p, 1000);
	request_1(f, 0xe1, 0x05);
	CHECK_EQ(feed_ev(&p, f, sizeof(f), 1000, reply, &ev), UNIFYING_FRAME_MAX);
	CHECK_EQ(ev, UNIFYING_RX_ANSWERED_1);
}

static void test_a_completed_attempt_takes_the_next_place_and_keeps_the_first(void)
{
	struct unifying_pairing p;
	struct unifying_device old;
	uint8_t f[UNIFYING_FRAME_MAX], reply[UNIFYING_FRAME_MAX];
	enum unifying_rx_event ev;

	restore_paired(&p, &old);
	start_second_attempt(&p);
	CHECK_EQ(p.attempt.place, 1);
	request_3(f, 0x00);
	feed_ev(&p, f, sizeof(f), 1020, reply, &ev);
	CHECK_EQ(ev, UNIFYING_RX_PAIRED);
	CHECK_EQ(p.attempt.place, 1);
	CHECK(p.stored[1]);
	CHECK_MEM(&p.devices[0], &old, sizeof(old));
	CHECK(memcmp(p.devices[1].key, old.key, UNIFYING_KEY_LEN) != 0);
	CHECK_EQ(feed_ev(&p, f, sizeof(f), 1030, reply, &ev), 0);
	CHECK_EQ(ev, UNIFYING_RX_NONE);
}

static void test_a_place_has_a_fixed_pipe_and_octet(void)
{
	for (uint8_t place = 0; place < UNIFYING_PLACES; place++) {
		CHECK_EQ(unifying_pipe_place(unifying_place_pipe(place)), place);
		CHECK_EQ(unifying_octet_place(unifying_place_octet(place)), place);
		CHECK(unifying_place_octet(place) != 0x00);
	}
	CHECK_EQ(unifying_place_pipe(0), 1);
	CHECK_EQ(unifying_place_octet(0), 0x07);
	CHECK_EQ(unifying_pipe_place(UNIFYING_PIPE_PAIRING), UNIFYING_NO_PLACE);
	CHECK_EQ(unifying_pipe_place(UNIFYING_PIPE_RECEIVER), UNIFYING_NO_PLACE);
	CHECK_EQ(unifying_octet_place(0x00), UNIFYING_NO_PLACE);
	CHECK_EQ(unifying_octet_place(0x06), UNIFYING_NO_PLACE);
	CHECK_EQ(unifying_octet_place(0x0d), UNIFYING_NO_PLACE);
}

static void test_request_1_is_answered_with_the_lowest_empty_places_address(void)
{
	struct unifying_pairing p;
	struct unifying_device d;
	uint8_t f[UNIFYING_FRAME_MAX], reply[UNIFYING_FRAME_MAX];

	restore_paired(&p, &d);
	request_1(f, 0xe7, 0x05);
	CHECK_EQ(feed(&p, f, sizeof(f), 1000, reply), UNIFYING_FRAME_MAX);
	CHECK_MEM(&reply[3], receiver.base, sizeof(receiver.base));
	CHECK_EQ(reply[7], unifying_place_octet(1));
}

static void store_every_place(struct unifying_pairing *p)
{
	static const struct unifying_device d = {0};

	for (uint8_t place = 0; place < UNIFYING_PLACES; place++) {
		unifying_pairing_restore(p, place, &d);
	}
}

static void test_pairing_does_not_open_with_every_place_stored(void)
{
	struct unifying_pairing p = {0};
	uint8_t f[UNIFYING_FRAME_MAX], reply[UNIFYING_FRAME_MAX];

	store_every_place(&p);
	CHECK(!unifying_pairing_open(&p, 0));
	CHECK(!unifying_pairing_window_open(&p, 10));
	request_1(f, 0xe1, 0x05);
	CHECK_EQ(feed(&p, f, sizeof(f), 10, reply), 0);
	CHECK_EQ(p.attempt.state, UNIFYING_IDLE);
}

static void test_a_forgotten_place_is_the_next_one_paired(void)
{
	struct unifying_pairing p = {0};
	uint8_t f[UNIFYING_FRAME_MAX], reply[UNIFYING_FRAME_MAX];

	store_every_place(&p);
	unifying_pairing_forget(&p, 3);
	CHECK(!p.stored[3]);
	CHECK(unifying_has_device(&p));
	CHECK(unifying_pairing_open(&p, 0));
	request_1(f, 0xe1, 0x05);
	CHECK_EQ(feed(&p, f, sizeof(f), 10, reply), UNIFYING_FRAME_MAX);
	CHECK_EQ(p.attempt.place, 3);
}

static void test_forgetting_the_only_place_leaves_no_device(void)
{
	struct unifying_pairing p;
	struct unifying_device d;
	static const uint8_t zero[UNIFYING_KEY_LEN];

	restore_paired(&p, &d);
	unifying_pairing_forget(&p, 0);
	CHECK(!unifying_has_device(&p));
	CHECK_MEM(p.devices[0].key, zero, sizeof(zero));
}

static void test_the_radio_listens_on_stored_places_and_the_attempts(void)
{
	const uint8_t always = 1u << UNIFYING_PIPE_PAIRING | 1u << UNIFYING_PIPE_RECEIVER;
	struct unifying_pairing p = open_pairing();
	struct unifying_device d;

	CHECK_EQ(unifying_listen_pipes(&p), always);
	restore_paired(&p, &d);
	CHECK_EQ(unifying_listen_pipes(&p), always | 1u << unifying_place_pipe(0));
	start_second_attempt(&p);
	CHECK_EQ(unifying_listen_pipes(&p),
		 always | 1u << unifying_place_pipe(0) | 1u << unifying_place_pipe(1));
	CHECK(unifying_pairing_expired(&p, 1011 + UNIFYING_PAIRING_TIMEOUT_MS));
	CHECK_EQ(unifying_listen_pipes(&p), always | 1u << unifying_place_pipe(0));
}

static void test_a_record_is_kept_per_place(void)
{
	struct unifying_pairing done = open_pairing();
	struct unifying_pairing p = {0};
	uint8_t record[UNIFYING_RECORD_LEN], back[UNIFYING_RECORD_LEN];

	pair_fully(&done);
	unifying_record_of(&done, 0, record);
	unifying_record_restore(&p, 4, record);
	CHECK(p.stored[4]);
	CHECK(!p.stored[0]);
	unifying_record_of(&p, 4, back);
	CHECK_MEM(back, record, sizeof(record));
}

static void session_paired(struct unifying_session *s);

static const uint32_t no_frames[UNIFYING_PLACES];

struct tick_result {
	uint8_t went_silent;
	uint8_t release;
	uint8_t release_all;
	uint32_t silent_ms[UNIFYING_PLACES];
	size_t sends;
	struct unifying_send send[UNIFYING_PLACES];
	struct hidpp_event hidpp_event[UNIFYING_PLACES];
	struct unifying_host_msg unanswered[UNIFYING_PLACES];
	bool attempt_expired;
	uint8_t expired_step;
	bool window_closed;
	bool set_channel;
	uint8_t channel;
	bool listen;
	uint8_t pipes;
};

static void tick_all(struct unifying_session *s, uint64_t now, bool leds_changed, uint8_t leds,
		     const uint32_t frames[UNIFYING_PLACES], struct tick_result *out)
{
	struct unifying_tick_out tick;

	_Static_assert(UNIFYING_PLACES <= 8, "a bit per place");
	*out = (struct tick_result){0};
	unifying_session_tick(s, now, leds_changed, leds, &tick);
	out->attempt_expired = tick.attempt_expired;
	out->expired_step = tick.expired_step;
	out->window_closed = tick.window_closed;
	out->set_channel = tick.set_channel;
	out->channel = tick.channel;
	out->listen = tick.listen;
	out->pipes = tick.pipes;
	for (uint8_t place = 0; place < UNIFYING_PLACES; place++) {
		struct unifying_place_out p;

		unifying_session_tick_place(s, place, now, frames[place], &p);
		out->went_silent |= (uint8_t)(p.went_silent << place);
		out->release |= (uint8_t)((p.release != UNIFYING_RELEASE_NONE) << place);
		out->release_all |= (uint8_t)((p.release == UNIFYING_RELEASE_ALL) << place);
		out->silent_ms[place] = p.silent_ms;
		if (p.send.len != 0) {
			out->send[out->sends++] = p.send;
		}
		out->hidpp_event[place] = p.hidpp_event;
		out->unanswered[place] = p.unanswered;
	}
}

static void tick_unqueued(struct unifying_session *s, uint64_t now, struct tick_result *out)
{
	tick_all(s, now, false, 0, no_frames, out);
	for (size_t i = 0; i < out->sends; i++) {
		if (out->send[i].frame == UNIFYING_QUEUED_HIDPP) {
			unifying_session_hidpp_unqueued(s, out->send[i].place);
		}
	}
}

/* The frame the tick gave the place, or NULL. */
static const struct unifying_send *sent_to(const struct tick_result *out, uint8_t place,
					   enum unifying_queued frame)
{
	for (size_t i = 0; i < out->sends; i++) {
		if (out->send[i].place == place && out->send[i].frame == frame) {
			return &out->send[i];
		}
	}
	return NULL;
}

static bool led_sent(const struct tick_result *out)
{
	return sent_to(out, 0, UNIFYING_QUEUED_LED) != NULL;
}

static uint8_t leds_of(const struct tick_result *out)
{
	const struct unifying_send *send = sent_to(out, 0, UNIFYING_QUEUED_LED);

	return send ? send->leds : 0xff;
}

static bool hidpp_sent(const struct tick_result *out)
{
	return sent_to(out, 0, UNIFYING_QUEUED_HIDPP) != NULL;
}

/* Queues every frame the tick gives, as the main loop does. */
static void tick_queue_leds(struct unifying_session *s, uint64_t now, bool leds_changed,
			    uint8_t leds, const uint32_t frames[UNIFYING_PLACES],
			    struct tick_result *out)
{
	tick_all(s, now, leds_changed, leds, frames, out);
	for (size_t i = 0; i < out->sends; i++) {
		const struct unifying_send *send = &out->send[i];

		if (send->frame == UNIFYING_QUEUED_LED) {
			unifying_session_led_queued(s, send->place, send->leds, frames[send->place]);
		} else {
			unifying_session_hidpp_queued(s, send->place, frames[send->place]);
		}
	}
}

static void tick_queue(struct unifying_session *s, uint64_t now,
		       const uint32_t frames[UNIFYING_PLACES], struct tick_result *out)
{
	tick_queue_leds(s, now, false, 0, frames, out);
}

static void two_packets(uint32_t frames[UNIFYING_PLACES], uint8_t place)
{
	frames[place] += 2;
}

static void test_a_window_that_ran_out_stays_closed_past_32_bits_of_uptime(void)
{
	struct unifying_session s;
	struct tick_result tick;
	struct unifying_frame_out out;
	uint8_t f[UNIFYING_FRAME_MAX];

	session_paired(&s);
	unifying_session_open_pairing(&s, 0);
	tick_unqueued(&s, DIAG_PAIR_WINDOW_MS, &tick);
	request_1(f, 0xe1, 0x05);
	unifying_session_frame(&s, UNIFYING_PIPE_PAIRING, f, sizeof(f), 0, (1ULL << 32) + 10, nonce,
			       NULL, &out);
	CHECK_EQ(out.reply_len, 0);
	CHECK_EQ(s.pairing.attempt.state, UNIFYING_IDLE);
}

static const uint8_t aes_key[UNIFYING_KEY_LEN] = {0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17,
						  0x18, 0x19, 0x1a, 0x1b, 0x1c, 0x1d, 0x1e, 0x1f};
static const uint8_t stream[UNIFYING_AES_BLOCK_LEN] = {
	0x3a, 0x91, 0x07, 0xc4, 0x55, 0xe2, 0x18, 0x6b,
	0xf0, 0x2d, 0x8e, 0x73, 0x49, 0xb6, 0x0c, 0xa5};
static const uint8_t press_a[REPORT_KEYBOARD_LEN] = {0x00, 0x04, 0x00, 0x00,
						     0x00, 0x00, 0x00, 0xc9};
static const uint8_t media_volume_up[] = {0x00, 0xc3, 0xe9, 0x00, 0x00,
					  0x00, 0x00, 0x00, 0x00, 0x54};
static const uint8_t media_volume_down[] = {0x00, 0xc3, 0xea, 0x00, 0x00,
					    0x00, 0x00, 0x00, 0x00, 0x53};
static const uint8_t media_mute[] = {0x00, 0xc3, 0xcd, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x70};
static const uint8_t media_release[] = {0x00, 0xc3, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x3d};
static const uint8_t keep_alive_1100[] = {0x00, 0x40, 0x04, 0x4c, 0x70};
static const uint8_t left_press[] = {0x00, 0xc2, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x3d};
static const uint8_t move_up_left[] = {0x00, 0xc2, 0x00, 0x00, 0xf7, 0x1f, 0xfe, 0x00, 0x00, 0x2a};
static const uint8_t forward_moving[] = {0x00, 0xc2, 0x10, 0x00, 0x02,
					 0xe0, 0xff, 0x00, 0x00, 0x4d};
static const uint8_t wheel_up[] = {0x00, 0xc2, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x3d};
static const uint8_t wheel_down[] = {0x00, 0xc2, 0x00, 0x00, 0x00, 0x00, 0x00, 0xff, 0x00, 0x3f};
static const uint8_t tilt_left[] = {0x00, 0xc2, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xff, 0x3f};
static const uint8_t set_keep_alive_88[] = {0x00, 0x4f, 0x00, 0x00, 0x58,
					    0x32, 0x14, 0x00, 0x00, 0x13};
static const uint8_t pairing_complete[] = {0x00, 0x4f, 0x06, 0x01, 0x00,
					   0x00, 0x00, 0x00, 0x00, 0xaa};

static uint8_t aes_seen_key[UNIFYING_KEY_LEN];
static uint8_t aes_seen_input[UNIFYING_AES_BLOCK_LEN];
static int aes_calls;

static void fake_aes(const uint8_t key[UNIFYING_KEY_LEN], const uint8_t in[UNIFYING_AES_BLOCK_LEN],
		     uint8_t out[UNIFYING_AES_BLOCK_LEN])
{
	memcpy(aes_seen_key, key, UNIFYING_KEY_LEN);
	memcpy(aes_seen_input, in, UNIFYING_AES_BLOCK_LEN);
	memcpy(out, stream, UNIFYING_AES_BLOCK_LEN);
	aes_calls++;
}

static void keystroke(uint8_t *f, uint32_t counter, const uint8_t plain[REPORT_KEYBOARD_LEN])
{
	memset(f, 0, UNIFYING_FRAME_MAX);
	f[1] = 0xd3;
	for (int i = 0; i < REPORT_KEYBOARD_LEN; i++) {
		f[2 + i] = plain[i] ^ stream[i];
	}
	f[10] = counter >> 24;
	f[11] = counter >> 16;
	f[12] = counter >> 8;
	f[13] = counter;
	seal(f, UNIFYING_FRAME_MAX);
}

static size_t receive_keystrokes_at(struct unifying_link *l, uint32_t counter,
				    const uint8_t plain[REPORT_KEYBOARD_LEN], uint64_t now,
				    struct report out[UNIFYING_KEYSTROKE_REPORTS])
{
	uint8_t f[UNIFYING_FRAME_MAX];

	keystroke(f, counter, plain);
	return unifying_keystroke(l, aes_key, checked(f, sizeof(f)), now, fake_aes, out);
}

static bool receive_keystroke_at(struct unifying_link *l, uint32_t counter,
				 const uint8_t plain[REPORT_KEYBOARD_LEN], uint64_t now,
				 struct report *r)
{
	struct report out[UNIFYING_KEYSTROKE_REPORTS];
	size_t n = receive_keystrokes_at(l, counter, plain, now, out);

	CHECK(n <= 1);
	if (n != 0) {
		*r = out[0];
	}
	return n != 0;
}

static bool receive_keystroke(struct unifying_link *l, uint32_t counter,
			      const uint8_t plain[REPORT_KEYBOARD_LEN], struct report *r)
{
	return receive_keystroke_at(l, counter, plain, 0, r);
}

static const uint8_t release[REPORT_KEYBOARD_LEN] = {0x00, 0x00, 0x00, 0x00,
						     0x00, 0x00, 0x00, 0xc9};

static void sync_at(struct unifying_link *l, uint32_t next_counter)
{
	struct report r;

	CHECK(receive_keystroke(l, next_counter - 1, release, &r));
	CHECK_EQ(l->next_counter, next_counter);
}

static void test_keystroke_passes_the_key_and_the_counter_block_to_aes(void)
{
	static const uint8_t expected[UNIFYING_AES_BLOCK_LEN] = {
		0x04, 0x14, 0x1d, 0x1f, 0x27, 0x28, 0x0d, 0x5f,
		0x66, 0xf4, 0x59, 0x0a, 0x0d, 0x13, 0x26, 0x0e};
	struct unifying_link l;
	struct report r;

	unifying_link_reset(&l);
	sync_at(&l, 0x5f66f459);
	aes_calls = 0;
	CHECK(receive_keystroke(&l, 0x5f66f459, press_a, &r));
	CHECK_EQ(aes_calls, 1);
	CHECK_MEM(aes_seen_input, expected, UNIFYING_AES_BLOCK_LEN);
	CHECK_MEM(aes_seen_key, aes_key, UNIFYING_KEY_LEN);
}

static void test_keystroke_report_is_the_decrypted_modifier_and_keys(void)
{
	static const struct {
		uint8_t plain[REPORT_KEYBOARD_LEN];
		uint8_t want[REPORT_KEYBOARD_LEN];
	} cases[] = {
		{{0x00, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00, 0xc9},
		 {0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00}},
		{{0x02, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00, 0xc9},
		 {0x02, 0x00, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00}},
		{{0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xc9},
		 {0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00}},
		{{0x00, 0x4f, 0x00, 0x00, 0x00, 0x00, 0x00, 0xc9},
		 {0x00, 0x00, 0x4f, 0x00, 0x00, 0x00, 0x00, 0x00}},
	};
	struct unifying_link l;
	struct report r, want;

	for (size_t i = 0; i < sizeof(cases) / sizeof(cases[0]); i++) {
		unifying_link_reset(&l);
		sync_at(&l, 1);
		CHECK(receive_keystroke(&l, 1, cases[i].plain, &r));
		CHECK_EQ(r.tag, REPORT_KEYBOARD);
		want = reports_held_keys(cases[i].want[0], &cases[i].want[2]);
		CHECK_MEM(r.keyboard, want.keyboard, REPORT_KEYS_LEN);
		CHECK(l.keyboard_down);
	}
}

static void test_a_counter_below_the_next_expected_one_is_refused(void)
{
	struct unifying_link l;
	struct report r;

	unifying_link_reset(&l);
	sync_at(&l, 1000);
	CHECK(receive_keystroke(&l, 1000, press_a, &r));
	aes_calls = 0;
	CHECK(!receive_keystroke(&l, 1000, press_a, &r));
	CHECK(!receive_keystroke(&l, 999, press_a, &r));
	CHECK_EQ(aes_calls, 0);
	CHECK(receive_keystroke(&l, 1001, press_a, &r));
	CHECK(!receive_keystroke(&l, 1001, press_a, &r));
	unifying_link_reset(&l);
	aes_calls = 0;
	CHECK(!receive_keystroke(&l, 1000, press_a, &r));
	CHECK_EQ(aes_calls, 1);
}

static const uint8_t forged[REPORT_KEYBOARD_LEN] = {0x00, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00};

static void accept_counter_1000(struct unifying_link *l)
{
	struct report r;

	unifying_link_reset(l);
	sync_at(l, 1000);
	CHECK(receive_keystroke(l, 1000, press_a, &r));
}

static void test_counters_inside_the_window_are_accepted_up_to_its_edge(void)
{
	struct unifying_link l;
	struct report r;

	accept_counter_1000(&l);
	CHECK(receive_keystroke(&l, 1001 + UNIFYING_COUNTER_WINDOW - 1, press_a, &r));
	CHECK_EQ(l.next_counter, 1001 + UNIFYING_COUNTER_WINDOW);
	CHECK(!receive_keystroke(&l, 1001 + 2 * UNIFYING_COUNTER_WINDOW, press_a, &r));
	CHECK_EQ(l.next_counter, 1001 + UNIFYING_COUNTER_WINDOW);
	CHECK(receive_keystroke(&l, 1001 + 2 * UNIFYING_COUNTER_WINDOW + 1, press_a, &r));
}

static void test_a_far_jump_alone_is_not_typed(void)
{
	struct unifying_link l;
	struct report r = {.tag = REPORT_SYSTEM};

	accept_counter_1000(&l);
	CHECK(!receive_keystroke(&l, 6000, press_a, &r));
	CHECK_EQ(r.tag, REPORT_SYSTEM);
	CHECK_EQ(l.next_counter, 1001);
}

static void test_a_far_jump_confirmed_by_the_next_counter_is_typed(void)
{
	struct unifying_link l;
	struct report r;

	accept_counter_1000(&l);
	CHECK(!receive_keystroke(&l, 6000, press_a, &r));
	CHECK(receive_keystroke(&l, 6001, press_a, &r));
	CHECK_EQ(r.tag, REPORT_KEYBOARD);
	CHECK_EQ(l.next_counter, 6002);
	CHECK(!receive_keystroke(&l, 6000, press_a, &r));
}

static void test_a_far_jump_followed_by_another_counter_is_dropped(void)
{
	struct unifying_link l;
	struct report r;

	accept_counter_1000(&l);
	CHECK(!receive_keystroke(&l, 6000, press_a, &r));
	CHECK(receive_keystroke(&l, 1005, press_a, &r));
	CHECK(!receive_keystroke(&l, 6001, press_a, &r));
	CHECK_EQ(l.next_counter, 1006);
	CHECK(!receive_keystroke(&l, 7000, press_a, &r));
	CHECK(!receive_keystroke(&l, 8000, press_a, &r));
	CHECK(!receive_keystroke(&l, 7001, press_a, &r));
	CHECK_EQ(l.next_counter, 1006);
}

static void test_a_refused_counter_keeps_the_jump_candidate(void)
{
	struct unifying_link l;
	struct report r;

	accept_counter_1000(&l);
	CHECK(!receive_keystroke(&l, 6000, press_a, &r));
	CHECK(!receive_keystroke(&l, 900, press_a, &r));
	CHECK(receive_keystroke(&l, 6001, press_a, &r));
}

static const uint8_t press_b[REPORT_KEYBOARD_LEN] = {0x00, 0x05, 0x00, 0x00,
						     0x00, 0x00, 0x00, 0xc9};

#define ATTACK_START 10000

static void start_attack(struct unifying_link *l)
{
	struct report r;

	accept_counter_1000(l);
	CHECK(!receive_keystroke_at(l, 1001, forged, ATTACK_START, &r));
}

static void test_under_attack_a_lone_valid_frame_types_nothing(void)
{
	struct unifying_link l;
	struct report r;

	start_attack(&l);
	CHECK(!receive_keystroke_at(&l, 1001, press_a, ATTACK_START + 10, &r));
	CHECK_EQ(l.next_counter, 1001);
}

static void test_under_attack_a_consecutive_pair_types_the_first(void)
{
	struct unifying_link l;
	struct report r = {.tag = REPORT_SYSTEM};

	start_attack(&l);
	CHECK(!receive_keystroke_at(&l, 1001, press_a, ATTACK_START + 10, &r));
	CHECK(receive_keystroke_at(&l, 1002, press_b, ATTACK_START + 20, &r));
	CHECK_EQ(r.tag, REPORT_KEYBOARD);
	CHECK(reports_key_held(&r, 0x04));
	CHECK_EQ(l.next_counter, 1002);
	CHECK(receive_keystroke_at(&l, 1003, press_a, ATTACK_START + 30, &r));
	CHECK(reports_key_held(&r, 0x05));
	CHECK_EQ(l.next_counter, 1003);
}

static void test_under_attack_a_pair_with_a_gap_types_nothing(void)
{
	struct unifying_link l;
	struct report r;

	start_attack(&l);
	CHECK(!receive_keystroke_at(&l, 1001, press_a, ATTACK_START + 10, &r));
	CHECK(!receive_keystroke_at(&l, 1003, press_a, ATTACK_START + 20, &r));
	CHECK(!receive_keystroke_at(&l, 1005, press_a, ATTACK_START + 30, &r));
	CHECK_EQ(l.next_counter, 1001);
}

static void test_under_attack_a_jump_is_refused_even_with_its_successor(void)
{
	struct unifying_link l;
	struct report r;

	start_attack(&l);
	CHECK(!receive_keystroke_at(&l, 6000, press_a, ATTACK_START + 10, &r));
	CHECK(!receive_keystroke_at(&l, 6001, press_b, ATTACK_START + 20, &r));
	CHECK(!receive_keystroke_at(&l, 6002, press_b, ATTACK_START + 30, &r));
	CHECK_EQ(l.next_counter, 1001);
}

static void test_under_attack_a_pair_ending_at_the_window_edge_types_the_first(void)
{
	struct unifying_link l;
	struct report r;

	start_attack(&l);
	CHECK(!receive_keystroke_at(&l, 1001 + UNIFYING_COUNTER_WINDOW - 1, press_a,
				    ATTACK_START + 10, &r));
	CHECK(receive_keystroke_at(&l, 1001 + UNIFYING_COUNTER_WINDOW, press_b, ATTACK_START + 20,
				   &r));
	CHECK(reports_key_held(&r, 0x04));
	CHECK_EQ(l.next_counter, 1001 + UNIFYING_COUNTER_WINDOW);
}

static void test_a_marker_failure_drops_the_pending_frame(void)
{
	struct unifying_link l;
	struct report r;

	start_attack(&l);
	CHECK(!receive_keystroke_at(&l, 1001, press_a, ATTACK_START + 10, &r));
	CHECK(!receive_keystroke_at(&l, 1002, forged, ATTACK_START + 20, &r));
	CHECK(!receive_keystroke_at(&l, 1002, press_a, ATTACK_START + 30, &r));
	CHECK_EQ(l.next_counter, 1001);
}

static void test_a_frame_pending_when_the_attack_ends_is_dropped(void)
{
	struct unifying_link l;
	struct report r;

	start_attack(&l);
	CHECK(!receive_keystroke_at(&l, 1001, press_a, ATTACK_START + 10, &r));
	CHECK(receive_keystroke_at(&l, 1002, press_b, ATTACK_START + UNIFYING_ATTACK_MS, &r));
	CHECK(reports_key_held(&r, 0x05));
	CHECK_EQ(l.next_counter, 1003);
}

static void test_a_forged_frame_after_a_marker_failure_does_not_raise_the_counter(void)
{
	struct unifying_link l;
	struct report r;

	start_attack(&l);
	CHECK(!receive_keystroke_at(&l, 1016, press_a, ATTACK_START + 10, &r));
	CHECK_EQ(l.next_counter, 1001);
}

static void test_under_attack_a_press_confirmed_by_its_release_types_both(void)
{
	static const uint8_t no_keys[REPORT_KEYS_LEN] = {0};
	struct unifying_link l;
	struct report out[UNIFYING_KEYSTROKE_REPORTS];

	start_attack(&l);
	CHECK_EQ(receive_keystrokes_at(&l, 1001, press_a, ATTACK_START + 10, out), 0);
	CHECK_EQ(receive_keystrokes_at(&l, 1002, release, ATTACK_START + 20, out), 2);
	CHECK(reports_key_held(&out[0], 0x04));
	CHECK_EQ(out[1].tag, REPORT_KEYBOARD);
	CHECK_MEM(out[1].keyboard, no_keys, REPORT_KEYS_LEN);
	CHECK_EQ(l.next_counter, 1003);
	CHECK(!l.keyboard_down);
	CHECK_EQ(receive_keystrokes_at(&l, 1004, press_a, ATTACK_START + 30, out), 0);
}

static void test_under_attack_a_lone_release_is_typed_at_once(void)
{
	struct unifying_link l;
	struct report out[UNIFYING_KEYSTROKE_REPORTS];

	start_attack(&l);
	CHECK_EQ(receive_keystrokes_at(&l, 1001, release, ATTACK_START + 10, out), 1);
	CHECK_EQ(l.next_counter, 1002);
	CHECK_EQ(receive_keystrokes_at(&l, 1001 + 1 + UNIFYING_COUNTER_WINDOW, release,
				       ATTACK_START + 20, out),
		 0);
}

static void test_a_first_lone_press_after_reset_types_nothing(void)
{
	struct unifying_link l;
	struct report r;

	unifying_link_reset(&l);
	CHECK(!receive_keystroke(&l, 500, press_a, &r));
	CHECK_EQ(l.next_counter, 0);
}

static void test_a_first_press_confirmed_by_the_next_counter_types_both(void)
{
	struct unifying_link l;
	struct report out[UNIFYING_KEYSTROKE_REPORTS];

	unifying_link_reset(&l);
	CHECK_EQ(receive_keystrokes_at(&l, 500, press_a, 0, out), 0);
	CHECK_EQ(receive_keystrokes_at(&l, 501, press_b, 0, out), 2);
	CHECK(reports_key_held(&out[0], 0x04));
	CHECK(reports_key_held(&out[1], 0x05));
	CHECK_EQ(l.next_counter, 502);
	CHECK_EQ(receive_keystrokes_at(&l, 502, press_a, 0, out), 1);
	CHECK(reports_key_held(&out[0], 0x04));
}

static void test_a_first_release_after_reset_is_typed_at_once(void)
{
	struct unifying_link l;
	struct report r;

	unifying_link_reset(&l);
	CHECK(receive_keystroke(&l, 500, release, &r));
	CHECK_EQ(l.next_counter, 501);
}

static void test_counters_near_the_top_are_refused_before_aes(void)
{
	struct unifying_link l;
	struct report r;

	unifying_link_reset(&l);
	aes_calls = 0;
	CHECK(!receive_keystroke(&l, 0xffffffff, release, &r));
	CHECK(!receive_keystroke(&l, 0xffffffff - (1 << 20) + 1, release, &r));
	CHECK_EQ(aes_calls, 0);
	CHECK_EQ(l.next_counter, 0);
	sync_at(&l, 0xfff00000 - UNIFYING_COUNTER_WINDOW);
	aes_calls = 0;
	CHECK(!receive_keystroke(&l, 0xfff00000, release, &r));
	CHECK_EQ(aes_calls, 0);
	CHECK(receive_keystroke(&l, 0xfff00000 - 1, press_a, &r));
	CHECK_EQ(l.next_counter, 0xfff00000);
}

static void test_with_no_counter_an_attack_refuses_every_press(void)
{
	struct unifying_link l;
	struct report out[UNIFYING_KEYSTROKE_REPORTS];
	uint64_t t = 10000;

	unifying_link_reset(&l);
	CHECK_EQ(receive_keystrokes_at(&l, 700, forged, t, out), 0);
	CHECK_EQ(receive_keystrokes_at(&l, 800, press_a, t + 10, out), 0);
	CHECK_EQ(receive_keystrokes_at(&l, 801, press_b, t + 20, out), 0);
	CHECK_EQ(receive_keystrokes_at(&l, 802, press_a, t + 30, out), 0);
	CHECK_EQ(l.next_counter, 0);
	CHECK_EQ(receive_keystrokes_at(&l, 800, press_a, t + UNIFYING_ATTACK_MS, out), 0);
	CHECK_EQ(receive_keystrokes_at(&l, 801, press_b, t + UNIFYING_ATTACK_MS + 10, out), 2);
	CHECK_EQ(l.next_counter, 802);
}

static void test_with_no_counter_an_attack_still_types_a_release(void)
{
	struct unifying_link l;
	struct report out[UNIFYING_KEYSTROKE_REPORTS];

	unifying_link_reset(&l);
	CHECK_EQ(receive_keystrokes_at(&l, 700, forged, 10000, out), 0);
	CHECK_EQ(receive_keystrokes_at(&l, 800, release, 10010, out), 1);
	CHECK_EQ(l.next_counter, 801);
}

static const uint8_t connect_22[UNIFYING_FRAME_MAX] = {
	0x07, 0x51, 0x07, 0x04, 0x00, 0x01, 0x01, 0x01, [21] = 0x9a};
static const uint8_t connect_10[] = {0x07, 0x4f, 0x07, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xa3};

static void test_after_a_reconnect_a_counter_below_the_old_one_is_confirmed_by_the_next(void)
{
	struct unifying_link l;
	struct report out[UNIFYING_KEYSTROKE_REPORTS];

	unifying_link_reset(&l);
	sync_at(&l, 3703468736u);
	unifying_link_reconnect(&l, 0x07, checked(connect_22, sizeof(connect_22)));
	CHECK(!l.synced);
	CHECK_EQ(receive_keystrokes_at(&l, 0x69c4de07, press_a, 0, out), 0);
	CHECK_EQ(receive_keystrokes_at(&l, 0x69c4de08, release, 0, out), 2);
	CHECK(reports_key_held(&out[0], 0x04));
	CHECK_EQ(l.next_counter, 0x69c4de09);
}

static void test_a_lone_press_after_a_reconnect_is_held(void)
{
	struct unifying_link l;
	struct report r;

	accept_counter_1000(&l);
	unifying_link_reconnect(&l, 0x07, checked(connect_10, sizeof(connect_10)));
	CHECK(!l.synced);
	CHECK(!receive_keystroke(&l, 1001, press_a, &r));
	CHECK(!l.synced);
}

static void test_a_reconnect_drops_a_held_jump(void)
{
	struct unifying_link l;
	struct report r;

	accept_counter_1000(&l);
	CHECK(!receive_keystroke(&l, 6000, press_a, &r));
	unifying_link_reconnect(&l, 0x07, checked(connect_22, sizeof(connect_22)));
	CHECK(!l.synced);
	CHECK(!l.has_candidate);
	CHECK(!receive_keystroke(&l, 6001, press_a, &r));
}

static void test_a_reconnect_releases_held_keys(void)
{
	struct unifying_link l;
	struct report r;

	accept_counter_1000(&l);
	CHECK(l.keyboard_down);
	CHECK(unifying_link_reconnect(&l, 0x07, checked(connect_22, sizeof(connect_22))));
	CHECK(!l.keyboard_down);
	CHECK(!unifying_link_reconnect(&l, 0x07, checked(connect_10, sizeof(connect_10))));
	unifying_media_report(&l, checked(media_volume_up, sizeof(media_volume_up)), &r);
	CHECK(unifying_link_reconnect(&l, 0x07, checked(connect_10, sizeof(connect_10))));
	CHECK(!l.media_down);
}

static void test_a_reconnect_with_no_key_held_releases_nothing(void)
{
	struct unifying_link l;

	unifying_link_reset(&l);
	sync_at(&l, 1000);
	CHECK(!unifying_link_reconnect(&l, 0x07, checked(connect_22, sizeof(connect_22))));
	CHECK(!l.synced);
}

static void test_other_receiver_frames_leave_the_counter(void)
{
	struct unifying_link l;
	struct report r;

	accept_counter_1000(&l);
	CHECK(!unifying_link_reconnect(&l, 0x07, checked(keep_alive_1100, sizeof(keep_alive_1100))));
	CHECK(!unifying_link_reconnect(&l, 0x07, checked(pairing_complete, sizeof(pairing_complete))));
	CHECK(!unifying_link_reconnect(&l, 0x06, checked(connect_22, sizeof(connect_22))));
	CHECK(!unifying_link_reconnect(&l, 0x06, checked(connect_10, sizeof(connect_10))));
	CHECK(receive_keystroke(&l, 1001, press_a, &r));
}

static void test_an_attack_after_a_reconnect_refuses_every_press(void)
{
	struct unifying_link l;
	struct report out[UNIFYING_KEYSTROKE_REPORTS];

	accept_counter_1000(&l);
	unifying_link_reconnect(&l, 0x07, checked(connect_22, sizeof(connect_22)));
	CHECK(!l.synced);
	CHECK_EQ(receive_keystrokes_at(&l, 50, forged, ATTACK_START, out), 0);
	CHECK_EQ(receive_keystrokes_at(&l, 60, press_a, ATTACK_START + 10, out), 0);
	CHECK_EQ(receive_keystrokes_at(&l, 61, press_a, ATTACK_START + 20, out), 0);
	CHECK(!l.synced);
}

static void test_the_first_counter_may_be_zero(void)
{
	struct unifying_link l;
	struct report out[UNIFYING_KEYSTROKE_REPORTS];

	unifying_link_reset(&l);
	CHECK_EQ(receive_keystrokes_at(&l, 0, press_a, 0, out), 0);
	CHECK_EQ(receive_keystrokes_at(&l, 1, press_a, 0, out), 2);
	CHECK_EQ(l.next_counter, 2);
	CHECK_EQ(receive_keystrokes_at(&l, 0, press_a, 0, out), 0);
}

static void test_a_plaintext_without_the_marker_byte_is_rejected_and_keeps_the_counter(void)
{
	struct unifying_link l;
	struct report r = {.tag = REPORT_SYSTEM};

	unifying_link_reset(&l);
	sync_at(&l, 1000);
	CHECK(!receive_keystroke(&l, 1000, forged, &r));
	CHECK_EQ(r.tag, REPORT_SYSTEM);
	CHECK(!l.keyboard_down);
	CHECK_EQ(l.next_counter, 1000);
	CHECK(receive_keystroke_at(&l, 1000, press_a, UNIFYING_ATTACK_MS, &r));
	CHECK(l.keyboard_down);
	CHECK_EQ(l.next_counter, 1001);
}

static void test_an_unencrypted_keyboard_frame_is_refused(void)
{
	struct unifying_link l;
	struct report r[UNIFYING_KEYSTROKE_REPORTS];
	uint8_t f[UNIFYING_FRAME_MAX] = {0x00, 0xc1};

	unifying_link_reset(&l);
	aes_calls = 0;
	seal(f, sizeof(f));
	CHECK_EQ(unifying_keystroke(&l, aes_key, checked(f, sizeof(f)), 0, fake_aes, r), 0);
	CHECK_EQ(aes_calls, 0);
	CHECK_EQ(l.next_counter, 0);
}

static void test_media_frames_carry_the_usage_in_bytes_2_and_3(void)
{
	struct unifying_link l;
	struct report r;

	unifying_link_reset(&l);
	CHECK(unifying_media_report(&l, checked(media_volume_up, sizeof(media_volume_up)), &r));
	CHECK_EQ(r.tag, REPORT_CONSUMER);
	CHECK_EQ(r.consumer, 0x00e9);
	CHECK(l.media_down);
	CHECK(unifying_media_report(&l, checked(media_volume_down, sizeof(media_volume_down)), &r));
	CHECK_EQ(r.consumer, 0x00ea);
	CHECK(unifying_media_report(&l, checked(media_mute, sizeof(media_mute)), &r));
	CHECK_EQ(r.consumer, 0x00cd);
	CHECK(unifying_media_report(&l, checked(media_release, sizeof(media_release)), &r));
	CHECK_EQ(r.tag, REPORT_CONSUMER);
	CHECK_EQ(r.consumer, 0);
	CHECK(!l.media_down);
}

static void test_a_pointer_frame_carries_buttons_motion_wheel_and_pan(void)
{
	struct report r;

	CHECK(unifying_pointer_report(checked(left_press, sizeof(left_press)), &r));
	CHECK_EQ(r.tag, REPORT_MOUSE);
	CHECK_EQ(r.mouse.buttons, 0x01);
	CHECK_EQ(r.mouse.x, 0);
	CHECK_EQ(r.mouse.y, 0);
	CHECK_EQ(r.mouse.wheel, 0);
	CHECK_EQ(r.mouse.pan, 0);
	CHECK(unifying_pointer_report(checked(move_up_left, sizeof(move_up_left)), &r));
	CHECK_EQ(r.mouse.buttons, 0);
	CHECK_EQ(r.mouse.x, -9);
	CHECK_EQ(r.mouse.y, -31);
	CHECK(unifying_pointer_report(checked(forward_moving, sizeof(forward_moving)), &r));
	CHECK_EQ(r.mouse.buttons, 0x10);
	CHECK_EQ(r.mouse.x, 2);
	CHECK_EQ(r.mouse.y, -2);
	CHECK(unifying_pointer_report(checked(wheel_up, sizeof(wheel_up)), &r));
	CHECK_EQ(r.mouse.wheel, 1);
	CHECK(unifying_pointer_report(checked(wheel_down, sizeof(wheel_down)), &r));
	CHECK_EQ(r.mouse.wheel, -1);
	CHECK(unifying_pointer_report(checked(tilt_left, sizeof(tilt_left)), &r));
	CHECK_EQ(r.mouse.pan, -1);
}

static void test_a_pointer_frame_carries_its_extremes(void)
{
	uint8_t f[] = {0x00, 0xc2, 0xff, 0x5a, 0x00, 0x08, 0x80, 0x80, 0x80, 0x00};
	struct report r;

	seal(f, sizeof(f));
	CHECK(unifying_pointer_report(checked(f, sizeof(f)), &r));
	CHECK_EQ(r.mouse.buttons, 0xff);
	CHECK_EQ(r.mouse.x, -2048);
	CHECK_EQ(r.mouse.y, -2048);
	CHECK_EQ(r.mouse.wheel, -128);
	CHECK_EQ(r.mouse.pan, -128);
}

static void test_a_frame_of_another_length_or_type_is_no_pointer_report(void)
{
	uint8_t f[UNIFYING_FRAME_MAX] = {0x00, 0xc2};
	struct report r;

	seal(f, sizeof(f));
	CHECK(!unifying_pointer_report(checked(keep_alive_1100, sizeof(keep_alive_1100)), &r));
	CHECK(!unifying_pointer_report(checked(media_mute, sizeof(media_mute)), &r));
	CHECK(!unifying_pointer_report(checked(f, sizeof(f)), &r));
}

static void test_a_media_usage_outside_the_descriptor_is_not_held(void)
{
	uint8_t f[sizeof(media_volume_up)];
	struct unifying_link l;
	struct report r;

	unifying_link_reset(&l);
	memcpy(f, media_volume_up, sizeof(f));
	f[2] = (REPORT_CONSUMER_MAX + 1) & 0xff;
	f[3] = (REPORT_CONSUMER_MAX + 1) >> 8;
	seal(f, sizeof(f));
	CHECK(unifying_media_report(&l, checked(f, sizeof(f)), &r));
	CHECK_EQ(r.consumer, 0);
	CHECK(!unifying_link_reconnect(&l, 0x07, checked(connect_10, sizeof(connect_10))));
}

static void test_a_media_frame_of_another_type_or_length_is_refused(void)
{
	uint8_t f[sizeof(media_volume_up)];
	struct unifying_link l;
	struct report r;

	unifying_link_reset(&l);
	memcpy(f, media_volume_up, sizeof(f));
	f[1] = 0xc1;
	seal(f, sizeof(f));
	CHECK(!unifying_media_report(&l, checked(f, sizeof(f)), &r));
	f[1] = 0xc3;
	seal(f, sizeof(f) - 1);
	CHECK(!unifying_media_report(&l, checked(f, sizeof(f) - 1), &r));
	CHECK(!l.media_down);
}

static void test_the_led_frame_carries_the_led_bits(void)
{
	static const uint8_t expected[UNIFYING_LED_FRAME_LEN] = {0x00, 0x0e, 0x02, 0x00, 0x00,
								 0x00, 0x00, 0x00, 0x00, 0xf0};
	uint8_t f[UNIFYING_LED_FRAME_LEN];

	CHECK_EQ(unifying_led_frame(0x02, f), UNIFYING_LED_FRAME_LEN);
	CHECK_MEM(f, expected, UNIFYING_LED_FRAME_LEN);
}

static void hold_a_key(struct unifying_link *l)
{
	struct report r;

	sync_at(l, 1);
	receive_keystroke(l, 1, press_a, &r);
}

static void test_keep_alive_frames_set_the_timeout(void)
{
	struct unifying_link l;

	unifying_link_reset(&l);
	CHECK_EQ(l.keepalive_ms, UNIFYING_KEEPALIVE_DEFAULT_MS);
	unifying_link_heard(&l, 5);
	unifying_link_keepalive(&l, checked(set_keep_alive_88, sizeof(set_keep_alive_88)));
	CHECK_EQ(l.keepalive_ms, 88);
	CHECK_EQ(l.last_ms, 5);
	unifying_link_heard(&l, 9);
	unifying_link_keepalive(&l, checked(keep_alive_1100, sizeof(keep_alive_1100)));
	CHECK_EQ(l.keepalive_ms, 1100);
	CHECK_EQ(l.last_ms, 9);
}

static void test_other_frames_leave_the_timeout_but_count_as_heard(void)
{
	struct unifying_link l;

	unifying_link_reset(&l);
	unifying_link_heard(&l, 7);
	unifying_link_keepalive(&l, checked(pairing_complete, sizeof(pairing_complete)));
	CHECK_EQ(l.keepalive_ms, UNIFYING_KEEPALIVE_DEFAULT_MS);
	CHECK_EQ(l.last_ms, 7);
	unifying_link_heard(&l, 8);
	CHECK_EQ(l.keepalive_ms, UNIFYING_KEEPALIVE_DEFAULT_MS);
	CHECK_EQ(l.last_ms, 8);
}

static void test_a_held_key_goes_stuck_after_twice_the_timeout_once(void)
{
	struct unifying_link l;
	uint64_t t = 10000;

	unifying_link_reset(&l);
	unifying_link_heard(&l, t);
	unifying_link_keepalive(&l, checked(set_keep_alive_88, sizeof(set_keep_alive_88)));
	hold_a_key(&l);
	CHECK(!unifying_link_silent(&l, t + 176));
	CHECK(unifying_link_silent(&l, t + 177));
	CHECK(!unifying_link_silent(&l, t + 1000));
	CHECK(!l.keyboard_down);
}

static void test_a_frame_heard_in_time_postpones_the_stuck_key(void)
{
	struct unifying_link l;

	unifying_link_reset(&l);
	unifying_link_heard(&l, 0);
	unifying_link_keepalive(&l, checked(set_keep_alive_88, sizeof(set_keep_alive_88)));
	hold_a_key(&l);
	unifying_link_heard(&l, 100);
	unifying_link_keepalive(&l, checked(keep_alive_1100, sizeof(keep_alive_1100)));
	CHECK(!unifying_link_silent(&l, 1000));
	CHECK(!unifying_link_silent(&l, 100 + 2 * 1100));
	CHECK(unifying_link_silent(&l, 100 + 2 * 1100 + 1));
}

static void test_nothing_held_is_never_silent(void)
{
	struct unifying_link l;

	unifying_link_reset(&l);
	unifying_link_heard(&l, 0);
	unifying_link_keepalive(&l, checked(set_keep_alive_88, sizeof(set_keep_alive_88)));
	CHECK(!unifying_link_silent(&l, 100000));
}

static void test_a_release_report_clears_the_held_state(void)
{
	static const uint8_t released[REPORT_KEYBOARD_LEN] = {0x00, 0x00, 0x00, 0x00,
							      0x00, 0x00, 0x00, 0xc9};
	struct unifying_link l;
	struct report r;

	unifying_link_reset(&l);
	unifying_link_heard(&l, 0);
	unifying_link_keepalive(&l, checked(set_keep_alive_88, sizeof(set_keep_alive_88)));
	hold_a_key(&l);
	receive_keystroke(&l, 2, released, &r);
	CHECK(!unifying_link_silent(&l, 100000));
	unifying_media_report(&l, checked(media_volume_up, sizeof(media_volume_up)), &r);
	CHECK(unifying_link_silent(&l, 100000));
	unifying_media_report(&l, checked(media_volume_up, sizeof(media_volume_up)), &r);
	unifying_media_report(&l, checked(media_release, sizeof(media_release)), &r);
	CHECK(!unifying_link_silent(&l, 200000));
}

static void test_a_known_counter_refuses_counters_below_it_and_bounds_the_window(void)
{
	struct unifying_link l;
	struct report r;

	unifying_link_reset(&l);
	sync_at(&l, 5000);
	CHECK(!receive_keystroke(&l, 4999, press_a, &r));
	CHECK(!receive_keystroke(&l, 5000 + UNIFYING_COUNTER_WINDOW, press_a, &r));
	CHECK(receive_keystroke(&l, 5000, press_a, &r));
}

static void test_the_record_is_the_wpid_the_key_then_the_keyboards_own_report(void)
{
	struct unifying_pairing p;
	struct unifying_device d;
	uint8_t rec[UNIFYING_RECORD_LEN];

	CHECK_EQ(UNIFYING_RECORD_LEN, 39);
	restore_paired(&p, &d);
	unifying_record_of(&p, 0, rec);
	CHECK_MEM(&rec[0], d.wpid, 2);
	CHECK_MEM(&rec[2], d.key, UNIFYING_KEY_LEN);
	CHECK_MEM(&rec[18], d.serial, UNIFYING_SERIAL_LEN);
	CHECK_EQ(rec[22], d.type);
	CHECK_MEM(&rec[23], mx_keys, sizeof(mx_keys));
}

static void test_a_restored_record_pairs_the_device(void)
{
	struct unifying_pairing p = open_pairing(), q = {0};
	uint8_t rec[UNIFYING_RECORD_LEN];

	pair_fully(&p);
	unifying_record_of(&p, 0, rec);
	unifying_record_restore(&q, 0, rec);
	CHECK(unifying_has_device(&q));
	CHECK_MEM(&q.devices[0], &p.devices[0], sizeof(p.devices[0]));
	CHECK_EQ(q.attempt.state, UNIFYING_IDLE);
}

static void check_due(const struct unifying_led *led, uint8_t want)
{
	uint8_t leds = 0xff;

	CHECK(unifying_led_due(led, &leds));
	CHECK_EQ(leds, want);
}

static void test_no_led_frame_is_due_before_a_change_or_resend(void)
{
	struct unifying_led led = {0};
	uint8_t leds;

	CHECK(!unifying_led_due(&led, &leds));
}

static void test_an_led_change_is_sent_at_once(void)
{
	struct unifying_led led = {0};
	uint8_t leds;

	unifying_led_want(&led, 0x02);
	check_due(&led, 0x02);
	unifying_led_sent(&led, 0x02);
	CHECK(!unifying_led_due(&led, &leds));
}

static void test_the_first_led_state_is_sent_even_when_it_is_zero(void)
{
	struct unifying_led led = {0};

	unifying_led_want(&led, 0x00);
	check_due(&led, 0x00);
}

static void test_changes_back_to_the_sent_state_send_nothing_more(void)
{
	struct unifying_led led = {0};
	uint8_t leds;

	unifying_led_want(&led, 0x02);
	unifying_led_sent(&led, 0x02);
	unifying_led_want(&led, 0x00);
	unifying_led_want(&led, 0x02);
	CHECK(!unifying_led_due(&led, &leds));
}

static void test_a_resend_sends_the_wanted_state(void)
{
	struct unifying_led led = {0};

	unifying_led_resend(&led);
	check_due(&led, 0x00);
}

static void test_an_led_frame_not_queued_stays_due(void)
{
	struct unifying_led led = {0};

	unifying_led_want(&led, 0x02);
	check_due(&led, 0x02);
	check_due(&led, 0x02);
}

static void session_paired_in(struct unifying_session *s, uint8_t place)
{
	struct unifying_pairing done = open_pairing();
	uint8_t record[UNIFYING_RECORD_LEN];

	pair_fully(&done);
	unifying_record_of(&done, 0, record);
	unifying_session_init(s, &receiver);
	unifying_session_restore(s, place, record);
}

static void session_paired(struct unifying_session *s)
{
	session_paired_in(s, 0);
}

static void test_a_session_with_nothing_stored_opens_pairing_at_start(void)
{
	struct unifying_session s;

	unifying_session_init(&s, &receiver);
	CHECK(unifying_session_open_pairing_at_start(&s, 0));
	CHECK(unifying_pairing_window_open(&s.pairing, DIAG_PAIR_WINDOW_MS - 1));
	CHECK(!unifying_pairing_window_open(&s.pairing, DIAG_PAIR_WINDOW_MS));
}

static void test_a_session_with_a_device_in_any_place_keeps_pairing_closed_at_start(void)
{
	for (uint8_t place = 0; place < UNIFYING_PLACES; place++) {
		struct unifying_session s;

		session_paired_in(&s, place);
		CHECK(!unifying_session_open_pairing_at_start(&s, 0));
		CHECK(!unifying_pairing_window_open(&s.pairing, 0));
	}
}

static void test_a_session_without_a_record_is_not_paired(void)
{
	struct unifying_session s;

	unifying_session_init(&s, &receiver);
	CHECK(!unifying_has_device(&s.pairing));
}

static void test_a_forgotten_last_keyboard_leaves_the_session_unpaired_and_pairing_closed(void)
{
	struct unifying_session s;
	struct unifying_forget_out out;
	uint8_t channel;

	session_paired(&s);
	channel = s.channel;
	CHECK(unifying_has_device(&s.pairing) && !unifying_session_place_connected(&s, 0, 0));
	unifying_session_forget(&s, 0, &out);
	CHECK(!out.release);
	CHECK_EQ(out.pipes, unifying_listen_pipes(&s.pairing));
	CHECK_EQ(out.set_channel, s.channel != channel);
	CHECK(!unifying_has_device(&s.pairing));
	CHECK(!unifying_pairing_window_open(&s.pairing, 100));
	CHECK_MEM(s.receiver.base, receiver.base, sizeof(receiver.base));
}

static void test_forgetting_the_last_keyboard_keeps_pairing_open(void)
{
	struct unifying_session s;
	struct unifying_forget_out out;

	session_paired(&s);
	CHECK(unifying_session_open_pairing(&s, 0));
	unifying_session_forget(&s, 0, &out);
	CHECK(unifying_pairing_window_open(&s.pairing, 100));
	CHECK(!unifying_pairing_window_open(&s.pairing, DIAG_PAIR_WINDOW_MS));
}

static void test_forgetting_the_last_device_does_not_repeat_a_refusal(void)
{
	struct unifying_session s;
	struct unifying_forget_out out;
	uint8_t f[UNIFYING_FRAME_MAX], reply[UNIFYING_FRAME_MAX];
	enum unifying_rx_event ev;

	session_paired(&s);
	unifying_session_open_pairing(&s, 0);
	request_1_of_type(f, 0x03);
	check_refused(&s.pairing, f, 10, HISTORY_UNIFYING_REFUSED_DEVICE_TYPE);
	unifying_session_forget(&s, 0, &out);
	CHECK_EQ(feed_ev(&s.pairing, f, sizeof(f), 20, reply, &ev), 0);
	CHECK_EQ(ev, UNIFYING_RX_NONE);
}

static void test_a_session_answers_pairing_on_the_frames_pipe(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	uint8_t f[UNIFYING_FRAME_MAX];

	unifying_session_init(&s, &receiver);
	unifying_session_open_pairing(&s, 0);
	CHECK(unifying_pairing_window_open(&s.pairing, 10));
	request_1(f, 0xe1, 0x05);
	unifying_session_frame(&s, UNIFYING_PIPE_PAIRING, f, sizeof(f), -50, 10, nonce, NULL, &out);
	CHECK_EQ(out.event, UNIFYING_RX_ANSWERED_1);
	CHECK_EQ(out.reply_pipe, UNIFYING_PIPE_PAIRING);
	CHECK_EQ(out.reply_len, UNIFYING_FRAME_MAX);
}

static void test_a_session_ignores_a_pairing_request_with_a_bad_checksum(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	uint8_t f[UNIFYING_FRAME_MAX];

	unifying_session_init(&s, &receiver);
	unifying_session_open_pairing(&s, 0);
	request_1(f, 0xe1, 0x05);
	f[21] ^= 0x10;
	unifying_session_frame(&s, UNIFYING_PIPE_PAIRING, f, sizeof(f), -50, 10, nonce, NULL, &out);
	CHECK_EQ(out.event, UNIFYING_RX_NONE);
	CHECK_EQ(out.reply_len, 0);
	CHECK_EQ(s.pairing.attempt.state, UNIFYING_IDLE);
}

static void test_a_session_types_nothing_from_a_media_frame_with_a_bad_checksum(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	uint8_t bad[sizeof(media_volume_up)];

	session_paired(&s);
	memcpy(bad, media_volume_up, sizeof(bad));
	bad[sizeof(bad) - 1] ^= 0x10;
	unifying_session_frame(&s, PIPE_0, bad, sizeof(bad), 0, 10, nonce, fake_aes, &out);
	CHECK_EQ(out.reports, 0);
	unifying_session_frame(&s, PIPE_0, media_volume_up, sizeof(media_volume_up), 0, 20, nonce,
			       fake_aes, &out);
	CHECK_EQ(out.reports, 1);
}

static void test_a_refused_request_gets_no_reply_from_the_session(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	uint8_t f[UNIFYING_FRAME_MAX];

	unifying_session_init(&s, &receiver);
	unifying_session_open_pairing(&s, 0);
	request_1(f, 0xe1, 0x01);
	unifying_session_frame(&s, UNIFYING_PIPE_PAIRING, f, sizeof(f), 0, 10, nonce, NULL, &out);
	CHECK_EQ(out.event, UNIFYING_RX_REFUSED);
	CHECK_EQ(out.reply_len, 0);
}

static void test_completing_pairing_through_the_session_closes_the_window(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	uint8_t f[UNIFYING_FRAME_MAX];

	unifying_session_init(&s, &receiver);
	unifying_session_open_pairing(&s, 0);
	request_1(f, 0xe1, 0x05);
	unifying_session_frame(&s, UNIFYING_PIPE_PAIRING, f, sizeof(f), 0, 0, nonce, NULL, &out);
	request_2(f, 0xe1);
	unifying_session_frame(&s, PIPE_0, f, sizeof(f), 0, 10, nonce, fake_aes, &out);
	CHECK_EQ(out.event, UNIFYING_RX_ANSWERED_2);
	request_3(f, 0x00);
	unifying_session_frame(&s, PIPE_0, f, sizeof(f), 0, 20, nonce, fake_aes, &out);
	CHECK_EQ(out.event, UNIFYING_RX_PAIRED);
	CHECK(!unifying_pairing_window_open(&s.pairing, 30));
}

static void test_a_connect_frame_on_the_receiver_pipe_resends_the_leds(void)
{
	struct unifying_session s;
	struct tick_result tick;
	struct unifying_frame_out out;

	uint32_t frames[UNIFYING_PLACES] = {0};

	session_paired(&s);
	tick_queue_leds(&s, 0, true, 0x02, frames, &tick);
	CHECK(led_sent(&tick));
	two_packets(frames, 0);
	tick_queue(&s, 10, frames, &tick);
	CHECK(!led_sent(&tick));
	unifying_session_frame(&s, UNIFYING_PIPE_RECEIVER, connect_10, sizeof(connect_10), 0, 20,
			       nonce, fake_aes, &out);
	tick_all(&s, 30, false, 0x02, frames, &tick);
	CHECK_EQ(leds_of(&tick), 0x02);
}

static void test_a_forgotten_keyboard_still_sending_is_ignored(void)
{
	struct unifying_session s;
	struct unifying_forget_out forgot;
	struct unifying_frame_out out;

	session_paired(&s);
	unifying_session_forget(&s, 0, &forgot);
	CHECK(!unifying_session_frame(&s, PIPE_0, keep_alive_1100,
				      sizeof(keep_alive_1100), -60, 1000, nonce, fake_aes, &out));
	CHECK_EQ(out.heard, UNIFYING_HEARD_NONE);
	CHECK(!unifying_session_frame(&s, UNIFYING_PIPE_RECEIVER, connect_10, sizeof(connect_10), 0,
				      1010, nonce, fake_aes, &out));
	CHECK(!out.reconnected);
	CHECK(!s.places[0].heard);
	CHECK(!unifying_has_device(&s.pairing));
}

static void test_a_heard_paired_keyboard_is_connected_then_silent(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;

	session_paired(&s);
	CHECK(unifying_has_device(&s.pairing) && !unifying_session_place_connected(&s, 0, 0));
	unifying_session_frame(&s, PIPE_0, keep_alive_1100, sizeof(keep_alive_1100),
			       -60, 1000, nonce, fake_aes, &out);
	CHECK_EQ(s.places[0].rssi, -60);
	CHECK(unifying_session_place_connected(&s, 0,
					       1000 + 2 * s.places[0].link.keepalive_ms - 1));
	CHECK(!unifying_session_place_connected(&s, 0,
						1000 + 2 * s.places[0].link.keepalive_ms));
}

static void test_the_tick_moves_the_channel_while_pairing_is_open(void)
{
	struct unifying_session s;
	struct tick_result out;

	unifying_session_init(&s, &receiver);
	unifying_session_open_pairing(&s, 0);
	tick_unqueued(&s, UNIFYING_SWEEP_DWELL_MS, &out);
	CHECK(out.set_channel);
	CHECK_EQ(out.channel, s.channel);
	tick_unqueued(&s, UNIFYING_SWEEP_DWELL_MS + 1, &out);
	CHECK(!out.set_channel);
}

static void test_a_move_sets_the_channel_and_holds_while_pairing_is_closed(void)
{
	struct unifying_session s;
	struct tick_result out;

	session_paired(&s);
	CHECK_EQ(unifying_session_move(&s, 41, 1000), CHANMOVE_DONE);
	tick_unqueued(&s, 1001, &out);
	CHECK(!out.set_channel);
	CHECK_EQ(s.channel, 41);
}

static void test_a_stored_keyboard_keeps_its_channel_while_pairing_is_open(void)
{
	struct unifying_session s;
	struct tick_result out;

	session_paired(&s);
	CHECK_EQ(unifying_session_move(&s, 41, 1000), CHANMOVE_DONE);
	unifying_session_open_pairing(&s, 1000);
	for (uint64_t t = 1000; t < 1000 + DIAG_PAIR_WINDOW_MS; t += UNIFYING_SWEEP_DWELL_MS) {
		tick_unqueued(&s, t, &out);
		CHECK(!out.set_channel);
	}
	CHECK_EQ(s.channel, 41);
	CHECK_EQ(unifying_session_home(&s), 41);
}

static void test_a_move_is_refused_while_an_attempt_outlasts_the_window(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	uint8_t f[UNIFYING_FRAME_MAX];

	session_paired(&s);
	unifying_session_open_pairing(&s, 0);
	request_1(f, 0xe1, 0x05);
	unifying_session_frame(&s, UNIFYING_PIPE_PAIRING, f, sizeof(f), -50, DIAG_PAIR_WINDOW_MS - 10, nonce,
			       NULL, &out);
	CHECK_EQ(out.event, UNIFYING_RX_ANSWERED_1);
	CHECK_EQ(unifying_session_move(&s, 41, DIAG_PAIR_WINDOW_MS + 1), CHANMOVE_NOT_MOVABLE);
	CHECK(s.channel != 41);
}

static void session_holding_a_key(struct unifying_session *s);

static void holding_a_key(struct unifying_session *s)
{
	struct unifying_frame_out out;

	session_holding_a_key(s);
	unifying_session_frame(s, PIPE_0, set_keep_alive_88,
			       sizeof(set_keep_alive_88), -60, 30, nonce, fake_aes, &out);
}

static void test_a_move_holds_keys_and_silence_while_the_keyboard_searches(void)
{
	struct unifying_session s;
	struct tick_result out;
	uint64_t found_by = 100 + UNIFYING_MOVE_SEARCH_MS;
	uint64_t idle_gap = 2 * (uint64_t)UNIFYING_KEEPALIVE_DEFAULT_MS;

	holding_a_key(&s);
	CHECK_EQ(unifying_session_move(&s, 41, 100), CHANMOVE_DONE);
	tick_unqueued(&s, found_by - 1, &out);
	CHECK(!out.release);
	CHECK(!out.went_silent);
	tick_unqueued(&s, found_by, &out);
	CHECK(out.release);
	tick_unqueued(&s, found_by + idle_gap - 1, &out);
	CHECK(!out.went_silent);
	tick_unqueued(&s, found_by + idle_gap, &out);
	CHECK(out.went_silent);
}

static void test_hearing_the_keyboard_after_a_move_ends_the_wait(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	struct tick_result tick;

	holding_a_key(&s);
	CHECK_EQ(unifying_session_move(&s, 41, 100), CHANMOVE_DONE);
	unifying_session_frame(&s, PIPE_0, keep_alive_1100, sizeof(keep_alive_1100),
			       -60, 150, nonce, fake_aes, &out);
	tick_unqueued(&s, 150 + 2 * s.places[0].link.keepalive_ms, &tick);
	CHECK(tick.went_silent);
	tick_unqueued(&s, 150 + 2 * s.places[0].link.keepalive_ms + 1, &tick);
	CHECK(tick.release);
}

static void test_a_keyboard_found_after_a_move_has_its_keys_released_without_the_wait(void)
{
	struct unifying_session s;
	struct unifying_frame_out frame;
	struct tick_result out;

	holding_a_key(&s);
	CHECK_EQ(unifying_session_move(&s, 41, 100), CHANMOVE_DONE);
	unifying_session_frame(&s, PIPE_0, set_keep_alive_88, sizeof(set_keep_alive_88), -60, 150,
			       nonce, fake_aes, &frame);
	tick_unqueued(&s, 150 + 2 * 88, &out);
	CHECK(!out.release);
	tick_unqueued(&s, 150 + 2 * 88 + 1, &out);
	CHECK(150 + 2 * 88 + 1 < 100 + UNIFYING_MOVE_SEARCH_MS);
	CHECK_EQ(out.release, 1u << 0);
}

static void test_a_move_to_the_current_channel_keeps_the_silence_timer(void)
{
	struct unifying_session s;
	struct tick_result out;

	holding_a_key(&s);
	CHECK_EQ(unifying_session_move(&s, s.channel, 100), CHANMOVE_DONE);
	tick_unqueued(&s, 30 + 2 * (uint64_t)UNIFYING_KEEPALIVE_DEFAULT_MS, &out);
	CHECK(out.went_silent);
}

static void test_a_move_off_the_pairing_channels_is_refused(void)
{
	struct unifying_session s;
	uint8_t at;

	holding_a_key(&s);
	at = s.channel;
	CHECK_EQ(unifying_session_move(&s, 6, 100), CHANMOVE_NOT_A_CHANNEL);
	CHECK_EQ(unifying_session_move(&s, 32, 100), CHANMOVE_NOT_A_CHANNEL);
	CHECK_EQ(unifying_session_move(&s, 38, 100), CHANMOVE_NOT_A_CHANNEL);
	CHECK_EQ(s.channel, at);
}

static void test_a_move_needs_a_paired_keyboard(void)
{
	struct unifying_session s;

	unifying_session_init(&s, &receiver);
	CHECK_EQ(unifying_session_move(&s, 41, 100), CHANMOVE_NOT_MOVABLE);
	session_paired(&s);
	unifying_session_open_pairing(&s, 100);
	CHECK_EQ(unifying_session_move(&s, 41, 100), CHANMOVE_DONE);
	CHECK_EQ(s.channel, 41);
}

static void test_a_move_works_on_a_silent_paired_keyboard(void)
{
	struct unifying_session s;
	struct tick_result out;

	holding_a_key(&s);
	tick_unqueued(&s, 100000, &out);
	CHECK_EQ(unifying_session_move(&s, 44, 100000), CHANMOVE_DONE);
	CHECK_EQ(s.channel, 44);
}

static void test_a_stored_keyboard_has_a_movable_home(void)
{
	struct unifying_session s;

	session_paired(&s);
	CHECK_EQ(unifying_session_movable(&s), s.channel);
	CHECK_EQ(unifying_session_home(&s), s.channel);
}

static void test_a_session_types_a_keystroke_from_the_device_pipe(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	uint8_t f[UNIFYING_FRAME_MAX];

	session_paired(&s);
	keystroke(f, 0x5f66f458, release);
	unifying_session_frame(&s, PIPE_0, f, sizeof(f), 0, 10, nonce, fake_aes, &out);
	CHECK_EQ(out.reports, 1);
	keystroke(f, 0x5f66f459, press_a);
	unifying_session_frame(&s, PIPE_0, f, sizeof(f), 0, 20, nonce, fake_aes, &out);
	CHECK_EQ(out.reports, 1);
	CHECK_EQ(out.report[0].tag, REPORT_KEYBOARD);
	CHECK(reports_key_held(&out.report[0], 0x04));
}

static void hear(struct unifying_session *s, uint64_t now, struct unifying_frame_out *out)
{
	unifying_session_frame(s, PIPE_0, keep_alive_1100, sizeof(keep_alive_1100),
			       -60, now, nonce, fake_aes, out);
}

static uint64_t silence_after(const struct unifying_session *s, uint64_t heard)
{
	return heard + 2 * (uint64_t)s->places[0].link.keepalive_ms;
}

static const uint8_t find_request[] = {0x00, 0x10, 0x07, 0x00, 0x01, 0x1b, 0x04, 0x00, 0x00, 0xc9};
static const uint8_t ping_request[] = {0x00, 0x10, 0x07, 0x00, 0x11,
				       0x00, 0x00, 0x01, 0x00, 0xd7};
static const uint8_t find_battery_request[] = {0x00, 0x10, 0x07, 0x00, 0x01,
					       0x10, 0x00, 0x00, 0x00, 0xd8};
static const uint8_t find_unified_battery_request[] = {0x00, 0x10, 0x07, 0x00, 0x01,
						       0x10, 0x04, 0x00, 0x00, 0xd4};
static const uint8_t read_battery_request[] = {0x00, 0x10, 0x07, 0x07, 0x01,
					       0x00, 0x00, 0x00, 0x00, 0xe1};

static void hidpp_frame(uint8_t f[UNIFYING_FRAME_MAX], uint8_t type, uint8_t feature,
			uint8_t function, uint8_t p0, uint8_t p1, uint8_t p2)
{
	memset(f, 0, UNIFYING_FRAME_MAX);
	f[1] = type;
	f[2] = 0x07;
	f[3] = feature;
	f[4] = function;
	f[5] = p0;
	f[6] = p1;
	f[7] = p2;
	seal(f, UNIFYING_FRAME_MAX);
}

static void hidpp(uint8_t f[UNIFYING_FRAME_MAX], uint8_t feature, uint8_t function, uint8_t p0,
		  uint8_t p1, uint8_t p2)
{
	hidpp_frame(f, 0x51, feature, function, p0, p1, p2);
}

static void divert_request(uint8_t f[UNIFYING_FRAME_MAX], uint8_t cid)
{
	hidpp_frame(f, 0x11, 0x08, 0x31, 0x00, cid, 0x03);
}

static void divert_reply(uint8_t f[UNIFYING_FRAME_MAX], uint8_t cid)
{
	hidpp(f, 0x08, 0x31, 0x00, cid, 0x03);
}

static void divert_refusal(uint8_t f[UNIFYING_FRAME_MAX])
{
	hidpp(f, 0xff, 0x08, 0x31, 0x02, 0x00);
}

static void session_feed(struct unifying_session *s, const uint8_t *f, size_t len, uint64_t now,
			 struct unifying_frame_out *out)
{
	unifying_session_frame(s, PIPE_0, f, len, 0, now, nonce, fake_aes, out);
}

static void hear_place(struct unifying_session *s, uint8_t place, uint64_t now,
		       struct unifying_frame_out *out)
{
	unifying_session_frame(s, unifying_place_pipe(place), keep_alive_1100,
			       sizeof(keep_alive_1100), -60, now, nonce, fake_aes, out);
}

static void session_heard(struct unifying_session *s)
{
	struct unifying_frame_out out;

	session_paired(s);
	hear(s, 10, &out);
}

static void session_found_the_feature(struct unifying_session *s)
{
	struct tick_result tick;
	struct unifying_frame_out out;
	uint8_t f[UNIFYING_FRAME_MAX];

	session_heard(s);
	tick_unqueued(s, 20, &tick);
	hidpp(f, 0x00, 0x01, 0x08, 0x00, 0x04);
	session_feed(s, f, sizeof(f), 30, &out);
}

static void session_diverted(struct unifying_session *s)
{
	struct tick_result tick;
	struct unifying_frame_out out;
	uint8_t f[UNIFYING_FRAME_MAX];

	session_found_the_feature(s);
	tick_unqueued(s, 40, &tick);
	divert_reply(f, 0xc7);
	session_feed(s, f, sizeof(f), 50, &out);
	tick_unqueued(s, 60, &tick);
	divert_reply(f, 0xc8);
	session_feed(s, f, sizeof(f), 70, &out);
}

/* want is the request as place 0 is sent it. */
static void check_hidpp_to(const struct tick_result *out, uint8_t place, const uint8_t *want,
			   size_t len)
{
	const struct unifying_send *send = sent_to(out, place, UNIFYING_QUEUED_HIDPP);
	uint8_t request[UNIFYING_FRAME_MAX];

	memcpy(request, want, len);
	request[2] = unifying_place_octet(place);
	seal(request, len);
	CHECK(send != NULL);
	if (send) {
		CHECK_EQ(send->len, len);
		CHECK(memcmp(send->bytes, request, len) == 0);
	}
}

static void check_hidpp(const struct tick_result *out, const uint8_t *want, size_t len)
{
	check_hidpp_to(out, 0, want, len);
}

static void check_end(const struct hidpp_event *e, enum history_divert outcome,
		      uint8_t diverted, uint8_t refused, uint16_t cid)
{
	CHECK(e->pending);
	CHECK_EQ(e->detail.tag, DIAG_DETAIL_KEYS_DIVERTED);
	CHECK_EQ(e->detail.KEYS_DIVERTED.outcome, outcome);
	CHECK_EQ(e->detail.KEYS_DIVERTED.diverted, diverted);
	CHECK_EQ(e->detail.KEYS_DIVERTED.refused, refused);
	CHECK_EQ(e->detail.KEYS_DIVERTED.control, cid);
}

static uint64_t run_out_retries(struct unifying_session *s, uint64_t now,
				uint32_t frames[UNIFYING_PLACES], const uint8_t *want, size_t len)
{
	uint64_t retry = 2 * (uint64_t)s->places[0].link.keepalive_ms;
	struct tick_result out;

	for (int i = 0; i < HIDPP_TRIES; i++) {
		tick_queue(s, now, frames, &out);
		check_hidpp(&out, want, len);
		CHECK(!out.hidpp_event[0].pending);
		two_packets(frames, 0);
		tick_queue(s, now + 1, frames, &out);
		CHECK(!hidpp_sent(&out));
		tick_queue(s, now + retry, frames, &out);
		CHECK(!hidpp_sent(&out));
		now += retry + 1;
	}
	return now;
}

static void test_a_heard_keyboard_is_asked_where_its_reprogrammable_controls_are(void)
{
	struct unifying_session s;
	struct tick_result out;

	session_heard(&s);
	tick_unqueued(&s, 20, &out);
	check_hidpp(&out, find_request, sizeof(find_request));
}

static void test_the_brightness_keys_are_diverted_in_turn_and_reported_once(void)
{
	struct unifying_session s;
	struct tick_result tick;
	struct unifying_frame_out out;
	uint8_t f[UNIFYING_FRAME_MAX];
	uint8_t want[UNIFYING_FRAME_MAX];

	session_found_the_feature(&s);
	tick_unqueued(&s, 40, &tick);
	divert_request(want, 0xc7);
	check_hidpp(&tick, want, sizeof(want));
	CHECK_EQ(want[UNIFYING_FRAME_MAX - 1], 0xe5);
	divert_reply(f, 0xc7);
	session_feed(&s, f, sizeof(f), 50, &out);
	CHECK(!out.hidpp_event.pending);
	tick_unqueued(&s, 60, &tick);
	divert_request(want, 0xc8);
	check_hidpp(&tick, want, sizeof(want));
	divert_reply(f, 0xc8);
	session_feed(&s, f, sizeof(f), 70, &out);
	check_end(&out.hidpp_event, HISTORY_DIVERT_FINISHED, 2, 0, 0);
	tick_unqueued(&s, 80, &tick);
	check_hidpp(&tick, find_battery_request, sizeof(find_battery_request));
	CHECK(!tick.hidpp_event[0].pending);
}

static void test_an_unanswered_lookup_is_sent_again_then_given_up(void)
{
	struct unifying_session s;
	struct tick_result out;
	uint64_t now;
	uint32_t frames[UNIFYING_PLACES] = {0};

	session_heard(&s);
	now = run_out_retries(&s, 20, frames, find_request, sizeof(find_request));
	tick_unqueued(&s, now, &out);
	CHECK(!hidpp_sent(&out));
	check_end(&out.hidpp_event[0], HISTORY_DIVERT_UNANSWERED, 0, 0, 0);
	tick_queue(&s, now + 1, frames, &out);
	check_hidpp(&out, ping_request, sizeof(ping_request));
	CHECK(!out.hidpp_event[0].pending);
}

static void test_an_unanswered_divert_reports_its_control(void)
{
	struct unifying_session s;
	struct tick_result out;
	uint8_t want[UNIFYING_FRAME_MAX];
	uint64_t now;
	uint32_t frames[UNIFYING_PLACES] = {0};

	session_found_the_feature(&s);
	divert_request(want, 0xc7);
	now = run_out_retries(&s, 40, frames, want, sizeof(want));
	tick_unqueued(&s, now, &out);
	check_end(&out.hidpp_event[0], HISTORY_DIVERT_UNANSWERED, 0, 0, 0x00c7);
}

static void test_a_keyboard_without_reprogrammable_controls_is_reported_and_left_alone(void)
{
	struct unifying_session s;
	struct tick_result tick;
	struct unifying_frame_out out;
	uint8_t f[UNIFYING_FRAME_MAX];

	session_heard(&s);
	tick_unqueued(&s, 20, &tick);
	hidpp(f, 0x00, 0x01, 0x00, 0x00, 0x00);
	session_feed(&s, f, sizeof(f), 30, &out);
	check_end(&out.hidpp_event, HISTORY_DIVERT_NO_FEATURE, 0, 0, 0);
	tick_unqueued(&s, 40, &tick);
	check_hidpp(&tick, find_battery_request, sizeof(find_battery_request));
}

static void test_a_refused_divert_is_counted_and_moves_on_to_the_other_key(void)
{
	struct unifying_session s;
	struct tick_result tick;
	struct unifying_frame_out out;
	uint8_t f[UNIFYING_FRAME_MAX];
	uint8_t want[UNIFYING_FRAME_MAX];

	session_found_the_feature(&s);
	tick_unqueued(&s, 40, &tick);
	divert_refusal(f);
	session_feed(&s, f, sizeof(f), 50, &out);
	tick_unqueued(&s, 60, &tick);
	divert_request(want, 0xc8);
	check_hidpp(&tick, want, sizeof(want));
	divert_reply(f, 0xc8);
	session_feed(&s, f, sizeof(f), 70, &out);
	check_end(&out.hidpp_event, HISTORY_DIVERT_FINISHED, 1, 1, 0);
}

static void test_diverted_brightness_keys_type_the_brightness_usages(void)
{
	static const struct {
		uint8_t cid;
		uint16_t usage;
	} steps[] = {{0xc7, HIDPP_BRIGHTNESS_DOWN},
		     {0x00, 0x0000},
		     {0xc8, HIDPP_BRIGHTNESS_UP},
		     {0x00, 0x0000}};
	struct unifying_session s;
	struct unifying_frame_out out;
	uint8_t f[UNIFYING_FRAME_MAX];

	session_diverted(&s);
	for (size_t i = 0; i < sizeof(steps) / sizeof(steps[0]); i++) {
		hidpp(f, 0x08, 0x00, 0x00, steps[i].cid, 0x00);
		session_feed(&s, f, sizeof(f), 100 + i, &out);
		CHECK_EQ(out.reports, 0);
		CHECK(out.diverted);
		CHECK_EQ(out.diverted_usage, steps[i].usage);
	}
}

static void test_an_fn_event_types_nothing(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	uint8_t f[UNIFYING_FRAME_MAX];

	session_diverted(&s);
	hidpp(f, 0x08, 0x00, 0x00, 0x34, 0x00);
	session_feed(&s, f, sizeof(f), 100, &out);
	CHECK_EQ(out.reports, 0);
	hidpp(f, 0x08, 0x00, 0x00, 0x00, 0x00);
	session_feed(&s, f, sizeof(f), 110, &out);
	CHECK_EQ(out.reports, 0);
}

static void test_a_brightness_event_before_the_feature_is_found_types_nothing(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	uint8_t f[UNIFYING_FRAME_MAX];

	session_heard(&s);
	hidpp(f, 0x08, 0x00, 0x00, 0xc7, 0x00);
	session_feed(&s, f, sizeof(f), 20, &out);
	CHECK_EQ(out.reports, 0);
}

static void test_a_connect_frame_diverts_again_without_a_second_lookup(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	struct tick_result tick;
	uint8_t want[UNIFYING_FRAME_MAX];
	uint32_t frames[UNIFYING_PLACES] = {0};

	session_diverted(&s);
	unifying_session_frame(&s, UNIFYING_PIPE_RECEIVER, connect_10, sizeof(connect_10), 0, 100,
			       nonce, fake_aes, &out);
	tick_queue(&s, 110, frames, &tick);
	CHECK(led_sent(&tick));
	two_packets(frames, 0);
	tick_queue(&s, 111, frames, &tick);
	divert_request(want, 0xc7);
	check_hidpp(&tick, want, sizeof(want));
}

static void test_no_divert_request_goes_out_during_a_pairing_attempt(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	struct tick_result tick;
	uint8_t f[UNIFYING_FRAME_MAX];

	session_heard(&s);
	unifying_session_open_pairing(&s, 15);
	request_1(f, 0xe1, 0x05);
	unifying_session_frame(&s, UNIFYING_PIPE_PAIRING, f, sizeof(f), 0, 16, nonce, fake_aes,
			       &out);
	tick_unqueued(&s, 20, &tick);
	CHECK(!hidpp_sent(&tick));
}

static void test_an_led_change_waits_until_the_queued_frame_is_taken(void)
{
	struct unifying_session s;
	struct tick_result out;

	uint32_t frames[UNIFYING_PLACES] = {7};

	session_paired(&s);
	tick_queue_leds(&s, 0, true, 0x02, frames, &out);
	CHECK(led_sent(&out));
	tick_queue_leds(&s, 1, true, 0x00, frames, &out);
	frames[0]++;
	tick_queue_leds(&s, 2, true, 0x03, frames, &out);
	CHECK(!led_sent(&out));
	frames[0]++;
	tick_queue(&s, 3, frames, &out);
	CHECK_EQ(leds_of(&out), 0x03);
	two_packets(frames, 0);
	tick_queue(&s, 4, frames, &out);
	CHECK(!led_sent(&out));
}

static void test_resends_while_a_frame_is_queued_are_sent_once_after_it_is_taken(void)
{
	struct unifying_session s;
	struct tick_result tick;
	struct unifying_frame_out out;

	uint32_t frames[UNIFYING_PLACES] = {7};

	session_paired(&s);
	tick_queue_leds(&s, 0, true, 0x02, frames, &tick);
	unifying_session_frame(&s, UNIFYING_PIPE_RECEIVER, connect_10, sizeof(connect_10), 0, 1,
			       nonce, fake_aes, &out);
	unifying_session_frame(&s, UNIFYING_PIPE_RECEIVER, connect_10, sizeof(connect_10), 0, 2,
			       nonce, fake_aes, &out);
	tick_queue(&s, 3, frames, &tick);
	CHECK(!led_sent(&tick));
	two_packets(frames, 0);
	tick_queue(&s, 4, frames, &tick);
	CHECK(led_sent(&tick));
	two_packets(frames, 0);
	tick_queue(&s, 5, frames, &tick);
	CHECK(!led_sent(&tick));
}

static void test_a_hidpp_frame_not_queued_is_given_again_once_reported(void)
{
	struct unifying_session s;
	struct tick_result first;
	struct tick_result out;

	session_heard(&s);
	tick_all(&s, 20, false, 0, no_frames, &first);
	CHECK(hidpp_sent(&first));
	tick_all(&s, 30, false, 0, no_frames, &out);
	CHECK(!hidpp_sent(&out));
	unifying_session_hidpp_unqueued(&s, 0);
	tick_all(&s, 40, false, 0, no_frames, &out);
	check_hidpp(&out, first.send[0].bytes, first.send[0].len);
}

static void test_a_dropped_hidpp_frame_is_given_again(void)
{
	struct unifying_session s;
	struct tick_result first;
	struct tick_result out;

	session_heard(&s);
	tick_queue(&s, 20, no_frames, &first);
	CHECK(hidpp_sent(&first));
	unifying_session_replies_dropped(&s, no_frames, 25);
	tick_all(&s, 30, false, 0, no_frames, &out);
	check_hidpp(&out, first.send[0].bytes, first.send[0].len);
}

static void test_a_dropped_led_frame_is_sent_again(void)
{
	struct unifying_session s;
	struct tick_result out;

	uint32_t frames[UNIFYING_PLACES] = {7};

	session_paired(&s);
	tick_queue_leds(&s, 0, true, 0x02, frames, &out);
	unifying_session_replies_dropped(&s, frames, 0);
	tick_queue(&s, 1, frames, &out);
	CHECK(led_sent(&out));
	two_packets(frames, 0);
	tick_queue(&s, 2, frames, &out);
	CHECK(!led_sent(&out));
	unifying_session_replies_dropped(&s, frames, 2);
	tick_queue(&s, 3, frames, &out);
	CHECK(!led_sent(&out));
}

static void test_a_divert_request_waits_behind_a_queued_led_frame(void)
{
	struct unifying_session s;
	struct tick_result out;

	uint32_t frames[UNIFYING_PLACES] = {0};

	session_heard(&s);
	tick_queue_leds(&s, 20, true, 0x02, frames, &out);
	CHECK(led_sent(&out));
	CHECK(!hidpp_sent(&out));
	frames[0]++;
	tick_queue(&s, 21, frames, &out);
	CHECK(!hidpp_sent(&out));
	frames[0]++;
	tick_queue(&s, 22, frames, &out);
	check_hidpp(&out, find_request, sizeof(find_request));
}

static void test_a_request_the_sleeping_keyboard_never_takes_is_not_sent_again(void)
{
	struct unifying_session s;
	struct tick_result out;

	session_heard(&s);
	tick_queue(&s, 20, no_frames, &out);
	check_hidpp(&out, find_request, sizeof(find_request));
	tick_queue(&s, 20 + 100000, no_frames, &out);
	CHECK(!hidpp_sent(&out));
	CHECK(!out.hidpp_event[0].pending);
}

static void test_a_dropped_request_is_sent_again_without_counting_a_try(void)
{
	struct unifying_session s;
	struct tick_result out;
	uint32_t frames[UNIFYING_PLACES] = {0};
	uint64_t now;

	session_heard(&s);
	tick_queue(&s, 20, frames, &out);
	unifying_session_replies_dropped(&s, frames, 20);
	now = run_out_retries(&s, 21, frames, find_request, sizeof(find_request));
	tick_queue(&s, now, frames, &out);
	check_end(&out.hidpp_event[0], HISTORY_DIVERT_UNANSWERED, 0, 0, 0);
}

static void test_a_wake_sends_the_divert_once(void)
{
	struct unifying_session s;
	struct tick_result tick;
	struct unifying_frame_out out;
	uint8_t want[UNIFYING_FRAME_MAX];
	uint64_t silent;
	uint32_t frames[UNIFYING_PLACES] = {0};

	session_diverted(&s);
	silent = silence_after(&s, 70) + 1;
	tick_unqueued(&s, silent, &tick);
	unifying_session_frame(&s, UNIFYING_PIPE_RECEIVER, connect_10, sizeof(connect_10), 0,
			       silent + 10, nonce, fake_aes, &out);
	tick_queue(&s, silent + 11, frames, &tick);
	CHECK(led_sent(&tick));
	two_packets(frames, 0);
	tick_queue(&s, silent + 12, frames, &tick);
	divert_request(want, 0xc7);
	check_hidpp(&tick, want, sizeof(want));
	unifying_session_frame(&s, UNIFYING_PIPE_RECEIVER, connect_10, sizeof(connect_10), 0,
			       silent + 13, nonce, fake_aes, &out);
	two_packets(frames, 0);
	tick_queue(&s, silent + 14, frames, &tick);
	CHECK(led_sent(&tick));
	hear(&s, silent + 15, &out);
	CHECK_EQ(out.heard, UNIFYING_HEARD_WOKE);
	two_packets(frames, 0);
	tick_queue(&s, silent + 16, frames, &tick);
	CHECK(!led_sent(&tick));
	CHECK(!hidpp_sent(&tick));
}

static void test_a_brightness_key_is_given_apart_from_a_held_media_key(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	uint8_t f[UNIFYING_FRAME_MAX];

	session_diverted(&s);
	session_feed(&s, media_volume_up, sizeof(media_volume_up), 100, &out);
	CHECK_EQ(out.report[0].consumer, 0x00e9);
	CHECK(!out.diverted);
	hidpp(f, 0x08, 0x00, 0x00, 0xc7, 0x00);
	session_feed(&s, f, sizeof(f), 110, &out);
	CHECK_EQ(out.reports, 0);
	CHECK_EQ(out.diverted_usage, HIDPP_BRIGHTNESS_DOWN);
	session_feed(&s, media_release, sizeof(media_release), 120, &out);
	CHECK_EQ(out.report[0].consumer, 0);
	CHECK(!out.diverted);
}

static void test_a_repeated_diverted_event_is_given_again(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	uint8_t f[UNIFYING_FRAME_MAX];

	session_diverted(&s);
	hidpp(f, 0x08, 0x00, 0x00, 0xc7, 0x00);
	session_feed(&s, f, sizeof(f), 100, &out);
	session_feed(&s, f, sizeof(f), 110, &out);
	CHECK(out.diverted);
	CHECK_EQ(out.diverted_usage, HIDPP_BRIGHTNESS_DOWN);
}

static void test_a_held_brightness_key_is_released_by_the_silence(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	struct tick_result tick;
	uint8_t f[UNIFYING_FRAME_MAX];

	session_diverted(&s);
	hidpp(f, 0x08, 0x00, 0x00, 0xc7, 0x00);
	session_feed(&s, f, sizeof(f), 100, &out);
	tick_all(&s, silence_after(&s, 100) + 1, false, 0, no_frames, &tick);
	CHECK(tick.release);
}

static void session_battery_answered(struct unifying_session *s, uint8_t index)
{
	struct tick_result tick;
	struct unifying_frame_out out;
	uint8_t f[UNIFYING_FRAME_MAX];

	session_diverted(s);
	tick_unqueued(s, 80, &tick);
	hidpp(f, 0x00, 0x01, index, 0x00, 0x00);
	session_feed(s, f, sizeof(f), 90, &out);
}

static void session_battery_found(struct unifying_session *s)
{
	session_battery_answered(s, 0x07);
}

static void session_battery_read(struct unifying_session *s)
{
	struct tick_result tick;
	struct unifying_frame_out out;
	uint8_t f[UNIFYING_FRAME_MAX];

	session_battery_found(s);
	tick_unqueued(s, 100, &tick);
	hidpp(f, 0x07, 0x01, 0x55, 0x32, 0x01);
	session_feed(s, f, sizeof(f), 110, &out);
}

static void test_the_battery_is_read_once_after_the_divert(void)
{
	struct unifying_session s;
	struct tick_result tick;
	struct unifying_frame_out out;
	uint8_t f[UNIFYING_FRAME_MAX];

	session_diverted(&s);
	tick_unqueued(&s, 80, &tick);
	check_hidpp(&tick, find_battery_request, sizeof(find_battery_request));
	hidpp(f, 0x00, 0x01, 0x07, 0x00, 0x00);
	session_feed(&s, f, sizeof(f), 90, &out);
	tick_unqueued(&s, 100, &tick);
	check_hidpp(&tick, read_battery_request, sizeof(read_battery_request));
	hidpp(f, 0x07, 0x01, 0x55, 0x32, 0x01);
	session_feed(&s, f, sizeof(f), 110, &out);
	CHECK_EQ(s.places[0].battery.level, 85);
	CHECK_EQ(s.places[0].battery.charging, DEVICE_CHARGING_CHARGING);
	tick_unqueued(&s, 120, &tick);
	CHECK(!hidpp_sent(&tick));
}

static void test_battery_events_update_the_level_and_charging(void)
{
	static const struct {
		uint8_t level, status;
		enum device_charging charging;
	} steps[] = {{80, 0x00, DEVICE_CHARGING_DISCHARGING},
		     {90, 0x02, DEVICE_CHARGING_CHARGING},
		     {100, 0x03, DEVICE_CHARGING_CHARGED},
		     {95, 0x04, DEVICE_CHARGING_CHARGING},
		     {95, 0x08, DEVICE_CHARGING_UNKNOWN}};
	struct unifying_session s;
	struct unifying_frame_out out;
	uint8_t f[UNIFYING_FRAME_MAX];

	session_battery_read(&s);
	for (size_t i = 0; i < sizeof(steps) / sizeof(steps[0]); i++) {
		hidpp(f, 0x07, 0x00, steps[i].level, 0x00, steps[i].status);
		session_feed(&s, f, sizeof(f), 200 + i, &out);
		CHECK_EQ(out.reports, 0);
		CHECK_EQ(s.places[0].battery.level, steps[i].level);
		CHECK_EQ(s.places[0].battery.charging, steps[i].charging);
	}
}

static void test_a_charging_event_without_a_level_keeps_the_level_unknown(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	uint8_t f[UNIFYING_FRAME_MAX];

	session_battery_read(&s);
	hidpp(f, 0x07, 0x00, 0x00, 0x00, 0x01);
	session_feed(&s, f, sizeof(f), 200, &out);
	CHECK_EQ(s.places[0].battery.level, DEVICE_NO_BATTERY);
	CHECK_EQ(s.places[0].battery.charging, DEVICE_CHARGING_CHARGING);
}

static void test_a_battery_event_before_the_lookup_is_ignored(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	uint8_t f[UNIFYING_FRAME_MAX];

	session_diverted(&s);
	hidpp(f, 0x07, 0x00, 0x64, 0x32, 0x00);
	session_feed(&s, f, sizeof(f), 80, &out);
	CHECK_EQ(s.places[0].battery.level, DEVICE_NO_BATTERY);
}

static void test_a_keyboard_without_battery_status_is_asked_for_unified_battery(void)
{
	struct unifying_session s;
	struct tick_result out;

	session_battery_answered(&s, 0x00);
	tick_unqueued(&s, 100, &out);
	check_hidpp(&out, find_unified_battery_request, sizeof(find_unified_battery_request));
}

static void test_a_keyboard_without_a_battery_feature_is_not_asked_its_level(void)
{
	struct unifying_session s;
	struct tick_result tick;
	struct unifying_frame_out out;
	uint8_t f[UNIFYING_FRAME_MAX];

	session_battery_answered(&s, 0x00);
	tick_unqueued(&s, 100, &tick);
	hidpp(f, 0x00, 0x01, 0x00, 0x00, 0x00);
	session_feed(&s, f, sizeof(f), 110, &out);
	tick_unqueued(&s, 120, &tick);
	CHECK(!hidpp_sent(&tick));
	CHECK_EQ(s.places[0].battery.level, DEVICE_NO_BATTERY);
}

static void test_an_unanswered_battery_read_logs_no_divert_event(void)
{
	struct unifying_session s;
	struct tick_result out;
	uint32_t frames[UNIFYING_PLACES] = {0};
	uint64_t now;

	session_battery_found(&s);
	now = run_out_retries(&s, 100, frames, read_battery_request,
			      sizeof(read_battery_request));
	tick_queue(&s, now, frames, &out);
	CHECK(!hidpp_sent(&out));
	CHECK(!out.hidpp_event[0].pending);
	CHECK_EQ(s.places[0].battery.level, DEVICE_NO_BATTERY);
}

static void session_reconnected_after_a_full_run(struct unifying_session *s)
{
	struct unifying_frame_out out;

	session_battery_read(s);
	unifying_session_frame(s, UNIFYING_PIPE_RECEIVER, connect_10, sizeof(connect_10), 0, 200,
			       nonce, fake_aes, &out);
}

static void test_a_reconnect_keeps_the_battery_level(void)
{
	struct unifying_session s;

	session_reconnected_after_a_full_run(&s);
	CHECK_EQ(s.places[0].battery.level, 85);
}

static void test_a_reconnect_takes_the_connect_battery_event_at_once(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	uint8_t f[UNIFYING_FRAME_MAX];

	session_reconnected_after_a_full_run(&s);
	hidpp(f, 0x07, 0x00, 0x32, 0x00, 0x00);
	session_feed(&s, f, sizeof(f), 210, &out);
	CHECK_EQ(s.places[0].battery.level, 50);
}

static void test_a_reconnect_reads_no_battery_after_the_divert(void)
{
	struct unifying_session s;
	struct tick_result tick;
	struct unifying_frame_out out;
	uint8_t f[UNIFYING_FRAME_MAX];

	session_reconnected_after_a_full_run(&s);
	tick_unqueued(&s, 210, &tick);
	divert_reply(f, 0xc7);
	session_feed(&s, f, sizeof(f), 220, &out);
	tick_unqueued(&s, 230, &tick);
	divert_reply(f, 0xc8);
	session_feed(&s, f, sizeof(f), 240, &out);
	check_end(&out.hidpp_event, HISTORY_DIVERT_FINISHED, 2, 0, 0);
	tick_unqueued(&s, 250, &tick);
	CHECK(!hidpp_sent(&tick));
}

static void test_a_battery_fault_is_its_own_state(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	uint8_t f[UNIFYING_FRAME_MAX];

	session_battery_read(&s);
	for (uint8_t status = 5; status <= 7; status++) {
		hidpp(f, 0x07, 0x00, 0x40, 0x00, status);
		session_feed(&s, f, sizeof(f), 200 + status, &out);
		CHECK_EQ(s.places[0].battery.charging, DEVICE_CHARGING_BATTERY_FAULT);
	}
}

static void pair_into_place(struct unifying_session *s, uint8_t place, uint8_t type)
{
	struct unifying_frame_out out;
	uint8_t f[UNIFYING_FRAME_MAX];

	unifying_session_open_pairing(s, 200);
	request_1_of_type(f, type);
	unifying_session_frame(s, UNIFYING_PIPE_PAIRING, f, sizeof(f), 0, 210, nonce, fake_aes,
			       &out);
	request_2(f, 0xe1);
	unifying_session_frame(s, unifying_place_pipe(place), f, sizeof(f), 0, 220, nonce, fake_aes,
			       &out);
	request_3(f, 0x00);
	unifying_session_frame(s, unifying_place_pipe(place), f, sizeof(f), 0, 230, nonce, fake_aes,
			       &out);
	CHECK_EQ(out.event, UNIFYING_RX_PAIRED);
	CHECK_EQ(out.paired_place, place);
	CHECK_EQ(out.earlier, 0);
}

static void test_a_keyboard_paired_into_a_place_gets_its_own_battery_run_and_leds(void)
{
	struct unifying_session s;
	struct tick_result tick;
	uint32_t frames[UNIFYING_PLACES] = {0};

	session_battery_read(&s);
	tick_queue_leds(&s, 200, true, 0x02, frames, &tick);
	two_packets(frames, 0);
	tick_queue(&s, 201, frames, &tick);
	pair_into_place(&s, 1, 0x01);
	CHECK_EQ(s.places[1].battery.level, DEVICE_NO_BATTERY);
	CHECK_EQ(s.places[0].battery.level, 85);
	tick_queue(&s, 240, frames, &tick);
	CHECK_EQ(tick.sends, 1);
	CHECK(sent_to(&tick, 1, UNIFYING_QUEUED_LED) != NULL);
	CHECK_EQ(tick.send[0].leds, 0x02);
	two_packets(frames, 1);
	tick_queue(&s, 250, frames, &tick);
	check_hidpp_to(&tick, 1, find_request, sizeof(find_request));
}

static void test_a_keyboard_paired_after_the_last_is_forgotten_gets_the_pcs_lock_state(void)
{
	struct unifying_session s;
	struct unifying_forget_out forgot;
	struct tick_result tick;
	uint32_t frames[UNIFYING_PLACES] = {0};

	session_paired(&s);
	tick_queue_leds(&s, 100, true, 0x02, frames, &tick);
	two_packets(frames, 0);
	tick_queue(&s, 101, frames, &tick);
	unifying_session_forget(&s, 0, &forgot);
	CHECK(!unifying_has_device(&s.pairing));
	pair_into_place(&s, 0, 0x01);
	tick_queue(&s, 240, frames, &tick);
	CHECK_EQ(leds_of(&tick), 0x02);
}

static void test_a_keyboard_paired_after_boot_is_sent_every_lock_off(void)
{
	struct unifying_session s;
	struct tick_result tick;
	uint32_t frames[UNIFYING_PLACES] = {0};

	unifying_session_init(&s, &receiver);
	pair_into_place(&s, 0, 0x01);
	tick_queue(&s, 240, frames, &tick);
	CHECK_EQ(leds_of(&tick), 0x00);
}

static void session_holding_a_key(struct unifying_session *s)
{
	struct unifying_frame_out out;
	uint8_t f[UNIFYING_FRAME_MAX];

	session_paired(s);
	keystroke(f, 0x5f66f458, release);
	unifying_session_frame(s, PIPE_0, f, sizeof(f), 0, 10, nonce, fake_aes, &out);
	keystroke(f, 0x5f66f459, press_a);
	unifying_session_frame(s, PIPE_0, f, sizeof(f), 0, 20, nonce, fake_aes, &out);
	CHECK_EQ(out.reports, 1);
}

static void test_a_session_releases_a_held_key_once_after_twice_the_keep_alive(void)
{
	struct unifying_session s;
	struct tick_result out;
	uint64_t limit;

	session_holding_a_key(&s);
	limit = 20 + 2 * (uint64_t)s.places[0].link.keepalive_ms;
	tick_unqueued(&s, limit, &out);
	CHECK(!out.release);
	tick_unqueued(&s, limit + 1, &out);
	CHECK(out.release);
	tick_unqueued(&s, limit + 1000, &out);
	CHECK(!out.release);
}

static void test_a_session_releases_a_held_key_on_a_connect_frame_only(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	uint8_t other[sizeof(connect_10)];

	session_holding_a_key(&s);
	memcpy(other, connect_10, sizeof(other));
	other[sizeof(other) - 1] ^= 0x10;
	unifying_session_frame(&s, UNIFYING_PIPE_RECEIVER, other, sizeof(other), 0, 30, nonce,
			       fake_aes, &out);
	CHECK(!out.release);
	unifying_session_frame(&s, UNIFYING_PIPE_RECEIVER, connect_10, sizeof(connect_10), 0, 40,
			       nonce, fake_aes, &out);
	CHECK(out.release);
}

static void test_the_first_frame_is_first_contact_counted_from_the_start(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;

	session_paired(&s);
	hear(&s, 700, &out);
	CHECK_EQ(out.heard, UNIFYING_HEARD_FIRST);
	CHECK_EQ(out.down_ms, 700);
	hear(&s, 800, &out);
	CHECK_EQ(out.heard, UNIFYING_HEARD_NONE);
}

static void test_silence_is_reported_once_and_the_next_frame_ends_it(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	struct tick_result tick;
	uint64_t silent;

	session_paired(&s);
	hear(&s, 1000, &out);
	silent = silence_after(&s, 1000);
	tick_unqueued(&s, silent - 1, &tick);
	CHECK(!tick.went_silent);
	tick_unqueued(&s, silent, &tick);
	CHECK(tick.went_silent);
	CHECK_EQ(tick.silent_ms[0], silent - 1000);
	tick_unqueued(&s, silent + 10, &tick);
	CHECK(!tick.went_silent);
	hear(&s, silent + 5000, &out);
	CHECK_EQ(out.heard, UNIFYING_HEARD_AGAIN);
	CHECK_EQ(out.down_ms, 5000);
}

static void test_a_gap_an_idle_keyboard_could_leave_is_no_silence_after_a_short_keep_alive(void)
{
	struct unifying_session s;
	struct unifying_frame_out frame;
	struct tick_result out;
	uint64_t idle_gap = 2 * (uint64_t)UNIFYING_KEEPALIVE_DEFAULT_MS;

	session_heard(&s);
	unifying_session_frame(&s, PIPE_0, set_keep_alive_88, sizeof(set_keep_alive_88), -60, 30,
			       nonce, fake_aes, &frame);
	tick_unqueued(&s, 30 + 2 * 88 + 1, &out);
	CHECK(!out.went_silent);
	CHECK(unifying_session_place_connected(&s, 0, 30 + idle_gap - 1));
	tick_unqueued(&s, 30 + idle_gap, &out);
	CHECK(out.went_silent);
}

static void test_a_connect_frame_during_the_silence_makes_it_a_wake(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	struct tick_result tick;
	uint64_t silent;

	session_paired(&s);
	hear(&s, 1000, &out);
	silent = silence_after(&s, 1000);
	tick_unqueued(&s, silent, &tick);
	unifying_session_frame(&s, UNIFYING_PIPE_RECEIVER, connect_10, sizeof(connect_10), 0,
			       silent + 100, nonce, fake_aes, &out);
	CHECK(!out.reconnected);
	hear(&s, silent + 120, &out);
	CHECK_EQ(out.heard, UNIFYING_HEARD_WOKE);
	tick_all(&s, silence_after(&s, silent + 120), false, 0, no_frames, &tick);
	hear(&s, silence_after(&s, silent + 120) + 50, &out);
	CHECK_EQ(out.heard, UNIFYING_HEARD_AGAIN);
}

static void test_a_connect_frame_while_connected_is_a_reconnect_not_a_wake(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	uint8_t other[sizeof(connect_10)];

	session_paired(&s);
	hear(&s, 1000, &out);
	memcpy(other, connect_10, sizeof(other));
	other[sizeof(other) - 1] ^= 0x10;
	unifying_session_frame(&s, UNIFYING_PIPE_RECEIVER, other, sizeof(other), 0, 1010, nonce,
			       fake_aes, &out);
	CHECK(!out.reconnected);
	unifying_session_frame(&s, UNIFYING_PIPE_RECEIVER, connect_10, sizeof(connect_10), 0, 1020,
			       nonce, fake_aes, &out);
	CHECK(out.reconnected);
	hear(&s, 1030, &out);
	CHECK_EQ(out.heard, UNIFYING_HEARD_NONE);
}

static void test_an_unpaired_session_never_goes_silent(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	struct tick_result tick;

	unifying_session_init(&s, &receiver);
	hear(&s, 1000, &out);
	tick_unqueued(&s, 100000, &tick);
	CHECK(!tick.went_silent);
}

static void test_a_keyboard_going_quiet_while_pairing_is_open_is_reported_silent(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	struct tick_result tick;

	session_paired(&s);
	hear(&s, 1000, &out);
	unifying_session_open_pairing(&s, 1500);
	tick_all(&s, silence_after(&s, 1000) - 1, false, 0, no_frames, &tick);
	CHECK(!tick.went_silent);
	tick_all(&s, silence_after(&s, 1000), false, 0, no_frames, &tick);
	CHECK(tick.went_silent);
	CHECK(!unifying_session_place_connected(&s, 0, silence_after(&s, 1000)));
}

static void test_silence_after_a_pairing_counts_from_its_last_frame(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	struct tick_result tick;
	uint8_t f[UNIFYING_FRAME_MAX];

	unifying_session_init(&s, &receiver);
	unifying_session_open_pairing(&s, 0);
	request_1(f, 0xe1, 0x05);
	unifying_session_frame(&s, UNIFYING_PIPE_PAIRING, f, sizeof(f), 0, 0, nonce, NULL, &out);
	tick_unqueued(&s, 5, &tick);
	request_2(f, 0xe1);
	unifying_session_frame(&s, PIPE_0, f, sizeof(f), 0, 10, nonce, fake_aes, &out);
	request_3(f, 0x00);
	unifying_session_frame(&s, PIPE_0, f, sizeof(f), 0, 20, nonce, fake_aes, &out);
	CHECK_EQ(out.event, UNIFYING_RX_PAIRED);
	tick_all(&s, silence_after(&s, 20) - 1, false, 0, no_frames, &tick);
	CHECK(!tick.went_silent);
	tick_all(&s, silence_after(&s, 20), false, 0, no_frames, &tick);
	CHECK(tick.went_silent);
}

static void test_silence_after_pairing_another_keyboard_counts_from_its_last_frame(void)
{
	struct unifying_session s;
	struct tick_result tick;
	struct unifying_frame_out out;
	uint8_t f[UNIFYING_FRAME_MAX];

	session_paired(&s);
	unifying_session_open_pairing(&s, 0);
	tick_unqueued(&s, 1, &tick);
	request_1(f, 0xe1, 0x05);
	unifying_session_frame(&s, UNIFYING_PIPE_PAIRING, f, sizeof(f), 0, 2, nonce, NULL, &out);
	request_2(f, 0xe1);
	unifying_session_frame(&s, unifying_place_pipe(1), f, sizeof(f), 0, 10, nonce, fake_aes,
			       &out);
	request_3(f, 0x00);
	unifying_session_frame(&s, unifying_place_pipe(1), f, sizeof(f), 0, 20, nonce, fake_aes,
			       &out);
	CHECK_EQ(out.event, UNIFYING_RX_PAIRED);
	CHECK_EQ(out.place, 1);
	tick_unqueued(&s, 30, &tick);
	tick_all(&s, silence_after(&s, 20) - 1, false, 0, no_frames, &tick);
	CHECK(!tick.went_silent);
	tick_all(&s, silence_after(&s, 20), false, 0, no_frames, &tick);
	CHECK(tick.went_silent);
}

static void test_a_refused_keystroke_and_a_bad_checksum_are_invalid(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	uint8_t f[UNIFYING_FRAME_MAX];
	uint8_t bad[sizeof(keep_alive_1100)];

	session_holding_a_key(&s);
	keystroke(f, 0x5f66f400, press_a);
	unifying_session_frame(&s, PIPE_0, f, sizeof(f), 0, 30, nonce, fake_aes, &out);
	CHECK(out.invalid);
	hear(&s, 40, &out);
	CHECK(!out.invalid);
	memcpy(bad, keep_alive_1100, sizeof(bad));
	bad[sizeof(bad) - 1] ^= 0x10;
	unifying_session_frame(&s, PIPE_0, bad, sizeof(bad), 0, 50, nonce, fake_aes,
			       &out);
	CHECK(out.invalid);
}

static void test_a_forged_keystroke_starts_the_attack_once(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	uint8_t f[UNIFYING_FRAME_MAX];

	session_holding_a_key(&s);
	keystroke(f, 0x5f66f45a, forged);
	unifying_session_frame(&s, PIPE_0, f, sizeof(f), 0, 30, nonce, fake_aes, &out);
	CHECK(out.attack_started);
	CHECK(out.invalid);
	keystroke(f, 0x5f66f45b, forged);
	unifying_session_frame(&s, PIPE_0, f, sizeof(f), 0, 40, nonce, fake_aes, &out);
	CHECK(!out.attack_started);
	keystroke(f, 0x5f66f45c, forged);
	unifying_session_frame(&s, PIPE_0, f, sizeof(f), 0, 40 + UNIFYING_ATTACK_MS,
			       nonce, fake_aes, &out);
	CHECK(out.attack_started);
}

static void test_a_window_that_runs_out_is_reported_closed_once(void)
{
	struct unifying_session s;
	struct tick_result out;

	session_paired(&s);
	unifying_session_open_pairing(&s, 0);
	tick_unqueued(&s, DIAG_PAIR_WINDOW_MS - 1, &out);
	CHECK(!out.window_closed);
	tick_unqueued(&s, DIAG_PAIR_WINDOW_MS, &out);
	CHECK(out.window_closed);
	tick_unqueued(&s, DIAG_PAIR_WINDOW_MS + 10, &out);
	CHECK(!out.window_closed);
}

static void test_a_window_closed_by_pairing_is_not_reported(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	struct tick_result tick;
	uint8_t f[UNIFYING_FRAME_MAX];

	unifying_session_init(&s, &receiver);
	unifying_session_open_pairing(&s, 0);
	request_1(f, 0xe1, 0x05);
	unifying_session_frame(&s, UNIFYING_PIPE_PAIRING, f, sizeof(f), 0, 0, nonce, NULL, &out);
	request_2(f, 0xe1);
	unifying_session_frame(&s, PIPE_0, f, sizeof(f), 0, 10, nonce, fake_aes, &out);
	request_3(f, 0x00);
	unifying_session_frame(&s, PIPE_0, f, sizeof(f), 0, 20, nonce, fake_aes, &out);
	CHECK_EQ(out.event, UNIFYING_RX_PAIRED);
	tick_unqueued(&s, 30, &tick);
	CHECK(!tick.window_closed);
}

static void test_an_expired_attempt_reports_the_step_it_reached(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	struct tick_result tick;
	uint8_t f[UNIFYING_FRAME_MAX];

	unifying_session_init(&s, &receiver);
	unifying_session_open_pairing(&s, 0);
	request_1(f, 0xe1, 0x05);
	unifying_session_frame(&s, UNIFYING_PIPE_PAIRING, f, sizeof(f), 0, 0, nonce, NULL, &out);
	tick_unqueued(&s, UNIFYING_PAIRING_TIMEOUT_MS + 1, &tick);
	CHECK(tick.attempt_expired);
	CHECK_EQ(tick.expired_step, 1);
}

static void test_a_window_is_not_reported_closed_while_an_attempt_finishes(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	struct tick_result tick;
	uint8_t f[UNIFYING_FRAME_MAX];
	uint64_t end = DIAG_PAIR_WINDOW_MS;

	unifying_session_init(&s, &receiver);
	unifying_session_open_pairing(&s, 0);
	request_1(f, 0xe1, 0x05);
	unifying_session_frame(&s, UNIFYING_PIPE_PAIRING, f, sizeof(f), 0, end - 1, nonce, NULL,
			       &out);
	tick_unqueued(&s, end, &tick);
	CHECK(!tick.window_closed);
	request_2(f, 0xe1);
	unifying_session_frame(&s, PIPE_0, f, sizeof(f), 0, end + 10, nonce, fake_aes,
			       &out);
	request_3(f, 0x00);
	unifying_session_frame(&s, PIPE_0, f, sizeof(f), 0, end + 20, nonce, fake_aes,
			       &out);
	CHECK_EQ(out.event, UNIFYING_RX_PAIRED);
	tick_unqueued(&s, end + 30, &tick);
	CHECK(!tick.window_closed);
}

static void test_a_window_is_reported_closed_when_the_attempt_it_outlasted_expires(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	struct tick_result tick;
	uint8_t f[UNIFYING_FRAME_MAX];
	uint64_t last = DIAG_PAIR_WINDOW_MS - 1;

	session_paired(&s);
	unifying_session_open_pairing(&s, 0);
	request_1(f, 0xe1, 0x05);
	unifying_session_frame(&s, UNIFYING_PIPE_PAIRING, f, sizeof(f), 0, last, nonce, NULL, &out);
	tick_unqueued(&s, DIAG_PAIR_WINDOW_MS, &tick);
	CHECK(!tick.window_closed);
	tick_unqueued(&s, last + UNIFYING_PAIRING_TIMEOUT_MS + 1, &tick);
	CHECK(tick.attempt_expired);
	CHECK(tick.window_closed);
	tick_unqueued(&s, last + UNIFYING_PAIRING_TIMEOUT_MS + 2, &tick);
	CHECK(!tick.window_closed);
}

static void test_a_window_opened_again_during_an_attempt_closes_when_it_expires(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	struct tick_result tick;
	uint8_t f[UNIFYING_FRAME_MAX];
	uint64_t expiry = 1000 + UNIFYING_PAIRING_TIMEOUT_MS + 1;

	session_paired(&s);
	unifying_session_open_pairing(&s, 0);
	request_1(f, 0xe1, 0x05);
	unifying_session_frame(&s, UNIFYING_PIPE_PAIRING, f, sizeof(f), 0, 1000, nonce, NULL, &out);
	unifying_session_open_pairing(&s, 1010);
	CHECK_EQ(window_of(&s.pairing, 1010).pairing_window, DIAG_WINDOW_PAIRING);
	tick_unqueued(&s, expiry, &tick);
	CHECK(tick.attempt_expired);
	CHECK(tick.window_closed);
	CHECK(!unifying_pairing_window_open(&s.pairing, expiry));
	tick_unqueued(&s, 1010 + DIAG_PAIR_WINDOW_MS, &tick);
	CHECK(!tick.window_closed);
}

static void test_forgetting_the_last_device_mid_attempt_closes_pairing(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	struct unifying_forget_out forgotten;
	uint8_t f[UNIFYING_FRAME_MAX];

	session_paired(&s);
	unifying_session_open_pairing(&s, 0);
	request_1(f, 0xe1, 0x05);
	unifying_session_frame(&s, UNIFYING_PIPE_PAIRING, f, sizeof(f), 0, 1000, nonce, NULL, &out);
	unifying_session_forget(&s, 0, &forgotten);
	CHECK(forgotten.window_closed);
	CHECK(!unifying_pairing_window_open(&s.pairing, 1000));
}

static void test_pairing_stays_open_when_the_keyboard_is_heard(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;

	session_paired(&s);
	unifying_session_open_pairing(&s, 0);
	hear(&s, 100, &out);
	CHECK(unifying_pairing_window_open(&s.pairing, 110));
	CHECK(unifying_session_place_connected(&s, 0, 110));
}

static void test_a_session_with_no_keyboard_closes_pairing_after_30_s(void)
{
	struct unifying_session s;
	struct tick_result out;

	unifying_session_init(&s, &receiver);
	unifying_session_open_pairing(&s, 0);
	tick_unqueued(&s, DIAG_PAIR_WINDOW_MS, &out);
	CHECK(out.window_closed);
	CHECK(!unifying_pairing_window_open(&s.pairing, DIAG_PAIR_WINDOW_MS));
	CHECK(!unifying_has_device(&s.pairing));
}

static void give_place_key(uint8_t record[UNIFYING_RECORD_LEN], uint8_t place)
{
	record[sizeof(((struct unifying_device *)0)->wpid)] = 0x10 + place;
}

/* types is NULL to keep the type the record was paired with. */
static void session_with_kinds(struct unifying_session *s, const uint8_t *types, uint8_t n)
{
	struct unifying_pairing done = open_pairing();
	uint8_t record[UNIFYING_RECORD_LEN];

	pair_fully(&done);
	unifying_record_of(&done, 0, record);
	unifying_session_init(s, &receiver);
	for (uint8_t place = 0; place < n; place++) {
		give_place_key(record, place);
		if (types) {
			record[offsetof(struct unifying_device, type)] = types[place];
		}
		unifying_session_restore(s, place, record);
	}
}

static void session_with_places(struct unifying_session *s, uint8_t n)
{
	session_with_kinds(s, NULL, n);
}

static void send(struct unifying_session *s, uint8_t place, const uint8_t *f, size_t len,
		 uint64_t now, struct unifying_frame_out *out)
{
	unifying_session_frame(s, unifying_place_pipe(place), f, len, -60, now, nonce, fake_aes,
			       out);
}

static void send_key(struct unifying_session *s, uint8_t place, uint32_t counter,
		     const uint8_t plain[REPORT_KEYBOARD_LEN], uint64_t now,
		     struct unifying_frame_out *out)
{
	uint8_t f[UNIFYING_FRAME_MAX];

	keystroke(f, counter, plain);
	send(s, place, f, sizeof(f), now, out);
}

static void connect_frame_from(struct unifying_session *s, uint8_t place, uint64_t now,
			       struct unifying_frame_out *out)
{
	uint8_t connect[sizeof(connect_10)];

	memcpy(connect, connect_10, sizeof(connect));
	connect[0] = unifying_place_octet(place);
	seal(connect, sizeof(connect));
	unifying_session_frame(s, UNIFYING_PIPE_RECEIVER, connect, sizeof(connect), 0, now, nonce,
			       fake_aes, out);
}

static void test_a_first_connect_after_the_dongle_starts_is_no_reconnect(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;

	session_with_places(&s, 1);
	connect_frame_from(&s, 0, 1000, &out);
	CHECK(!out.reconnected);
	hear_place(&s, 0, 1010, &out);
	CHECK_EQ(out.heard, UNIFYING_HEARD_FIRST);
}

static void test_a_repeated_connect_frame_is_one_reconnect(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;

	session_with_places(&s, 1);
	hear_place(&s, 0, 1000, &out);
	connect_frame_from(&s, 0, 1010, &out);
	CHECK(out.reconnected);
	connect_frame_from(&s, 0, 1012, &out);
	CHECK(!out.reconnected);
	hear_place(&s, 0, 1020, &out);
	connect_frame_from(&s, 0, 1030, &out);
	CHECK(out.reconnected);
}

/* Places 0 to n - 1 hold the device pair_into_place pairs. */
static void session_with_earlier_pairings(struct unifying_session *s, uint8_t n)
{
	session_with_places(s, n);
	pair_into_place(s, n, 0x01);
	unifying_session_saved(s, n);
}

static void test_a_device_paired_again_names_its_earlier_places_once_it_connects(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;

	session_with_earlier_pairings(&s, 2);
	send(&s, 2, keep_alive_1100, sizeof(keep_alive_1100), 240, &out);
	CHECK_EQ(out.earlier, 0);
	connect_frame_from(&s, 2, 250, &out);
	CHECK_EQ(out.earlier, 1u << 0 | 1u << 1);
	connect_frame_from(&s, 2, 260, &out);
	CHECK_EQ(out.earlier, 0);
}

static void test_a_pairing_leaves_devices_of_another_serial_or_wpid(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;

	session_with_places(&s, 3);
	s.pairing.devices[0].serial[3] ^= 1;
	s.pairing.devices[1].wpid[1] ^= 1;
	pair_into_place(&s, 3, 0x01);
	unifying_session_saved(&s, 3);
	connect_frame_from(&s, 3, 250, &out);
	CHECK_EQ(out.earlier, 1u << 2);
}

static void test_an_old_place_connecting_after_the_pairing_names_none(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;

	session_with_earlier_pairings(&s, 1);
	connect_frame_from(&s, 0, 240, &out);
	CHECK_EQ(out.earlier, 0);
	connect_frame_from(&s, 1, 250, &out);
	CHECK_EQ(out.earlier, 1u << 0);
}

static void test_a_pairing_that_was_not_saved_keeps_the_earlier_ones(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;

	session_with_places(&s, 1);
	pair_into_place(&s, 1, 0x01);
	connect_frame_from(&s, 1, 250, &out);
	CHECK(out.reconnected);
	CHECK_EQ(out.earlier, 0);
}

static void test_devices_without_a_serial_are_not_taken_for_one(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;

	session_with_earlier_pairings(&s, 1);
	memset(s.pairing.devices[0].serial, 0, UNIFYING_SERIAL_LEN);
	memset(s.pairing.devices[1].serial, 0, UNIFYING_SERIAL_LEN);
	connect_frame_from(&s, 1, 250, &out);
	CHECK_EQ(out.earlier, 0);
}

static void test_a_place_outside_the_table_changes_nothing(void)
{
	struct unifying_session s, before;
	struct unifying_forget_out out;
	uint8_t record[UNIFYING_RECORD_LEN];
	uint8_t address[DIAG_ADDR_LEN];
	static const uint8_t zero[UNIFYING_RECORD_LEN];

	session_with_places(&s, 2);
	unifying_record_of(&s.pairing, 0, record);
	memcpy(&before, &s, sizeof(s));
	unifying_session_restore(&s, UNIFYING_PLACES, record);
	CHECK(memcmp(&s, &before, sizeof(s)) == 0);
	unifying_session_forget(&s, UNIFYING_NO_PLACE, &out);
	CHECK(memcmp(&s, &before, sizeof(s)) == 0);
	CHECK(!out.release);
	CHECK(!out.set_channel);
	CHECK_EQ(out.pipes, unifying_listen_pipes(&s.pairing));
	memset(record, 0xff, sizeof(record));
	unifying_record_of(&s.pairing, UNIFYING_PLACES, record);
	CHECK_MEM(record, zero, sizeof(record));
	memset(address, 0xff, sizeof(address));
	unifying_list_address(&s.pairing, UNIFYING_PLACES, address);
	CHECK_MEM(address, zero, sizeof(address));
}

static const struct hidpp_msg host_ping = {.device = 0xff, .feature = 0x00, .function = 0x1b,
					   .params = {0, 0, 0x5a}, .is_long = true};

static void session_run_done(struct unifying_session *s)
{
	struct tick_result tick;
	struct unifying_frame_out out;
	uint8_t f[UNIFYING_FRAME_MAX];

	session_diverted(s);
	tick_unqueued(s, 80, &tick);
	hidpp(f, 0x00, 0x01, 0x07, 0x00, 0x00);
	session_feed(s, f, sizeof(f), 90, &out);
	tick_unqueued(s, 100, &tick);
	hidpp(f, 0x07, 0x01, 0x55, 0x32, 0x01);
	session_feed(s, f, sizeof(f), 110, &out);
}

static void test_a_host_reply_in_the_frame_that_proves_the_take_reaches_the_host(void)
{
	struct unifying_session s;
	struct tick_result tick;
	struct unifying_frame_out out;
	struct hidpp_msg reply;
	uint8_t f[UNIFYING_FRAME_MAX];
	uint32_t frames[UNIFYING_PLACES] = {3};

	session_run_done(&s);
	CHECK_EQ(unifying_session_from_host(&s, 1, &host_ping, 200, &reply), HIDCHAN_ACCEPTED);
	tick_queue(&s, 210, frames, &tick);
	CHECK(hidpp_sent(&tick));
	two_packets(frames, 0);
	unifying_session_taken(&s, 0, frames[0], 240);
	hidpp(f, 0x00, 0x1b, 0x04, 0x05, 0x5a);
	session_feed(&s, f, sizeof(f), 240, &out);
	CHECK_EQ(out.for_host.number, 1);
	CHECK_EQ(out.for_host.m.function, 0x1b);
	CHECK_EQ(out.for_host.m.params[2], 0x5a);
	tick_queue(&s, 250, frames, &tick);
	CHECK_EQ(unifying_session_from_host(&s, 1, &host_ping, 250, &reply), HIDCHAN_ACCEPTED);
}

static void test_a_keyboard_hidpp_frame_carries_its_message_for_the_host(void)
{
	struct unifying_session s;
	struct tick_result tick;
	struct unifying_frame_out out;
	uint8_t f[UNIFYING_FRAME_MAX];

	session_heard(&s);
	tick_unqueued(&s, 20, &tick);
	hidpp(f, 0x05, 0x00, 0x08, 0x00, 0x04);
	session_feed(&s, f, sizeof(f), 30, &out);
	CHECK_EQ(out.for_host.number, 1);
	CHECK_EQ(out.for_host.m.feature, 0x05);
	hear(&s, 40, &out);
	CHECK_EQ(out.for_host.number, 0);
}

static void test_a_held_host_request_is_answered_when_its_keyboard_is_forgotten(void)
{
	struct unifying_session s;
	struct unifying_forget_out forgot;
	struct tick_result tick;
	struct hidpp_msg reply;

	session_run_done(&s);
	CHECK_EQ(unifying_session_from_host(&s, 1, &host_ping, 200, &reply), HIDCHAN_ACCEPTED);
	unifying_session_forget(&s, 0, &forgot);
	CHECK_EQ(forgot.unanswered.number, 1);
	CHECK_EQ(forgot.unanswered.m.function, 0x1b);
	tick_queue(&s, 210, no_frames, &tick);
	CHECK_EQ(tick.unanswered[0].number, 0);
}

static void test_a_held_host_request_is_answered_when_the_keyboard_goes_silent(void)
{
	struct unifying_session s;
	struct tick_result tick;
	struct hidpp_msg reply;

	session_run_done(&s);
	CHECK_EQ(unifying_session_from_host(&s, 1, &host_ping, 200, &reply), HIDCHAN_ACCEPTED);
	tick_queue(&s, 100000, no_frames, &tick);
	CHECK(tick.went_silent);
	CHECK_EQ(tick.unanswered[0].number, 1);
	CHECK_EQ(tick.unanswered[0].m.function, 0x1b);
}

static void test_a_late_answer_to_a_request_dropped_at_silence_is_kept_from_the_host(void)
{
	struct unifying_session s;
	struct tick_result tick;
	struct unifying_frame_out out;
	struct hidpp_msg reply;
	uint8_t f[UNIFYING_FRAME_MAX];
	uint32_t frames[UNIFYING_PLACES] = {3};

	session_run_done(&s);
	CHECK_EQ(unifying_session_from_host(&s, 1, &host_ping, 200, &reply), HIDCHAN_ACCEPTED);
	tick_queue(&s, 210, frames, &tick);
	CHECK(hidpp_sent(&tick));
	two_packets(frames, 0);
	unifying_session_taken(&s, 0, frames[0], 240);
	tick_queue(&s, 100000, frames, &tick);
	CHECK(tick.went_silent);
	CHECK_EQ(tick.unanswered[0].number, 1);
	hidpp(f, 0x00, 0x1b, 0x04, 0x05, 0x5a);
	session_feed(&s, f, sizeof(f), 100010, &out);
	CHECK_EQ(out.for_host.number, 0);
}

static void set_keepalive(struct unifying_session *s, uint16_t ms, uint64_t now)
{
	struct unifying_frame_out out;
	uint8_t f[sizeof(set_keep_alive_88)] = {0x00, 0x4f, 0x00, (uint8_t)(ms >> 8), (uint8_t)ms};

	seal(f, sizeof(f));
	session_feed(s, f, sizeof(f), now, &out);
}

static uint64_t ms_until_retry(uint16_t keepalive_ms)
{
	struct unifying_session s;
	struct tick_result tick;
	uint32_t frames[UNIFYING_PLACES] = {3};

	session_heard(&s);
	set_keepalive(&s, keepalive_ms, 15);
	tick_queue(&s, 20, frames, &tick);
	CHECK(hidpp_sent(&tick));
	two_packets(frames, 0);
	for (uint64_t now = 20; now < 10000; now++) {
		tick_queue(&s, now, frames, &tick);
		if (hidpp_sent(&tick)) {
			return now - 20;
		}
	}
	return UINT64_MAX;
}

static void test_a_request_is_sent_again_within_bounds_whatever_the_keep_alive(void)
{
	CHECK_EQ(ms_until_retry(1), 100);
	CHECK_EQ(ms_until_retry(88), 176);
	CHECK_EQ(ms_until_retry(UINT16_MAX), 2 * UNIFYING_KEEPALIVE_DEFAULT_MS);
}

static void test_another_place_and_a_silent_keyboard_refuse_host_requests(void)
{
	struct unifying_session s;
	struct hidpp_msg reply;

	session_run_done(&s);
	CHECK_EQ(unifying_session_from_host(&s, 0, &host_ping, 200, &reply), HIDCHAN_REFUSED);
	CHECK_EQ(unifying_session_from_host(&s, 2, &host_ping, 200, &reply), HIDCHAN_REFUSED);
	CHECK_EQ(unifying_session_from_host(&s, 1, &host_ping, 100000, &reply), HIDCHAN_REFUSED);
	CHECK_EQ(unifying_session_from_host(&s, 1, &host_ping, 200, &reply), HIDCHAN_ACCEPTED);
}

static void test_a_dropped_host_request_a_keyboard_frame_may_have_carried_is_not_given_again(void)
{
	struct unifying_session s;
	struct tick_result tick;
	struct unifying_frame_out out;
	struct hidpp_msg reply;
	uint8_t f[UNIFYING_FRAME_MAX];
	uint32_t frames[UNIFYING_PLACES] = {3};

	session_run_done(&s);
	CHECK_EQ(unifying_session_from_host(&s, 1, &host_ping, 200, &reply), HIDCHAN_ACCEPTED);
	tick_queue(&s, 210, frames, &tick);
	CHECK(hidpp_sent(&tick));
	frames[0]++;
	unifying_session_replies_dropped(&s, frames, 220);
	tick_queue(&s, 230, frames, &tick);
	CHECK(!hidpp_sent(&tick));
	hidpp(f, 0x00, 0x1b, 0x04, 0x05, 0x5a);
	session_feed(&s, f, sizeof(f), 240, &out);
	CHECK_EQ(out.for_host.number, 1);
	CHECK_EQ(unifying_session_from_host(&s, 1, &host_ping, 250, &reply), HIDCHAN_ACCEPTED);
}

static void test_a_host_request_taken_as_its_queue_drops_waits_from_the_tick_after(void)
{
	struct unifying_session s;
	struct tick_result tick;
	struct hidpp_msg reply;
	uint32_t frames[UNIFYING_PLACES] = {3};

	session_run_done(&s);
	CHECK_EQ(unifying_session_from_host(&s, 1, &host_ping, 200, &reply), HIDCHAN_ACCEPTED);
	tick_queue(&s, 210, frames, &tick);
	CHECK(hidpp_sent(&tick));
	frames[0]++;
	unifying_session_replies_dropped(&s, frames, 230);
	tick_queue(&s, 230, frames, &tick);
	CHECK_EQ(unifying_session_from_host(&s, 1, &host_ping, 230, &reply), HIDCHAN_REFUSED);
}

static void test_the_view_lists_stored_places_with_the_heard_ones_online(void)
{
	struct unifying_session s;
	struct receiver_view v;
	const struct unifying_device *d;

	session_run_done(&s);
	d = &s.pairing.devices[0];
	unifying_session_view(&s, 200, &v);
	CHECK(v.devices[0].listed);
	CHECK(v.devices[0].online);
	CHECK_EQ(v.devices[0].kind, DEVICE_KIND_KEYBOARD);
	CHECK_EQ(v.devices[0].wpid, d->wpid[0] << 8 | d->wpid[1]);
	CHECK_MEM(v.devices[0].unit_id, d->serial, sizeof(v.devices[0].unit_id));
	CHECK_MEM(v.devices[0].name, d->name, RECEIVER_NAME_MAX);
	CHECK(!v.devices[1].listed);
	unifying_session_view(&s, 100000, &v);
	CHECK(v.devices[0].listed);
	CHECK(!v.devices[0].online);
}

static void test_the_view_shows_a_name_byte_outside_ascii_as_a_question_mark(void)
{
	struct unifying_session s;
	struct receiver_view v;

	session_paired(&s);
	memcpy(s.pairing.devices[0].name, "K\xe9y", 4);
	unifying_session_view(&s, 0, &v);
	CHECK_EQ(strcmp(v.devices[0].name, "K?y"), 0);
}

static void test_each_place_keeps_its_own_counter(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;

	session_with_places(&s, 2);
	send_key(&s, 0, 100, release, 1000, &out);
	send_key(&s, 0, 101, press_a, 1010, &out);
	send_key(&s, 0, 102, release, 1020, &out);
	send_key(&s, 1, 500, release, 1030, &out);
	send_key(&s, 1, 501, press_a, 1040, &out);
	send_key(&s, 1, 502, release, 1050, &out);
	send_key(&s, 0, 101, press_a, 1060, &out);
	CHECK(out.invalid);
	CHECK_EQ(out.reports, 0);
	send_key(&s, 0, 103, press_a, 1070, &out);
	CHECK_EQ(out.place, 0);
	CHECK_EQ(out.reports, 1);
}

static void test_a_connect_frame_resets_only_its_own_places_counter(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;

	session_with_places(&s, 2);
	send_key(&s, 0, 100, release, 1000, &out);
	send_key(&s, 1, 500, release, 1010, &out);
	CHECK(s.places[0].link.synced);
	CHECK(s.places[1].link.synced);
	connect_frame_from(&s, 1, 1020, &out);
	CHECK(!s.places[1].link.synced);
	CHECK(s.places[0].link.synced);
	CHECK(out.reconnected);
	CHECK_EQ(out.place, 1);
}

static void test_a_new_pairing_takes_a_place_beside_the_stored_one(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	uint8_t f[UNIFYING_FRAME_MAX];
	uint8_t with_place_1;

	session_with_places(&s, 1);
	CHECK(unifying_session_open_pairing(&s, 0));
	with_place_1 = unifying_listen_pipes(&s.pairing) | 1u << unifying_place_pipe(1);
	request_1(f, 0xe1, 0x05);
	unifying_session_frame(&s, UNIFYING_PIPE_PAIRING, f, sizeof(f), 0, 10, nonce, fake_aes,
			       &out);
	CHECK_EQ(out.event, UNIFYING_RX_ANSWERED_1);
	CHECK(out.listen);
	CHECK_EQ(out.pipes, with_place_1);
	CHECK_EQ(out.reply[7], unifying_place_octet(1));
	request_2(f, 0xe1);
	send(&s, 1, f, sizeof(f), 20, &out);
	CHECK_EQ(out.event, UNIFYING_RX_ANSWERED_2);
	CHECK_EQ(out.reply_pipe, unifying_place_pipe(1));
	CHECK_EQ(out.place, UNIFYING_NO_PLACE);
	request_3(f, 0x00);
	send(&s, 1, f, sizeof(f), 30, &out);
	CHECK_EQ(out.event, UNIFYING_RX_PAIRED);
	CHECK_EQ(out.heard, UNIFYING_HEARD_FIRST);
	CHECK_EQ(out.down_ms, 30);
	CHECK_EQ(out.paired_place, 1);
	CHECK_EQ(out.place, 1);
	CHECK(s.pairing.stored[0]);
}

static void test_an_expired_attempt_stops_listening_on_its_place(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	struct tick_result tick;
	uint8_t f[UNIFYING_FRAME_MAX];
	uint8_t before;

	session_with_places(&s, 1);
	before = unifying_listen_pipes(&s.pairing);
	unifying_session_open_pairing(&s, 0);
	request_1(f, 0xe1, 0x05);
	unifying_session_frame(&s, UNIFYING_PIPE_PAIRING, f, sizeof(f), 0, 10, nonce, fake_aes,
			       &out);
	tick_unqueued(&s, 11 + UNIFYING_PAIRING_TIMEOUT_MS, &tick);
	CHECK(tick.attempt_expired);
	CHECK(tick.listen);
	CHECK_EQ(tick.pipes, before);
}

static void test_pairing_does_not_open_on_a_full_session(void)
{
	struct unifying_session s;

	session_with_places(&s, UNIFYING_PLACES);
	CHECK(!unifying_session_open_pairing(&s, 0));
	CHECK(!unifying_pairing_window_open(&s.pairing, 10));
}

static void test_forgetting_another_place_leaves_the_heard_keyboard(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	struct unifying_forget_out forgot;

	session_with_places(&s, 3);
	hear(&s, 1000, &out);
	unifying_session_forget(&s, 1, &forgot);
	CHECK(!forgot.release);
	CHECK(!forgot.set_channel);
	CHECK_EQ(forgot.pipes, unifying_listen_pipes(&s.pairing));
	CHECK(!(forgot.pipes & 1u << unifying_place_pipe(1)));
	CHECK(unifying_session_place_connected(&s, 0, 1010));
	CHECK(!s.pairing.stored[1]);
	CHECK(!unifying_pairing_window_open(&s.pairing, 1010));
	CHECK(!unifying_session_frame(&s, unifying_place_pipe(1), keep_alive_1100,
				      sizeof(keep_alive_1100), -60, 1020, nonce, fake_aes, &out));
}

static void test_forgetting_the_keyboard_heard_last_leaves_the_one_heard_before(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	struct unifying_forget_out forgot;

	session_with_places(&s, 3);
	send(&s, 2, keep_alive_1100, sizeof(keep_alive_1100), 990, &out);
	hear(&s, 1000, &out);
	unifying_session_forget(&s, 0, &forgot);
	CHECK(!forgot.release);
	CHECK(unifying_session_place_connected(&s, 2, 1010));
	unifying_session_forget(&s, 2, &forgot);
	CHECK(unifying_has_device(&s.pairing) && !unifying_session_place_connected(&s, 1, 1010));
	CHECK(!unifying_pairing_window_open(&s.pairing, 1010));
}

static void test_a_first_link_up_after_a_forget_reports_the_time_it_was_heard(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	struct unifying_forget_out forgot;

	session_with_places(&s, 2);
	hear(&s, 1000, &out);
	unifying_session_forget(&s, 0, &forgot);
	send(&s, 1, keep_alive_1100, sizeof(keep_alive_1100), 5020, &out);
	CHECK_EQ(out.heard, UNIFYING_HEARD_FIRST);
	CHECK_EQ(out.down_ms, 5020);
}

static void test_a_first_link_up_after_forgetting_every_keyboard_reports_the_time_it_was_heard(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	struct unifying_forget_out forgot;
	uint8_t f[UNIFYING_FRAME_MAX];

	session_with_places(&s, 1);
	hear(&s, 1000, &out);
	unifying_session_forget(&s, 0, &forgot);
	unifying_session_open_pairing(&s, 5000);
	request_1(f, 0xe1, 0x05);
	unifying_session_frame(&s, UNIFYING_PIPE_PAIRING, f, sizeof(f), 0, 5002, nonce, NULL, &out);
	request_2(f, 0xe1);
	send(&s, 0, f, sizeof(f), 5010, &out);
	request_3(f, 0x00);
	send(&s, 0, f, sizeof(f), 5020, &out);
	CHECK_EQ(out.event, UNIFYING_RX_PAIRED);
	CHECK_EQ(out.heard, UNIFYING_HEARD_FIRST);
	CHECK_EQ(out.down_ms, 5020);
}

static void test_each_place_keeps_its_own_signal(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;

	session_with_places(&s, 2);
	hear(&s, 1000, &out);
	unifying_session_frame(&s, unifying_place_pipe(1), keep_alive_1100,
			       sizeof(keep_alive_1100), -30, 1010, nonce, fake_aes, &out);
	CHECK_EQ(s.places[0].rssi, -60);
	CHECK_EQ(s.places[1].rssi, -30);
}

static void test_two_keyboards_type_under_their_own_places(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;

	session_with_places(&s, 2);
	send_key(&s, 0, 100, release, 1000, &out);
	send_key(&s, 0, 101, press_a, 1010, &out);
	CHECK_EQ(out.place, 0);
	CHECK_EQ(out.reports, 1);
	send_key(&s, 1, 500, release, 1020, &out);
	send_key(&s, 1, 501, press_b, 1030, &out);
	CHECK_MEM(aes_seen_key, s.pairing.devices[1].key, UNIFYING_KEY_LEN);
	CHECK_EQ(out.place, 1);
	CHECK_EQ(out.reports, 1);
	CHECK(reports_key_held(&out.report[0], 0x05));
	CHECK(!out.release);
	CHECK(s.places[0].link.keyboard_down);
}

static void test_a_silent_keyboard_releases_only_its_own_keys(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	struct tick_result tick;

	session_with_places(&s, 2);
	send_key(&s, 0, 100, release, 1000, &out);
	send_key(&s, 0, 101, press_a, 1010, &out);
	send_key(&s, 1, 500, release, 1010, &out);
	send_key(&s, 1, 501, press_b, 1010, &out);
	unifying_session_frame(&s, unifying_place_pipe(1), keep_alive_1100,
			       sizeof(keep_alive_1100), -60, 2000, nonce, fake_aes, &out);
	tick_unqueued(&s, silence_after(&s, 1010) + 1, &tick);
	CHECK_EQ(tick.release, 1u << 0);
}

static void test_a_connect_frame_releases_only_its_keyboard(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;

	session_with_places(&s, 2);
	send_key(&s, 0, 100, release, 1000, &out);
	send_key(&s, 0, 101, press_a, 1010, &out);
	send_key(&s, 1, 500, release, 1010, &out);
	send_key(&s, 1, 501, press_b, 1010, &out);
	connect_frame_from(&s, 1, 1020, &out);
	CHECK_EQ(out.place, 1);
	CHECK(out.release);
	CHECK(s.places[0].link.keyboard_down);
}

static void test_the_keyboard_pressed_last_is_used_last(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	uint64_t silent;

	session_with_places(&s, 2);
	send_key(&s, 0, 100, release, 1000, &out);
	send_key(&s, 1, 500, release, 1010, &out);
	CHECK(unifying_session_used_last(&s, 1, 1010));
	send_key(&s, 0, 101, press_a, 1020, &out);
	CHECK(unifying_session_used_last(&s, 0, 1020));
	CHECK(!unifying_session_used_last(&s, 1, 1020));
	CHECK(unifying_session_place_connected(&s, 1, 1020));
	silent = silence_after(&s, 1020);
	send(&s, 1, keep_alive_1100, sizeof(keep_alive_1100), silent - 1, &out);
	CHECK(!unifying_session_place_connected(&s, 0, silent));
	CHECK(unifying_session_used_last(&s, 1, silent));
	CHECK(!unifying_session_used_last(&s, 0, silent));
}

static void session_with_a_keyboard_and_a_mouse(struct unifying_session *s)
{
	static const uint8_t types[] = {0x01, 0x02};

	session_with_kinds(s, types, sizeof(types));
}

static void test_a_mouse_place_reports_its_pointer_frames(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;

	session_with_a_keyboard_and_a_mouse(&s);
	send(&s, 1, left_press, sizeof(left_press), 1000, &out);
	CHECK_EQ(out.place, 1);
	CHECK(!out.invalid);
	CHECK_EQ(out.reports, 1);
	CHECK_EQ(out.report[0].tag, REPORT_MOUSE);
	CHECK_EQ(out.report[0].mouse.buttons, 0x01);
	CHECK(s.places[1].link.buttons_down);
}

static void test_a_keyboard_place_ignores_a_pointer_frame(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;

	session_with_a_keyboard_and_a_mouse(&s);
	send(&s, 0, left_press, sizeof(left_press), 1000, &out);
	CHECK_EQ(out.place, 0);
	CHECK(!out.invalid);
	CHECK_EQ(out.reports, 0);
	CHECK(!s.places[0].link.buttons_down);
}

static void test_a_mouse_place_refuses_a_pointer_frame_with_a_bad_checksum(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	uint8_t bad[sizeof(left_press)];

	session_with_a_keyboard_and_a_mouse(&s);
	memcpy(bad, left_press, sizeof(bad));
	bad[sizeof(bad) - 1] ^= 0x10;
	send(&s, 1, bad, sizeof(bad), 1000, &out);
	CHECK(out.invalid);
	CHECK_EQ(out.reports, 0);
	CHECK(!s.places[1].link.buttons_down);
}

static void test_a_mouse_place_types_between_its_pointer_frames(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;

	session_with_a_keyboard_and_a_mouse(&s);
	send_key(&s, 1, 100, release, 1000, &out);
	send(&s, 1, move_up_left, sizeof(move_up_left), 1010, &out);
	CHECK_EQ(out.reports, 1);
	send_key(&s, 1, 101, press_a, 1020, &out);
	CHECK_EQ(out.reports, 1);
	CHECK(reports_key_held(&out.report[0], 0x04));
}

static const uint8_t keep_alive_8[] = {0x00, 0x40, 0x00, 0x08, 0xb8};

static void session_with_a_mouse_holding_left(struct unifying_session *s)
{
	struct unifying_frame_out out;

	session_with_a_keyboard_and_a_mouse(s);
	send(s, 1, keep_alive_8, sizeof(keep_alive_8), 990, &out);
	send(s, 1, left_press, sizeof(left_press), 1000, &out);
}

static void session_with_a_mouse_holding_a_and_left(struct unifying_session *s,
						    const uint8_t keep_alive[5])
{
	struct unifying_frame_out out;

	session_with_a_keyboard_and_a_mouse(s);
	send(s, 1, keep_alive, 5, 980, &out);
	send_key(s, 1, 100, release, 985, &out);
	send_key(s, 1, 101, press_a, 990, &out);
	send(s, 1, left_press, sizeof(left_press), 1000, &out);
}

static void test_a_held_button_outlasts_twice_the_keep_alive(void)
{
	struct unifying_session s;
	struct tick_result tick;

	session_with_a_mouse_holding_left(&s);
	CHECK_EQ(s.places[1].link.keepalive_ms, 8);
	tick_unqueued(&s, 1000 + 2 * 8 + 1, &tick);
	CHECK_EQ(tick.release, 0);
	CHECK(s.places[1].link.buttons_down);
}

static void test_a_held_button_is_released_when_the_mouse_goes_silent(void)
{
	struct unifying_session s;
	struct tick_result tick;
	uint64_t silent = 1000 + 2 * UNIFYING_KEEPALIVE_DEFAULT_MS;

	session_with_a_mouse_holding_left(&s);
	tick_unqueued(&s, silent - 1, &tick);
	CHECK_EQ(tick.release, 0);
	tick_unqueued(&s, silent, &tick);
	CHECK_EQ(tick.went_silent, 1u << 1);
	CHECK_EQ(tick.release_all, 1u << 1);
	CHECK(!s.places[1].link.buttons_down);
	tick_unqueued(&s, silent + 1000, &tick);
	CHECK_EQ(tick.release, 0);
}

static void test_a_button_stays_held_while_the_mouse_searches_after_a_move(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	struct tick_result tick;
	uint64_t silent = 1010 + UNIFYING_MOVE_SEARCH_MS + 2 * UNIFYING_KEEPALIVE_DEFAULT_MS;

	session_with_a_mouse_holding_left(&s);
	CHECK_EQ(unifying_session_move(&s, 41, 1010), CHANMOVE_DONE);
	tick_unqueued(&s, silent - 1, &tick);
	CHECK_EQ(tick.release, 0);
	send(&s, 1, left_press, sizeof(left_press), silent - 1, &out);
	CHECK_EQ(out.reports, 1);
	CHECK_EQ(out.report[0].mouse.buttons, 0x01);
	CHECK(!out.release);
	tick_unqueued(&s, silent, &tick);
	CHECK_EQ(tick.release, 0);
	CHECK(s.places[1].link.buttons_down);
}

static void test_a_mouse_never_found_after_a_move_has_its_button_released(void)
{
	struct unifying_session s;
	struct tick_result tick;
	uint64_t silent = 1010 + UNIFYING_MOVE_SEARCH_MS + 2 * UNIFYING_KEEPALIVE_DEFAULT_MS;

	session_with_a_mouse_holding_left(&s);
	CHECK_EQ(unifying_session_move(&s, 41, 1010), CHANMOVE_DONE);
	tick_unqueued(&s, silent, &tick);
	CHECK_EQ(tick.went_silent, 1u << 1);
	CHECK_EQ(tick.release_all, 1u << 1);
	CHECK(!s.places[1].link.buttons_down);
}

static void test_a_key_release_leaves_the_same_places_button_down(void)
{
	struct unifying_session s;
	struct tick_result tick;

	session_with_a_mouse_holding_a_and_left(&s, keep_alive_8);
	tick_unqueued(&s, 1000 + 2 * 8 + 1, &tick);
	CHECK_EQ(tick.release, 1u << 1);
	CHECK_EQ(tick.release_all, 0);
	CHECK(!s.places[1].link.keyboard_down);
	CHECK(s.places[1].link.buttons_down);
}

static void test_a_silent_mouse_holding_a_key_and_a_button_is_released_whole(void)
{
	static const uint8_t keep_alive_2000[] = {0x00, 0x40, 0x07, 0xd0, 0xe9};
	struct unifying_session s;
	struct tick_result tick;

	session_with_a_mouse_holding_a_and_left(&s, keep_alive_2000);
	tick_unqueued(&s, 1000 + 2 * 2000 + 1, &tick);
	CHECK_EQ(tick.went_silent, 1u << 1);
	CHECK_EQ(tick.release_all, 1u << 1);
	CHECK(!s.places[1].link.keyboard_down);
	CHECK(!s.places[1].link.buttons_down);
}

static void test_a_connect_frame_just_before_the_silence_makes_it_a_wake(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	struct tick_result tick;
	uint64_t silent;

	session_with_places(&s, 1);
	hear_place(&s, 0, 1000, &out);
	silent = silence_after(&s, 1000);
	connect_frame_from(&s, 0, silent - 1, &out);
	CHECK(out.reconnected);
	tick_unqueued(&s, silent, &tick);
	CHECK_EQ(tick.went_silent, 1u << 0);
	hear_place(&s, 0, silent + 10, &out);
	CHECK_EQ(out.heard, UNIFYING_HEARD_WOKE);
}

static void test_a_connect_frame_in_the_silence_that_releases_a_key_is_a_reconnect(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	struct tick_result tick;
	uint64_t silent;

	session_holding_a_key(&s);
	silent = silence_after(&s, 20);
	tick_unqueued(&s, silent, &tick);
	CHECK_EQ(tick.went_silent, 1u << 0);
	connect_frame_from(&s, 0, silent, &out);
	CHECK(out.release);
	CHECK(out.reconnected);
}

static void test_a_connect_frame_releases_a_held_button(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;

	session_with_a_mouse_holding_left(&s);
	connect_frame_from(&s, 1, 1010, &out);
	CHECK(out.release);
	CHECK(!s.places[1].link.buttons_down);
}

static void test_forgetting_a_mouse_releases_its_button(void)
{
	struct unifying_session s;
	struct unifying_forget_out forget;

	session_with_a_mouse_holding_left(&s);
	unifying_session_forget(&s, 1, &forget);
	CHECK(forget.release);
}

static void test_a_silent_mouse_holding_nothing_releases_nothing(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	struct tick_result tick;

	session_with_a_keyboard_and_a_mouse(&s);
	send(&s, 1, keep_alive_8, sizeof(keep_alive_8), 1000, &out);
	tick_unqueued(&s, 1000 + 2 * UNIFYING_KEEPALIVE_DEFAULT_MS, &tick);
	CHECK_EQ(tick.went_silent, 1u << 1);
	CHECK_EQ(tick.release, 0);
}

static void test_a_place_has_its_devices_kind(void)
{
	struct unifying_session s;

	session_with_a_keyboard_and_a_mouse(&s);
	CHECK_EQ(unifying_session_kind(&s, 0), DEVICE_KIND_KEYBOARD);
	CHECK_EQ(unifying_session_kind(&s, 1), DEVICE_KIND_MOUSE);
	CHECK_EQ(unifying_session_kind(&s, 2), DEVICE_KIND_KEYBOARD);
	CHECK_EQ(unifying_session_kind(&s, UNIFYING_PLACES), DEVICE_KIND_KEYBOARD);
}

static void test_a_mouse_place_is_sent_no_leds(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	struct tick_result tick;
	uint32_t frames[UNIFYING_PLACES] = {0};

	session_with_a_keyboard_and_a_mouse(&s);
	hear_place(&s, 0, 10, &out);
	hear_place(&s, 1, 10, &out);
	tick_queue_leds(&s, 20, true, 0x02, frames, &tick);
	CHECK(sent_to(&tick, 0, UNIFYING_QUEUED_LED) != NULL);
	CHECK(sent_to(&tick, 1, UNIFYING_QUEUED_LED) == NULL);
	two_packets(frames, 0);
	two_packets(frames, 1);
	connect_frame_from(&s, 1, 30, &out);
	tick_queue(&s, 40, frames, &tick);
	CHECK(sent_to(&tick, 1, UNIFYING_QUEUED_LED) == NULL);
}

static void test_a_mouse_place_gets_the_mouse_run(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	struct tick_result tick;

	session_with_a_keyboard_and_a_mouse(&s);
	hear_place(&s, 1, 10, &out);
	tick_unqueued(&s, 20, &tick);
	check_hidpp_to(&tick, 1, find_battery_request, sizeof(find_battery_request));
}

static void test_a_keyboard_and_a_mouse_are_each_used_last(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;

	session_with_a_keyboard_and_a_mouse(&s);
	send_key(&s, 0, 100, release, 1000, &out);
	send_key(&s, 0, 101, press_a, 1010, &out);
	send(&s, 1, move_up_left, sizeof(move_up_left), 1020, &out);
	CHECK(unifying_session_used_last(&s, 0, 1020));
	CHECK(unifying_session_used_last(&s, 1, 1020));
}

static void test_of_two_mice_the_one_moved_last_is_used_last(void)
{
	static const uint8_t mice[] = {0x02, 0x02};
	struct unifying_session s;
	struct unifying_frame_out out;

	session_with_kinds(&s, mice, sizeof(mice));
	send(&s, 0, move_up_left, sizeof(move_up_left), 1000, &out);
	send(&s, 1, move_up_left, sizeof(move_up_left), 1010, &out);
	hear_place(&s, 0, 1020, &out);
	CHECK(unifying_session_used_last(&s, 1, 1020));
	CHECK(!unifying_session_used_last(&s, 0, 1020));
}

static void test_the_receiver_view_gives_each_place_its_kind(void)
{
	struct unifying_session s;
	struct receiver_view v;

	session_with_a_keyboard_and_a_mouse(&s);
	unifying_session_view(&s, 0, &v);
	CHECK_EQ(v.devices[0].kind, DEVICE_KIND_KEYBOARD);
	CHECK_EQ(v.devices[1].kind, DEVICE_KIND_MOUSE);
}

static void test_a_mouse_that_pairs_gets_the_mouse_run_and_no_leds(void)
{
	struct unifying_session s;
	struct tick_result tick;
	uint32_t frames[UNIFYING_PLACES] = {0};

	unifying_session_init(&s, &receiver);
	pair_into_place(&s, 0, 0x02);
	CHECK_EQ(unifying_session_kind(&s, 0), DEVICE_KIND_MOUSE);
	tick_queue_leds(&s, 240, true, 0x02, frames, &tick);
	CHECK(sent_to(&tick, 0, UNIFYING_QUEUED_LED) == NULL);
	check_hidpp(&tick, find_battery_request, sizeof(find_battery_request));
}

static void test_a_keyboard_paired_into_a_forgotten_mouses_place_is_a_keyboard(void)
{
	static const uint8_t mouse[] = {0x02};
	struct unifying_session s;
	struct unifying_frame_out out;
	struct unifying_forget_out forgot;
	struct tick_result tick;
	uint32_t frames[UNIFYING_PLACES] = {0};

	session_with_kinds(&s, mouse, sizeof(mouse));
	hear_place(&s, 0, 10, &out);
	unifying_session_forget(&s, 0, &forgot);
	pair_into_place(&s, 0, 0x01);
	CHECK_EQ(unifying_session_kind(&s, 0), DEVICE_KIND_KEYBOARD);
	tick_queue(&s, 240, frames, &tick);
	CHECK(sent_to(&tick, 0, UNIFYING_QUEUED_LED) != NULL);
	two_packets(frames, 0);
	tick_queue(&s, 250, frames, &tick);
	check_hidpp(&tick, find_request, sizeof(find_request));
	send(&s, 0, left_press, sizeof(left_press), 260, &out);
	CHECK_EQ(out.reports, 0);
}

static void mouse_run_to_its_wheel(struct unifying_session *s, uint64_t now, struct tick_result *tick)
{
	static const uint8_t replies[][5] = {
		{0x00, 0x01, 0x00},
		{0x00, 0x01, 0x00},
		{0x00, 0x01, 0x0d},
		{0x0d, 0x01, 8},
	};
	struct unifying_frame_out out;
	uint8_t f[UNIFYING_FRAME_MAX];

	hear_place(s, 0, now, &out);
	for (size_t i = 0; i < sizeof(replies) / sizeof(replies[0]); i++) {
		tick_unqueued(s, now += 10, tick);
		hidpp(f, replies[i][0], replies[i][1], replies[i][2], 0x00, 0x00);
		session_feed(s, f, sizeof(f), now += 10, &out);
	}
	tick_unqueued(s, now + 10, tick);
}

static void check_wheel_set(const struct tick_result *tick, uint8_t mode)
{
	const uint8_t want[10] = {0x00, 0x10, 0x07, 0x0d, 0x21, mode};

	check_hidpp(tick, want, sizeof(want));
}

static void confirm_fine_wheel(struct unifying_session *s, uint64_t now)
{
	struct unifying_frame_out out;
	uint8_t f[UNIFYING_FRAME_MAX];

	hidpp(f, 0x0d, 0x21, 0x02, 0x00, 0x00);
	session_feed(s, f, sizeof(f), now, &out);
}

static void session_with_a_fine_wheel(struct unifying_session *s)
{
	static const uint8_t mouse[] = {0x02};
	struct tick_result tick;

	session_with_kinds(s, mouse, sizeof(mouse));
	unifying_session_want_hires(s, true);
	mouse_run_to_its_wheel(s, 10, &tick);
	check_wheel_set(&tick, 0x02);
	confirm_fine_wheel(s, 110);
}

static void test_a_mouse_is_set_to_high_resolution_when_the_pc_wants_it(void)
{
	struct unifying_session s;
	struct tick_result tick;

	session_with_a_fine_wheel(&s);
	CHECK_EQ(unifying_session_wheel(&s, 0, 3, 8), 3);
	unifying_session_want_hires(&s, false);
	tick_unqueued(&s, 120, &tick);
	check_wheel_set(&tick, 0x00);
}

static void test_a_mouses_wheel_counts_as_notches_until_it_confirms_high_resolution(void)
{
	static const uint8_t mouse[] = {0x02};
	struct unifying_session s;
	struct tick_result tick;

	session_with_kinds(&s, mouse, sizeof(mouse));
	unifying_session_want_hires(&s, true);
	mouse_run_to_its_wheel(&s, 10, &tick);
	CHECK_EQ(unifying_session_wheel(&s, 0, 1, 8), 8);
	confirm_fine_wheel(&s, 110);
	CHECK_EQ(unifying_session_wheel(&s, 0, 1, 8), 1);
}

static void test_a_part_of_a_notch_is_kept_for_the_next_wheel_report(void)
{
	struct unifying_session s;

	session_with_a_fine_wheel(&s);
	CHECK_EQ(unifying_session_wheel(&s, 0, 7, 1), 0);
	CHECK_EQ(unifying_session_wheel(&s, 0, 1, 1), 1);
	CHECK_EQ(unifying_session_wheel(&s, 0, 7, 1), 0);
}

static void test_a_part_of_a_notch_is_not_left_for_the_places_next_device(void)
{
	struct unifying_session s;
	struct unifying_forget_out forgot;
	struct tick_result tick;

	session_with_a_fine_wheel(&s);
	CHECK_EQ(unifying_session_wheel(&s, 0, 7, 1), 0);
	unifying_session_forget(&s, 0, &forgot);
	pair_into_place(&s, 0, 0x02);
	unifying_session_want_hires(&s, true);
	mouse_run_to_its_wheel(&s, 300, &tick);
	confirm_fine_wheel(&s, 400);
	CHECK_EQ(unifying_session_wheel(&s, 0, 1, 1), 0);
}

static void test_forgetting_a_keyboard_releases_its_keys_and_keeps_the_other(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	struct unifying_forget_out forget;

	session_with_places(&s, 2);
	send_key(&s, 0, 100, release, 1000, &out);
	send_key(&s, 0, 101, press_a, 1010, &out);
	send_key(&s, 1, 500, release, 1010, &out);
	unifying_session_forget(&s, 0, &forget);
	CHECK(forget.release);
	CHECK(unifying_session_place_connected(&s, 1, 1020));
}

static void test_a_keyboard_heard_again_after_a_silence_is_sent_the_leds_again(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	struct tick_result tick;
	uint32_t frames[UNIFYING_PLACES] = {0};
	uint64_t silent;

	session_paired(&s);
	hear(&s, 1000, &out);
	tick_queue_leds(&s, 1010, true, 0x02, frames, &tick);
	two_packets(frames, 0);
	unifying_session_taken(&s, 0, frames[0], 1020);
	tick_unqueued(&s, 1020, &tick);
	CHECK(!led_sent(&tick));
	silent = silence_after(&s, 1000);
	tick_unqueued(&s, silent, &tick);
	CHECK(tick.went_silent);
	hear(&s, silent + 100, &out);
	CHECK_EQ(out.heard, UNIFYING_HEARD_AGAIN);
	tick_unqueued(&s, silent + 110, &tick);
	CHECK_EQ(leds_of(&tick), 0x02);
}

static void test_a_lock_change_queues_a_frame_for_each_heard_keyboard(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	struct tick_result tick;
	uint32_t frames[UNIFYING_PLACES] = {0};

	session_with_places(&s, 2);
	hear_place(&s, 0, 1000, &out);
	hear_place(&s, 1, 1000, &out);
	tick_all(&s, 1010, true, 0x02, frames, &tick);
	CHECK_EQ(tick.sends, 2);
	CHECK_EQ(tick.send[0].frame, UNIFYING_QUEUED_LED);
	CHECK_EQ(tick.send[0].leds, 0x02);
	CHECK_EQ(tick.send[1].place, 1);
}

static void test_a_keyboards_frame_is_taken_two_packets_after_queueing(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	struct tick_result tick;
	uint32_t frames[UNIFYING_PLACES] = {0};

	session_with_places(&s, 1);
	hear_place(&s, 0, 1000, &out);
	tick_all(&s, 1010, true, 0x02, frames, &tick);
	unifying_session_led_queued(&s, 0, 0x02, 5);
	unifying_session_taken(&s, 0, 6, 1020);
	CHECK_EQ(s.places[0].queue.frame, UNIFYING_QUEUED_LED);
	unifying_session_taken(&s, 0, 7, 1030);
	CHECK_EQ(s.places[0].queue.frame, UNIFYING_QUEUED_NONE);
}

static void test_a_sleeping_keyboards_frame_does_not_hold_back_another(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	struct tick_result tick;
	uint32_t frames[UNIFYING_PLACES] = {0};

	session_with_places(&s, 2);
	hear_place(&s, 0, 1000, &out);
	hear_place(&s, 1, 1000, &out);
	tick_all(&s, 1010, true, 0x02, frames, &tick);
	unifying_session_led_queued(&s, 0, 0x02, 0);
	unifying_session_led_queued(&s, 1, 0x02, 0);
	unifying_session_taken(&s, 1, 2, 1020);
	tick_all(&s, 1030, true, 0x00, frames, &tick);
	CHECK_EQ(tick.sends, 1);
	CHECK_EQ(tick.send[0].place, 1);
}

static void test_each_keyboard_runs_its_own_hidpp_lookup(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	struct tick_result tick;
	uint32_t frames[UNIFYING_PLACES] = {0};

	session_with_places(&s, 2);
	hear_place(&s, 0, 1000, &out);
	hear_place(&s, 1, 1000, &out);
	tick_all(&s, 1010, false, 0, frames, &tick);
	CHECK_EQ(tick.sends, 2);
	CHECK_EQ(tick.send[0].frame, UNIFYING_QUEUED_HIDPP);
	CHECK_EQ(tick.send[1].bytes[2], unifying_place_octet(1));
}

static void test_a_host_request_reaches_a_keyboard_not_used_last(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	struct hidpp_msg request = {.device = 2, .feature = 0x00, .function = 0x01};
	struct hidpp_msg reply;

	session_with_places(&s, 2);
	hear_place(&s, 0, 1000, &out);
	hear_place(&s, 1, 1000, &out);
	send_key(&s, 0, 100, release, 1010, &out);
	send_key(&s, 0, 101, press_a, 1020, &out);
	CHECK(unifying_session_from_host(&s, 2, &request, 1030, &reply) != HIDCHAN_REFUSED);
}

static void test_a_frame_left_on_the_old_places_pipe_does_not_hold_back_the_new_place(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	struct tick_result tick;
	uint32_t frames[UNIFYING_PLACES] = {0};

	session_with_places(&s, 2);
	hear_place(&s, 0, 1000, &out);
	tick_queue(&s, 1010, frames, &tick);
	CHECK(hidpp_sent(&tick));
	hear_place(&s, 1, 1100, &out);
	tick_queue_leds(&s, 1110, true, 0x02, frames, &tick);
	CHECK_EQ(tick.sends, 1);
	CHECK(sent_to(&tick, 1, UNIFYING_QUEUED_LED) != NULL);
	two_packets(frames, 1);
	tick_queue(&s, 1120, frames, &tick);
	CHECK_EQ(tick.sends, 1);
	check_hidpp_to(&tick, 1, find_request, sizeof(find_request));
}

static void test_a_keyboard_heard_for_the_first_time_gets_the_led_state(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	struct tick_result tick;
	uint32_t frames[UNIFYING_PLACES] = {0};
	const struct unifying_send *led;

	session_with_places(&s, 2);
	hear_place(&s, 0, 1000, &out);
	tick_queue_leds(&s, 1010, true, 0x02, frames, &tick);
	led = sent_to(&tick, 1, UNIFYING_QUEUED_LED);
	CHECK(led != NULL);
	CHECK_EQ(led ? led->leds : 0, 0x02);
	tick_queue(&s, 1500, frames, &tick);
	CHECK(sent_to(&tick, 1, UNIFYING_QUEUED_LED) == NULL);
	hear_place(&s, 1, 2000, &out);
	CHECK_EQ(out.heard, UNIFYING_HEARD_FIRST);
	two_packets(frames, 1);
	unifying_session_taken(&s, 1, frames[1], 2010);
	tick_queue(&s, 2020, frames, &tick);
	CHECK(sent_to(&tick, 1, UNIFYING_QUEUED_LED) == NULL);
}

static void test_forgetting_a_place_hands_back_its_held_host_request(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	struct unifying_forget_out forgot;
	struct tick_result tick;
	struct hidpp_msg reply;

	session_with_places(&s, 2);
	hear_place(&s, 0, 1000, &out);
	hear_place(&s, 1, 1000, &out);
	CHECK_EQ(unifying_session_from_host(&s, 2, &host_ping, 1010, &reply), HIDCHAN_ACCEPTED);
	unifying_session_forget(&s, 1, &forgot);
	CHECK(s.pairing.stored[0]);
	CHECK_EQ(forgot.unanswered.number, 2);
	CHECK_EQ(forgot.unanswered.m.function, 0x1b);
	tick_queue(&s, 1020, no_frames, &tick);
	CHECK_EQ(tick.unanswered[0].number, 0);
	CHECK_EQ(tick.unanswered[1].number, 0);
}

static void drop_an_led_and_a_hidpp_frame(struct unifying_session *s, uint32_t frames_0,
					  uint32_t frames_1, struct tick_result *tick)
{
	struct unifying_frame_out out;
	uint32_t frames[UNIFYING_PLACES] = {0, 2};

	session_with_places(s, 2);
	hear_place(s, 0, 1000, &out);
	hear_place(s, 1, 1000, &out);
	tick_queue(s, 1010, frames, tick);
	CHECK(sent_to(tick, 1, UNIFYING_QUEUED_HIDPP) != NULL);
	two_packets(frames, 0);
	connect_frame_from(s, 0, 1015, &out);
	tick_queue(s, 1020, frames, tick);
	CHECK(sent_to(tick, 0, UNIFYING_QUEUED_LED) != NULL);
	frames[0] = frames_0;
	frames[1] = frames_1;
	unifying_session_replies_dropped(s, frames, 1030);
	tick_all(s, 1040, false, 0, frames, tick);
}

static void test_dropped_frames_are_judged_by_their_own_pipes_count(void)
{
	struct unifying_session s;
	struct tick_result tick;

	drop_an_led_and_a_hidpp_frame(&s, 2, 3, &tick);
	CHECK(led_sent(&tick));
	CHECK(sent_to(&tick, 1, UNIFYING_QUEUED_HIDPP) == NULL);
	drop_an_led_and_a_hidpp_frame(&s, 3, 2, &tick);
	CHECK(led_sent(&tick));
	CHECK(sent_to(&tick, 1, UNIFYING_QUEUED_HIDPP) != NULL);
}

static void test_a_host_request_goes_to_its_own_keyboard_and_its_reply_comes_back(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	struct tick_result tick;
	struct hidpp_msg reply;
	const struct unifying_send *sent;
	uint32_t frames[UNIFYING_PLACES] = {0};
	uint8_t f[UNIFYING_FRAME_MAX];

	session_with_places(&s, 2);
	hear_place(&s, 0, 1000, &out);
	hear_place(&s, 1, 1000, &out);
	send_key(&s, 0, 100, release, 1010, &out);
	send_key(&s, 0, 101, press_a, 1020, &out);
	CHECK(unifying_session_used_last(&s, 0, 1020));
	CHECK_EQ(unifying_session_from_host(&s, 2, &host_ping, 1030, &reply), HIDCHAN_ACCEPTED);
	tick_queue(&s, 1040, frames, &tick);
	sent = sent_to(&tick, 0, UNIFYING_QUEUED_HIDPP);
	CHECK(sent != NULL && sent->bytes[4] != host_ping.function);
	two_packets(frames, 1);
	unifying_session_taken(&s, 1, frames[1], 1050);
	hidpp(f, 0x00, 0x01, 0x08, 0x00, 0x04);
	send(&s, 1, f, sizeof(f), 1050, &out);
	tick_queue(&s, 1060, frames, &tick);
	CHECK_EQ(tick.sends, 1);
	sent = sent_to(&tick, 1, UNIFYING_QUEUED_HIDPP);
	CHECK(sent != NULL);
	if (sent) {
		CHECK_EQ(sent->bytes[2], unifying_place_octet(1));
		CHECK_EQ(sent->bytes[4], host_ping.function);
		CHECK_EQ(sent->bytes[7], host_ping.params[2]);
	}
	two_packets(frames, 1);
	unifying_session_taken(&s, 1, frames[1], 1070);
	hidpp(f, 0x00, 0x1b, 0x04, 0x05, 0x5a);
	send(&s, 1, f, sizeof(f), 1070, &out);
	CHECK_EQ(out.for_host.number, 2);
	CHECK_EQ(out.for_host.m.function, 0x1b);
	CHECK_EQ(out.for_host.m.params[2], 0x5a);
}

static void test_a_hidpp_reply_from_a_place_reaches_the_host_under_its_number(void)
{
	struct unifying_session s;
	struct unifying_frame_out out;
	struct tick_result tick;
	uint8_t f[UNIFYING_FRAME_MAX];

	session_with_places(&s, 2);
	hear_place(&s, 1, 1000, &out);
	hear_place(&s, 0, 1001, &out);
	tick_unqueued(&s, 1010, &tick);
	hidpp(f, 0x05, 0x00, 0x08, 0x00, 0x04);
	send(&s, 1, f, sizeof(f), 1020, &out);
	CHECK_EQ(out.for_host.number, 2);
}

static void test_stored_places_with_one_id_and_serial_have_their_own_list_addresses(void)
{
	struct unifying_session s;
	uint8_t first[DIAG_ADDR_LEN];
	uint8_t second[DIAG_ADDR_LEN];

	session_with_places(&s, 2);
	unifying_list_address(&s.pairing, 0, first);
	unifying_list_address(&s.pairing, 1, second);
	CHECK_MEM(first, s.pairing.devices[0].wpid, sizeof(s.pairing.devices[0].wpid));
	CHECK_MEM(&first[2], s.pairing.devices[0].serial, UNIFYING_SERIAL_LEN);
	CHECK_EQ(first[2 + UNIFYING_SERIAL_LEN], unifying_place_octet(0));
	CHECK(memcmp(first, second, sizeof(first)) != 0);
	CHECK_EQ(unifying_find_place(&s.pairing, first), 0);
	CHECK_EQ(unifying_find_place(&s.pairing, second), 1);
}

static void test_the_list_gives_each_stored_keyboard_its_place_as_its_slot_unheard(void)
{
	struct unifying_session s;
	struct diag_device list[UNIFYING_PLACES];
	uint8_t addr[DIAG_ADDR_LEN];

	session_with_places(&s, 3);
	unifying_pairing_forget(&s.pairing, 1);
	CHECK_EQ(unifying_list(&s.pairing, list), 2);
	CHECK_EQ(list[0].slot, 0);
	CHECK_EQ(list[1].slot, 2);
	CHECK_EQ(list[1].kind, DEVICE_KIND_KEYBOARD);
	unifying_list_address(&s.pairing, 2, addr);
	CHECK_MEM(list[1].addr, addr, sizeof(addr));
	CHECK_MEM(list[1].name, s.pairing.devices[2].name, sizeof(s.pairing.devices[2].name));
}

static void test_a_stored_record_gives_the_device_the_list_shows_without_a_slot(void)
{
	struct unifying_session s;
	struct diag_device list[UNIFYING_PLACES];
	uint8_t record[UNIFYING_RECORD_LEN];
	struct diag_device d;

	session_with_places(&s, 3);
	unifying_list(&s.pairing, list);
	unifying_record_of(&s.pairing, 2, record);
	memset(&d, 0xff, sizeof(d));
	unifying_record_device(record, 2, &d);
	CHECK_EQ(d.slot, DEVICE_NO_SLOT);
	d.slot = 2;
	CHECK_MEM(&d, &list[2], sizeof(d));
}

static void test_a_pointing_type_is_a_mouse_that_may_point(void)
{
	static const uint8_t pointing[] = {0x02, 0x08, 0x09};

	for (size_t i = 0; i < sizeof(pointing); i++) {
		struct unifying_device d = {.type = pointing[i]};

		CHECK_EQ(unifying_device_kind(&d), DEVICE_KIND_MOUSE);
		CHECK(unifying_device_points(&d));
	}
}

static void test_any_other_type_is_a_keyboard_that_may_not_point(void)
{
	static const uint8_t others[] = {0x00, 0x01, 0x03, 0x0b, 0xff};

	for (size_t i = 0; i < sizeof(others); i++) {
		struct unifying_device d = {.type = others[i]};

		CHECK_EQ(unifying_device_kind(&d), DEVICE_KIND_KEYBOARD);
		CHECK(!unifying_device_points(&d));
	}
}

static void test_the_device_list_gives_each_place_its_kind(void)
{
	struct unifying_pairing p = {0};
	struct unifying_device keyboard = {.type = 0x01};
	struct unifying_device mouse = {.type = 0x02};
	struct diag_device list[UNIFYING_PLACES];

	unifying_pairing_restore(&p, 0, &keyboard);
	unifying_pairing_restore(&p, 1, &mouse);
	CHECK_EQ(unifying_list(&p, list), 2);
	CHECK_EQ(list[0].kind, DEVICE_KIND_KEYBOARD);
	CHECK_EQ(list[1].kind, DEVICE_KIND_MOUSE);
}

static void test_a_list_address_of_an_unstored_place_finds_no_place(void)
{
	struct unifying_session s;
	uint8_t addr[DIAG_ADDR_LEN];

	session_with_places(&s, 1);
	unifying_list_address(&s.pairing, 1, addr);
	CHECK_EQ(unifying_find_place(&s.pairing, addr), UNIFYING_NO_PLACE);
	unifying_list_address(&s.pairing, 0, addr);
	addr[2 + UNIFYING_SERIAL_LEN] = unifying_place_octet(1);
	CHECK_EQ(unifying_find_place(&s.pairing, addr), UNIFYING_NO_PLACE);
}

static void test_the_prefix_table_has_the_pairing_receiver_and_place_octets(void)
{
	uint8_t prefixes[UNIFYING_PIPES];

	unifying_prefixes(prefixes);
	CHECK_EQ(prefixes[UNIFYING_PIPE_PAIRING], unifying_pairing_address[4]);
	CHECK_EQ(prefixes[UNIFYING_PIPE_RECEIVER], 0x00);
	for (uint8_t place = 0; place < UNIFYING_PLACES; place++) {
		CHECK_EQ(prefixes[unifying_place_pipe(place)], unifying_place_octet(place));
	}
}

int main(void)
{
	RUN(test_checksum_is_the_negated_sum);
	RUN(test_checksum_check_tolerates_a_wrong_low_bit);
	RUN(test_key_permutes_and_masks_the_key_data);
	RUN(test_request_1_is_answered_with_the_assigned_address);
	RUN(test_request_1_without_the_unifying_bit_is_refused);
	RUN(test_request_1_from_a_pointing_device_is_answered);
	RUN(test_the_m720s_captured_requests_pair_it_as_a_mouse);
	RUN(test_request_1_from_a_numpad_is_refused);
	RUN(test_a_missing_unifying_bit_is_the_reason_before_the_device_type);
	RUN(test_a_device_repeating_its_request_is_refused_once_a_window);
	RUN(test_a_window_reports_only_so_many_refused_devices);
	RUN(test_request_2_is_answered_with_the_nonce_and_derives_the_key);
	RUN(test_request_3_gets_the_final_response_and_completes);
	RUN(test_a_paired_device_holds_what_the_keyboard_reported_about_itself);
	RUN(test_a_name_longer_than_the_frame_holds_is_cut);
	RUN(test_request_3_is_accepted_though_its_id_byte_is_zero);
	RUN(test_a_repeated_request_gets_no_second_reply);
	RUN(test_a_request_out_of_order_or_with_another_id_is_ignored);
	RUN(test_request_1_with_a_new_id_restarts_with_a_fresh_nonce);
	RUN(test_an_attempt_silent_for_the_timeout_returns_to_idle);
	RUN(test_a_completed_pairing_does_not_time_out);
	RUN(test_encrypted_keyboard_frame_is_recognized);
	RUN(test_pairing_address_and_channels_are_the_fixed_ones);
	RUN(test_idle_sweep_steps_through_the_pairing_channels);
	RUN(test_sweep_holds_the_channel_from_the_first_request);
	RUN(test_sweep_resumes_once_an_attempt_expires);
	RUN(test_request_1_after_the_window_is_ignored);
	RUN(test_an_attempt_started_in_the_window_finishes_after_it);
	RUN(test_the_window_reads_pairing_while_a_keyboard_pairs);
	RUN(test_request_1_before_pairing_opens_is_ignored);
	RUN(test_the_window_runs_30_s_from_opening);
	RUN(test_the_window_stays_open_while_an_attempt_outlasts_it);
	RUN(test_a_refused_request_leaves_the_attempt_and_its_window);
	RUN(test_a_closed_window_ends_the_attempt_it_held);
	RUN(test_pairing_closes_the_window);
	RUN(test_a_paired_dongle_holds_its_channel_with_pairing_closed_or_open);
	RUN(test_a_restored_device_is_paired_and_a_new_request_still_starts_an_attempt);
	RUN(test_a_refused_request_keeps_the_restored_device_paired);
	RUN(test_an_expired_attempt_returns_to_the_restored_device);
	RUN(test_an_expired_attempt_can_be_retried_with_its_id);
	RUN(test_the_paired_device_is_kept_while_an_attempt_runs);
	RUN(test_a_refused_request_during_an_attempt_keeps_the_paired_device);
	RUN(test_request_1_with_the_id_of_a_completed_attempt_starts_a_new_one);
	RUN(test_a_completed_attempt_takes_the_next_place_and_keeps_the_first);
	RUN(test_a_place_has_a_fixed_pipe_and_octet);
	RUN(test_request_1_is_answered_with_the_lowest_empty_places_address);
	RUN(test_pairing_does_not_open_with_every_place_stored);
	RUN(test_a_forgotten_place_is_the_next_one_paired);
	RUN(test_forgetting_the_only_place_leaves_no_device);
	RUN(test_the_radio_listens_on_stored_places_and_the_attempts);
	RUN(test_a_record_is_kept_per_place);
	RUN(test_a_window_that_ran_out_stays_closed_past_32_bits_of_uptime);
	RUN(test_keystroke_passes_the_key_and_the_counter_block_to_aes);
	RUN(test_keystroke_report_is_the_decrypted_modifier_and_keys);
	RUN(test_a_counter_below_the_next_expected_one_is_refused);
	RUN(test_counters_inside_the_window_are_accepted_up_to_its_edge);
	RUN(test_a_far_jump_alone_is_not_typed);
	RUN(test_a_far_jump_confirmed_by_the_next_counter_is_typed);
	RUN(test_a_far_jump_followed_by_another_counter_is_dropped);
	RUN(test_a_refused_counter_keeps_the_jump_candidate);
	RUN(test_under_attack_a_lone_valid_frame_types_nothing);
	RUN(test_under_attack_a_consecutive_pair_types_the_first);
	RUN(test_under_attack_a_pair_with_a_gap_types_nothing);
	RUN(test_under_attack_a_jump_is_refused_even_with_its_successor);
	RUN(test_under_attack_a_pair_ending_at_the_window_edge_types_the_first);
	RUN(test_a_marker_failure_drops_the_pending_frame);
	RUN(test_a_frame_pending_when_the_attack_ends_is_dropped);
	RUN(test_a_forged_frame_after_a_marker_failure_does_not_raise_the_counter);
	RUN(test_under_attack_a_press_confirmed_by_its_release_types_both);
	RUN(test_under_attack_a_lone_release_is_typed_at_once);
	RUN(test_a_first_lone_press_after_reset_types_nothing);
	RUN(test_a_first_press_confirmed_by_the_next_counter_types_both);
	RUN(test_a_first_release_after_reset_is_typed_at_once);
	RUN(test_counters_near_the_top_are_refused_before_aes);
	RUN(test_with_no_counter_an_attack_refuses_every_press);
	RUN(test_with_no_counter_an_attack_still_types_a_release);
	RUN(test_after_a_reconnect_a_counter_below_the_old_one_is_confirmed_by_the_next);
	RUN(test_a_lone_press_after_a_reconnect_is_held);
	RUN(test_a_reconnect_drops_a_held_jump);
	RUN(test_a_reconnect_releases_held_keys);
	RUN(test_a_reconnect_with_no_key_held_releases_nothing);
	RUN(test_other_receiver_frames_leave_the_counter);
	RUN(test_an_attack_after_a_reconnect_refuses_every_press);
	RUN(test_the_first_counter_may_be_zero);
	RUN(test_a_plaintext_without_the_marker_byte_is_rejected_and_keeps_the_counter);
	RUN(test_an_unencrypted_keyboard_frame_is_refused);
	RUN(test_media_frames_carry_the_usage_in_bytes_2_and_3);
	RUN(test_a_media_usage_outside_the_descriptor_is_not_held);
	RUN(test_a_media_frame_of_another_type_or_length_is_refused);
	RUN(test_a_pointer_frame_carries_buttons_motion_wheel_and_pan);
	RUN(test_a_pointer_frame_carries_its_extremes);
	RUN(test_a_frame_of_another_length_or_type_is_no_pointer_report);
	RUN(test_the_led_frame_carries_the_led_bits);
	RUN(test_keep_alive_frames_set_the_timeout);
	RUN(test_other_frames_leave_the_timeout_but_count_as_heard);
	RUN(test_a_held_key_goes_stuck_after_twice_the_timeout_once);
	RUN(test_a_frame_heard_in_time_postpones_the_stuck_key);
	RUN(test_nothing_held_is_never_silent);
	RUN(test_a_release_report_clears_the_held_state);
	RUN(test_a_known_counter_refuses_counters_below_it_and_bounds_the_window);
	RUN(test_the_record_is_the_wpid_the_key_then_the_keyboards_own_report);
	RUN(test_a_restored_record_pairs_the_device);
	RUN(test_no_led_frame_is_due_before_a_change_or_resend);
	RUN(test_an_led_change_is_sent_at_once);
	RUN(test_the_first_led_state_is_sent_even_when_it_is_zero);
	RUN(test_changes_back_to_the_sent_state_send_nothing_more);
	RUN(test_a_resend_sends_the_wanted_state);
	RUN(test_an_led_frame_not_queued_stays_due);
	RUN(test_a_session_without_a_record_is_not_paired);
	RUN(test_a_forgotten_last_keyboard_leaves_the_session_unpaired_and_pairing_closed);
	RUN(test_forgetting_the_last_keyboard_keeps_pairing_open);
	RUN(test_forgetting_the_last_device_does_not_repeat_a_refusal);
	RUN(test_a_session_answers_pairing_on_the_frames_pipe);
	RUN(test_a_session_ignores_a_pairing_request_with_a_bad_checksum);
	RUN(test_a_session_types_nothing_from_a_media_frame_with_a_bad_checksum);
	RUN(test_a_refused_request_gets_no_reply_from_the_session);
	RUN(test_completing_pairing_through_the_session_closes_the_window);
	RUN(test_a_connect_frame_on_the_receiver_pipe_resends_the_leds);
	RUN(test_a_forgotten_keyboard_still_sending_is_ignored);
	RUN(test_a_heard_paired_keyboard_is_connected_then_silent);
	RUN(test_the_tick_moves_the_channel_while_pairing_is_open);
	RUN(test_a_move_sets_the_channel_and_holds_while_pairing_is_closed);
	RUN(test_a_stored_keyboard_keeps_its_channel_while_pairing_is_open);
	RUN(test_a_move_is_refused_while_an_attempt_outlasts_the_window);
	RUN(test_a_stored_keyboard_has_a_movable_home);
	RUN(test_a_move_holds_keys_and_silence_while_the_keyboard_searches);
	RUN(test_hearing_the_keyboard_after_a_move_ends_the_wait);
	RUN(test_a_keyboard_found_after_a_move_has_its_keys_released_without_the_wait);
	RUN(test_a_move_to_the_current_channel_keeps_the_silence_timer);
	RUN(test_a_move_off_the_pairing_channels_is_refused);
	RUN(test_a_move_needs_a_paired_keyboard);
	RUN(test_a_move_works_on_a_silent_paired_keyboard);
	RUN(test_a_session_types_a_keystroke_from_the_device_pipe);
	RUN(test_a_heard_keyboard_is_asked_where_its_reprogrammable_controls_are);
	RUN(test_the_brightness_keys_are_diverted_in_turn_and_reported_once);
	RUN(test_an_unanswered_lookup_is_sent_again_then_given_up);
	RUN(test_an_unanswered_divert_reports_its_control);
	RUN(test_a_keyboard_without_reprogrammable_controls_is_reported_and_left_alone);
	RUN(test_a_refused_divert_is_counted_and_moves_on_to_the_other_key);
	RUN(test_diverted_brightness_keys_type_the_brightness_usages);
	RUN(test_an_fn_event_types_nothing);
	RUN(test_a_brightness_event_before_the_feature_is_found_types_nothing);
	RUN(test_a_connect_frame_diverts_again_without_a_second_lookup);
	RUN(test_no_divert_request_goes_out_during_a_pairing_attempt);
	RUN(test_a_held_brightness_key_is_released_by_the_silence);
	RUN(test_the_battery_is_read_once_after_the_divert);
	RUN(test_battery_events_update_the_level_and_charging);
	RUN(test_a_charging_event_without_a_level_keeps_the_level_unknown);
	RUN(test_a_battery_event_before_the_lookup_is_ignored);
	RUN(test_a_keyboard_without_battery_status_is_asked_for_unified_battery);
	RUN(test_a_keyboard_without_a_battery_feature_is_not_asked_its_level);
	RUN(test_an_unanswered_battery_read_logs_no_divert_event);
	RUN(test_a_reconnect_keeps_the_battery_level);
	RUN(test_a_reconnect_takes_the_connect_battery_event_at_once);
	RUN(test_a_reconnect_reads_no_battery_after_the_divert);
	RUN(test_a_battery_fault_is_its_own_state);
	RUN(test_a_keyboard_paired_into_a_place_gets_its_own_battery_run_and_leds);
	RUN(test_a_keyboard_paired_after_the_last_is_forgotten_gets_the_pcs_lock_state);
	RUN(test_a_keyboard_paired_after_boot_is_sent_every_lock_off);
	RUN(test_an_led_change_waits_until_the_queued_frame_is_taken);
	RUN(test_resends_while_a_frame_is_queued_are_sent_once_after_it_is_taken);
	RUN(test_a_dropped_host_request_a_keyboard_frame_may_have_carried_is_not_given_again);
	RUN(test_a_host_request_taken_as_its_queue_drops_waits_from_the_tick_after);
	RUN(test_a_dropped_led_frame_is_sent_again);
	RUN(test_a_hidpp_frame_not_queued_is_given_again_once_reported);
	RUN(test_a_dropped_hidpp_frame_is_given_again);
	RUN(test_a_divert_request_waits_behind_a_queued_led_frame);
	RUN(test_a_request_the_sleeping_keyboard_never_takes_is_not_sent_again);
	RUN(test_a_dropped_request_is_sent_again_without_counting_a_try);
	RUN(test_a_wake_sends_the_divert_once);
	RUN(test_a_brightness_key_is_given_apart_from_a_held_media_key);
	RUN(test_a_repeated_diverted_event_is_given_again);
	RUN(test_a_session_releases_a_held_key_once_after_twice_the_keep_alive);
	RUN(test_a_session_releases_a_held_key_on_a_connect_frame_only);
	RUN(test_the_first_frame_is_first_contact_counted_from_the_start);
	RUN(test_silence_is_reported_once_and_the_next_frame_ends_it);
	RUN(test_a_gap_an_idle_keyboard_could_leave_is_no_silence_after_a_short_keep_alive);
	RUN(test_a_connect_frame_during_the_silence_makes_it_a_wake);
	RUN(test_a_connect_frame_while_connected_is_a_reconnect_not_a_wake);
	RUN(test_a_first_connect_after_the_dongle_starts_is_no_reconnect);
	RUN(test_a_repeated_connect_frame_is_one_reconnect);
	RUN(test_an_unpaired_session_never_goes_silent);
	RUN(test_a_keyboard_going_quiet_while_pairing_is_open_is_reported_silent);
	RUN(test_silence_after_a_pairing_counts_from_its_last_frame);
	RUN(test_a_refused_keystroke_and_a_bad_checksum_are_invalid);
	RUN(test_a_forged_keystroke_starts_the_attack_once);
	RUN(test_a_window_that_runs_out_is_reported_closed_once);
	RUN(test_a_window_closed_by_pairing_is_not_reported);
	RUN(test_an_expired_attempt_reports_the_step_it_reached);
	RUN(test_a_window_is_not_reported_closed_while_an_attempt_finishes);
	RUN(test_a_window_is_reported_closed_when_the_attempt_it_outlasted_expires);
	RUN(test_a_window_opened_again_during_an_attempt_closes_when_it_expires);
	RUN(test_forgetting_the_last_device_mid_attempt_closes_pairing);
	RUN(test_pairing_stays_open_when_the_keyboard_is_heard);
	RUN(test_a_session_with_no_keyboard_closes_pairing_after_30_s);
	RUN(test_silence_after_pairing_another_keyboard_counts_from_its_last_frame);
	RUN(test_a_device_paired_again_names_its_earlier_places_once_it_connects);
	RUN(test_a_pairing_leaves_devices_of_another_serial_or_wpid);
	RUN(test_an_old_place_connecting_after_the_pairing_names_none);
	RUN(test_a_pairing_that_was_not_saved_keeps_the_earlier_ones);
	RUN(test_devices_without_a_serial_are_not_taken_for_one);
	RUN(test_a_place_outside_the_table_changes_nothing);
	RUN(test_a_host_reply_in_the_frame_that_proves_the_take_reaches_the_host);
	RUN(test_a_keyboard_hidpp_frame_carries_its_message_for_the_host);
	RUN(test_a_held_host_request_is_answered_when_its_keyboard_is_forgotten);
	RUN(test_a_held_host_request_is_answered_when_the_keyboard_goes_silent);
	RUN(test_a_late_answer_to_a_request_dropped_at_silence_is_kept_from_the_host);
	RUN(test_a_request_is_sent_again_within_bounds_whatever_the_keep_alive);
	RUN(test_another_place_and_a_silent_keyboard_refuse_host_requests);
	RUN(test_the_view_lists_stored_places_with_the_heard_ones_online);
	RUN(test_the_view_shows_a_name_byte_outside_ascii_as_a_question_mark);
	RUN(test_each_place_keeps_its_own_counter);
	RUN(test_a_connect_frame_resets_only_its_own_places_counter);
	RUN(test_a_new_pairing_takes_a_place_beside_the_stored_one);
	RUN(test_an_expired_attempt_stops_listening_on_its_place);
	RUN(test_pairing_does_not_open_on_a_full_session);
	RUN(test_forgetting_another_place_leaves_the_heard_keyboard);
	RUN(test_forgetting_the_keyboard_heard_last_leaves_the_one_heard_before);
	RUN(test_a_first_link_up_after_a_forget_reports_the_time_it_was_heard);
	RUN(test_a_first_link_up_after_forgetting_every_keyboard_reports_the_time_it_was_heard);
	RUN(test_each_place_keeps_its_own_signal);
	RUN(test_stored_places_with_one_id_and_serial_have_their_own_list_addresses);
	RUN(test_a_list_address_of_an_unstored_place_finds_no_place);
	RUN(test_the_list_gives_each_stored_keyboard_its_place_as_its_slot_unheard);
	RUN(test_a_stored_record_gives_the_device_the_list_shows_without_a_slot);
	RUN(test_a_pointing_type_is_a_mouse_that_may_point);
	RUN(test_any_other_type_is_a_keyboard_that_may_not_point);
	RUN(test_the_device_list_gives_each_place_its_kind);
	RUN(test_the_prefix_table_has_the_pairing_receiver_and_place_octets);
	RUN(test_two_keyboards_type_under_their_own_places);
	RUN(test_a_silent_keyboard_releases_only_its_own_keys);
	RUN(test_a_connect_frame_releases_only_its_keyboard);
	RUN(test_the_keyboard_pressed_last_is_used_last);
	RUN(test_a_mouse_place_reports_its_pointer_frames);
	RUN(test_a_keyboard_place_ignores_a_pointer_frame);
	RUN(test_a_mouse_place_refuses_a_pointer_frame_with_a_bad_checksum);
	RUN(test_a_mouse_place_types_between_its_pointer_frames);
	RUN(test_a_held_button_outlasts_twice_the_keep_alive);
	RUN(test_a_held_button_is_released_when_the_mouse_goes_silent);
	RUN(test_a_button_stays_held_while_the_mouse_searches_after_a_move);
	RUN(test_a_mouse_never_found_after_a_move_has_its_button_released);
	RUN(test_a_key_release_leaves_the_same_places_button_down);
	RUN(test_a_silent_mouse_holding_a_key_and_a_button_is_released_whole);
	RUN(test_a_connect_frame_just_before_the_silence_makes_it_a_wake);
	RUN(test_a_connect_frame_in_the_silence_that_releases_a_key_is_a_reconnect);
	RUN(test_a_connect_frame_releases_a_held_button);
	RUN(test_forgetting_a_mouse_releases_its_button);
	RUN(test_a_silent_mouse_holding_nothing_releases_nothing);
	RUN(test_a_place_has_its_devices_kind);
	RUN(test_a_mouse_place_is_sent_no_leds);
	RUN(test_a_mouse_place_gets_the_mouse_run);
	RUN(test_a_keyboard_and_a_mouse_are_each_used_last);
	RUN(test_of_two_mice_the_one_moved_last_is_used_last);
	RUN(test_the_receiver_view_gives_each_place_its_kind);
	RUN(test_a_mouse_that_pairs_gets_the_mouse_run_and_no_leds);
	RUN(test_a_keyboard_paired_into_a_forgotten_mouses_place_is_a_keyboard);
	RUN(test_a_mouse_is_set_to_high_resolution_when_the_pc_wants_it);
	RUN(test_a_mouses_wheel_counts_as_notches_until_it_confirms_high_resolution);
	RUN(test_a_part_of_a_notch_is_kept_for_the_next_wheel_report);
	RUN(test_a_part_of_a_notch_is_not_left_for_the_places_next_device);
	RUN(test_forgetting_a_keyboard_releases_its_keys_and_keeps_the_other);
	RUN(test_a_keyboard_heard_again_after_a_silence_is_sent_the_leds_again);
	RUN(test_a_lock_change_queues_a_frame_for_each_heard_keyboard);
	RUN(test_a_keyboards_frame_is_taken_two_packets_after_queueing);
	RUN(test_a_sleeping_keyboards_frame_does_not_hold_back_another);
	RUN(test_each_keyboard_runs_its_own_hidpp_lookup);
	RUN(test_a_host_request_reaches_a_keyboard_not_used_last);
	RUN(test_a_frame_left_on_the_old_places_pipe_does_not_hold_back_the_new_place);
	RUN(test_a_keyboard_heard_for_the_first_time_gets_the_led_state);
	RUN(test_forgetting_a_place_hands_back_its_held_host_request);
	RUN(test_a_hidpp_reply_from_a_place_reaches_the_host_under_its_number);
	RUN(test_dropped_frames_are_judged_by_their_own_pipes_count);
	RUN(test_a_host_request_goes_to_its_own_keyboard_and_its_reply_comes_back);
	RUN(test_a_session_with_nothing_stored_opens_pairing_at_start);
	RUN(test_a_session_with_a_device_in_any_place_keeps_pairing_closed_at_start);
	return TEST_EXIT();
}
