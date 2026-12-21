#include "test.h"
#include "reports.h"

static struct reports r;
static struct report held;

static void hold_bit(uint8_t usage, bool down)
{
	if (down) {
		held.keyboard[usage / 8] |= 1u << (usage % 8);
	} else {
		held.keyboard[usage / 8] &= ~(1u << (usage % 8));
	}
}

static unsigned set_key(uint8_t usage, bool down)
{
	hold_bit(usage, down);
	return reports_update(&r, 0, &held, REPORT_UNSTAMPED);
}

static unsigned press(uint8_t usage)
{
	return set_key(usage, true);
}

static unsigned release(uint8_t usage)
{
	return set_key(usage, false);
}

static unsigned send_key(uint8_t code)
{
	held = (struct report){.tag = REPORT_KEYBOARD};
	if (code == 0) {
		return reports_update(&r, 0, &held, REPORT_UNSTAMPED);
	}
	return press(code);
}

static void drain(void)
{
	struct report_entry out;

	for (int iface = 0; iface < REPORT_IFACES; iface++) {
		while (reports_peek(&r, iface, &out)) {
			reports_pop(&r, iface);
		}
	}
}

static void before(void)
{
	held = (struct report){.tag = REPORT_KEYBOARD};
	reports_init(&r);
	reports_set_live(&r, true);
	drain();
}

static void test_repeated_report_is_queued_once(void)
{
	struct report_entry out;

	before();
	CHECK(send_key(0x09));
	CHECK(!send_key(0x09));
	CHECK(!send_key(0x09));
	CHECK(reports_peek(&r, REPORT_IFACE_KEYBOARD, &out));
	reports_pop(&r, REPORT_IFACE_KEYBOARD);
	CHECK(!reports_peek(&r, REPORT_IFACE_KEYBOARD, &out));
}

static void test_quick_tap_keeps_press_and_release_in_order(void)
{
	struct report_entry out;

	before();
	send_key(0x09);
	send_key(0x00);
	CHECK(reports_peek(&r, REPORT_IFACE_KEYBOARD, &out));
	CHECK_EQ(out.report.kind, REPORT_USB_BOOT);
	CHECK_EQ(out.report.boot[2], 0x09);
	reports_pop(&r, REPORT_IFACE_KEYBOARD);
	CHECK(reports_peek(&r, REPORT_IFACE_KEYBOARD, &out));
	CHECK_EQ(out.report.boot[2], 0x00);
}

/* Linux maps 0x2a2 to All Applications and 0x2c7-0x2cc to the keyboard input assist keys. */
static void test_media_report_carries_its_usage(void)
{
	static const uint16_t usages[] = {0x00e9, 0x2a2, 0x2c7, 0x2cc};
	struct report_entry out;

	for (size_t i = 0; i < sizeof(usages) / sizeof(usages[0]); i++) {
		struct report consumer = {.tag = REPORT_CONSUMER, .consumer = usages[i]};

		before();
		reports_update(&r, 0, &consumer, REPORT_UNSTAMPED);
		CHECK(reports_peek(&r, REPORT_IFACE_EXTRA, &out));
		CHECK_EQ(out.report.kind, REPORT_USB_CONSUMER);
		CHECK_EQ(out.report.usage, usages[i]);
	}
}

static struct report usage_report(report_Tag kind, uint16_t usage)
{
	return kind == REPORT_CONSUMER ? (struct report){.tag = kind, .consumer = usage}
				       : (struct report){.tag = kind, .system = usage};
}

static void test_a_usage_outside_the_descriptor_is_sent_as_released(void)
{
	static const struct {
		report_Tag kind;
		uint16_t declared, outside;
	} cases[] = {
		{REPORT_CONSUMER, REPORT_CONSUMER_MAX, REPORT_CONSUMER_MAX + 1},
		{REPORT_SYSTEM, REPORT_SYSTEM_MIN, REPORT_SYSTEM_MIN - 1},
		{REPORT_SYSTEM, REPORT_SYSTEM_MAX, REPORT_SYSTEM_MAX + 1},
	};
	struct report_entry out;

	for (size_t i = 0; i < sizeof(cases) / sizeof(cases[0]); i++) {
		struct report declared = usage_report(cases[i].kind, cases[i].declared);
		struct report outside = usage_report(cases[i].kind, cases[i].outside);

		before();
		CHECK(!reports_update(&r, 0, &outside, REPORT_UNSTAMPED));
		CHECK(!reports_any_held(&r));
		CHECK(reports_update(&r, 0, &declared, REPORT_UNSTAMPED));
		CHECK(reports_peek(&r, REPORT_IFACE_EXTRA, &out));
		CHECK_EQ(out.report.usage, cases[i].declared);
		reports_pop(&r, REPORT_IFACE_EXTRA);
		CHECK(reports_update(&r, 0, &outside, REPORT_UNSTAMPED));
		CHECK(reports_peek(&r, REPORT_IFACE_EXTRA, &out));
		CHECK_EQ(out.report.usage, 0);
	}
}

static void test_while_not_live_only_the_current_state_survives(void)
{
	struct report_entry out;
	int keyboards = 0;

	before();
	reports_set_live(&r, false);
	send_key(0x09);
	send_key(0x0a);
	CHECK(!reports_peek(&r, REPORT_IFACE_KEYBOARD, &out));
	CHECK(!reports_peek(&r, REPORT_IFACE_EXTRA, &out));
	reports_set_live(&r, true);
	while (reports_peek(&r, REPORT_IFACE_KEYBOARD, &out)) {
		keyboards++;
		CHECK_EQ(out.report.kind, REPORT_USB_BOOT);
		CHECK_EQ(out.report.boot[2], 0x0a);
		reports_pop(&r, REPORT_IFACE_KEYBOARD);
	}
	CHECK_EQ(keyboards, 1);
}

static void test_release_all_lets_go_of_a_held_key(void)
{
	struct report_entry out;

	before();
	send_key(0x09);
	drain();
	reports_release_all(&r);
	CHECK(reports_peek(&r, REPORT_IFACE_KEYBOARD, &out));
	CHECK_EQ(out.report.kind, REPORT_USB_BOOT);
	CHECK_EQ(out.report.boot[2], 0x00);
}

