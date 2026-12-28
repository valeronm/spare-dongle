#include <string.h>
#include <zephyr/kernel.h>
#include <zephyr/random/random.h>
#include <zephyr/sys/printk.h>
#include <nrfx.h>
#include "core.h"
#include "diag.h"
#include "radio.h"
#include "store.h"
#include "unifying.h"
#include "usb.h"

#define TICK_MS 10

_Static_assert(sizeof(((struct diag_status *)0)->name) >= UNIFYING_NAME_MAX, "status name");
_Static_assert(sizeof(((struct diag_status *)0)->keyboard_serial) == UNIFYING_SERIAL_LEN,
	       "status serial");

static struct unifying_session session;
static uint8_t next_nonce[UNIFYING_NONCE_LEN];

static enum device_kind kind_of(uint8_t place)
{
	return unifying_session_kind(&session, place);
}

static void print_hex(const char *label, const uint8_t *buf, size_t len)
{
	printk("%s", label);
	for (size_t i = 0; i < len; i++) {
		printk(" %02x", buf[i]);
	}
	printk("\n");
}

static struct {
	uint8_t key[16];
	uint8_t clear[16];
	uint8_t cipher[16];
} ecb_block;

static void aes_ecb(const uint8_t key[UNIFYING_KEY_LEN], const uint8_t in[UNIFYING_AES_BLOCK_LEN],
		    uint8_t out[UNIFYING_AES_BLOCK_LEN])
{
	memcpy(ecb_block.key, key, sizeof(ecb_block.key));
	memcpy(ecb_block.clear, in, sizeof(ecb_block.clear));
	NRF_ECB->EVENTS_ENDECB = 0;
	NRF_ECB->EVENTS_ERRORECB = 0;
	NRF_ECB->ECBDATAPTR = (uint32_t)(uintptr_t)&ecb_block;
	NRF_ECB->TASKS_STARTECB = 1;
	while (NRF_ECB->EVENTS_ENDECB == 0 && NRF_ECB->EVENTS_ERRORECB == 0) {
	}
	memcpy(out, ecb_block.cipher, sizeof(ecb_block.cipher));
}

static void on_paired(uint8_t place)
{
	const struct unifying_device *d = &session.pairing.devices[place];
	uint8_t record[UNIFYING_RECORD_LEN];
	int err;

	unifying_record_of(&session.pairing, place, record);
	err = store_save_unifying(place, record, sizeof(record));
	printk("pairing saved in place %u: %d\n", place, err);
	if (err == 0) {
		unifying_session_saved(&session, place);
	}
	core_slot_paired(place);
	core_log(place, kind_of(place),
		 (struct diag_detail){.tag = DIAG_DETAIL_UNIFYING_PAIRED,
				      .UNIFYING_PAIRED = {.wpid = {d->wpid[0], d->wpid[1]},
							  .kind = d->type,
							  .store_err = err}});
}

/* A device is stored before the host is told of it: it expects each step of its pairing
 * answered within milliseconds, faster than the host asks to pair it. */
static void report_found(uint8_t place)
{
	const struct unifying_device *d = &session.pairing.devices[place];
	struct receiver_found f = {.kind = kind_of(place), .number = receiver_number_of(place)};
	uint8_t addr[DIAG_ADDR_LEN];

	unifying_list_address(&session.pairing, place, addr);
	memcpy(f.addr, addr, sizeof(f.addr));
	receiver_copy_name(f.name, (const char *)d->name, sizeof(d->name));
	core_receiver_found(&f);
}

static int listen(uint8_t pipes)
{
	int err = core_listen(pipes);

	if (err) {
		printk("listening on pipes %02x failed: %d\n", pipes, err);
	}
	return err;
}

static void report_pairing(enum unifying_rx_event event, const uint8_t *reply, size_t n)
{
	const struct unifying_attempt *a = &session.pairing.attempt;

	switch (event) {
	case UNIFYING_RX_ANSWERED_1:
		printk("request 1: id %02x wpid %02x%02x type %02x caps %02x\n", a->id,
		       a->dev.wpid[0], a->dev.wpid[1], a->dev.type, a->caps);
		print_hex("reply", reply, n);
		break;
	case UNIFYING_RX_ANSWERED_2:
		printk("request 2: id %02x\n", a->id);
		break;
	case UNIFYING_RX_PAIRED:
		printk("request 3: name \"%.*s\", paired\n", UNIFYING_NAME_MAX, a->dev.name);
		break;
	default:
		break;
	}
}

