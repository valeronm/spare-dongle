#include "test.h"
#include "receiver.h"

static struct receiver_view view_with_mouse(bool online)
{
	struct receiver_view v = {.serial = {0xde, 0xad}, .version = {0, 8, 1}};

	v.devices[1] = (struct receiver_device){.listed = true,
						.online = online,
						.kind = DEVICE_KIND_MOUSE,
						.wpid = 0xb034,
						.unit_id = {1, 2, 3, 4},
						.name = "MX Master 3S"};
	return v;
}

static struct receiver_out ask(struct receiver *r, const struct receiver_view *v,
			       const uint8_t *report, size_t len)
{
	struct receiver_out out;

	receiver_from_host(r, v, report, len, &out);
	return out;
}

#define ASK(r, v, ...)                                                                             \
	ask(r, v, (const uint8_t[]){__VA_ARGS__}, sizeof((const uint8_t[]){__VA_ARGS__}))

static void check_msg(const struct receiver_msg *m, const uint8_t *want, size_t len)
{
	CHECK_EQ(m->len, len);
	CHECK_MEM(m->bytes, want, len);
}

#define CHECK_SHORT(m, ...)                                                                        \
	check_msg(m, (const uint8_t[RECEIVER_SHORT_LEN]){__VA_ARGS__}, RECEIVER_SHORT_LEN)
#define CHECK_LONG(m, ...)                                                                         \
	check_msg(m, (const uint8_t[RECEIVER_LONG_LEN]){__VA_ARGS__}, RECEIVER_LONG_LEN)

static void test_the_unique_id_is_the_serial(void)
{
	struct receiver r = {0};
	struct receiver_view v = view_with_mouse(true);
	struct receiver_out out = ASK(&r, &v, 0x10, 0xff, 0x83, 0xfb, 0, 0, 0);

	CHECK_EQ(out.count, 1);
	CHECK_LONG(&out.msgs[0], 0x11, 0xff, 0x83, 0xfb, 0xde, 0xad);
}

static void test_notification_flags_are_read_back(void)
{
	struct receiver r = {0};
	struct receiver_view v = view_with_mouse(true);
	struct receiver_out out = ASK(&r, &v, 0x10, 0xff, 0x80, 0x00, 0x00, 0x09, 0x00);

	CHECK_SHORT(&out.msgs[0], 0x10, 0xff, 0x80, 0x00);
	out = ASK(&r, &v, 0x10, 0xff, 0x81, 0x00, 0, 0, 0);
	CHECK_SHORT(&out.msgs[0], 0x10, 0xff, 0x81, 0x00, 0x00, 0x09, 0x00);
}

static void test_the_connection_register_counts_listed_devices(void)
{
	struct receiver r = {0};
	struct receiver_view v = view_with_mouse(false);
	struct receiver_out out = ASK(&r, &v, 0x10, 0xff, 0x81, 0x02, 0, 0, 0);

	CHECK_SHORT(&out.msgs[0], 0x10, 0xff, 0x81, 0x02, 0x00, 0x01, 0x00);
}

static void test_a_pairing_record_gives_kind_product_and_unit(void)
{
	struct receiver r = {0};
	struct receiver_view v = view_with_mouse(false);
	struct receiver_out out = ASK(&r, &v, 0x10, 0xff, 0x83, 0xb5, 0x52, 0, 0);

	CHECK_LONG(&out.msgs[0], 0x11, 0xff, 0x83, 0xb5, 0x52, 0x02, 0x34, 0xb0, 1, 2, 3, 4);
}

static void test_a_name_record_carries_its_length(void)
{
	struct receiver r = {0};
	struct receiver_view v = view_with_mouse(false);
	struct receiver_out out = ASK(&r, &v, 0x10, 0xff, 0x83, 0xb5, 0x62, 0x01, 0);

	CHECK_LONG(&out.msgs[0], 0x11, 0xff, 0x83, 0xb5, 0x62, 0x01, 12, 'M', 'X', ' ', 'M', 'a',
		   's', 't', 'e', 'r', ' ', '3', 'S');
}

static void test_an_empty_number_is_an_unknown_device(void)
{
	struct receiver r = {0};
	struct receiver_view v = view_with_mouse(true);
	struct receiver_out out = ASK(&r, &v, 0x10, 0xff, 0x83, 0xb5, 0x51, 0, 0);

	CHECK_SHORT(&out.msgs[0], 0x10, 0xff, 0x8f, 0x83, 0xb5, 0x08);
	out = ASK(&r, &v, 0x10, 0x01, 0x00, 0x1b, 0, 0, 0x5a);
	CHECK_SHORT(&out.msgs[0], 0x10, 0x01, 0x8f, 0x00, 0x1b, 0x08);
	CHECK(!receiver_waiting(&r));
}

static void test_listing_acknowledges_then_tells_each_device(void)
{
	struct receiver r = {0};
	struct receiver_view v = view_with_mouse(false);
	struct receiver_out out = ASK(&r, &v, 0x10, 0xff, 0x80, 0x02, 0x02, 0, 0);

	CHECK_EQ(out.count, 2);
	CHECK_SHORT(&out.msgs[0], 0x10, 0xff, 0x80, 0x02);
	CHECK_SHORT(&out.msgs[1], 0x10, 0x02, 0x41, 0x10, 0x42, 0x34, 0xb0);
}

static void test_pairing_is_refused(void)
{
	struct receiver r = {0};
	struct receiver_view v = view_with_mouse(true);
	struct receiver_out out = ASK(&r, &v, 0x10, 0xff, 0x80, 0xb2, 0x03, 0x02, 0);

	CHECK_SHORT(&out.msgs[0], 0x10, 0xff, 0x8f, 0x80, 0xb2, 0x02);
}

static void test_a_ping_of_the_receiver_names_it_hidpp_1(void)
{
	struct receiver r = {0};
	struct receiver_view v = view_with_mouse(true);
	struct receiver_out out = ASK(&r, &v, 0x10, 0xff, 0x00, 0x1b, 0, 0, 0x5a);

	CHECK_SHORT(&out.msgs[0], 0x10, 0xff, 0x8f, 0x00, 0x1b, 0x01);
}