static void test_release_all_lets_go_of_held_media_and_system_keys(void)
{
	struct report consumer = {.tag = REPORT_CONSUMER, .consumer = 0x00e9};
	struct report system = {.tag = REPORT_SYSTEM, .system = 0x0081};
	struct report_entry out;

	before();
	reports_update(&r, 0, &consumer, REPORT_UNSTAMPED);
	reports_update(&r, 0, &system, REPORT_UNSTAMPED);
	drain();
	reports_release_all(&r);
	CHECK(reports_peek(&r, REPORT_IFACE_EXTRA, &out));
	CHECK_EQ(out.report.kind, REPORT_USB_CONSUMER);
	CHECK_EQ(out.report.usage, 0);
	reports_pop(&r, REPORT_IFACE_EXTRA);
	CHECK(reports_peek(&r, REPORT_IFACE_EXTRA, &out));
	CHECK_EQ(out.report.kind, REPORT_USB_SYSTEM);
	CHECK_EQ(out.report.usage, 0);
	reports_pop(&r, REPORT_IFACE_EXTRA);
	CHECK(!reports_peek(&r, REPORT_IFACE_EXTRA, &out));
}

static void test_overflow_merges_the_oldest_change(void)
{
	struct report_entry out;

	before();
	for (int i = 0; i <= REPORTS_QUEUE_LEN; i++) {
		send_key((uint8_t)(REPORT_KEY_FIRST + i));
	}
	CHECK_EQ(r.merges, 1);
	CHECK(reports_peek(&r, REPORT_IFACE_KEYBOARD, &out));
	CHECK_EQ(out.report.boot[2], REPORT_KEY_FIRST + 1);
}

static void test_consumer_report_does_not_hold_up_the_keyboard(void)
{
	struct report consumer = {.tag = REPORT_CONSUMER, .consumer = 0x00e9};
	struct report_entry out;

	before();
	reports_update(&r, 0, &consumer, REPORT_UNSTAMPED);
	send_key(0x09);
	CHECK(reports_peek(&r, REPORT_IFACE_KEYBOARD, &out));
	CHECK_EQ(out.report.kind, REPORT_USB_BOOT);
	CHECK_EQ(out.report.boot[2], 0x09);
	CHECK(reports_peek(&r, REPORT_IFACE_EXTRA, &out));
	CHECK_EQ(out.report.kind, REPORT_USB_CONSUMER);
	CHECK_EQ(out.report.usage, 0x00e9);
}

static void test_going_live_queues_each_kind_on_its_interface(void)
{
	struct report consumer = {.tag = REPORT_CONSUMER, .consumer = 0x00e9};
	struct report system = {.tag = REPORT_SYSTEM, .system = 0x0081};
	struct report_entry out;

	before();
	reports_set_live(&r, false);
	send_key(0x09);
	reports_update(&r, 0, &consumer, REPORT_UNSTAMPED);
	reports_update(&r, 0, &system, REPORT_UNSTAMPED);
	reports_set_live(&r, true);
	CHECK(reports_peek(&r, REPORT_IFACE_KEYBOARD, &out));
	CHECK_EQ(out.report.kind, REPORT_USB_BOOT);
	CHECK_EQ(out.report.boot[2], 0x09);
	reports_pop(&r, REPORT_IFACE_KEYBOARD);
	CHECK(!reports_peek(&r, REPORT_IFACE_KEYBOARD, &out));
	CHECK(reports_peek(&r, REPORT_IFACE_EXTRA, &out));
	CHECK_EQ(out.report.kind, REPORT_USB_CONSUMER);
	CHECK_EQ(out.report.usage, 0x00e9);
	reports_pop(&r, REPORT_IFACE_EXTRA);
	CHECK(reports_peek(&r, REPORT_IFACE_EXTRA, &out));
	CHECK_EQ(out.report.kind, REPORT_USB_SYSTEM);
	CHECK_EQ(out.report.usage, 0x0081);
	reports_pop(&r, REPORT_IFACE_EXTRA);
	CHECK(reports_peek(&r, REPORT_IFACE_EXTRA, &out));
	CHECK_EQ(out.report.kind, REPORT_USB_NKRO);
	reports_pop(&r, REPORT_IFACE_EXTRA);
	CHECK(!reports_peek(&r, REPORT_IFACE_EXTRA, &out));
}

static void test_a_key_modifier_or_media_usage_counts_as_held(void)
{
	static const uint8_t no_keys[REPORT_KEY_SLOTS];
	struct report shift = reports_held_keys(0x02, no_keys);
	struct report volume = {.tag = REPORT_CONSUMER, .consumer = 0xe9};

	before();
	CHECK(!reports_any_held(&r));
	send_key(0x04);
	CHECK(reports_any_held(&r));
	send_key(0);
	CHECK(!reports_any_held(&r));
	reports_update(&r, 0, &shift, REPORT_UNSTAMPED);
	CHECK(reports_any_held(&r));
	reports_release_all(&r);
	reports_update(&r, 0, &volume, REPORT_UNSTAMPED);
	CHECK(reports_any_held(&r));
	reports_release_all(&r);
	CHECK(!reports_any_held(&r));
}

static struct report mouse_report(uint16_t buttons, int16_t x, int16_t y)
{
	return (struct report){.tag = REPORT_MOUSE, .mouse = {.buttons = buttons, .x = x, .y = y}};
}

static bool move(uint16_t buttons, int16_t x, int16_t y)
{
	struct report next = mouse_report(buttons, x, y);

	return reports_update(&r, 0, &next, REPORT_UNSTAMPED);
}

static unsigned mouse_from(uint8_t slot, uint16_t buttons, int16_t x)
{
	struct report next = mouse_report(buttons, x, 0);

	return reports_update(&r, slot, &next, REPORT_UNSTAMPED);
}

static int mouse_queued(void)
{
	return r.queues[REPORT_IFACE_MOUSE].count;
}

static void test_mouse_reports_go_to_their_own_interface(void)
{
	struct report_entry out;

	before();
	CHECK(move(0, 3, -2));
	CHECK(!reports_peek(&r, REPORT_IFACE_KEYBOARD, &out));
	CHECK(!reports_peek(&r, REPORT_IFACE_EXTRA, &out));
	CHECK(reports_peek(&r, REPORT_IFACE_MOUSE, &out));
	CHECK_EQ(out.report.kind, REPORT_USB_MOUSE);
	CHECK_EQ(out.report.mouse.x, 3);
	CHECK_EQ(out.report.mouse.y, -2);
}