static void report_refusal(const struct rx_item *item)
{
	const struct unifying_refusal *r = unifying_last_refusal(&session.pairing);

	print_hex(r->why == HISTORY_UNIFYING_REFUSED_DEVICE_TYPE
			  ? "request 1 refused, a device type that does not pair:"
			  : "request 1 refused, not Unifying-compatible:",
		  item->data, item->len);
	core_log_dongle((struct diag_detail){.tag = DIAG_DETAIL_UNIFYING_REFUSED,
					     .UNIFYING_REFUSED = {.wpid = {r->wpid[0], r->wpid[1]},
								  .kind = r->type,
								  .why = r->why}});
}

static void queue_send(const struct unifying_send *send)
{
	uint8_t pipe = unifying_place_pipe(send->place);
	uint32_t frames = radio_frames_received(pipe);
	int err = radio_reply(pipe, send->bytes, send->len);

	if (send->frame == UNIFYING_QUEUED_LED) {
		if (err == 0) {
			unifying_session_led_queued(&session, send->place, send->leds, frames);
		}
		return;
	}
	if (err) {
		printk("queueing HID++ request failed: %d\n", err);
		unifying_session_hidpp_unqueued(&session, send->place);
		return;
	}
	unifying_session_hidpp_queued(&session, send->place, frames);
}

static uint8_t link_up_kind(enum unifying_heard h)
{
	switch (h) {
	case UNIFYING_HEARD_WOKE:
		return HISTORY_UP_WOKE;
	case UNIFYING_HEARD_AGAIN:
		return HISTORY_UP_AGAIN;
	default:
		return HISTORY_UP_FIRST;
	}
}

static void log_hidpp_event(uint8_t place, const struct hidpp_event *e)
{
	if (e->pending) {
		core_log(place, kind_of(place), e->detail);
	}
}

/* A mouse report's wheel arrives in the mouse's steps and leaves in the PC's. */
static void submit(uint8_t place, const struct report *report, const uint32_t *received_us)
{
	struct report r = *report;

	if (r.tag == REPORT_MOUSE) {
		r.mouse.wheel = unifying_session_wheel(&session, place, r.mouse.wheel,
						       usb_mouse_wheel_steps());
	}
	core_submit(place, &r, received_us);
}

static void apply_frame(const struct unifying_frame_out *out, const struct rx_item *item)
{
	if (out->invalid) {
		core_count(CORE_INVALID);
	} else if (out->place != UNIFYING_NO_PLACE &&
		   item->pipe == unifying_place_pipe(out->place)) {
		core_packet(out->place);
		core_rssi(out->place, item->rssi);
	}
	if (out->listen) {
		listen(out->pipes);
	}
	if (out->heard != UNIFYING_HEARD_NONE) {
		core_log(out->place, kind_of(out->place),
			 (struct diag_detail){.tag = DIAG_DETAIL_LINK_UP,
					      .LINK_UP = {.channel = session.channel,
							  .rssi = item->rssi,
							  .up = link_up_kind(out->heard),
							  .down_ms = out->down_ms}});
	}
	if (out->reconnected) {
		core_log(out->place, kind_of(out->place),
			 (struct diag_detail){.tag = DIAG_DETAIL_RECONNECT,
					      .RECONNECT = {.release_all = out->release}});
	}
	if (out->attack_started) {
		core_log(out->place, kind_of(out->place),
			 (struct diag_detail){.tag = DIAG_DETAIL_ATTACK});
	}
	if (out->event == UNIFYING_RX_ANSWERED_1) {
		sys_rand_get(next_nonce, sizeof(next_nonce));
	}
	if (out->event == UNIFYING_RX_REFUSED) {
		report_refusal(item);
	}
	if (out->reply_len != 0) {
		int err = radio_reply(out->reply_pipe, out->reply, out->reply_len);

		if (err) {
			printk("queueing reply failed: %d\n", err);
		}
		report_pairing(out->event, out->reply, out->reply_len);
	}
	if (out->event == UNIFYING_RX_PAIRED) {
		on_paired(out->paired_place);
		report_found(out->paired_place);
	}
	if (out->release) {
		core_release_device(out->place);
	}
	for (size_t i = 0; i < out->reports; i++) {
		submit(out->place, &out->report[i], &item->received_us);
	}
	if (out->diverted) {
		core_submit_diverted(out->place, out->diverted_usage, &item->received_us);
	}
	if (out->place != UNIFYING_NO_PLACE) {
		log_hidpp_event(out->place, &out->hidpp_event);
	}
	if (out->for_host.number != 0) {
		core_hidpp_to_host(out->for_host.number, &out->for_host.m);
	}
}