static void test_a_short_request_is_forwarded_as_a_long_one(void)
{
	struct receiver r = {0};
	struct receiver_view v = view_with_mouse(true);
	struct receiver_out out = ASK(&r, &v, 0x10, 0x02, 0x00, 0x1b, 0, 0, 0x5a);
	const uint8_t want[RECEIVER_DATA_LEN] = {0xff, 0x00, 0x1b, 0, 0, 0x5a};

	CHECK_EQ(out.count, 0);
	CHECK(receiver_waiting(&r) != NULL);
	CHECK_EQ(receiver_waiting(&r)->number, 2);
	CHECK_MEM(receiver_waiting(&r)->data, want, sizeof(want));
}

static void test_an_offline_device_is_unreachable(void)
{
	struct receiver r = {0};
	struct receiver_view v = view_with_mouse(false);
	struct receiver_out out = ASK(&r, &v, 0x10, 0x02, 0x00, 0x1b, 0, 0, 0x5a);

	CHECK(!receiver_waiting(&r));
	CHECK_SHORT(&out.msgs[0], 0x10, 0x02, 0x8f, 0x00, 0x1b, 0x09);
}

static void test_a_device_reply_takes_its_number(void)
{
	const uint8_t data[RECEIVER_DATA_LEN] = {0xff, 0x00, 0x1b, 4, 5, 0x5a};
	struct receiver r = {0};
	struct receiver_msg m;

	CHECK(receiver_from_device(&r, 2, data, &m));
	CHECK_LONG(&m, 0x11, 0x02, 0x00, 0x1b, 4, 5, 0x5a);
}

static void test_sync_tells_only_changes_once_notices_are_on(void)
{
	struct receiver r = {0};
	struct receiver_view v = view_with_mouse(false);
	struct receiver_out out;

	receiver_sync(&r, &v, &out);
	CHECK_EQ(out.count, 0);
	ASK(&r, &v, 0x10, 0xff, 0x80, 0x00, 0x00, 0x01, 0x00);
	v.devices[1].online = true;
	receiver_sync(&r, &v, &out);
	CHECK_EQ(out.count, 1);
	CHECK_SHORT(&out.msgs[0], 0x10, 0x02, 0x41, 0x10, 0x22, 0x34, 0xb0);
	receiver_sync(&r, &v, &out);
	CHECK_EQ(out.count, 0);
	v.devices[1] = (struct receiver_device){0};
	receiver_sync(&r, &v, &out);
	CHECK_EQ(out.count, 1);
	CHECK_SHORT(&out.msgs[0], 0x10, 0x02, 0x40, 0x02);
}

static void test_a_name_part_other_than_the_first_is_invalid(void)
{
	struct receiver r = {0};
	struct receiver_view v = view_with_mouse(false);
	struct receiver_out out = ASK(&r, &v, 0x10, 0xff, 0x83, 0xb5, 0x62, 0x02, 0);

	CHECK_EQ(out.count, 1);
	CHECK_SHORT(&out.msgs[0], 0x10, 0xff, 0x8f, 0x83, 0xb5, 0x03);
}

static void test_the_firmware_registers_give_the_version(void)
{
	struct receiver r = {0};
	struct receiver_view v = view_with_mouse(false);
	struct receiver_out out = ASK(&r, &v, 0x10, 0xff, 0x81, 0xf1, 0x01, 0, 0);

	CHECK_SHORT(&out.msgs[0], 0x10, 0xff, 0x81, 0xf1, 0x01, 0, 8);
	out = ASK(&r, &v, 0x10, 0xff, 0x81, 0xf1, 0x02, 0, 0);
	CHECK_SHORT(&out.msgs[0], 0x10, 0xff, 0x81, 0xf1, 0x02, 0, 1);
}

static void test_the_firmware_version_is_sent_as_decimal_digits_in_hex(void)
{
	struct receiver r = {0};
	struct receiver_view v = view_with_mouse(false);
	struct receiver_out out;

	v.version[0] = 1;
	v.version[1] = 10;
	v.version[2] = 12;
	out = ASK(&r, &v, 0x10, 0xff, 0x81, 0xf1, 0x01, 0, 0);
	CHECK_SHORT(&out.msgs[0], 0x10, 0xff, 0x81, 0xf1, 0x01, 0x01, 0x10);
	out = ASK(&r, &v, 0x10, 0xff, 0x81, 0xf1, 0x02, 0, 0);
	CHECK_SHORT(&out.msgs[0], 0x10, 0xff, 0x81, 0xf1, 0x02, 0x00, 0x12);
}

static void test_a_pending_write_is_acknowledged(void)
{
	struct receiver r = {0};
	struct receiver_view v = view_with_mouse(false);
	struct receiver_out out = ASK(&r, &v, 0x10, 0xff, 0x80, 0x03, 0xff, 0, 0);

	CHECK_EQ(out.count, 1);
	CHECK_SHORT(&out.msgs[0], 0x10, 0xff, 0x80, 0x03, 0, 0, 0);
}

static void test_a_long_request_is_forwarded_whole(void)
{
	struct receiver r = {0};
	struct receiver_view v = view_with_mouse(true);
	struct receiver_out out = ASK(&r, &v, 0x11, 0x02, 0x00, 0x2d, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10,
				      11, 12, 13, 14, 15, 16);
	const uint8_t want[RECEIVER_DATA_LEN] = {0xff, 0x00, 0x2d, 1, 2,  3,  4,  5,  6, 7,
						 8,    9,    10,   11, 12, 13, 14, 15, 16};

	CHECK_EQ(out.count, 0);
	CHECK(receiver_waiting(&r) != NULL);
	CHECK_EQ(receiver_waiting(&r)->number, 2);
	CHECK_MEM(receiver_waiting(&r)->data, want, sizeof(want));
}

static void test_a_long_request_to_an_offline_device_is_unreachable(void)
{
	struct receiver r = {0};
	struct receiver_view v = view_with_mouse(false);
	struct receiver_out out = ASK(&r, &v, 0x11, 0x02, 0x00, 0x2d, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10,
				      11, 12, 13, 14, 15, 16);

	CHECK(!receiver_waiting(&r));
	CHECK_EQ(out.count, 1);
	CHECK_SHORT(&out.msgs[0], 0x10, 0x02, 0x8f, 0x00, 0x2d, 0x09);
}