static void test_a_mouse_report_without_motion_or_button_change_is_dropped(void)
{
	before();
	CHECK(!move(0, 0, 0));
	CHECK_EQ(mouse_queued(), 0);
	CHECK(move(1, 0, 0));
	CHECK(!move(1, 0, 0));
	CHECK_EQ(mouse_queued(), 1);
}

static void test_queued_motion_with_the_same_buttons_adds_up(void)
{
	struct report_entry out;

	before();
	move(0, 3, 1);
	move(0, 4, -5);
	CHECK_EQ(mouse_queued(), 1);
	CHECK(reports_peek(&r, REPORT_IFACE_MOUSE, &out));
	CHECK_EQ(out.report.mouse.x, 7);
	CHECK_EQ(out.report.mouse.y, -4);
}

static void test_a_click_is_never_merged_away(void)
{
	struct report_entry out;

	before();
	move(0, 1, 0);
	move(1, 0, 0);
	move(0, 0, 0);
	move(0, 2, 0);
	CHECK_EQ(mouse_queued(), 3);
	reports_peek(&r, REPORT_IFACE_MOUSE, &out);
	CHECK_EQ(out.report.mouse.buttons, 0);
	reports_pop(&r, REPORT_IFACE_MOUSE);
	reports_peek(&r, REPORT_IFACE_MOUSE, &out);
	CHECK_EQ(out.report.mouse.buttons, 1);
	reports_pop(&r, REPORT_IFACE_MOUSE);
	reports_peek(&r, REPORT_IFACE_MOUSE, &out);
	CHECK_EQ(out.report.mouse.buttons, 0);
	CHECK_EQ(out.report.mouse.x, 2);
}

static void test_merged_motion_saturates(void)
{
	struct report next = {.tag = REPORT_MOUSE, .mouse = {.x = 30000, .wheel = 100}};
	struct report_entry out;

	before();
	reports_update(&r, 0, &next, REPORT_UNSTAMPED);
	reports_update(&r, 0, &next, REPORT_UNSTAMPED);
	reports_peek(&r, REPORT_IFACE_MOUSE, &out);
	CHECK_EQ(out.report.mouse.x, 32767);
	CHECK_EQ(out.report.mouse.wheel, 127);
}

static void test_going_live_sends_the_buttons_without_motion(void)
{
	struct report_entry out;

	before();
	reports_set_live(&r, false);
	move(2, 50, 50);
	reports_set_live(&r, true);
	CHECK(reports_peek(&r, REPORT_IFACE_MOUSE, &out));
	CHECK_EQ(out.report.mouse.buttons, 2);
	CHECK_EQ(out.report.mouse.x, 0);
	CHECK_EQ(out.report.mouse.y, 0);
}

static void test_release_all_lets_go_of_a_held_mouse_button(void)
{
	struct report_entry out;

	before();
	move(1, 0, 0);
	CHECK(reports_any_held(&r));
	drain();
	reports_release_all(&r);
	CHECK(!reports_any_held(&r));
	CHECK(reports_peek(&r, REPORT_IFACE_MOUSE, &out));
	CHECK_EQ(out.report.mouse.buttons, 0);
}

static void test_releasing_a_keyboard_keeps_a_mouse_button_held(void)
{
	struct report consumer = {.tag = REPORT_CONSUMER, .consumer = 0x00e9};
	struct report system = {.tag = REPORT_SYSTEM, .system = 0x0081};
	struct report_entry out;

	before();
	send_key(0x09);
	reports_update(&r, 0, &consumer, REPORT_UNSTAMPED);
	reports_update(&r, 0, &system, REPORT_UNSTAMPED);
	mouse_from(1, 1, 0);
	drain();
	CHECK_EQ(reports_release_device(&r, 0),
		 1u << REPORT_IFACE_KEYBOARD | 1u << REPORT_IFACE_EXTRA);
	CHECK(reports_peek(&r, REPORT_IFACE_KEYBOARD, &out));
	CHECK_EQ(out.report.boot[2], 0x00);
	CHECK(reports_peek(&r, REPORT_IFACE_EXTRA, &out));
	CHECK_EQ(out.report.kind, REPORT_USB_CONSUMER);
	CHECK_EQ(out.report.usage, 0);
	reports_pop(&r, REPORT_IFACE_EXTRA);
	CHECK(reports_peek(&r, REPORT_IFACE_EXTRA, &out));
	CHECK_EQ(out.report.kind, REPORT_USB_SYSTEM);
	CHECK_EQ(out.report.usage, 0);
	CHECK(!reports_peek(&r, REPORT_IFACE_MOUSE, &out));
	CHECK(reports_any_held(&r));
}

static void test_releasing_a_slots_keys_keeps_its_button_held(void)
{
	struct report consumer = {.tag = REPORT_CONSUMER, .consumer = 0x00e9};
	struct report_entry out;

	before();
	send_key(0x09);
	reports_update(&r, 0, &consumer, REPORT_UNSTAMPED);
	mouse_from(0, 1, 0);
	drain();
	CHECK_EQ(reports_release_device_keys(&r, 0),
		 1u << REPORT_IFACE_KEYBOARD | 1u << REPORT_IFACE_EXTRA);
	CHECK(reports_peek(&r, REPORT_IFACE_KEYBOARD, &out));
	CHECK_EQ(out.report.boot[2], 0x00);
	CHECK(reports_peek(&r, REPORT_IFACE_EXTRA, &out));
	CHECK_EQ(out.report.usage, 0);
	CHECK(!reports_peek(&r, REPORT_IFACE_MOUSE, &out));
	drain();
	CHECK_EQ(reports_release_device(&r, 0), 1u << REPORT_IFACE_MOUSE);
}

