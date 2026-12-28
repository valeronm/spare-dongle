#include <string.h>
#include <zephyr/drivers/hwinfo.h>
#include <zephyr/drivers/watchdog.h>
#include <zephyr/kernel.h>
#include <zephyr/sys/printk.h>
#include "blink.h"
#include "boot.h"
#include "build_commit.h"
#include "clock.h"
#include "core.h"
#include "diag.h"
#include "elsewhere.h"
#include "indicator.h"
#include "radiogap.h"
#include "survey.h"
#include "store.h"
#include "usb.h"

/* A watchdog already running keeps its timeout when the driver starts it. */
#define WATCHDOG_TIMEOUT_MS 3000

#define USB_RETRY_MS 2
#define SCAN_PERIOD_MS 250

BUILD_ASSERT(sizeof(CONFIG_BOARD) - 1 <= IMAGE_BOARD_MAX);
BUILD_ASSERT(IMAGE_BOARD_MAX <= DIAG_BOARD_NAME_MAX);
/* The tool finds it in the image by its magic. */
static const struct image_ident image_ident __used __attribute__((section(".image_ident"))) = {
	.magic = IMAGE_IDENT_MAGIC,
	.format = IMAGE_IDENT_FORMAT,
	.firmware_version = {FIRMWARE_VERSION_MAJOR, FIRMWARE_VERSION_MINOR, FIRMWARE_VERSION_PATCH},
	.commit_known = BUILD_COMMIT_KNOWN,
	.dirty = BUILD_COMMIT_DIRTY,
	.commit = BUILD_COMMIT,
	.board_len = sizeof(CONFIG_BOARD) - 1,
	.board = CONFIG_BOARD,
};

K_MSGQ_DEFINE(rx_queue, sizeof(struct rx_item), 64, 4);
static K_MUTEX_DEFINE(reports_lock);
static struct k_sem reports_ready[REPORT_IFACES];

static enum protocol active;
static struct diag_identity identity;
static uint32_t boot_reset_cause;
static struct reports reports;
static atomic_t host_leds;
static atomic_t leds_changed;
static atomic_t rx_dropped;
static atomic_t usb_retries;
static struct history history;
static uint32_t counts[CORE_COUNTERS];
static const struct core_loop *loop;
static uint32_t packets[DEVICE_SLOTS];
static uint32_t gaps[DEVICE_SLOTS];
static uint32_t link_losses[DEVICE_SLOTS];
/* The history takes each minute's counts as differences of the running totals, which a pairing
 * therefore cannot zero. */
static struct history_totals at_pairing;
/* Below 0 for a slot that has sent nothing since boot. */
static int64_t last_input_ms[DEVICE_SLOTS];
static bool usb_was_suspended;
static bool radio_failed;
static bool usb_seen_live;
static struct chanwatch watch;
static uint64_t last_scan_ms;
static struct radiogap gap;
static uint8_t payload[DIAG_PAYLOAD_MAX];
static struct survey survey;
/* As many as the diag request queue holds. */
static struct diag_request noise_requests[DIAG_REQUEST_SLOTS];
static size_t noise_waiting;
static int64_t survey_started_ms;
static uint32_t survey_forced_before;

K_MSGQ_DEFINE(hidpp_requests, sizeof(struct receiver_msg), 8, 4);
static struct receiver receiver;

/* The keyboard sends a release on the channel a move leaves, so a key down at a move stays down on
 * the host until the keyboard finds the new one. */
#define MOVE_KEY_WAIT_MS 1000

static bool request_waiting;
static struct diag_request waiting_request;
static int64_t request_wait_until;

static const struct device *const wdt = DEVICE_DT_GET(DT_ALIAS(watchdog0));
static int wdt_channel = -1;

static void watchdog_start(void)
{
	struct wdt_timeout_cfg cfg = {
		.window = {.min = 0, .max = WATCHDOG_TIMEOUT_MS},
		.flags = WDT_FLAG_RESET_SOC,
	};

	wdt_channel = wdt_install_timeout(wdt, &cfg);
	if (wdt_channel < 0 || wdt_setup(wdt, WDT_OPT_PAUSE_HALTED_BY_DBG) != 0) {
		printk("watchdog not running\n");
		wdt_channel = -1;
	}
}

void core_watchdog_feed(void)
{
	if (wdt_channel >= 0) {
		wdt_feed(wdt, wdt_channel);
	}
}

static void on_radio_rx(const uint8_t *data, size_t len, uint8_t pipe, int8_t rssi)
{
	struct rx_item item = {.received_us = clock_now_us(), .len = len, .pipe = pipe, .rssi = rssi};

	memcpy(item.data, data, MIN(len, sizeof(item.data)));
	if (k_msgq_put(&rx_queue, &item, K_NO_WAIT) != 0) {
		core_count_dropped();
	}
}