static void test_a_long_pairing_write_of_an_unknown_action_is_refused(void)
{
	struct receiver r = {0};
	struct receiver_view v = view_with_mouse(true);
	struct receiver_out out = ASK(&r, &v, 0x11, 0xff, 0x82, 0xc1, 0x04, 0x02, 0, 0, 0, 0, 0, 0,
				      0, 0, 0, 0, 0, 0, 0, 0);

	CHECK_EQ(out.count, 1);
	CHECK_SHORT(&out.msgs[0], 0x10, 0xff, 0x8f, 0x82, 0xc1, 0x02);
	CHECK_EQ(receiver_unpairing(&r), 0);
}

static struct receiver_out unpair(struct receiver *r, uint8_t number)
{
	struct receiver_view v = view_with_mouse(false);
	const uint8_t report[RECEIVER_LONG_LEN] = {0x11, 0xff, 0x82, 0xc1, 0x03, number};
	struct receiver_out out;

	receiver_from_host(r, &v, report, sizeof(report), &out);
	return out;
}

static struct receiver_out forgot(struct receiver *r, enum receiver_forget result)
{
	struct receiver_out out;

	receiver_forgot(r, result, &out);
	return out;
}

static void test_an_unpair_waits_for_its_forget(void)
{
	struct receiver r = {0};
	struct receiver_out out = unpair(&r, 0x02);

	CHECK_EQ(out.count, 0);
	CHECK_EQ(receiver_unpairing(&r), 0x02);
	CHECK(!receiver_waiting(&r));
}

static void test_a_forgotten_device_acknowledges_its_unpair(void)
{
	struct receiver r = {0};
	struct receiver_out out;

	unpair(&r, 0x02);
	out = forgot(&r, RECEIVER_FORGOTTEN);
	CHECK_EQ(out.count, 1);
	CHECK_SHORT(&out.msgs[0], 0x10, 0xff, 0x82, 0xc1, 0, 0, 0);
	CHECK_EQ(receiver_unpairing(&r), 0);
}

static void test_a_forgotten_device_is_told_unpaired_before_the_acknowledgment(void)
{
	struct receiver r = {0};
	struct receiver_view v = view_with_mouse(false);
	struct receiver_view gone = {0};
	struct receiver_out out;

	ASK(&r, &v, 0x10, 0xff, 0x80, 0x00, 0x00, 0x01, 0x00);
	receiver_sync(&r, &v, &out);
	unpair(&r, 0x02);
	out = forgot(&r, RECEIVER_FORGOTTEN);
	CHECK_EQ(out.count, 2);
	CHECK_SHORT(&out.msgs[0], 0x10, 0x02, 0x40, 0x02, 0, 0, 0);
	CHECK_SHORT(&out.msgs[1], 0x10, 0xff, 0x82, 0xc1, 0, 0, 0);
	receiver_sync(&r, &gone, &out);
	CHECK_EQ(out.count, 0);
}

static void test_a_failed_forget_answers_its_unpair_with_a_resource_error(void)
{
	struct receiver r = {0};
	struct receiver_out out;

	unpair(&r, 0x02);
	out = forgot(&r, RECEIVER_FORGET_FAILED);
	CHECK_EQ(out.count, 1);
	CHECK_SHORT(&out.msgs[0], 0x10, 0xff, 0x8f, 0x82, 0xc1, 0x09);
	CHECK_EQ(receiver_unpairing(&r), 0);
}

static void test_a_busy_forget_answers_its_unpair_with_busy(void)
{
	struct receiver r = {0};
	struct receiver_out out;

	unpair(&r, 0x02);
	out = forgot(&r, RECEIVER_FORGET_BUSY);
	CHECK_EQ(out.count, 1);
	CHECK_SHORT(&out.msgs[0], 0x10, 0xff, 0x8f, 0x82, 0xc1, 0x07);
	CHECK_EQ(receiver_unpairing(&r), 0);
}

static void test_an_unpair_of_an_empty_number_is_an_unknown_device(void)
{
	struct receiver r = {0};
	struct receiver_out out = unpair(&r, 0x01);

	CHECK_EQ(out.count, 1);
	CHECK_SHORT(&out.msgs[0], 0x10, 0xff, 0x8f, 0x82, 0xc1, 0x08);
	CHECK_EQ(receiver_unpairing(&r), 0);
	out = unpair(&r, 0x07);
	CHECK_SHORT(&out.msgs[0], 0x10, 0xff, 0x8f, 0x82, 0xc1, 0x08);
	CHECK_EQ(receiver_unpairing(&r), 0);
}

static void test_a_forget_with_no_unpair_waiting_says_nothing(void)
{
	struct receiver r = {0};
	struct receiver_out out = forgot(&r, RECEIVER_FORGOTTEN);

	CHECK_EQ(out.count, 0);
}

static void test_malformed_reports_give_nothing(void)
{
	struct receiver r = {0};
	struct receiver_view v = view_with_mouse(true);
	const uint8_t zeros[RECEIVER_LONG_LEN] = {0};
	uint8_t short_report[RECEIVER_SHORT_LEN] = {0x10, 0x02, 0x00, 0x1b};
	uint8_t long_report[RECEIVER_LONG_LEN] = {0x11, 0x02, 0x00, 0x1b};
	uint8_t unknown[RECEIVER_LONG_LEN] = {0x12, 0x02, 0x00, 0x1b};
	struct receiver_out out = ask(&r, &v, zeros, 0);

	CHECK_EQ(out.count, 0);
	CHECK(!receiver_waiting(&r));
	out = ask(&r, &v, short_report, RECEIVER_SHORT_LEN - 1);
	CHECK_EQ(out.count, 0);
	CHECK(!receiver_waiting(&r));
	out = ask(&r, &v, long_report, RECEIVER_LONG_LEN - 1);
	CHECK_EQ(out.count, 0);
	CHECK(!receiver_waiting(&r));
	out = ask(&r, &v, unknown, RECEIVER_LONG_LEN);
	CHECK_EQ(out.count, 0);
	CHECK(!receiver_waiting(&r));
}

static struct receiver_out sent(struct receiver *r, bool reached)
{
	struct receiver_out out;

	receiver_sent(r, reached, &out);
	return out;
}

static struct receiver_out forwarded(struct receiver *r)
{
	struct receiver_view v = view_with_mouse(true);
	const uint8_t report[] = {0x10, 0x02, 0x00, 0x1b, 0, 0, 0x5a};
	struct receiver_out out;

	receiver_from_host(r, &v, report, sizeof(report), &out);
	return out;
}