static void test_releasing_a_mouse_keeps_a_key_held(void)
{
	struct report consumer = {.tag = REPORT_CONSUMER, .consumer = 0x00e9};
	struct report_entry out;

	before();
	send_key(0x09);
	reports_update(&r, 0, &consumer, REPORT_UNSTAMPED);
	mouse_from(1, 1, 0);
	drain();
	CHECK_EQ(reports_release_device(&r, 1), 1u << REPORT_IFACE_MOUSE);
	CHECK(reports_peek(&r, REPORT_IFACE_MOUSE, &out));
	CHECK_EQ(out.report.mouse.buttons, 0);
	CHECK(!reports_peek(&r, REPORT_IFACE_KEYBOARD, &out));
	CHECK(!reports_peek(&r, REPORT_IFACE_EXTRA, &out));
	CHECK(reports_any_held(&r));
}

static void test_releasing_a_mouse_lets_go_of_the_consumer_usage_it_holds(void)
{
	struct report consumer = {.tag = REPORT_CONSUMER, .consumer = 0x00e9};
	struct report_entry out;

	before();
	reports_update(&r, 0, &consumer, REPORT_UNSTAMPED);
	move(1, 0, 0);
	drain();
	CHECK_EQ(reports_release_device(&r, 0),
		 1u << REPORT_IFACE_MOUSE | 1u << REPORT_IFACE_EXTRA);
	CHECK(reports_peek(&r, REPORT_IFACE_EXTRA, &out));
	CHECK_EQ(out.report.kind, REPORT_USB_CONSUMER);
	CHECK_EQ(out.report.usage, 0);
	CHECK(!reports_any_held(&r));
}

static void test_a_mouse_report_encodes_in_report_protocol(void)
{
	const struct report_usb r = {
		.kind = REPORT_USB_MOUSE,
		.mouse = {.buttons = 0x0102, .x = -300, .y = 2, .wheel = -1, .pan = 1},
	};
	uint8_t out[REPORT_USB_MAX_LEN];
	const uint8_t want[REPORT_MOUSE_LEN] = {0x02, 0x01, 0xd4, 0xfe, 0x02, 0x00, 0xff, 0x01};

	CHECK_EQ(reports_encode(&r, false, out), REPORT_MOUSE_LEN);
	CHECK_MEM(out, want, REPORT_MOUSE_LEN);
}

static void test_a_mouse_report_stays_within_the_range_the_pc_is_told(void)
{
	const struct report_usb r = {
		.kind = REPORT_USB_MOUSE,
		.mouse = {.x = INT16_MIN, .y = INT16_MIN, .wheel = INT8_MIN, .pan = INT8_MIN},
	};
	uint8_t out[REPORT_USB_MAX_LEN];
	const uint8_t want[REPORT_MOUSE_LEN] = {0, 0, 0x01, 0x80, 0x01, 0x80, 0x81, 0x81};

	CHECK_EQ(reports_encode(&r, false, out), REPORT_MOUSE_LEN);
	CHECK_MEM(out, want, REPORT_MOUSE_LEN);
}

static void test_a_mouse_report_encodes_in_boot_protocol(void)
{
	const struct report_usb r = {
		.kind = REPORT_USB_MOUSE,
		.mouse = {.buttons = 0x0102, .x = -300, .y = 200, .wheel = -1},
	};
	uint8_t out[REPORT_USB_MAX_LEN];
	const uint8_t want[REPORT_MOUSE_BOOT_LEN] = {0x02, 0x81, 0x7f};

	CHECK_EQ(reports_encode(&r, true, out), REPORT_MOUSE_BOOT_LEN);
	CHECK_MEM(out, want, REPORT_MOUSE_BOOT_LEN);
}

static void test_a_boot_keyboard_report_encodes_as_its_eight_bytes(void)
{
	const struct report_usb r = {.kind = REPORT_USB_BOOT, .boot = {0x02, 0, 0x04, 0x05}};
	const uint8_t want[REPORT_KEYBOARD_LEN] = {0x02, 0, 0x04, 0x05};
	uint8_t out[REPORT_USB_MAX_LEN];

	CHECK_EQ(reports_encode(&r, false, out), REPORT_KEYBOARD_LEN);
	CHECK_MEM(out, want, REPORT_KEYBOARD_LEN);
}

static void test_an_nkro_report_encodes_behind_its_report_id(void)
{
	struct report_usb r = {.kind = REPORT_USB_NKRO};
	uint8_t out[REPORT_USB_MAX_LEN];

	r.nkro[0] = 0x10;
	r.nkro[REPORT_NKRO_LEN - 1] = 0x80;
	CHECK_EQ(reports_encode(&r, false, out), REPORT_EXTRA_LEN);
	CHECK_EQ(out[0], 3);
	CHECK_MEM(&out[1], r.nkro, REPORT_NKRO_LEN);
}

static void test_consumer_and_system_reports_encode_as_id_and_usage(void)
{
	const struct report_usb consumer = {.kind = REPORT_USB_CONSUMER, .usage = 0x01e9};
	const struct report_usb system = {.kind = REPORT_USB_SYSTEM, .usage = 0x0082};
	const uint8_t want_consumer[] = {1, 0xe9, 0x01};
	const uint8_t want_system[] = {2, 0x82, 0x00};
	uint8_t out[REPORT_USB_MAX_LEN];

	CHECK_EQ(reports_encode(&consumer, false, out), sizeof(want_consumer));
	CHECK_MEM(out, want_consumer, sizeof(want_consumer));
	CHECK_EQ(reports_encode(&system, false, out), sizeof(want_system));
	CHECK_MEM(out, want_system, sizeof(want_system));
}

static void move_mouse(uint16_t buttons, uint8_t slot, uint32_t received_us)
{
	struct report next = mouse_report(buttons, 1, 0);
	struct report_stamp stamp = {.slot = slot, .received_us = received_us};

	reports_update(&r, slot, &next, stamp);
}

static void deliver(enum report_iface iface, uint32_t now_us)
{
	struct report_entry out;

	while (reports_peek(&r, iface, &out)) {
		reports_pop(&r, iface);
		reports_delivered(&r, &out, now_us);
	}
}

static void test_a_delivered_report_counts_its_delay_toward_its_slot(void)
{
	before();
	move_mouse(0, 1, 1000);
	deliver(REPORT_IFACE_MOUSE, 2000);
	move_mouse(1, 1, 5000);
	deliver(REPORT_IFACE_MOUSE, 8000);
	CHECK_EQ(r.latency[1].count, 2);
	CHECK_EQ(reports_latency_average_us(&r.latency[1]), 2000);
	CHECK_EQ(r.latency[1].max_us, 3000);
	CHECK_EQ(r.latency[0].count, 0);
}