void core_start_radio(const struct radio_config *rc)
{
	int err;

	while ((err = radio_start(rc, on_radio_rx)) != 0) {
		radio_failed = true;
		boot_set_failed(BOOT_RADIO, true);
		core_show_state();
		printk("radio start failed: %d\n", err);
		k_sleep(K_SECONDS(1));
		core_watchdog_feed();
	}
	radio_failed = false;
	boot_set_failed(BOOT_RADIO, false);
}

bool core_take_rx(struct rx_item *out, k_timeout_t wait)
{
	if (k_msgq_get(&rx_queue, out, wait) != 0) {
		return false;
	}
	radiogap_frame(&gap, out->received_us);
	return true;
}

uint32_t core_rx_dropped(void)
{
	return (uint32_t)atomic_get(&rx_dropped);
}

void core_count_dropped(void)
{
	atomic_inc(&rx_dropped);
}

static void lock_reports(void)
{
	k_mutex_lock(&reports_lock, K_FOREVER);
}

#define ALL_IFACES ((1u << REPORT_IFACES) - 1)

static void unlock_reports(unsigned iface_mask)
{
	k_mutex_unlock(&reports_lock);
	for (int iface = 0; iface < REPORT_IFACES; iface++) {
		if (iface_mask & (1u << iface)) {
			k_sem_give(&reports_ready[iface]);
		}
	}
}

static struct report_stamp stamp_of(uint8_t slot, const uint32_t *received_us)
{
	return received_us ? (struct report_stamp){.slot = slot, .received_us = *received_us}
			   : REPORT_UNSTAMPED;
}

static bool submitted(uint8_t slot, unsigned changed)
{
	if (changed) {
		last_input_ms[slot] = k_uptime_get();
		if (usb_suspended()) {
			usb_wakeup();
		}
	}
	return changed != 0;
}

bool core_submit(uint8_t slot, const struct report *r, const uint32_t *received_us)
{
	unsigned changed;

	lock_reports();
	changed = reports_update(&reports, slot, r, stamp_of(slot, received_us));
	unlock_reports(changed);
	return submitted(slot, changed);
}

bool core_submit_diverted(uint8_t slot, uint16_t usage, const uint32_t *received_us)
{
	unsigned changed;

	lock_reports();
	changed = reports_update_diverted(&reports, slot, usage, stamp_of(slot, received_us));
	unlock_reports(changed);
	return submitted(slot, changed);
}

void core_release_keys(void)
{
	lock_reports();
	reports_release_all(&reports);
	unlock_reports(ALL_IFACES);
}

void core_release_device(uint8_t slot)
{
	unsigned changed;

	lock_reports();
	changed = reports_release_device(&reports, slot);
	unlock_reports(changed);
}

void core_release_device_keys(uint8_t slot)
{
	unsigned changed;

	lock_reports();
	changed = reports_release_device_keys(&reports, slot);
	unlock_reports(changed);
}

static struct history_totals totals(void)
{
	struct history_totals t = {
		.invalid = counts[CORE_INVALID],
		.dropped = core_rx_dropped(),
		.usb_retries = (uint32_t)atomic_get(&usb_retries),
	};

	memcpy(t.packets, packets, sizeof(t.packets));
	memcpy(t.gaps, gaps, sizeof(t.gaps));
	memcpy(t.link_losses, link_losses, sizeof(t.link_losses));
	return t;
}

static void log_event(uint8_t slot, enum device_kind kind, struct diag_detail d)
{
	struct history_event e = diag_event(slot, kind, &d);

	e.time_ms = k_uptime_get();
	history_event(&history, &e);
}

static void take_noise(void)
{
	struct noise_tally t;
	int home;
	bool counts = loop->take_noise(&t, &home);

	history_noise(&history, &t, counts);
	if (home != CHANMOVE_NO_HOME) {
		chanwatch_home(&watch, (uint8_t)home, &t);
	}
}

bool core_take_radio_noise(struct noise_tally *t, int *home)
{
	uint8_t channel = radio_noise_take(t);

	*home = loop->home ? loop->home() : CHANMOVE_NO_HOME;
	if (*home != channel) {
		*home = CHANMOVE_NO_HOME;
	}
	return *home != CHANMOVE_NO_HOME;
}

void core_start_history(const struct core_loop *l)
{
	struct crash crash;

	loop = l;
	for (int s = 0; s < DEVICE_SLOTS; s++) {
		last_input_ms[s] = -1;
	}
	history_init(&history, k_uptime_get(), &(struct history_totals){0});
	log_event(DEVICE_NO_SLOT, DEVICE_NO_KIND,
		  (struct diag_detail){.tag = DIAG_DETAIL_BOOT,
				       .BOOT = {.reset_cause = boot_reset_cause}});
	if (boot_take_crash(&crash)) {
		printk("crashed before this boot: reason %u at 0x%08x\n", crash.reason, crash.pc);
		log_event(DEVICE_NO_SLOT, DEVICE_NO_KIND,
			  (struct diag_detail){
				  .tag = DIAG_DETAIL_CRASH,
				  .CRASH = {.reason = crash.reason, .pc = crash.pc}});
	}
}

void core_count(enum core_counter c)
{
	counts[c]++;
}

void core_packet(uint8_t slot)
{
	packets[slot]++;
}