static void test_a_sent_request_stops_waiting(void)
{
	struct receiver r = {0};
	struct receiver_out out;

	forwarded(&r);
	out = sent(&r, true);
	CHECK_EQ(out.count, 0);
	CHECK(!receiver_waiting(&r));
}

static void test_an_unreachable_device_is_answered_at_once(void)
{
	struct receiver r = {0};
	struct receiver_out out;

	forwarded(&r);
	out = sent(&r, false);
	CHECK_EQ(out.count, 1);
	CHECK_SHORT(&out.msgs[0], 0x10, 0x02, 0x8f, 0x00, 0x1b, 0x09);
	CHECK(!receiver_waiting(&r));
}

static void test_a_result_with_nothing_waiting_says_nothing(void)
{
	struct receiver r = {0};
	struct receiver_out out = sent(&r, false);

	CHECK_EQ(out.count, 0);
}

static void test_a_request_its_device_left_unanswered_gets_a_resource_error(void)
{
	struct receiver_msg m = receiver_unanswered(0x02, 0x00, 0x1b);

	CHECK_SHORT(&m, 0x10, 0x02, 0x8f, 0x00, 0x1b, 0x09);
}

static void test_a_request_with_the_dongles_software_id_is_refused(void)
{
	struct receiver r = {0};
	struct receiver_view v = view_with_mouse(true);
	struct receiver_out out = ASK(&r, &v, 0x10, 0x02, 0x00, 0x11, 0, 0, 0);

	CHECK(!receiver_waiting(&r));
	CHECK_EQ(out.count, 1);
	CHECK_SHORT(&out.msgs[0], 0x10, 0x02, 0x8f, 0x00, 0x11, 0x03);
	out = ASK(&r, &v, 0x11, 0x02, 0x05, 0x21, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15,
		  16);
	CHECK(!receiver_waiting(&r));
	CHECK_EQ(out.count, 1);
	CHECK_SHORT(&out.msgs[0], 0x10, 0x02, 0x8f, 0x05, 0x21, 0x03);
}

static void test_a_request_with_software_id_zero_is_refused(void)
{
	struct receiver r = {0};
	struct receiver_view v = view_with_mouse(true);
	struct receiver_out out = ASK(&r, &v, 0x10, 0x02, 0x00, 0x10, 0, 0, 0);

	CHECK(!receiver_waiting(&r));
	CHECK_EQ(out.count, 1);
	CHECK_SHORT(&out.msgs[0], 0x10, 0x02, 0x8f, 0x00, 0x10, 0x03);
	out = ASK(&r, &v, 0x11, 0x02, 0x05, 0x20, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15,
		  16);
	CHECK(!receiver_waiting(&r));
	CHECK_SHORT(&out.msgs[0], 0x10, 0x02, 0x8f, 0x05, 0x20, 0x03);
}

static void test_an_offline_device_keeps_its_error_for_software_id_zero(void)
{
	struct receiver r = {0};
	struct receiver_view v = view_with_mouse(false);
	struct receiver_out out = ASK(&r, &v, 0x10, 0x02, 0x00, 0x10, 0, 0, 0);

	CHECK_SHORT(&out.msgs[0], 0x10, 0x02, 0x8f, 0x00, 0x10, 0x09);
	out = ASK(&r, &v, 0x10, 0x03, 0x00, 0x10, 0, 0, 0);
	CHECK_SHORT(&out.msgs[0], 0x10, 0x03, 0x8f, 0x00, 0x10, 0x08);
}

static void test_an_offline_device_keeps_its_error_for_the_dongles_software_id(void)
{
	struct receiver r = {0};
	struct receiver_view v = view_with_mouse(false);
	struct receiver_out out = ASK(&r, &v, 0x10, 0x02, 0x00, 0x11, 0, 0, 0);

	CHECK_SHORT(&out.msgs[0], 0x10, 0x02, 0x8f, 0x00, 0x11, 0x09);
	out = ASK(&r, &v, 0x10, 0x03, 0x00, 0x11, 0, 0, 0);
	CHECK_SHORT(&out.msgs[0], 0x10, 0x03, 0x8f, 0x00, 0x11, 0x08);
}

static const struct receiver_found keyboard_found = {
	.addr = {0x40, 0x8a, 0xb8, 0xbc, 0xd5, 0xb3},
	.kind = DEVICE_KIND_KEYBOARD,
	.name = "MX Keys",
	.number = 0x02,
};

static struct receiver_out act(struct receiver *r, bool done)
{
	struct receiver_out out;

	receiver_acted(r, done, &out);
	return out;
}

static struct receiver_out discover(struct receiver *r, uint8_t action)
{
	struct receiver_view v = view_with_mouse(false);

	return ASK(r, &v, 0x10, 0xff, 0x80, 0xc0, 30, action, 0);
}

#define FOUND_AT 5000

static struct receiver_out found(struct receiver *r, const struct receiver_found *f)
{
	struct receiver_out out;

	receiver_found(r, f, FOUND_AT, &out);
	return out;
}

static struct receiver_out pair(struct receiver *r, const uint8_t addr[RECEIVER_ADDR_LEN])
{
	struct receiver_view v = view_with_mouse(false);
	uint8_t report[RECEIVER_LONG_LEN] = {0x11, 0xff, 0x82, 0xc1, 0x01, 0x00};
	struct receiver_out out;

	memcpy(&report[6], addr, RECEIVER_ADDR_LEN);
	report[12] = 0x00;
	report[13] = 20;
	receiver_from_host(r, &v, report, sizeof(report), &out);
	return out;
}

static void test_a_discovery_start_waits_for_the_loop(void)
{
	struct receiver r = {0};
	struct receiver_out out = discover(&r, 0x01);

	CHECK_EQ(out.count, 0);
	CHECK_EQ(receiver_action(&r), RECEIVER_ACT_DISCOVER);
}

static void test_an_opened_discovery_is_acknowledged_then_told(void)
{
	struct receiver r = {0};
	struct receiver_out out;

	discover(&r, 0x01);
	out = act(&r, true);
	CHECK_EQ(out.count, 2);
	CHECK_SHORT(&out.msgs[0], 0x10, 0xff, 0x80, 0xc0, 0, 0, 0);
	CHECK_SHORT(&out.msgs[1], 0x10, 0xff, 0x53, 0x00, 0, 0, 0);
	CHECK_EQ(receiver_action(&r), RECEIVER_ACT_NONE);
}

