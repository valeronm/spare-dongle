#include "test.h"
#include "history.h"
#include "fixture.h"

#define MINUTE HISTORY_MINUTE_MS

static struct history h;

static void test_a_closed_minute_holds_its_counter_changes_and_signal(void)
{
	struct history_totals t = {.packets = {100}, .invalid = 1};
	struct history_minute m;
	uint32_t first;

	history_init(&h, 0, &t);
	t.packets[0] = 400;
	t.invalid = 3;
	t.link_losses[0] = 1;
	t.gaps[0] = 2;
	history_rssi(&h, 0, -60);
	history_rssi(&h, 0, -80);
	history_rssi(&h, 0, -71);
	history_tick(&h, MINUTE - 1, &t);
	CHECK_EQ(history_minutes(&h, 0, &first, &m, 1), 0);
	history_tick(&h, MINUTE, &t);
	CHECK_EQ(history_minutes(&h, 0, &first, &m, 1), 1);
	CHECK_EQ(first, 0);
	CHECK_EQ(m.packets[0], 300);
	CHECK_EQ(m.invalid, 2);
	CHECK_EQ(m.link_losses[0], 1);
	CHECK_EQ(m.gaps[0], 2);
	CHECK_EQ(m.rssi[0].min, -80);
	CHECK_EQ(m.rssi[0].max, -60);
	CHECK_EQ(m.rssi[0].avg, -70);
}

static void test_a_minute_without_packets_has_zero_signal(void)
{
	struct history_totals t = {0};
	struct history_minute m[2];
	uint32_t first;

	history_init(&h, 0, &t);
	history_rssi(&h, 0, -50);
	history_tick(&h, 2 * MINUTE, &t);
	CHECK_EQ(history_minutes(&h, 0, &first, m, 2), 2);
	CHECK_EQ(m[0].rssi[0].min, -50);
	CHECK_EQ(m[1].rssi[0].min, 0);
	CHECK_EQ(m[1].rssi[0].avg, 0);
	CHECK_EQ(m[1].rssi[0].max, 0);
}

static void test_a_closed_minute_holds_its_noise(void)
{
	struct history_totals t = {0};
	struct noise_tally n = {0};
	struct history_minute m[2];
	uint32_t first;

	history_init(&h, 0, &t);
	noise_add(&n, -96);
	noise_add(&n, -50);
	history_noise(&h, &n, true);
	history_tick(&h, 2 * MINUTE, &t);
	CHECK_EQ(history_minutes(&h, 0, &first, m, 2), 2);
	CHECK_EQ(m[0].noise.peak, -50);
	CHECK_EQ(m[0].noise.busy, 5000);
	CHECK_EQ(m[0].noise.strong, 5000);
	CHECK_EQ(m[1].noise.peak, 0);
	CHECK_EQ(m[1].noise.busy, 0);
}

static void test_counts_saturate(void)
{
	struct history_totals t = {0};
	struct history_minute m;
	uint32_t first;

	history_init(&h, 0, &t);
	t.packets[0] = 70000;
	t.gaps[0] = 300;
	t.link_losses[0] = 300;
	t.invalid = 300;
	t.dropped = 300;
	t.usb_retries = 300;
	history_tick(&h, MINUTE, &t);
	history_minutes(&h, 0, &first, &m, 1);
	CHECK_EQ(m.packets[0], 65535);
	CHECK_EQ(m.gaps[0], 255);
	CHECK_EQ(m.link_losses[0], 255);
	CHECK_EQ(m.invalid, 255);
	CHECK_EQ(m.dropped, 255);
	CHECK_EQ(m.usb_retries, 255);
}