void core_gap(uint8_t slot)
{
	gaps[slot]++;
}

void core_link_lost(uint8_t slot)
{
	link_losses[slot]++;
}

void core_slot_paired(uint8_t slot)
{
	at_pairing.packets[slot] = packets[slot];
	at_pairing.gaps[slot] = gaps[slot];
	at_pairing.link_losses[slot] = link_losses[slot];
	lock_reports();
	reports.latency[slot] = (struct report_latency){0};
	unlock_reports(0);
}

void core_log(uint8_t slot, enum device_kind kind, struct diag_detail d)
{
	take_noise();
	log_event(slot, kind, d);
}

void core_log_dongle(struct diag_detail d)
{
	core_log(DEVICE_NO_SLOT, DEVICE_NO_KIND, d);
}

void core_log_pairing_opened(uint32_t window_ms)
{
	printk("pairing open for %u s\n", window_ms / 1000);
	core_log_dongle((struct diag_detail){.tag = DIAG_DETAIL_PAIRING_OPENED});
}

#define SAME_ADDR(body) (offsetof(struct diag_detail, body.addr) == \
			 offsetof(struct diag_detail, BT_CONNECTED.addr))
BUILD_ASSERT(SAME_ADDR(BT_PAIRED) && SAME_ADDR(BT_BOND_LOST) && SAME_ADDR(BT_FORGOTTEN) &&
	     SAME_ADDR(BT_NOT_FORGOTTEN) && SAME_ADDR(BT_PASSKEY_AWAITED) &&
	     SAME_ADDR(KEYBOARD_FORGOTTEN));
BUILD_ASSERT(DIAG_ADDR_LEN == 1 + DIAG_EVENT_ADDR_LEN);

void core_log_address(uint8_t slot, enum device_kind kind, struct diag_detail d,
		      const uint8_t addr[DIAG_ADDR_LEN])
{
	memcpy(d.BT_CONNECTED.addr, &addr[1], DIAG_EVENT_ADDR_LEN);
	core_log(slot, kind, d);
}

BUILD_ASSERT(DIAG_REQUEST_DATA_LEN == DIAG_ADDR_LEN);

void core_log_keyboard_forgotten(enum device_kind kind, const uint8_t addr[DIAG_ADDR_LEN],
				 uint8_t cause)
{
	core_log_address(0, kind,
			 (struct diag_detail){.tag = DIAG_DETAIL_KEYBOARD_FORGOTTEN,
					      .KEYBOARD_FORGOTTEN = {.cause = cause}},
			 addr);
}

void core_keyboard_forgotten(const struct diag_request *req, enum diag_error error)
{
	core_log_keyboard_forgotten(DEVICE_KIND_KEYBOARD, req->data, HISTORY_FORGOTTEN_ON_REQUEST);
	if (error != 0) {
		diag_reply_error(req, error, 0);
		return;
	}
	diag_reply(req, NULL, 0, DIAG_AFTER_NONE);
}

void core_log_pairing_closed(void)
{
	printk("pairing closed\n");
	core_log_dongle((struct diag_detail){.tag = DIAG_DETAIL_PAIRING_CLOSED});
}

void core_rssi(uint8_t slot, int8_t dbm)
{
	take_noise();
	history_rssi(&history, slot, dbm);
}

uint16_t core_since_input_s(uint8_t slot)
{
	int64_t last = last_input_ms[slot];

	return diag_since_input_s(last < 0 ? -1 : k_uptime_get() - last);
}

/* Noise on the shared channel harms the keyboard heard most weakly. */
static uint8_t threshold_bucket(void)
{
	int8_t weakest;

	return history_weakest_heard(&history, loop->slot_count, &weakest)
		       ? chanwatch_threshold_bucket(weakest)
		       : CHANWATCH_NO_THRESHOLD;
}

static void scan(void)
{
	uint64_t now = (uint64_t)k_uptime_get();
	const uint8_t *channels;
	int8_t dbm[CHANWATCH_MAX];
	size_t n;
	int home;

	if (!diag_protocol_has_esb(active) || survey_running(&survey) ||
	    now - last_scan_ms < SCAN_PERIOD_MS) {
		return;
	}
	n = loop->candidates ? loop->candidates(&channels) : 0;
	chanwatch_set_channels(&watch, channels, n, now);
	home = loop->movable ? loop->movable(now) : CHANMOVE_NO_HOME;
	if (home == CHANMOVE_NO_HOME || watch.count == 0) {
		last_scan_ms = now;
		return;
	}
	/* A refused round is retried at the next poll. */
	if (!radiogap_allows(&gap, clock_now_us())) {
		return;
	}
	last_scan_ms = now;
	/* Stopping the receiver drops the noise readings not yet taken. */
	take_noise();
	if (radio_sample(watch.channels, watch.count, dbm, false) != 0) {
		return;
	}
	chanwatch_round(&watch, dbm, (uint8_t)home, now);
	chanwatch_decide(&watch, (uint8_t)home, threshold_bucket(), now);
}