static void test_no_latency_reads_as_unknown(void)
{
	before();
	CHECK_EQ(reports_latency_average_us(&r.latency[0]), UINT32_MAX);
}

static void test_merged_motion_keeps_the_oldest_receipt(void)
{
	before();
	move_mouse(0, 1, 1000);
	move_mouse(0, 1, 2500);
	deliver(REPORT_IFACE_MOUSE, 4000);
	CHECK_EQ(r.latency[1].count, 1);
	CHECK_EQ(r.latency[1].max_us, 3000);
}

static void test_a_release_the_dongle_makes_up_is_not_timed(void)
{
	before();
	move_mouse(1, 1, 1000);
	deliver(REPORT_IFACE_MOUSE, 2000);
	reports_release_all(&r);
	deliver(REPORT_IFACE_MOUSE, 9000);
	CHECK_EQ(r.latency[1].count, 1);
	CHECK_EQ(r.latency[1].max_us, 1000);
}

static void test_the_state_resent_on_going_live_is_not_timed(void)
{
	before();
	move_mouse(1, 1, 1000);
	reports_set_live(&r, false);
	reports_set_live(&r, true);
	deliver(REPORT_IFACE_MOUSE, 9000);
	CHECK_EQ(r.latency[1].count, 0);
}

static void test_a_delay_across_the_clock_wrapping_counts_its_length(void)
{
	before();
	move_mouse(0, 0, UINT32_MAX - 99);
	deliver(REPORT_IFACE_MOUSE, 400);
	CHECK_EQ(r.latency[0].max_us, 500);
}

static void test_taking_a_slots_longest_delay_starts_it_over(void)
{
	before();
	move_mouse(0, 1, 1000);
	deliver(REPORT_IFACE_MOUSE, 4000);
	move_mouse(1, 1, 5000);
	deliver(REPORT_IFACE_MOUSE, 6000);
	CHECK_EQ(reports_take_latency_max_us(&r, 1), 3000);
	CHECK_EQ(reports_take_latency_max_us(&r, 1), 0);
	move_mouse(0, 1, 7000);
	deliver(REPORT_IFACE_MOUSE, 8000);
	CHECK_EQ(reports_take_latency_max_us(&r, 1), 1000);
	CHECK_EQ(reports_take_latency_max_us(&r, 0), 0);
	CHECK_EQ(r.latency[1].max_us, 3000);
}

static void test_a_wheel_in_notches_is_multiplied_for_a_high_resolution_host(void)
{
	int carry = 0;

	CHECK_EQ(reports_scale_wheel(&carry, 2, 1, 8), 16);
	CHECK_EQ(reports_scale_wheel(&carry, -1, 1, 8), -8);
	CHECK_EQ(carry, 0);
}

static void test_a_finer_wheel_carries_what_does_not_make_a_whole_step(void)
{
	int carry = 0;

	CHECK_EQ(reports_scale_wheel(&carry, 1, 15, 8), 0);
	CHECK_EQ(reports_scale_wheel(&carry, 1, 15, 8), 1);
	CHECK_EQ(reports_scale_wheel(&carry, 13, 15, 8), 7);
	CHECK_EQ(carry, 0);
	CHECK_EQ(reports_scale_wheel(&carry, -15, 15, 8), -8);
}

static void test_equal_resolutions_pass_the_wheel_through(void)
{
	int carry = 0;

	CHECK_EQ(reports_scale_wheel(&carry, 5, 8, 8), 5);
	CHECK_EQ(reports_scale_wheel(&carry, -3, 1, 1), -3);
}

static void test_a_wheel_turned_past_what_a_report_holds_stops_at_its_limit(void)
{
	int carry = 0;

	CHECK_EQ(reports_scale_wheel(&carry, 100, 1, 8), 127);
	CHECK_EQ(reports_scale_wheel(&carry, -100, 1, 8), -127);
	CHECK_EQ(carry, 0);
}

static const uint8_t asdfjkl[] = {0x04, 0x16, 0x07, 0x09, 0x0d, 0x0e, 0x0f};

static bool nkro_has(const struct report_usb *u, uint8_t usage)
{
	return u->nkro[usage / 8] & (1u << (usage % 8));
}

static bool last_on(enum report_iface iface, struct report_usb *out)
{
	struct report_entry e;
	bool any = false;

	while (reports_peek(&r, iface, &e)) {
		*out = e.report;
		any = true;
		reports_pop(&r, iface);
	}
	return any;
}

static void press_asdfjkl(void)
{
	for (size_t i = 0; i < sizeof(asdfjkl); i++) {
		press(asdfjkl[i]);
	}
}

static void test_a_seventh_key_goes_to_the_nkro_report(void)
{
	static const uint8_t six[REPORT_KEYBOARD_LEN] = {0, 0, 0x04, 0x16, 0x07, 0x09, 0x0d, 0x0e};
	struct report_usb u;

	before();
	for (size_t i = 0; i < 6; i++) {
		press(asdfjkl[i]);
	}
	CHECK(last_on(REPORT_IFACE_KEYBOARD, &u));
	CHECK_MEM(u.boot, six, sizeof(six));
	CHECK(!last_on(REPORT_IFACE_EXTRA, &u));
	CHECK_EQ(press(0x0f), 1u << REPORT_IFACE_EXTRA);
	CHECK(!last_on(REPORT_IFACE_KEYBOARD, &u));
	CHECK(last_on(REPORT_IFACE_EXTRA, &u));
	CHECK_EQ(u.kind, REPORT_USB_NKRO);
	CHECK(nkro_has(&u, 0x0f));
	CHECK(!nkro_has(&u, 0x04));
}