static void test_a_closed_minute_holds_each_slots_longest_report_delay(void)
{
	struct history_totals t = {0};
	struct history_minute m[2];
	uint32_t first;

	history_init(&h, 0, &t);
	history_latency(&h, 1, 1100);
	history_latency(&h, 1, 408700);
	history_latency(&h, 1, 2500);
	history_latency(&h, 0, 1);
	history_latency(&h, 2, 7000000);
	history_tick(&h, 2 * MINUTE, &t);
	CHECK_EQ(history_minutes(&h, 0, &first, m, 2), 2);
	CHECK_EQ(m[0].latency_max[1], 4087);
	CHECK_EQ(m[0].latency_max[0], 1);
	CHECK_EQ(m[0].latency_max[2], UINT16_MAX);
	CHECK_EQ(m[0].latency_max[3], 0);
	CHECK_EQ(m[1].latency_max[1], 0);
}

static void test_a_clear_drops_the_open_minutes_report_delay(void)
{
	struct history_totals t = {0};
	struct history_minute m;
	uint32_t first;

	history_init(&h, 0, &t);
	history_latency(&h, 0, 5000);
	history_clear(&h, 0, &t);
	history_tick(&h, MINUTE, &t);
	CHECK_EQ(history_minutes(&h, 0, &first, &m, 1), 1);
	CHECK_EQ(m.latency_max[0], 0);
}

static void test_a_clear_drops_the_open_minutes_signal(void)
{
	struct history_totals t = {0};
	struct history_minute m;
	uint32_t first;

	history_init(&h, 0, &t);
	history_rssi(&h, 0, -50);
	history_clear(&h, 0, &t);
	history_rssi(&h, 0, -70);
	history_tick(&h, MINUTE, &t);
	CHECK_EQ(history_minutes(&h, 0, &first, &m, 1), 1);
	CHECK_EQ(m.rssi[0].max, -70);
	CHECK_EQ(m.rssi[0].avg, -70);
}

static void test_the_ring_keeps_the_newest_day(void)
{
	struct history_totals t = {0};
	struct history_minute m;
	uint32_t first;

	history_init(&h, 0, &t);
	for (uint32_t i = 1; i <= 1500; i++) {
		t.packets[0] += (i - 1) % 7 + 1;
		history_tick(&h, (uint64_t)i * MINUTE, &t);
	}
	CHECK_EQ(h.minute_next, 1500);
	CHECK_EQ(h.minute_oldest, 60);
	CHECK_EQ(history_minutes(&h, 0, &first, &m, 1), 1);
	CHECK_EQ(first, 60);
	CHECK_EQ(m.packets[0], 60 % 7 + 1);
	CHECK_EQ(history_minutes(&h, 1440, &first, &m, 1), 1);
	CHECK_EQ(m.packets[0], 1440 % 7 + 1);
	CHECK_EQ(history_minutes(&h, 1499, &first, &m, 1), 1);
	CHECK_EQ(m.packets[0], 1499 % 7 + 1);
	CHECK_EQ(history_minutes(&h, 1500, &first, &m, 1), 0);
}

static void test_a_boot_late_in_uptime_starts_at_that_minute(void)
{
	struct history_totals t = {0};

	history_init(&h, 5 * MINUTE + 10, &t);
	CHECK_EQ(h.minute_next, 5);
	CHECK_EQ(h.minute_oldest, 5);
}

static void test_events_keep_the_newest_512_in_order(void)
{
	struct history_totals t = {0};
	struct history_event e[2];
	uint32_t first;

	history_init(&h, 0, &t);
	for (uint32_t i = 0; i < 600; i++) {
		history_event(&h, &(struct history_event){.time_ms = i, .type = EVENT_LINK_LOST});
	}
	CHECK_EQ(h.events_total, 600);
	CHECK_EQ(h.events_oldest, 88);
	CHECK_EQ(history_events(&h, 0, &first, e, 2), 2);
	CHECK_EQ(first, 88);
	CHECK_EQ(e[0].time_ms, 88);
	CHECK_EQ(e[1].time_ms, 89);
}