static void test_a_discovery_the_loop_could_not_open_is_a_resource_error(void)
{
	struct receiver r = {0};
	struct receiver_out out;

	discover(&r, 0x01);
	out = act(&r, false);
	CHECK_EQ(out.count, 1);
	CHECK_SHORT(&out.msgs[0], 0x10, 0xff, 0x8f, 0x80, 0xc0, 0x09, 0);
	out = found(&r, &keyboard_found);
	CHECK_EQ(out.count, 0);
}

static void test_a_cancelled_discovery_is_told_stopped(void)
{
	struct receiver r = {0};
	struct receiver_out out;

	discover(&r, 0x01);
	act(&r, true);
	out = discover(&r, 0x02);
	CHECK_EQ(receiver_action(&r), RECEIVER_ACT_STOP_DISCOVERY);
	out = act(&r, true);
	CHECK_EQ(out.count, 2);
	CHECK_SHORT(&out.msgs[0], 0x10, 0xff, 0x80, 0xc0, 0, 0, 0);
	CHECK_SHORT(&out.msgs[1], 0x10, 0xff, 0x53, 0x01, 0, 0, 0);
	out = found(&r, &keyboard_found);
	CHECK_EQ(out.count, 0);
}

static void test_a_found_device_is_told_by_address_then_name(void)
{
	struct receiver r = {0};
	struct receiver_out out;

	discover(&r, 0x01);
	act(&r, true);
	out = found(&r, &keyboard_found);
	CHECK_EQ(out.count, 2);
	CHECK_LONG(&out.msgs[0], 0x11, 0xff, 0x4f, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x40,
		   0x8a, 0xb8, 0xbc, 0xd5, 0xb3, 0x00, 0x00, 0x00);
	CHECK_LONG(&out.msgs[1], 0x11, 0xff, 0x4f, 0x00, 0x00, 0x01, 7, 'M', 'X', ' ', 'K', 'e',
		   'y', 's');
}

static void test_a_device_that_types_its_passkey_is_told_so(void)
{
	struct receiver r = {0};
	struct receiver_found f = keyboard_found;
	struct receiver_out out;

	f.typed_passkey = true;
	discover(&r, 0x01);
	act(&r, true);
	out = found(&r, &f);
	CHECK_EQ(out.msgs[0].bytes[18], 0x01);
}

static void test_a_device_found_while_not_discovering_is_not_told(void)
{
	struct receiver r = {0};
	struct receiver_out out = found(&r, &keyboard_found);

	CHECK_EQ(out.count, 0);
}

static void test_only_the_first_device_found_is_told(void)
{
	struct receiver r = {0};
	struct receiver_out out;

	discover(&r, 0x01);
	act(&r, true);
	found(&r, &keyboard_found);
	out = found(&r, &keyboard_found);
	CHECK_EQ(out.count, 0);
}

static void test_a_discovery_that_ran_out_is_told_stopped_by_timeout(void)
{
	struct receiver r = {0};
	struct receiver_out out;

	discover(&r, 0x01);
	act(&r, true);
	receiver_pairing_ended(&r, &out);
	CHECK_EQ(out.count, 1);
	CHECK_SHORT(&out.msgs[0], 0x10, 0xff, 0x53, 0x01, 0x01, 0, 0);
	receiver_pairing_ended(&r, &out);
	CHECK_EQ(out.count, 0);
}

static void test_a_discovery_ending_after_a_find_says_nothing(void)
{
	struct receiver r = {0};
	struct receiver_out out;

	discover(&r, 0x01);
	act(&r, true);
	found(&r, &keyboard_found);
	receiver_pairing_ended(&r, &out);
	CHECK_EQ(out.count, 0);
}

static void test_pairing_a_listed_find_stops_discovery_then_opens_and_ends_pairing(void)
{
	struct receiver r = {0};
	struct receiver_out out;

	discover(&r, 0x01);
	act(&r, true);
	found(&r, &keyboard_found);
	out = pair(&r, keyboard_found.addr);
	CHECK_EQ(receiver_action(&r), RECEIVER_ACT_NONE);
	CHECK_EQ(out.count, 5);
	CHECK_SHORT(&out.msgs[0], 0x10, 0xff, 0x82, 0xc1, 0, 0, 0);
	CHECK_SHORT(&out.msgs[1], 0x10, 0xff, 0x53, 0x01, 0, 0, 0);
	CHECK_LONG(&out.msgs[2], 0x11, 0xff, 0x54, 0x00);
	CHECK_SHORT(&out.msgs[3], 0x10, 0xff, 0x53, 0x00, 0, 0, 0);
	CHECK_LONG(&out.msgs[4], 0x11, 0xff, 0x54, 0x02, 0x00, 0, 0, 0, 0, 0, 0, 0x02);
}

static void test_a_pair_of_another_address_is_an_invalid_value(void)
{
	struct receiver r = {0};
	const uint8_t other[RECEIVER_ADDR_LEN] = {1, 2, 3, 4, 5, 6};
	struct receiver_out out;

	discover(&r, 0x01);
	act(&r, true);
	found(&r, &keyboard_found);
	out = pair(&r, other);
	CHECK_EQ(out.count, 1);
	CHECK_SHORT(&out.msgs[0], 0x10, 0xff, 0x8f, 0x82, 0xc1, 0x03, 0);
}

static void test_a_pair_with_nothing_found_is_an_invalid_value(void)
{
	struct receiver r = {0};
	struct receiver_out out = pair(&r, keyboard_found.addr);

	CHECK_EQ(out.count, 1);
	CHECK_SHORT(&out.msgs[0], 0x10, 0xff, 0x8f, 0x82, 0xc1, 0x03, 0);
}

static void test_a_found_number_is_told_connected_only_after_its_pairing_ends(void)
{
	struct receiver r = {0};
	struct receiver_view none = {0};
	struct receiver_view v = {0};
	struct receiver_out out;

	ASK(&r, &none, 0x10, 0xff, 0x80, 0x00, 0x00, 0x01, 0x00);
	discover(&r, 0x01);
	act(&r, true);
	v.devices[1] = (struct receiver_device){.listed = true,
						.online = true,
						.kind = DEVICE_KIND_KEYBOARD,
						.wpid = 0x408a,
						.name = "MX Keys"};
	found(&r, &keyboard_found);
	receiver_sync(&r, &v, &out);
	CHECK_EQ(out.count, 0);
	pair(&r, keyboard_found.addr);
	receiver_sync(&r, &v, &out);
	CHECK_EQ(out.count, 1);
	CHECK_SHORT(&out.msgs[0], 0x10, 0x02, 0x41, 0x10, 0x21, 0x8a, 0x40);
}