static void test_a_freed_slot_waits_for_a_new_key(void)
{
	static const uint8_t hole[REPORT_KEYBOARD_LEN] = {0, 0, 0x04, 0, 0x07, 0x09, 0x0d, 0x0e};
	struct report_usb u;

	before();
	press_asdfjkl();
	drain();
	CHECK_EQ(release(0x16), 1u << REPORT_IFACE_KEYBOARD);
	CHECK(last_on(REPORT_IFACE_KEYBOARD, &u));
	CHECK_MEM(u.boot, hole, sizeof(hole));
	CHECK(!last_on(REPORT_IFACE_EXTRA, &u));
	CHECK_EQ(press(0x05), 1u << REPORT_IFACE_KEYBOARD);
	CHECK(last_on(REPORT_IFACE_KEYBOARD, &u));
	CHECK_EQ(u.boot[3], 0x05);
}

static void test_keys_pressed_together_fill_slots_in_usage_order(void)
{
	static const uint8_t six[REPORT_KEYBOARD_LEN] = {0, 0, 0x04, 0x07, 0x09, 0x0d, 0x0e, 0x0f};
	struct report_usb u;

	before();
	for (size_t i = 0; i < sizeof(asdfjkl); i++) {
		hold_bit(asdfjkl[i], true);
	}
	CHECK_EQ(reports_update(&r, 0, &held, REPORT_UNSTAMPED),
		 (1u << REPORT_IFACE_KEYBOARD) | (1u << REPORT_IFACE_EXTRA));
	CHECK(last_on(REPORT_IFACE_KEYBOARD, &u));
	CHECK_MEM(u.boot, six, sizeof(six));
	CHECK(last_on(REPORT_IFACE_EXTRA, &u));
	CHECK(nkro_has(&u, 0x16));
	CHECK(!nkro_has(&u, 0x0f));
}

static void test_modifiers_go_to_the_boot_report_only(void)
{
	struct report_usb u;

	before();
	press(0xe1);
	press(0x04);
	CHECK(last_on(REPORT_IFACE_KEYBOARD, &u));
	CHECK_EQ(u.boot[0], 0x02);
	CHECK_EQ(u.boot[2], 0x04);
	CHECK_EQ(u.boot[3], 0);
	CHECK(!last_on(REPORT_IFACE_EXTRA, &u));
}

static void test_a_reserved_key_takes_only_a_boot_slot(void)
{
	struct report_usb u;

	before();
	CHECK_EQ(press(0xe8), 1u << REPORT_IFACE_KEYBOARD);
	CHECK(last_on(REPORT_IFACE_KEYBOARD, &u));
	CHECK_EQ(u.boot[2], 0xe8);
	for (size_t i = 0; i < 5; i++) {
		press(asdfjkl[i]);
	}
	drain();
	CHECK_EQ(press(0xe9), 0);
	CHECK(!last_on(REPORT_IFACE_EXTRA, &u));
}

static void test_release_all_empties_both_reports(void)
{
	static const uint8_t no_boot[REPORT_KEYBOARD_LEN];
	static const uint8_t no_nkro[REPORT_NKRO_LEN];
	struct report_usb u;

	before();
	press_asdfjkl();
	drain();
	reports_release_all(&r);
	CHECK(last_on(REPORT_IFACE_KEYBOARD, &u));
	CHECK_MEM(u.boot, no_boot, sizeof(no_boot));
	CHECK(last_on(REPORT_IFACE_EXTRA, &u));
	CHECK_EQ(u.kind, REPORT_USB_NKRO);
	CHECK_MEM(u.nkro, no_nkro, sizeof(no_nkro));
}

static void test_going_live_resends_both_reports(void)
{
	struct report_usb u;

	before();
	press_asdfjkl();
	reports_set_live(&r, false);
	reports_set_live(&r, true);
	CHECK(last_on(REPORT_IFACE_KEYBOARD, &u));
	CHECK_EQ(u.boot[2], 0x04);
	CHECK(last_on(REPORT_IFACE_EXTRA, &u));
	CHECK_EQ(u.kind, REPORT_USB_NKRO);
	CHECK(nkro_has(&u, 0x0f));
}

static void test_boot_slots_become_held_keys(void)
{
	static const uint8_t slots[REPORT_KEY_SLOTS] = {0x04, 0x01, 0x00, 0x16, 0, 0};
	struct report k = reports_held_keys(0x02, slots);

	CHECK_EQ(k.tag, REPORT_KEYBOARD);
	CHECK(reports_key_held(&k, 0xe1));
	CHECK(!reports_key_held(&k, 0xe0));
	CHECK(reports_key_held(&k, 0x04));
	CHECK(reports_key_held(&k, 0x16));
	CHECK(!reports_key_held(&k, 0x01));
	CHECK(!reports_key_held(&k, 0x00));
}

static void test_buttons_held_when_a_mouse_connects_are_muted_until_released(void)
{
	bool muted = true;
	struct report r = {.tag = REPORT_MOUSE, .mouse = {.buttons = 0x03, .x = 5}};

	reports_mute_buttons(&muted, &r);
	CHECK_EQ(r.mouse.buttons, 0);
	CHECK_EQ(r.mouse.x, 5);
	CHECK(muted);
	r.mouse.buttons = 0;
	reports_mute_buttons(&muted, &r);
	CHECK(!muted);
	r.mouse.buttons = 0x02;
	reports_mute_buttons(&muted, &r);
	CHECK_EQ(r.mouse.buttons, 0x02);
}

static void a_press_is_any_held_input_or_movement(void)
{
	struct report r[2] = {{.tag = REPORT_KEYBOARD}, {.tag = REPORT_CONSUMER}};

	CHECK(!reports_pressed(r, 2));
	r[1].consumer = 0xe9;
	CHECK(reports_pressed(r, 2));
	r[1].consumer = 0;
	r[0].keyboard[0] = 0x04;
	CHECK(reports_pressed(r, 2));

	struct report m = {.tag = REPORT_MOUSE};

	CHECK(!reports_pressed(&m, 1));
	m.mouse.y = -1;
	CHECK(reports_pressed(&m, 1));
	m.mouse = (struct report_mouse){.buttons = 1};
	CHECK(reports_pressed(&m, 1));
	m.mouse = (struct report_mouse){.pan = 1};
	CHECK(reports_pressed(&m, 1));
	CHECK(!reports_pressed(&m, 0));
}

#define SHIFT 0x02

static unsigned keys_from(uint8_t slot, uint8_t modifiers, uint8_t k0, uint8_t k1)
{
	const uint8_t slots[REPORT_KEY_SLOTS] = {k0, k1};
	struct report next = reports_held_keys(modifiers, slots);

	return reports_update(&r, slot, &next, REPORT_UNSTAMPED);
}