static void test_clear_drops_what_is_held_and_keeps_counting(void)
{
	struct history_totals t = {.packets = {50}};
	struct history_minute m;
	struct history_event e;
	uint32_t first;

	history_init(&h, 0, &t);
	history_event(&h, &(struct history_event){.type = EVENT_BOOT});
	t.packets[0] = 80;
	history_tick(&h, 3 * MINUTE, &t);
	history_noise(&h, &(struct noise_tally){.readings = 1, .busy = 1, .strong = 1, .peak = -40},
		      true);
	t = (struct history_totals){0};
	history_clear(&h, 3 * MINUTE + 5, &t);
	CHECK_EQ(history_minutes(&h, 0, &first, &m, 1), 0);
	CHECK_EQ(history_events(&h, 0, &first, &e, 1), 0);
	CHECK_EQ(h.events_total, 1);
	t.packets[0] = 7;
	history_tick(&h, 4 * MINUTE, &t);
	CHECK_EQ(history_minutes(&h, 0, &first, &m, 1), 1);
	CHECK_EQ(first, 3);
	CHECK_EQ(m.packets[0], 7);
	CHECK_EQ(m.noise.peak, 0);
	history_event(&h, &(struct history_event){.type = EVENT_LINK_GAP});
	CHECK_EQ(history_events(&h, 0, &first, &e, 1), 1);
	CHECK_EQ(e.noise.peak, 0);
}

static struct history_event last_event(void)
{
	struct history_event e;
	uint32_t first;

	history_events(&h, h.events_total - 1, &first, &e, 1);
	return e;
}

static void test_readings_off_the_home_channel_reach_a_gap_but_not_the_minute(void)
{
	struct history_totals t = {0};
	struct noise_tally n = {0};
	struct history_minute m;
	uint32_t first;

	history_init(&h, 0, &t);
	noise_add(&n, -50);
	history_noise(&h, &n, false);
	history_event(&h, &(struct history_event){.type = EVENT_LINK_GAP});
	CHECK_EQ(last_event().noise.peak, -50);
	CHECK_EQ(last_event().noise.strong, 10000);
	history_tick(&h, MINUTE, &t);
	CHECK_EQ(history_minutes(&h, 0, &first, &m, 1), 1);
	CHECK_EQ(m.noise.peak, 0);
}

static void test_a_gap_records_the_readings_since_its_slots_last_packet(void)
{
	struct history_totals t = {0};
	struct noise_tally before = {0};
	struct noise_tally after = {0};

	history_init(&h, 0, &t);
	noise_add(&before, -30);
	history_noise(&h, &before, true);
	history_rssi(&h, 0, -60);
	noise_add(&after, -96);
	noise_add(&after, -80);
	history_noise(&h, &after, true);
	history_event(&h, &(struct history_event){.type = EVENT_LINK_GAP});
	CHECK_EQ(last_event().noise.peak, -80);
	CHECK_EQ(last_event().noise.busy, 5000);
	CHECK_EQ(last_event().noise.strong, 0);
	history_rssi(&h, 0, -60);
	history_event(&h, &(struct history_event){.type = EVENT_LINK_GAP});
	CHECK_EQ(last_event().noise.peak, 0);
}

static void test_a_loss_records_the_readings_and_starts_over(void)
{
	struct history_totals t = {0};
	struct noise_tally n = {0};

	history_init(&h, 0, &t);
	noise_add(&n, -70);
	history_noise(&h, &n, true);
	history_event(&h, &(struct history_event){.type = EVENT_LINK_LOST});
	CHECK_EQ(last_event().noise.peak, -70);
	CHECK_EQ(last_event().noise.busy, 10000);
	history_event(&h, &(struct history_event){.type = EVENT_LINK_GAP});
	CHECK_EQ(last_event().noise.peak, 0);
}