static void test_a_cancelled_discovery_releases_the_found_number(void)
{
	struct receiver r = {0};
	struct receiver_view v = {0};
	struct receiver_out out;

	ASK(&r, &v, 0x10, 0xff, 0x80, 0x00, 0x00, 0x01, 0x00);
	discover(&r, 0x01);
	act(&r, true);
	found(&r, &keyboard_found);
	discover(&r, 0x02);
	act(&r, true);
	v.devices[1] = (struct receiver_device){.listed = true, .kind = DEVICE_KIND_KEYBOARD};
	receiver_sync(&r, &v, &out);
	CHECK_EQ(out.count, 1);
}

static void test_a_found_device_the_host_never_pairs_is_shown_after_the_window(void)
{
	struct receiver r = {0};
	struct receiver_view v = {0};
	struct receiver_out out;

	ASK(&r, &v, 0x10, 0xff, 0x80, 0x00, 0x00, 0x01, 0x00);
	discover(&r, 0x01);
	act(&r, true);
	found(&r, &keyboard_found);
	v.devices[1] = (struct receiver_device){.listed = true, .kind = DEVICE_KIND_KEYBOARD};
	receiver_tick(&r, FOUND_AT + DIAG_PAIR_WINDOW_MS - 1, &out);
	CHECK_EQ(out.count, 0);
	receiver_sync(&r, &v, &out);
	CHECK_EQ(out.count, 0);
	receiver_tick(&r, FOUND_AT + DIAG_PAIR_WINDOW_MS, &out);
	CHECK_EQ(out.count, 1);
	CHECK_SHORT(&out.msgs[0], 0x10, 0xff, 0x53, 0x01, 0x01, 0, 0);
	receiver_sync(&r, &v, &out);
	CHECK_EQ(out.count, 1);
	receiver_tick(&r, FOUND_AT + DIAG_PAIR_WINDOW_MS + 1, &out);
	CHECK_EQ(out.count, 0);
}

static void test_a_find_without_a_number_waits_for_its_own_window(void)
{
	struct receiver r = {0};
	struct receiver_found f = keyboard_found;
	struct receiver_out out;

	f.number = 0;
	discover(&r, 0x01);
	act(&r, true);
	found(&r, &f);
	receiver_tick(&r, FOUND_AT + DIAG_PAIR_WINDOW_MS, &out);
	CHECK_EQ(out.count, 0);
	pair(&r, f.addr);
	CHECK_EQ(receiver_action(&r), RECEIVER_ACT_PAIR);
}

static struct receiver_view view_with_found_keyboard(void)
{
	struct receiver_view v = {0};

	v.devices[1] = (struct receiver_device){.listed = true,
						.online = true,
						.kind = DEVICE_KIND_KEYBOARD,
						.wpid = 0x408a,
						.unit_id = {0xb8, 0xbc, 0xd5, 0xb3},
						.name = "MX Keys"};
	return v;
}

static void hold_found_keyboard(struct receiver *r)
{
	discover(r, 0x01);
	act(r, true);
	found(r, &keyboard_found);
}

static void test_a_found_device_has_no_records_until_paired(void)
{
	struct receiver r = {0};
	struct receiver_view v = view_with_found_keyboard();
	struct receiver_out out;

	hold_found_keyboard(&r);
	out = ASK(&r, &v, 0x10, 0xff, 0x83, 0xb5, 0x52, 0, 0);
	CHECK_SHORT(&out.msgs[0], 0x10, 0xff, 0x8f, 0x83, 0xb5, 0x08);
	out = ASK(&r, &v, 0x10, 0xff, 0x83, 0xb5, 0x62, 0x01, 0);
	CHECK_SHORT(&out.msgs[0], 0x10, 0xff, 0x8f, 0x83, 0xb5, 0x08);
	pair(&r, keyboard_found.addr);
	out = ASK(&r, &v, 0x10, 0xff, 0x83, 0xb5, 0x52, 0, 0);
	CHECK_EQ(out.msgs[0].bytes[2], 0x83);
}

static void test_a_found_device_is_unknown_to_requests_until_paired(void)
{
	struct receiver r = {0};
	struct receiver_view v = view_with_found_keyboard();
	struct receiver_out out;

	hold_found_keyboard(&r);
	out = ASK(&r, &v, 0x10, 0x02, 0x00, 0x1b, 0, 0, 0);
	CHECK_SHORT(&out.msgs[0], 0x10, 0x02, 0x8f, 0x00, 0x1b, 0x08);
	CHECK(!receiver_waiting(&r));
}

static void test_a_found_devices_messages_are_dropped_until_paired(void)
{
	struct receiver r = {0};
	const uint8_t event[RECEIVER_DATA_LEN] = {0xff, 0x05, 0x00, 50};
	struct receiver_msg m;

	hold_found_keyboard(&r);
	CHECK(!receiver_from_device(&r, 2, event, &m));
	CHECK(receiver_from_device(&r, 3, event, &m));
	pair(&r, keyboard_found.addr);
	CHECK(receiver_from_device(&r, 2, event, &m));
}

static void test_a_found_device_is_left_out_of_the_listing_and_the_count(void)
{
	struct receiver r = {0};
	struct receiver_view v = view_with_found_keyboard();
	struct receiver_out out;

	hold_found_keyboard(&r);
	out = ASK(&r, &v, 0x10, 0xff, 0x81, 0x02, 0, 0, 0);
	CHECK_SHORT(&out.msgs[0], 0x10, 0xff, 0x81, 0x02, 0x00, 0x00, 0x00);
	out = ASK(&r, &v, 0x10, 0xff, 0x80, 0x02, 0x02, 0, 0);
	CHECK_EQ(out.count, 1);
}