static unsigned consumer_from(uint8_t slot, uint16_t usage)
{
	struct report next = usage_report(REPORT_CONSUMER, usage);

	return reports_update(&r, slot, &next, REPORT_UNSTAMPED);
}

static void test_a_modifier_held_on_one_keyboard_applies_to_keys_typed_on_another(void)
{
	static const uint8_t shifted_a[REPORT_KEYBOARD_LEN] = {SHIFT, 0, 0x04};
	struct report_usb u;

	before();
	keys_from(0, SHIFT, 0, 0);
	keys_from(1, 0, 0x04, 0);
	CHECK(last_on(REPORT_IFACE_KEYBOARD, &u));
	CHECK_MEM(u.boot, shifted_a, sizeof(shifted_a));
}

static void test_a_keyboard_letting_go_keeps_what_another_holds(void)
{
	static const uint8_t a[REPORT_KEYBOARD_LEN] = {0, 0, 0x04};
	struct report_usb u;

	before();
	keys_from(0, SHIFT, 0, 0);
	keys_from(1, 0, 0x04, 0);
	drain();
	CHECK_EQ(keys_from(0, 0, 0, 0), 1u << REPORT_IFACE_KEYBOARD);
	CHECK(last_on(REPORT_IFACE_KEYBOARD, &u));
	CHECK_MEM(u.boot, a, sizeof(a));
}

static void test_a_key_held_on_two_keyboards_stays_down_until_both_let_go(void)
{
	static const uint8_t none[REPORT_KEYBOARD_LEN] = {0};
	struct report_usb u;

	before();
	keys_from(0, 0, 0x04, 0);
	keys_from(1, 0, 0x04, 0);
	drain();
	CHECK_EQ(keys_from(0, 0, 0, 0), 0);
	CHECK_EQ(keys_from(1, 0, 0, 0), 1u << REPORT_IFACE_KEYBOARD);
	CHECK(last_on(REPORT_IFACE_KEYBOARD, &u));
	CHECK_MEM(u.boot, none, sizeof(none));
}

static void test_keys_over_two_keyboards_past_six_go_to_the_nkro_report(void)
{
	struct report_usb u;

	before();
	keys_from(0, 0, 0x04, 0x16);
	keys_from(1, 0, 0x07, 0x09);
	keys_from(2, 0, 0x0d, 0x0e);
	drain();
	CHECK_EQ(keys_from(3, 0, 0x0f, 0), 1u << REPORT_IFACE_EXTRA);
	CHECK(last_on(REPORT_IFACE_EXTRA, &u));
	CHECK(nkro_has(&u, 0x0f));
}

static void test_releasing_a_keyboard_keeps_another_keyboards_keys(void)
{
	static const uint8_t b[REPORT_KEYBOARD_LEN] = {0, 0, 0, 0x05};
	struct report_usb u;

	before();
	keys_from(0, 0, 0x04, 0);
	keys_from(1, 0, 0x05, 0);
	drain();
	reports_release_device(&r, 0);
	CHECK(last_on(REPORT_IFACE_KEYBOARD, &u));
	CHECK_MEM(u.boot, b, sizeof(b));
	CHECK(reports_any_held(&r));
}

static void test_release_all_lets_go_of_every_devices_keys(void)
{
	static const uint8_t c[REPORT_KEYBOARD_LEN] = {0, 0, 0x06};
	struct report_usb u;

	before();
	keys_from(0, 0, 0x04, 0);
	keys_from(1, 0, 0x05, 0);
	reports_release_all(&r);
	CHECK(!reports_any_held(&r));
	drain();
	keys_from(0, 0, 0x06, 0);
	CHECK(last_on(REPORT_IFACE_KEYBOARD, &u));
	CHECK_MEM(u.boot, c, sizeof(c));
}

static void test_buttons_held_on_two_mice_are_down_together(void)
{
	struct report_usb u;

	before();
	mouse_from(0, 1, 0);
	mouse_from(1, 2, 0);
	CHECK(last_on(REPORT_IFACE_MOUSE, &u));
	CHECK_EQ(u.mouse.buttons, 3);
	mouse_from(1, 2, 5);
	CHECK(last_on(REPORT_IFACE_MOUSE, &u));
	CHECK_EQ(u.mouse.buttons, 3);
	CHECK_EQ(u.mouse.x, 5);
	reports_release_device(&r, 1);
	CHECK(last_on(REPORT_IFACE_MOUSE, &u));
	CHECK_EQ(u.mouse.buttons, 1);
}

static void test_motion_from_two_mice_adds_up_before_the_host_takes_it(void)
{
	struct report_usb u;

	before();
	mouse_from(0, 0, 3);
	mouse_from(1, 0, 4);
	CHECK_EQ(mouse_queued(), 1);
	CHECK(last_on(REPORT_IFACE_MOUSE, &u));
	CHECK_EQ(u.mouse.x, 7);
}

static void test_a_media_key_released_on_one_device_gives_way_to_another_held(void)
{
	struct report_usb u;

	before();
	consumer_from(0, 0x00e9);
	consumer_from(1, 0x00ea);
	CHECK(last_on(REPORT_IFACE_EXTRA, &u));
	CHECK_EQ(u.usage, 0x00ea);
	consumer_from(1, 0);
	CHECK(last_on(REPORT_IFACE_EXTRA, &u));
	CHECK_EQ(u.usage, 0x00e9);
	consumer_from(0, 0);
	CHECK(last_on(REPORT_IFACE_EXTRA, &u));
	CHECK_EQ(u.usage, 0);
}

static unsigned diverted_from(uint8_t slot, uint16_t usage)
{
	return reports_update_diverted(&r, slot, usage, REPORT_UNSTAMPED);
}

static void test_a_diverted_button_let_go_leaves_the_same_devices_media_key_down(void)
{
	struct report_usb u;

	before();
	consumer_from(0, 0x00e9);
	diverted_from(0, 0x0070);
	CHECK(last_on(REPORT_IFACE_EXTRA, &u));
	CHECK_EQ(u.usage, 0x0070);
	diverted_from(0, 0);
	CHECK(last_on(REPORT_IFACE_EXTRA, &u));
	CHECK_EQ(u.usage, 0x00e9);
	consumer_from(0, 0);
	CHECK(last_on(REPORT_IFACE_EXTRA, &u));
	CHECK_EQ(u.usage, 0);
}