static void test_other_events_leave_the_readings_for_the_next_gap(void)
{
	struct history_totals t = {0};
	struct noise_tally n = {0};

	history_init(&h, 0, &t);
	noise_add(&n, -70);
	history_noise(&h, &n, true);
	history_event(&h, &(struct history_event){.type = EVENT_PAIRED});
	CHECK_EQ(last_event().noise.peak, 0);
	CHECK_EQ(last_event().noise.busy, 0);
	history_event(&h, &(struct history_event){.type = EVENT_LINK_GAP});
	CHECK_EQ(last_event().noise.peak, -70);
}

static void test_weakest_is_absent_without_packets(void)
{
	struct history_totals t = {0};
	int8_t weakest;

	history_init(&h, 0, &t);
	CHECK(!history_weakest(&h, 0, &weakest));
}

static void test_weakest_spans_the_current_and_the_previous_minute(void)
{
	struct history_totals t = {0};
	int8_t weakest = 0;

	history_init(&h, 0, &t);
	history_rssi(&h, 0, -60);
	history_rssi(&h, 0, -80);
	history_tick(&h, MINUTE, &t);
	history_rssi(&h, 0, -70);
	CHECK(history_weakest(&h, 0, &weakest));
	CHECK_EQ(weakest, -80);
	history_tick(&h, 2 * MINUTE, &t);
	CHECK(history_weakest(&h, 0, &weakest));
	CHECK_EQ(weakest, -70);
	history_tick(&h, 3 * MINUTE, &t);
	CHECK(!history_weakest(&h, 0, &weakest));
}

static void test_each_slot_has_its_own_packets_and_signal(void)
{
	struct history_totals t = {.packets = {100, 10}};
	struct history_minute m;
	uint32_t first;

	history_init(&h, 0, &t);
	t.packets[0] = 400;
	t.packets[1] = 60;
	history_rssi(&h, 0, -60);
	history_rssi(&h, 1, -40);
	history_rssi(&h, 1, -50);
	history_tick(&h, MINUTE, &t);
	history_minutes(&h, 0, &first, &m, 1);
	CHECK_EQ(m.packets[0], 300);
	CHECK_EQ(m.packets[1], 50);
	CHECK_EQ(m.rssi[0].min, -60);
	CHECK_EQ(m.rssi[0].max, -60);
	CHECK_EQ(m.rssi[1].min, -50);
	CHECK_EQ(m.rssi[1].avg, -45);
	CHECK_EQ(m.rssi[1].max, -40);
}

static void test_a_reading_in_one_slot_leaves_the_other_slots_readings(void)
{
	struct history_totals t = {0};
	struct noise_tally loud = {0};
	struct noise_tally quiet = {0};

	history_init(&h, 0, &t);
	noise_add(&loud, -70);
	history_noise(&h, &loud, true);
	history_rssi(&h, 1, -50);
	noise_add(&quiet, -80);
	history_noise(&h, &quiet, true);
	history_event(&h, &(struct history_event){.type = EVENT_LINK_GAP, .slot = 1});
	CHECK_EQ(last_event().noise.peak, -80);
	history_event(&h, &(struct history_event){.type = EVENT_LINK_LOST, .slot = 0});
	CHECK_EQ(last_event().noise.peak, -70);
}

static void test_each_slot_has_its_own_gaps_and_losses(void)
{
	struct history_totals t = {.gaps = {1, 4}};
	struct history_minute m;
	uint32_t first;

	history_init(&h, 0, &t);
	t.gaps[0] = 3;
	t.gaps[1] = 9;
	t.link_losses[1] = 2;
	history_tick(&h, MINUTE, &t);
	history_minutes(&h, 0, &first, &m, 1);
	CHECK_EQ(m.gaps[0], 2);
	CHECK_EQ(m.gaps[1], 5);
	CHECK_EQ(m.link_losses[0], 0);
	CHECK_EQ(m.link_losses[1], 2);
}