static bool keys_held(void)
{
	bool held;

	lock_reports();
	held = reports_any_held(&reports);
	unlock_reports(0);
	return held;
}

static enum diag_error apply_move(uint8_t to, uint8_t reason, const struct chanwatch_move *m,
				  uint8_t *from)
{
	enum chanmove_result result;

	if (!loop->move) {
		return DIAG_ERROR_NOT_MOVABLE;
	}
	result = loop->move(to, from, (uint64_t)k_uptime_get());

	if (result == CHANMOVE_NOT_A_CHANNEL) {
		return DIAG_ERROR_BAD_CHANNELS;
	}
	if (result == CHANMOVE_NOT_MOVABLE) {
		return DIAG_ERROR_NOT_MOVABLE;
	}
	if (to == *from) {
		return 0;
	}
	if (core_set_channel(to) != 0) {
		return DIAG_ERROR_RADIO;
	}
	chanwatch_hold(&watch, (uint64_t)k_uptime_get());
	core_log_dongle((struct diag_detail){.tag = DIAG_DETAIL_LINK_MOVED,
					     .LINK_MOVED = {.from = *from,
							    .to = to,
							    .reason = reason,
							    .home_share = m ? m->home_share : 0,
							    .to_share = m ? m->to_share : 0}});
	return 0;
}

static void poll_noise_move(void)
{
	struct chanwatch_move m;
	uint8_t from;

	if (!watch.move_waiting || keys_held() || !chanwatch_take_move(&watch, &m)) {
		return;
	}
	apply_move(m.to, HISTORY_MOVED_FOR_NOISE, &m, &from);
}

static void poll_move_request(void)
{
	enum diag_error err;
	uint8_t from;

	if (!request_waiting) {
		return;
	}
	if (keys_held()) {
		if (k_uptime_get() >= request_wait_until) {
			request_waiting = false;
			diag_reply_error(&waiting_request, DIAG_ERROR_KEY_HELD, 0);
		}
		return;
	}
	request_waiting = false;
	err = apply_move((uint8_t)waiting_request.arg, HISTORY_MOVED_ON_REQUEST, NULL, &from);
	if (err != 0) {
		diag_reply_error(&waiting_request, err, 0);
	} else {
		diag_reply(&waiting_request, &from, 1, DIAG_AFTER_NONE);
	}
}

static void on_usb_hidpp(const uint8_t *report, size_t len)
{
	struct receiver_msg r = {.len = MIN(len, sizeof(r.bytes))};

	memcpy(r.bytes, report, r.len);
	k_msgq_put(&hidpp_requests, &r, K_NO_WAIT);
	if (loop && loop->wake) {
		loop->wake();
	}
}

static void receiver_view_now(struct receiver_view *v)
{
	*v = (struct receiver_view){0};
	hwinfo_get_device_id(v->serial, sizeof(v->serial));
	memcpy(v->version, image_ident.firmware_version, sizeof(v->version));
	if (loop->receiver_view) {
		loop->receiver_view(v, (uint64_t)k_uptime_get());
	}
}

static void send_all(const struct receiver_out *out)
{
	for (size_t i = 0; i < out->count; i++) {
		usb_hidpp_send(&out->msgs[i]);
	}
}

void core_hidpp_to_host(uint8_t number, const struct hidpp_msg *m)
{
	uint8_t data[RECEIVER_DATA_LEN] = {0};
	struct receiver_msg msg;

	hidpp_msg_write(m, data, sizeof(data));
	if (receiver_from_device(&receiver, number, data, &msg)) {
		usb_hidpp_send(&msg);
	}
}

void core_hidpp_unanswered(uint8_t number, const struct hidpp_msg *request)
{
	struct receiver_msg msg = receiver_unanswered(number, request->feature, request->function);

	usb_hidpp_send(&msg);
}

static void poll_forward(void)
{
	const struct receiver_forward *f = receiver_waiting(&receiver);
	static struct receiver_out out;
	bool reached = false;

	if (!f) {
		return;
	}
	if (loop->receiver_forward) {
		struct hidpp_msg request;
		struct hidpp_msg reply;
		enum hidchan_host_result result;

		hidpp_msg_read(f->data, RECEIVER_DATA_LEN, true, &request);
		result = loop->receiver_forward(f->number, &request, &reply,
						(uint64_t)k_uptime_get());
		if (result == HIDCHAN_ANSWERED) {
			core_hidpp_to_host(f->number, &reply);
		}
		reached = result != HIDCHAN_REFUSED;
	}
	receiver_sent(&receiver, reached, &out);
	send_all(&out);
}

void core_receiver_forgotten(enum receiver_forget result)
{
	static struct receiver_out out;

	receiver_forgot(&receiver, result, &out);
	send_all(&out);
}

static void start_unpair(void)
{
	uint8_t number = receiver_unpairing(&receiver);

	if (number == 0) {
		return;
	}
	if (loop->receiver_forget) {
		loop->receiver_forget(number);
	} else {
		core_receiver_forgotten(RECEIVER_FORGET_FAILED);
	}
}