static void test_a_diverted_usage_outside_the_descriptor_gives_way_to_a_held_media_key(void)
{
	struct report_usb u;

	before();
	consumer_from(0, 0x006f);
	drain();
	CHECK_EQ(diverted_from(0, REPORT_CONSUMER_MAX + 1), 0);
	CHECK(!last_on(REPORT_IFACE_EXTRA, &u));
}

static void test_releasing_a_device_holding_two_usages_sends_only_the_release(void)
{
	struct report_entry out;

	before();
	diverted_from(1, 0x0070);
	consumer_from(1, 0x00e9);
	drain();
	reports_release_device(&r, 1);
	CHECK(reports_peek(&r, REPORT_IFACE_EXTRA, &out));
	CHECK_EQ(out.report.usage, 0);
	reports_pop(&r, REPORT_IFACE_EXTRA);
	CHECK(!reports_peek(&r, REPORT_IFACE_EXTRA, &out));
}

static void test_releasing_a_device_lets_go_of_its_diverted_button(void)
{
	struct report_usb u;

	before();
	diverted_from(1, 0x0070);
	drain();
	reports_release_device(&r, 1);
	CHECK(last_on(REPORT_IFACE_EXTRA, &u));
	CHECK_EQ(u.usage, 0);
	CHECK(!reports_any_held(&r));
}

int main(void)
{
	RUN(test_a_diverted_button_let_go_leaves_the_same_devices_media_key_down);
	RUN(test_a_diverted_usage_outside_the_descriptor_gives_way_to_a_held_media_key);
	RUN(test_releasing_a_device_lets_go_of_its_diverted_button);
	RUN(test_releasing_a_device_holding_two_usages_sends_only_the_release);
	RUN(test_a_modifier_held_on_one_keyboard_applies_to_keys_typed_on_another);
	RUN(test_a_keyboard_letting_go_keeps_what_another_holds);
	RUN(test_a_key_held_on_two_keyboards_stays_down_until_both_let_go);
	RUN(test_keys_over_two_keyboards_past_six_go_to_the_nkro_report);
	RUN(test_releasing_a_keyboard_keeps_another_keyboards_keys);
	RUN(test_release_all_lets_go_of_every_devices_keys);
	RUN(test_buttons_held_on_two_mice_are_down_together);
	RUN(test_motion_from_two_mice_adds_up_before_the_host_takes_it);
	RUN(test_a_media_key_released_on_one_device_gives_way_to_another_held);
	RUN(a_press_is_any_held_input_or_movement);
	RUN(test_buttons_held_when_a_mouse_connects_are_muted_until_released);
	RUN(test_a_seventh_key_goes_to_the_nkro_report);
	RUN(test_a_freed_slot_waits_for_a_new_key);
	RUN(test_keys_pressed_together_fill_slots_in_usage_order);
	RUN(test_modifiers_go_to_the_boot_report_only);
	RUN(test_a_reserved_key_takes_only_a_boot_slot);
	RUN(test_release_all_empties_both_reports);
	RUN(test_going_live_resends_both_reports);
	RUN(test_boot_slots_become_held_keys);
	RUN(test_a_wheel_in_notches_is_multiplied_for_a_high_resolution_host);
	RUN(test_a_finer_wheel_carries_what_does_not_make_a_whole_step);
	RUN(test_equal_resolutions_pass_the_wheel_through);
	RUN(test_a_wheel_turned_past_what_a_report_holds_stops_at_its_limit);
	RUN(test_a_key_modifier_or_media_usage_counts_as_held);
	RUN(test_repeated_report_is_queued_once);
	RUN(test_quick_tap_keeps_press_and_release_in_order);
	RUN(test_media_report_carries_its_usage);
	RUN(test_a_usage_outside_the_descriptor_is_sent_as_released);
	RUN(test_while_not_live_only_the_current_state_survives);
	RUN(test_release_all_lets_go_of_a_held_key);
	RUN(test_release_all_lets_go_of_held_media_and_system_keys);
	RUN(test_overflow_merges_the_oldest_change);
	RUN(test_consumer_report_does_not_hold_up_the_keyboard);
	RUN(test_going_live_queues_each_kind_on_its_interface);
	RUN(test_mouse_reports_go_to_their_own_interface);
	RUN(test_a_mouse_report_without_motion_or_button_change_is_dropped);
	RUN(test_queued_motion_with_the_same_buttons_adds_up);
	RUN(test_a_click_is_never_merged_away);
	RUN(test_merged_motion_saturates);
	RUN(test_going_live_sends_the_buttons_without_motion);
	RUN(test_release_all_lets_go_of_a_held_mouse_button);
	RUN(test_releasing_a_keyboard_keeps_a_mouse_button_held);
	RUN(test_releasing_a_mouse_keeps_a_key_held);
	RUN(test_releasing_a_slots_keys_keeps_its_button_held);
	RUN(test_releasing_a_mouse_lets_go_of_the_consumer_usage_it_holds);
	RUN(test_a_mouse_report_encodes_in_report_protocol);
	RUN(test_a_mouse_report_stays_within_the_range_the_pc_is_told);
	RUN(test_a_mouse_report_encodes_in_boot_protocol);
	RUN(test_a_boot_keyboard_report_encodes_as_its_eight_bytes);
	RUN(test_an_nkro_report_encodes_behind_its_report_id);
	RUN(test_consumer_and_system_reports_encode_as_id_and_usage);
	RUN(test_a_delivered_report_counts_its_delay_toward_its_slot);
	RUN(test_no_latency_reads_as_unknown);
	RUN(test_merged_motion_keeps_the_oldest_receipt);
	RUN(test_a_release_the_dongle_makes_up_is_not_timed);
	RUN(test_the_state_resent_on_going_live_is_not_timed);
	RUN(test_a_delay_across_the_clock_wrapping_counts_its_length);
	RUN(test_taking_a_slots_longest_delay_starts_it_over);
	return TEST_EXIT();
}