static void test_an_event_about_no_slot_leaves_the_readings(void)
{
	struct history_totals t = {0};
	struct noise_tally n = {0};

	history_init(&h, 0, &t);
	noise_add(&n, -70);
	history_noise(&h, &n, true);
	history_event(&h, &(struct history_event){.type = EVENT_LINK_GAP,
						  .slot = DEVICE_NO_SLOT});
	history_event(&h, &(struct history_event){.type = EVENT_LINK_GAP});
	CHECK_EQ(last_event().noise.peak, -70);
}

static void test_weakest_is_per_slot(void)
{
	struct history_totals t = {0};
	int8_t weakest = 0;

	history_init(&h, 0, &t);
	history_rssi(&h, 1, -90);
	CHECK(!history_weakest(&h, 0, &weakest));
	history_rssi(&h, 0, -60);
	CHECK(history_weakest(&h, 0, &weakest));
	CHECK_EQ(weakest, -60);
	CHECK(history_weakest(&h, 1, &weakest));
	CHECK_EQ(weakest, -90);
}

static void test_weakest_heard_is_the_weakest_of_the_slots_heard(void)
{
	struct history_totals t = {0};
	int8_t weakest = 0;

	history_init(&h, 0, &t);
	CHECK(!history_weakest_heard(&h, 6, &weakest));
	history_rssi(&h, 4, -85);
	CHECK(history_weakest_heard(&h, 6, &weakest));
	CHECK_EQ(weakest, -85);
	history_rssi(&h, 0, -60);
	history_rssi(&h, 2, -90);
	CHECK(history_weakest_heard(&h, 6, &weakest));
	CHECK_EQ(weakest, -90);
	CHECK(history_weakest_heard(&h, 2, &weakest));
	CHECK_EQ(weakest, -60);
	history_tick(&h, MINUTE, &t);
	history_rssi(&h, 0, -50);
	CHECK(history_weakest_heard(&h, 6, &weakest));
	CHECK_EQ(weakest, -90);
	history_tick(&h, 2 * MINUTE, &t);
	CHECK(history_weakest_heard(&h, 6, &weakest));
	CHECK_EQ(weakest, -50);
	history_tick(&h, 3 * MINUTE, &t);
	CHECK(!history_weakest_heard(&h, 6, &weakest));
}

int main(void)
{
	RUN(test_weakest_is_absent_without_packets);
	RUN(test_weakest_spans_the_current_and_the_previous_minute);
	RUN(test_a_closed_minute_holds_its_counter_changes_and_signal);
	RUN(test_a_minute_without_packets_has_zero_signal);
	RUN(test_a_closed_minute_holds_its_noise);
	RUN(test_counts_saturate);
	RUN(test_a_closed_minute_holds_each_slots_longest_report_delay);
	RUN(test_a_clear_drops_the_open_minutes_report_delay);
	RUN(test_a_clear_drops_the_open_minutes_signal);
	RUN(test_the_ring_keeps_the_newest_day);
	RUN(test_a_boot_late_in_uptime_starts_at_that_minute);
	RUN(test_events_keep_the_newest_512_in_order);
	RUN(test_clear_drops_what_is_held_and_keeps_counting);
	RUN(test_readings_off_the_home_channel_reach_a_gap_but_not_the_minute);
	RUN(test_a_gap_records_the_readings_since_its_slots_last_packet);
	RUN(test_a_loss_records_the_readings_and_starts_over);
	RUN(test_other_events_leave_the_readings_for_the_next_gap);
	RUN(test_each_slot_has_its_own_packets_and_signal);
	RUN(test_a_reading_in_one_slot_leaves_the_other_slots_readings);
	RUN(test_each_slot_has_its_own_gaps_and_losses);
	RUN(test_an_event_about_no_slot_leaves_the_readings);
	RUN(test_weakest_is_per_slot);
	RUN(test_weakest_heard_is_the_weakest_of_the_slots_heard);
	return TEST_EXIT();
}