static void test_a_found_device_listed_before_pairing_is_told_once_paired(void)
{
	struct receiver r = {0};
	struct receiver_view v = view_with_found_keyboard();
	struct receiver_out out;

	ASK(&r, &v, 0x10, 0xff, 0x80, 0x00, 0x00, 0x01, 0x00);
	hold_found_keyboard(&r);
	ASK(&r, &v, 0x10, 0xff, 0x80, 0x02, 0x02, 0, 0);
	pair(&r, keyboard_found.addr);
	receiver_sync(&r, &v, &out);
	CHECK_EQ(out.count, 1);
	CHECK_SHORT(&out.msgs[0], 0x10, 0x02, 0x41, 0x10, 0x21, 0x8a, 0x40);
}

static const struct receiver_found mouse_found = {
	.addr = {0x11, 0x22, 0x33, 0x44, 0x55, 0x66},
	.kind = DEVICE_KIND_MOUSE,
	.name = "MX Master 3S",
};

static struct receiver_out cancel_pairing(struct receiver *r)
{
	struct receiver_view v = view_with_mouse(false);
	const uint8_t report[RECEIVER_LONG_LEN] = {0x11, 0xff, 0x82, 0xc1, 0x02};
	struct receiver_out out;

	receiver_from_host(r, &v, report, sizeof(report), &out);
	return out;
}

static struct receiver_out ask_to_pair_mouse(struct receiver *r)
{
	discover(r, 0x01);
	act(r, true);
	found(r, &mouse_found);
	return pair(r, mouse_found.addr);
}

static void start_mouse_pairing(struct receiver *r)
{
	ask_to_pair_mouse(r);
	act(r, true);
}

static void test_pairing_a_find_not_yet_listed_waits_for_the_loop(void)
{
	struct receiver r = {0};
	struct receiver_out out = ask_to_pair_mouse(&r);

	CHECK_EQ(out.count, 0);
	CHECK_EQ(receiver_action(&r), RECEIVER_ACT_PAIR);
}

static void test_a_pairing_the_loop_started_stops_discovery_then_opens_the_lock(void)
{
	struct receiver r = {0};
	struct receiver_out out;

	ask_to_pair_mouse(&r);
	out = act(&r, true);
	CHECK_EQ(out.count, 3);
	CHECK_SHORT(&out.msgs[0], 0x10, 0xff, 0x82, 0xc1, 0, 0, 0);
	CHECK_SHORT(&out.msgs[1], 0x10, 0xff, 0x53, 0x01, 0, 0, 0);
	CHECK_LONG(&out.msgs[2], 0x11, 0xff, 0x54, 0x00);
}

static void test_a_pairing_the_loop_could_not_start_is_a_resource_error(void)
{
	struct receiver r = {0};
	struct receiver_out out;

	ask_to_pair_mouse(&r);
	out = act(&r, false);
	CHECK_EQ(out.count, 1);
	CHECK_SHORT(&out.msgs[0], 0x10, 0xff, 0x8f, 0x82, 0xc1, 0x09, 0);
}

static void test_a_passkey_is_told_as_six_digits(void)
{
	struct receiver r = {0};
	struct receiver_out out;

	start_mouse_pairing(&r);
	receiver_passkey(&r, 12345, &out);
	CHECK_EQ(out.count, 1);
	CHECK_LONG(&out.msgs[0], 0x11, 0xff, 0x4d, 0x00, '0', '1', '2', '3', '4', '5');
}

static void test_a_passkey_while_not_pairing_is_not_told(void)
{
	struct receiver r = {0};
	struct receiver_out out;

	receiver_passkey(&r, 12345, &out);
	CHECK_EQ(out.count, 0);
}

static void test_a_paired_device_ends_the_pairing_with_its_number(void)
{
	struct receiver r = {0};
	struct receiver_out out;

	start_mouse_pairing(&r);
	receiver_paired(&r, 0x03, &out);
	CHECK_EQ(out.count, 2);
	CHECK_SHORT(&out.msgs[0], 0x10, 0xff, 0x53, 0x00, 0, 0, 0);
	CHECK_LONG(&out.msgs[1], 0x11, 0xff, 0x54, 0x02, 0x00, 0, 0, 0, 0, 0, 0, 0x03);
	receiver_paired(&r, 0x03, &out);
	CHECK_EQ(out.count, 0);
}

static void test_a_failed_pairing_is_told_failed(void)
{
	struct receiver r = {0};
	struct receiver_out out;

	start_mouse_pairing(&r);
	receiver_pairing_ended(&r, &out);
	CHECK_EQ(out.count, 1);
	CHECK_LONG(&out.msgs[0], 0x11, 0xff, 0x54, 0x01, 0x02);
	receiver_paired(&r, 0x03, &out);
	CHECK_EQ(out.count, 0);
}

static void test_a_cancelled_pairing_is_told_closed(void)
{
	struct receiver r = {0};
	struct receiver_out out;

	start_mouse_pairing(&r);
	out = cancel_pairing(&r);
	CHECK_EQ(out.count, 0);
	CHECK_EQ(receiver_action(&r), RECEIVER_ACT_STOP_PAIRING);
	out = act(&r, true);
	CHECK_EQ(out.count, 2);
	CHECK_SHORT(&out.msgs[0], 0x10, 0xff, 0x82, 0xc1, 0, 0, 0);
	CHECK_LONG(&out.msgs[1], 0x11, 0xff, 0x54, 0x01, 0x00);
	receiver_paired(&r, 0x03, &out);
	CHECK_EQ(out.count, 0);
}

static void test_a_second_forward_while_one_waits_is_busy(void)
{
	struct receiver r = {0};
	struct receiver_view v = view_with_mouse(true);
	struct receiver_out out;
	const struct receiver_forward *w;

	out = ASK(&r, &v, 0x10, 0x02, 0x00, 0x1b, 0, 0, 0x5a);
	CHECK_EQ(out.count, 0);
	out = ASK(&r, &v, 0x10, 0x02, 0x01, 0x2b, 0, 0, 0);
	CHECK_EQ(out.count, 1);
	CHECK_SHORT(&out.msgs[0], 0x10, 0x02, 0x8f, 0x01, 0x2b, 0x07, 0);
	w = receiver_waiting(&r);
	CHECK(w != NULL);
	CHECK_EQ(w->data[1], 0x00);
	CHECK_EQ(w->data[2], 0x1b);
}