static void send_unanswered(const struct unifying_host_msg *unanswered)
{
	if (unanswered->number != 0) {
		core_hidpp_unanswered(unanswered->number, &unanswered->m);
	}
}

static void pairing_ended(void)
{
	core_log_pairing_closed();
	core_receiver_pairing_ended();
}

static void apply_tick(const struct unifying_tick_out *out)
{
	if (out->listen) {
		listen(out->pipes);
	}
	if (out->attempt_expired) {
		printk("pairing timed out\n");
		core_log_dongle(
			(struct diag_detail){.tag = DIAG_DETAIL_PAIRING_TIMEOUT,
					     .PAIRING_TIMEOUT = {.step = out->expired_step}});
	}
	if (out->window_closed) {
		pairing_ended();
	}
	if (out->set_channel) {
		core_set_channel(out->channel);
	}
}

static void apply_place(uint8_t place, const struct unifying_place_out *out)
{
	if (out->release == UNIFYING_RELEASE_KEYS) {
		core_release_device_keys(place);
	} else if (out->release == UNIFYING_RELEASE_ALL) {
		core_release_device(place);
	}
	if (out->send.len != 0) {
		queue_send(&out->send);
	}
	if (out->went_silent) {
		core_log(place, kind_of(place),
			 (struct diag_detail){.tag = DIAG_DETAIL_LINK_LOST,
					      .LINK_LOST = {.rssi = session.places[place].rssi,
							    .since_input_s = core_since_input_s(place),
							    .gap_ms = out->silent_ms}});
	}
	send_unanswered(&out->unanswered);
	log_hidpp_event(place, &out->hidpp_event);
}

static void tick(uint64_t now, bool leds_changed, uint8_t leds)
{
	struct unifying_tick_out out;

	unifying_session_want_hires(&session, usb_mouse_hires());
	unifying_session_tick(&session, now, leds_changed, leds, &out);
	apply_tick(&out);
	for (uint8_t place = 0; place < UNIFYING_PLACES; place++) {
		struct unifying_place_out place_out;

		unifying_session_tick_place(&session, place, now,
					    radio_frames_received(unifying_place_pipe(place)),
					    &place_out);
		apply_place(place, &place_out);
	}
}

static struct radio_config unifying_radio(const struct unifying_receiver *r, uint8_t channel)
{
	const uint8_t *pairing = unifying_pairing_address;

	struct radio_config rc = {
		.rate = RADIO_2MBPS,
		.crc = RADIO_CRC_16,
		.base0 = {pairing[3], pairing[2], pairing[1], pairing[0]},
		.base1 = {r->base[3], r->base[2], r->base[1], r->base[0]},
		.pipes = UNIFYING_PIPES,
		.channel = channel,
		.noise = true,
	};

	_Static_assert(sizeof(rc.prefixes) == UNIFYING_PIPES, "one prefix per pipe");
	unifying_prefixes(rc.prefixes);
	return rc;
}

static int home(void)
{
	return unifying_session_home(&session);
}

static int movable(uint64_t now_ms)
{
	ARG_UNUSED(now_ms);
	return unifying_session_movable(&session);
}

static void frames_received(uint32_t frames[UNIFYING_PLACES])
{
	for (uint8_t place = 0; place < UNIFYING_PLACES; place++) {
		frames[place] = radio_frames_received(unifying_place_pipe(place));
	}
}

static void replies_dropped(uint64_t now_ms)
{
	uint32_t frames[UNIFYING_PLACES];

	frames_received(frames);
	unifying_session_replies_dropped(&session, frames, now_ms);
}

static enum chanmove_result move_on_request(uint8_t channel, uint8_t *from, uint64_t now_ms)
{
	*from = session.channel;
	return unifying_session_move(&session, channel, now_ms);
}

static bool pairing(uint64_t now_ms)
{
	return unifying_pairing_window_open(&session.pairing, now_ms);
}

_Static_assert(UNIFYING_PLACES <= DEVICE_SLOTS, "a slot per place");

static void slots(struct diag_slot *out, uint64_t now_ms)
{
	for (uint8_t place = 0; place < UNIFYING_PLACES; place++) {
		out[place] = (struct diag_slot){
			.kind = kind_of(place),
			.stored = session.pairing.stored[place],
			.ready = unifying_session_place_connected(&session, place, now_ms),
			.used_last = unifying_session_used_last(&session, place, now_ms),
		};
	}
}