static void run_action(void)
{
	enum receiver_action action = receiver_action(&receiver);
	static struct receiver_out out;
	bool done;

	if (action == RECEIVER_ACT_NONE) {
		return;
	}
	done = loop->receiver_act && loop->receiver_act(action, (uint64_t)k_uptime_get());
	receiver_acted(&receiver, done, &out);
	send_all(&out);
}

void core_receiver_found(const struct receiver_found *f)
{
	static struct receiver_out out;

	receiver_found(&receiver, f, (uint64_t)k_uptime_get(), &out);
	send_all(&out);
}

void core_receiver_pairing_ended(void)
{
	static struct receiver_out out;

	receiver_pairing_ended(&receiver, &out);
	send_all(&out);
}

void core_receiver_passkey(uint32_t passkey)
{
	static struct receiver_out out;

	receiver_passkey(&receiver, passkey, &out);
	send_all(&out);
}

void core_receiver_paired(uint8_t number)
{
	static struct receiver_out out;

	receiver_paired(&receiver, number, &out);
	send_all(&out);
}

static void poll_receiver(void)
{
	static struct receiver_view view;
	static struct receiver_out out;
	struct receiver_msg r;

	receiver_view_now(&view);
	if (!usb_suspended()) {
		receiver_tick(&receiver, (uint64_t)k_uptime_get(), &out);
		send_all(&out);
		receiver_sync(&receiver, &view, &out);
		send_all(&out);
	}
	poll_forward();
	while (!receiver_waiting(&receiver) && !receiver_unpairing(&receiver) &&
	       k_msgq_get(&hidpp_requests, &r, K_NO_WAIT) == 0) {
		receiver_from_host(&receiver, &view, r.bytes, r.len, &out);
		send_all(&out);
		poll_forward();
		start_unpair();
		run_action();
	}
}

static void survey_join(enum survey_caller caller)
{
	if (!survey_running(&survey)) {
		survey_started_ms = k_uptime_get();
		survey_forced_before = gap.forced;
	}
	survey_start(&survey, caller);
}

void core_survey_start(void)
{
	survey_join(SURVEY_FOR_LOOP);
}

static void reply_noise(const struct chan_survey *result)
{
	if (result != NULL) {
		log_event(DEVICE_NO_SLOT, DEVICE_NO_KIND,
			  (struct diag_detail){.tag = DIAG_DETAIL_NOISE});
	}
	for (size_t i = 0; i < noise_waiting; i++) {
		if (result == NULL) {
			diag_reply_error(&noise_requests[i], DIAG_ERROR_RADIO, 0);
			continue;
		}
		diag_reply(&noise_requests[i], payload,
			   diag_encode_noise(payload, DIAG_PAYLOAD_MAX, CHAN_FIRST, CHAN_SAMPLES,
					     &result->dbm[0][0], CHAN_COUNT * CHAN_SAMPLES),
			   DIAG_AFTER_NONE);
	}
	noise_waiting = 0;
}

static void survey_ended(uint8_t callers, const struct chan_survey *result)
{
	printk("survey %s in %lld ms, %u pieces past the wait bound\n", result ? "done" : "failed",
	       k_uptime_get() - survey_started_ms, gap.forced - survey_forced_before);
	if (callers & SURVEY_FOR_NOISE) {
		reply_noise(result);
	}
	if ((callers & SURVEY_FOR_LOOP) && loop->surveyed) {
		loop->surveyed(result, (uint64_t)k_uptime_get());
	}
}

static void poll_survey(void)
{
	int64_t now = k_uptime_get();
	struct survey_step st = survey_next(&survey, (uint64_t)now);
	uint8_t channels[SURVEY_PIECE_MAX];
	int8_t dbm[SURVEY_PIECE_MAX];
	uint8_t callers;

	if (st.kind != SURVEY_READ || !radiogap_allows(&gap, clock_now_us())) {
		return;
	}
	for (uint8_t i = 0; i < st.count; i++) {
		channels[i] = CHAN_FIRST + st.first + i;
	}
	/* Stopping the receiver drops the noise readings not yet taken. */
	take_noise();
	if (radio_sample(channels, st.count, dbm, true) != 0) {
		survey_ended(survey_fail(&survey), NULL);
		return;
	}
	callers = survey_read(&survey, dbm, (uint64_t)now);
	if (callers) {
		survey_ended(callers, &survey.result);
	}
}

void core_poll(void)
{
	bool suspended = usb_suspended();
	struct history_totals t;

	poll_receiver();
	usb_seen_live |= usb_live();
	if (suspended != usb_was_suspended) {
		if (usb_seen_live) {
			core_log_dongle(
				(struct diag_detail){.tag = suspended ? DIAG_DETAIL_USB_SUSPEND
								      : DIAG_DETAIL_USB_RESUME});
		}
		usb_was_suspended = suspended;
		if (loop->host_suspended) {
			loop->host_suspended(suspended);
		}
	}
	take_noise();
	scan();
	poll_survey();
	poll_noise_move();
	poll_move_request();
	lock_reports();
	for (uint8_t slot = 0; slot < DEVICE_SLOTS; slot++) {
		history_latency(&history, slot, reports_take_latency_max_us(&reports, slot));
	}
	unlock_reports(0);
	t = totals();
	history_tick(&history, k_uptime_get(), &t);
}