static void test_a_second_unpair_while_one_waits_is_busy(void)
{
	struct receiver r = {0};
	struct receiver_view v = view_with_mouse(true);
	struct receiver_out out;

	v.devices[0] = (struct receiver_device){.listed = true, .kind = DEVICE_KIND_KEYBOARD};
	out = ASK(&r, &v, 0x11, 0xff, 0x82, 0xc1, 0x03, 0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
		  0, 0);
	CHECK_EQ(out.count, 0);
	CHECK_EQ(receiver_unpairing(&r), 0x02);
	out = ASK(&r, &v, 0x11, 0xff, 0x82, 0xc1, 0x03, 0x01, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
		  0, 0);
	CHECK_EQ(out.count, 1);
	CHECK_SHORT(&out.msgs[0], 0x10, 0xff, 0x8f, 0x82, 0xc1, 0x07, 0);
	CHECK_EQ(receiver_unpairing(&r), 0x02);
}

static void test_a_second_pairing_action_while_one_waits_is_busy(void)
{
	struct receiver r = {0};
	struct receiver_out out;

	out = discover(&r, 0x01);
	CHECK_EQ(out.count, 0);
	CHECK_EQ(receiver_action(&r), RECEIVER_ACT_DISCOVER);
	out = discover(&r, 0x02);
	CHECK_EQ(out.count, 1);
	CHECK_SHORT(&out.msgs[0], 0x10, 0xff, 0x8f, 0x80, 0xc0, 0x07, 0);
	CHECK_EQ(receiver_action(&r), RECEIVER_ACT_DISCOVER);
}

int main(void)
{
	RUN(test_the_unique_id_is_the_serial);
	RUN(test_notification_flags_are_read_back);
	RUN(test_the_connection_register_counts_listed_devices);
	RUN(test_a_pairing_record_gives_kind_product_and_unit);
	RUN(test_a_name_record_carries_its_length);
	RUN(test_an_empty_number_is_an_unknown_device);
	RUN(test_listing_acknowledges_then_tells_each_device);
	RUN(test_pairing_is_refused);
	RUN(test_a_ping_of_the_receiver_names_it_hidpp_1);
	RUN(test_a_short_request_is_forwarded_as_a_long_one);
	RUN(test_an_offline_device_is_unreachable);
	RUN(test_a_device_reply_takes_its_number);
	RUN(test_sync_tells_only_changes_once_notices_are_on);
	RUN(test_a_name_part_other_than_the_first_is_invalid);
	RUN(test_the_firmware_registers_give_the_version);
	RUN(test_the_firmware_version_is_sent_as_decimal_digits_in_hex);
	RUN(test_a_pending_write_is_acknowledged);
	RUN(test_a_long_request_is_forwarded_whole);
	RUN(test_a_long_request_to_an_offline_device_is_unreachable);
	RUN(test_a_long_pairing_write_of_an_unknown_action_is_refused);
	RUN(test_an_unpair_waits_for_its_forget);
	RUN(test_a_forgotten_device_acknowledges_its_unpair);
	RUN(test_a_forgotten_device_is_told_unpaired_before_the_acknowledgment);
	RUN(test_a_failed_forget_answers_its_unpair_with_a_resource_error);
	RUN(test_a_busy_forget_answers_its_unpair_with_busy);
	RUN(test_an_unpair_of_an_empty_number_is_an_unknown_device);
	RUN(test_a_forget_with_no_unpair_waiting_says_nothing);
	RUN(test_malformed_reports_give_nothing);
	RUN(test_a_sent_request_stops_waiting);
	RUN(test_an_unreachable_device_is_answered_at_once);
	RUN(test_a_result_with_nothing_waiting_says_nothing);
	RUN(test_a_request_its_device_left_unanswered_gets_a_resource_error);
	RUN(test_a_request_with_the_dongles_software_id_is_refused);
	RUN(test_a_request_with_software_id_zero_is_refused);
	RUN(test_an_offline_device_keeps_its_error_for_software_id_zero);
	RUN(test_an_offline_device_keeps_its_error_for_the_dongles_software_id);
	RUN(test_a_discovery_start_waits_for_the_loop);
	RUN(test_an_opened_discovery_is_acknowledged_then_told);
	RUN(test_a_discovery_the_loop_could_not_open_is_a_resource_error);
	RUN(test_a_cancelled_discovery_is_told_stopped);
	RUN(test_a_found_device_is_told_by_address_then_name);
	RUN(test_a_device_that_types_its_passkey_is_told_so);
	RUN(test_a_device_found_while_not_discovering_is_not_told);
	RUN(test_only_the_first_device_found_is_told);
	RUN(test_a_discovery_that_ran_out_is_told_stopped_by_timeout);
	RUN(test_a_discovery_ending_after_a_find_says_nothing);
	RUN(test_pairing_a_listed_find_stops_discovery_then_opens_and_ends_pairing);
	RUN(test_a_pair_of_another_address_is_an_invalid_value);
	RUN(test_a_pair_with_nothing_found_is_an_invalid_value);
	RUN(test_a_found_number_is_told_connected_only_after_its_pairing_ends);
	RUN(test_a_cancelled_discovery_releases_the_found_number);
	RUN(test_a_found_device_the_host_never_pairs_is_shown_after_the_window);
	RUN(test_a_find_without_a_number_waits_for_its_own_window);
	RUN(test_a_found_device_has_no_records_until_paired);
	RUN(test_a_found_device_is_unknown_to_requests_until_paired);
	RUN(test_a_found_devices_messages_are_dropped_until_paired);
	RUN(test_a_found_device_is_left_out_of_the_listing_and_the_count);
	RUN(test_a_found_device_listed_before_pairing_is_told_once_paired);
	RUN(test_pairing_a_find_not_yet_listed_waits_for_the_loop);
	RUN(test_a_pairing_the_loop_started_stops_discovery_then_opens_the_lock);
	RUN(test_a_pairing_the_loop_could_not_start_is_a_resource_error);
	RUN(test_a_passkey_is_told_as_six_digits);
	RUN(test_a_passkey_while_not_pairing_is_not_told);
	RUN(test_a_paired_device_ends_the_pairing_with_its_number);
	RUN(test_a_failed_pairing_is_told_failed);
	RUN(test_a_cancelled_pairing_is_told_closed);
	RUN(test_a_second_forward_while_one_waits_is_busy);
	RUN(test_a_second_unpair_while_one_waits_is_busy);
	RUN(test_a_second_pairing_action_while_one_waits_is_busy);
	return TEST_EXIT();
}