static void fill_status(struct diag_status *st, uint8_t slot, uint64_t now_ms)
{
	const struct unifying_place *k = &session.places[slot];

	unifying_pairing_status(&session.pairing, now_ms, st);
	st->channel = session.channel;
	if (k->heard) {
		st->last_rssi = k->rssi;
		st->last_rx_age_ms = core_rx_age_ms(now_ms, k->link.last_ms);
	}
	if (session.pairing.stored[slot]) {
		const struct unifying_device *d = &session.pairing.devices[slot];

		memcpy(st->keyboard_id, d->wpid, sizeof(d->wpid));
		memcpy(st->keyboard_serial, d->serial, sizeof(st->keyboard_serial));
		st->keyboard_type = d->type;
		memcpy(st->name, d->name, sizeof(d->name));
		st->battery = k->battery;
	}
}

static void send_devices(const struct diag_request *req)
{
	struct diag_device devices[UNIFYING_PLACES];

	core_reply_devices(req, devices, unifying_list(&session.pairing, devices));
}

/* cause is a HISTORY_FORGOTTEN_* value. A store failure keeps the device; a radio failure comes
 * after it is forgotten. *unanswered is reported after the caller's own answer. */
static enum diag_error forget_place(uint8_t place, uint8_t cause,
				    struct unifying_host_msg *unanswered)
{
	struct unifying_forget_out out;
	enum device_kind kind = kind_of(place);
	uint8_t addr[DIAG_ADDR_LEN];
	int radio_err = 0;
	int listen_err;

	unanswered->number = 0;
	if (store_delete_unifying(place) != 0) {
		return DIAG_ERROR_STORE;
	}
	unifying_list_address(&session.pairing, place, addr);
	unifying_session_forget(&session, place, &out);
	if (out.set_channel) {
		radio_err = core_set_channel(out.channel);
	}
	listen_err = listen(out.pipes);
	if (out.release) {
		core_release_device(place);
	}
	*unanswered = out.unanswered;
	core_log_keyboard_forgotten(kind, addr, cause);
	if (out.window_closed) {
		pairing_ended();
	}
	return radio_err != 0 || listen_err != 0 ? DIAG_ERROR_RADIO : 0;
}

static void forget_earlier_pairings(uint8_t earlier)
{
	for (uint8_t place = 0; place < UNIFYING_PLACES; place++) {
		struct unifying_host_msg unanswered;

		if (!(earlier & 1u << place)) {
			continue;
		}
		if (forget_place(place, HISTORY_FORGOTTEN_PAIRED_AGAIN, &unanswered) ==
		    DIAG_ERROR_STORE) {
			printk("forgetting the earlier pairing in place %u failed\n", place);
		}
		send_unanswered(&unanswered);
	}
}

static void forget_keyboard(const struct diag_request *req)
{
	uint8_t place = unifying_find_place(&session.pairing, req->data);
	struct unifying_host_msg unanswered;
	enum diag_error err;

	if (place == UNIFYING_NO_PLACE) {
		diag_reply_error(req, DIAG_ERROR_NO_SUCH_DEVICE, 0);
		return;
	}
	err = forget_place(place, HISTORY_FORGOTTEN_ON_REQUEST, &unanswered);
	if (err != 0) {
		diag_reply_error(req, err, 0);
	} else {
		diag_reply(req, NULL, 0, DIAG_AFTER_NONE);
	}
	send_unanswered(&unanswered);
}

static bool open_pairing(uint64_t now)
{
	if (!unifying_session_open_pairing(&session, now)) {
		return false;
	}
	core_log_pairing_opened(DIAG_PAIR_WINDOW_MS);
	return true;
}

static void serve_diag(const struct diag_request *req, uint64_t now)
{
	switch (req->command) {
	case DIAG_COMMAND_DEVICES:
		send_devices(req);
		break;
	case DIAG_COMMAND_FORGET:
		forget_keyboard(req);
		break;
	case DIAG_COMMAND_PAIR:
		if (!open_pairing(now)) {
			diag_reply_error(req, DIAG_ERROR_LIST_FULL, 0);
			break;
		}
		diag_reply(req, NULL, 0, DIAG_AFTER_NONE);
		break;
	default:
		diag_reply_error(req, DIAG_ERROR_UNKNOWN_COMMAND, 0);
		break;
	}
}

static void receiver_view(struct receiver_view *v, uint64_t now_ms)
{
	unifying_session_view(&session, now_ms, v);
}

static enum hidchan_host_result receiver_forward(uint8_t number, const struct hidpp_msg *request,
						 struct hidpp_msg *reply, uint64_t now_ms)
{
	return unifying_session_from_host(&session, number, request, now_ms, reply);
}