int core_set_channel(uint8_t channel)
{
	int err;

	if (!diag_protocol_has_esb(active)) {
		return -ENOTSUP;
	}
	take_noise();
	err = radio_set_channel(channel);
	if (err == 0 && loop->replies_dropped) {
		loop->replies_dropped((uint64_t)k_uptime_get());
	}
	return err;
}

int core_listen(uint8_t pipes)
{
	int err;

	if (!diag_protocol_has_esb(active)) {
		return -ENOTSUP;
	}
	take_noise();
	err = radio_listen(pipes);
	/* radio_listen drops the queued replies before the step that can fail. */
	if (loop->replies_dropped) {
		loop->replies_dropped((uint64_t)k_uptime_get());
	}
	return err;
}

static void clear(const struct diag_request *req)
{
	lock_reports();
	reports.merges = 0;
	memset(reports.latency, 0, sizeof(reports.latency));
	unlock_reports(0);
	atomic_clear(&rx_dropped);
	atomic_clear(&usb_retries);
	memset(counts, 0, sizeof(counts));
	memset(packets, 0, sizeof(packets));
	memset(gaps, 0, sizeof(gaps));
	memset(link_losses, 0, sizeof(link_losses));
	at_pairing = (struct history_totals){0};
	history_clear(&history, k_uptime_get(), &(struct history_totals){0});
	log_event(DEVICE_NO_SLOT, DEVICE_NO_KIND, (struct diag_detail){.tag = DIAG_DETAIL_CLEAR});
	diag_reply(req, NULL, 0, DIAG_AFTER_NONE);
}

static bool slot_asked(const struct diag_request *req, uint8_t *slot)
{
	*slot = req->data[0];
	if (*slot >= loop->slot_count) {
		diag_reply_error(req, DIAG_ERROR_NO_SUCH_DEVICE, 0);
		return false;
	}
	return true;
}

/* Requests are served one at a time, so their pages share one buffer. */
static union {
	struct history_minute minutes[DIAG_MINUTES_PER_PAGE];
	struct history_event events[DIAG_EVENTS_PER_PAGE];
	struct diag_watch_channel watch[CHANWATCH_MAX];
} page;

static void serve_minutes(const struct diag_request *req, uint8_t *payload)
{
	uint32_t first;
	uint8_t slot;
	size_t n;

	if (!slot_asked(req, &slot)) {
		return;
	}
	n = history_minutes(&history, req->arg, &first, page.minutes, ARRAY_SIZE(page.minutes));
	diag_reply(req, payload,
		   diag_encode_minutes(payload, DIAG_PAYLOAD_MAX, first, page.minutes, n, slot),
		   DIAG_AFTER_NONE);
}

static void serve_events(const struct diag_request *req, uint8_t *payload)
{
	uint32_t first;
	size_t n = history_events(&history, req->arg, &first, page.events, ARRAY_SIZE(page.events));

	diag_reply(req, payload, diag_encode_events(payload, DIAG_PAYLOAD_MAX, first, page.events, n),
		   DIAG_AFTER_NONE);
}

static void serve_noise(const struct diag_request *req)
{
	if (noise_waiting == ARRAY_SIZE(noise_requests)) {
		diag_reply_error(req, DIAG_ERROR_RADIO, 0);
		return;
	}
	noise_requests[noise_waiting++] = *req;
	survey_join(SURVEY_FOR_NOISE);
}

static void serve_watch(const struct diag_request *req, uint8_t *payload)
{
	uint64_t now = (uint64_t)k_uptime_get();
	int home = loop->home ? loop->home() : CHANMOVE_NO_HOME;
	int movable = loop->movable ? loop->movable(now) : CHANMOVE_NO_HOME;
	uint8_t threshold = threshold_bucket();
	const struct diag_watch_head head = {
		.home = home == CHANMOVE_NO_HOME ? 0 : (uint8_t)home,
		.threshold = threshold,
		.paused = movable == CHANMOVE_NO_HOME,
		.hold_left_ms = chanwatch_hold_left(&watch, now),
	};
	size_t n = chanwatch_report(&watch, threshold, page.watch);

	diag_reply(req, payload, diag_encode_watch(payload, DIAG_PAYLOAD_MAX, &head, page.watch, n),
		   DIAG_AFTER_NONE);
}

bool core_take_leds(uint8_t *leds)
{
	bool changed = atomic_clear(&leds_changed) != 0;

	*leds = (uint8_t)atomic_get(&host_leds);
	return changed;
}

void core_show_state(void)
{
	uint64_t now = (uint64_t)k_uptime_get();
	struct diag_slot slots[DEVICE_SLOTS] = {0};
	struct blink_state s = {
		.radio_failed = radio_failed,
		.usb_suspended = usb_suspended(),
		.pairing_open = loop->pairing(now),
	};

	loop->slots(slots, now);
	for (uint8_t i = 0; i < loop->slot_count; i++) {
		s.connected |= slots[i].ready;
		s.stored |= slots[i].stored;
	}
	indicator_set(blink_mode(s));
}

void core_mark_radio_failed(void)
{
	radio_failed = true;
}

bool core_radio_has_failed(void)
{
	return radio_failed;
}

static void usb_thread(void *a, void *b, void *c)
{
	enum report_iface iface = (enum report_iface)(uintptr_t)a;

	for (;;) {
		struct report_entry e;
		bool have;
		int err;

		lock_reports();
		have = reports_peek(&reports, iface, &e);
		if (have) {
			reports_pop(&reports, iface);
		}
		unlock_reports(0);
		if (!have) {
			k_sem_take(&reports_ready[iface], K_FOREVER);
			continue;
		}
		while ((err = usb_send(&e.report)) != 0 && usb_live()) {
			atomic_inc(&usb_retries);
			k_msleep(USB_RETRY_MS);
		}
		if (err == 0) {
			lock_reports();
			reports_delivered(&reports, &e, clock_now_us());
			unlock_reports(0);
		}
	}
}

K_THREAD_DEFINE(keyboard_tid, 1024, usb_thread, (void *)REPORT_IFACE_KEYBOARD, NULL, NULL, 5, 0,
		SYS_FOREVER_MS);
K_THREAD_DEFINE(extra_tid, 1024, usb_thread, (void *)REPORT_IFACE_EXTRA, NULL, NULL, 5, 0,
		SYS_FOREVER_MS);
K_THREAD_DEFINE(mouse_tid, 1024, usb_thread, (void *)REPORT_IFACE_MOUSE, NULL, NULL, 5, 0,
		SYS_FOREVER_MS);

static void on_usb_live(void)
{
	lock_reports();
	reports_set_live(&reports, usb_live());
	unlock_reports(ALL_IFACES);
}

static void on_usb_leds(uint8_t leds)
{
	atomic_set(&host_leds, leds);
	atomic_set(&leds_changed, 1);
}

/* The linker's GNU build ID note: a header, then the hash. */
extern const uint8_t build_id_note[];

void core_start(enum protocol protocol, const struct bootinfo *boot, uint32_t reset_cause)
{
	static const struct usb_callbacks usb_cb = {
		.on_live = on_usb_live,
		.on_leds = on_usb_leds,
		.on_diag_request = diag_on_request,
		.on_hidpp = on_usb_hidpp,
	};
	int err;

	active = protocol;
	boot_reset_cause = reset_cause;
	identity = (struct diag_identity){
		.commit_known = image_ident.commit_known,
		.dirty = image_ident.dirty,
		.image_start = CONFIG_FLASH_BASE_ADDRESS + CONFIG_FLASH_LOAD_OFFSET,
		.boot = *boot,
	};
	memcpy(identity.firmware_version, image_ident.firmware_version,
	       sizeof(identity.firmware_version));
	memcpy(identity.commit, image_ident.commit, sizeof(identity.commit));
	memcpy(identity.build_id, &build_id_note[BUILD_ID_NOTE_HEADER_LEN], sizeof(identity.build_id));
	reports_init(&reports);
	for (int iface = 0; iface < REPORT_IFACES; iface++) {
		k_sem_init(&reports_ready[iface], 0, 1);
	}
	err = usb_start(&usb_cb);
	if (err) {
		printk("usb start failed: %d\n", err);
		boot_set_failed(BOOT_USB, true);
	}
	k_thread_start(keyboard_tid);
	k_thread_start(extra_tid);
	k_thread_start(mouse_tid);
	watchdog_start();
}

uint32_t core_reset_cause(void)
{
	return boot_reset_cause;
}

void core_fill_status(struct diag_status *st, uint8_t slot)
{
	struct history_totals t = totals();
	struct report_latency l;
	uint32_t merges;

	lock_reports();
	merges = reports.merges;
	l = reports.latency[slot];
	unlock_reports(0);
	*st = (struct diag_status){
		.uptime_ms = (uint64_t)k_uptime_get(),
		.reset_cause = boot_reset_cause,
		.radio_failed = radio_failed,
		.protocol = active,
		.usb_live = usb_live(),
		.usb_suspended = usb_suspended(),
		.invalid = t.invalid,
		.dropped = t.dropped,
		.usb_retries = t.usb_retries,
		.slot_count = loop->slot_count,
		.slot = slot,
		.last_rssi = DIAG_NO_RSSI,
		.last_rx_age_ms = UINT32_MAX,
		.packets = t.packets[slot] - at_pairing.packets[slot],
		.gaps = t.gaps[slot] - at_pairing.gaps[slot],
		.link_losses = t.link_losses[slot] - at_pairing.link_losses[slot],
		.latency_average_us = reports_latency_average_us(&l),
		.latency_max_us = l.max_us,
		.battery = DEVICE_BATTERY_UNKNOWN,
	};
	loop->slots(st->slots, st->uptime_ms);
	st->merges = merges;
	st->surveys = counts[CORE_SURVEYS];
	st->minute_next = history.minute_next;
	st->minute_oldest = history.minute_oldest;
	st->events_total = history.events_total;
	st->events_oldest = history.events_oldest;
}