/* The receiver lists only stored places, numbered as unifying_session_view numbers them. */
static void receiver_forget(uint8_t number)
{
	struct unifying_host_msg unanswered;
	uint8_t place;
	enum diag_error err;

	if (!receiver_index_of(number, &place)) {
		core_receiver_forgotten(RECEIVER_FORGET_FAILED);
		return;
	}
	err = forget_place(place, HISTORY_FORGOTTEN_ON_REQUEST, &unanswered);
	core_receiver_forgotten(err == DIAG_ERROR_STORE ? RECEIVER_FORGET_FAILED
							: RECEIVER_FORGOTTEN);
	send_unanswered(&unanswered);
}

/* A found device is already paired, so the host never asks to pair one. */
static bool receiver_act(enum receiver_action action, uint64_t now_ms)
{
	switch (action) {
	case RECEIVER_ACT_DISCOVER:
		return open_pairing(now_ms);
	case RECEIVER_ACT_STOP_DISCOVERY:
		if (unifying_pairing_window_open(&session.pairing, now_ms)) {
			unifying_pairing_close(&session.pairing);
			core_log_pairing_closed();
		}
		return true;
	case RECEIVER_ACT_PAIR:
	case RECEIVER_ACT_STOP_PAIRING:
	case RECEIVER_ACT_NONE:
		break;
	}
	return false;
}

static const struct core_loop loop = {
	.home = home,
	.take_noise = core_take_radio_noise,
	.slot_count = UNIFYING_PLACES,
	.slots = slots,
	.fill_status = fill_status,
	.movable = movable,
	.candidates = unifying_session_channels,
	.replies_dropped = replies_dropped,
	.move = move_on_request,
	.pairing = pairing,
	.receiver_view = receiver_view,
	.receiver_forward = receiver_forward,
	.receiver_forget = receiver_forget,
	.receiver_act = receiver_act,
};

FUNC_NORETURN void unifying_run(int store_err)
{
	uint32_t raw = NRF_FICR->DEVICEID[0] ^ NRF_FICR->DEVICEID[1];
	struct radio_config rc;
	struct unifying_receiver receiver = {.wpid = {0x88, 0x02}};
	uint8_t record[UNIFYING_RECORD_LEN];
	uint32_t reported_drops = 0;

	core_start_history(&loop);
	memcpy(receiver.base, &raw, sizeof(receiver.base));
	unifying_session_init(&session, &receiver);
	if (store_err == 0) {
		store_delete_single_unifying();
	}
	for (uint8_t place = 0; store_err == 0 && place < UNIFYING_PLACES; place++) {
		if (store_load_unifying(place, record, sizeof(record))) {
			unifying_session_restore(&session, place, record);
			printk("restored the %s in place %u\n", device_kind_name(kind_of(place)),
			       place);
		}
	}
	sys_rand_get(next_nonce, sizeof(next_nonce));

	rc = unifying_radio(&receiver, session.channel);
	core_start_radio(&rc);
	listen(unifying_listen_pipes(&session.pairing));
	print_hex("unifying receiver, base address", receiver.base, sizeof(receiver.base));
	if (store_err == 0 &&
	    unifying_session_open_pairing_at_start(&session, (uint64_t)k_uptime_get())) {
		core_log_pairing_opened(DIAG_PAIR_WINDOW_MS);
	}

	for (;;) {
		struct unifying_frame_out frame_out;
		struct diag_request req;
		struct rx_item item;
		uint32_t dropped;
		uint8_t leds;
		bool changed;
		bool got = core_take_rx(&item, K_MSEC(TICK_MS));
		uint64_t now = (uint64_t)k_uptime_get();

		if (got) {
			unifying_session_taken(&session, unifying_pipe_place(item.pipe),
					       radio_frames_received(item.pipe), now);
		}
		if (got && unifying_session_frame(&session, item.pipe, item.data, item.len, item.rssi,
						  now, next_nonce, aes_ecb, &frame_out)) {
			apply_frame(&frame_out, &item);
			forget_earlier_pairings(frame_out.earlier);
		}
		changed = core_take_leds(&leds);
		core_poll();
		/* core_poll calls into session with its own time. */
		now = (uint64_t)k_uptime_get();
		tick(now, changed, leds);
		while (core_take_request(&req)) {
			serve_diag(&req, now);
		}
		dropped = core_rx_dropped();
		/* A clear request zeroes the drop count. */
		if (dropped > reported_drops) {
			printk("receive queue full, %u frames dropped\n", dropped - reported_drops);
		}
		reported_drops = dropped;
		core_show_state();
		core_watchdog_feed();
	}
}