static void serve_status(const struct diag_request *req, uint8_t *payload)
{
	struct diag_status st;
	uint8_t slot;

	if (!slot_asked(req, &slot)) {
		return;
	}
	core_fill_status(&st, slot);
	loop->fill_status(&st, slot, st.uptime_ms);
	diag_reply(req, payload, diag_encode_status(payload, DIAG_PAYLOAD_MAX, &st), DIAG_AFTER_NONE);
}

static void serve_protocol(const struct diag_request *req)
{
	enum protocol want;
	uint8_t reply[2] = {active, 0};
	int err;

	if (req->arg == 0) {
		diag_reply(req, reply, sizeof(reply), DIAG_AFTER_NONE);
		return;
	}
	if (!protocol_from_arg(req->arg, &want)) {
		diag_reply_error(req, DIAG_ERROR_UNKNOWN_COMMAND, 0);
		return;
	}
	if (want == active) {
		diag_reply(req, reply, sizeof(reply), DIAG_AFTER_NONE);
		return;
	}
	/* A protocol saved without its rebooting reply takes effect at an unrelated later reboot. */
	if (!diag_reply_fits(sizeof(reply))) {
		return;
	}
	err = store_save_protocol(want);
	if (err) {
		printk("saving the protocol failed: %d\n", err);
		diag_reply_error(req, DIAG_ERROR_STORE, 0);
		return;
	}
	reply[1] = 1;
	diag_reply(req, reply, sizeof(reply), DIAG_AFTER_REBOOT);
}

static void serve_move(const struct diag_request *req)
{
	if (req->arg > UINT8_MAX) {
		diag_reply_error(req, DIAG_ERROR_BAD_CHANNELS, 0);
		return;
	}
	waiting_request = *req;
	request_waiting = true;
	request_wait_until = k_uptime_get() + MOVE_KEY_WAIT_MS;
	poll_move_request();
}

void core_reply_devices(const struct diag_request *req, const struct diag_device *d, size_t n)
{
	diag_reply(req, payload, diag_encode_devices(payload, sizeof(payload), d, n),
		   DIAG_AFTER_NONE);
}

void core_reply_heard(const struct diag_request *req, const struct diag_heard *h, size_t n)
{
	diag_reply(req, payload, diag_encode_heard(payload, sizeof(payload), h, n), DIAG_AFTER_NONE);
}

/* False for the active protocol's devices, which its loop lists. */
static bool serve_devices_elsewhere(const struct diag_request *req)
{
	const struct diag_device *devices;
	enum protocol of;
	size_t n;

	if (!protocol_from_arg(req->arg, &of)) {
		diag_reply_error(req, DIAG_ERROR_UNKNOWN_COMMAND, 0);
		return true;
	}
	if (of == active) {
		return false;
	}
	n = elsewhere_devices(of, &devices);
	core_reply_devices(req, devices, n);
	return true;
}

bool core_take_request(struct diag_request *out)
{
	while (diag_take_request(out)) {
		if (!diag_command_answered(out->command, active)) {
			diag_reply_error(out, DIAG_ERROR_WRONG_PROTOCOL, active);
			continue;
		}
		switch (out->command) {
		case DIAG_COMMAND_STATUS:
			serve_status(out, payload);
			break;
		case DIAG_COMMAND_PROTOCOL:
			serve_protocol(out);
			break;
		case DIAG_COMMAND_BOARD:
			diag_reply(out, payload,
				   diag_encode_board(payload, DIAG_PAYLOAD_MAX, image_ident.board,
						     image_ident.board_len, &identity),
				   DIAG_AFTER_NONE);
			break;
		case DIAG_COMMAND_REBOOT:
			diag_reply(out, NULL, 0, DIAG_AFTER_REBOOT);
			break;
		case DIAG_COMMAND_BOOTLOADER:
			diag_reply(out, NULL, 0, DIAG_AFTER_BOOTLOADER);
			break;
		case DIAG_COMMAND_RESET:
			diag_reply(out, NULL, 0, DIAG_AFTER_RESET);
			break;
		case DIAG_COMMAND_HISTORY:
			serve_minutes(out, payload);
			break;
		case DIAG_COMMAND_EVENTS:
			serve_events(out, payload);
			break;
		case DIAG_COMMAND_NOISE:
			serve_noise(out);
			break;
		case DIAG_COMMAND_CLEAR:
			clear(out);
			break;
		case DIAG_COMMAND_MOVE:
			serve_move(out);
			break;
		case DIAG_COMMAND_WATCH:
			serve_watch(out, payload);
			break;
		case DIAG_COMMAND_DEVICES:
			if (!serve_devices_elsewhere(out)) {
				return true;
			}
			break;
		default:
			return true;
		}
	}
	return false;
}
