#include <string.h>
#include "unifying.h"

#define REPORT_MEDIA 0x03
#define MEDIA_FRAME_LEN 10
#define REPORT_POINTER 0x02
#define POINTER_FRAME_LEN 10
#define PLAINTEXT_MARKER 0xc9
#define REPORT_KEEPALIVE 0x40
#define REPORT_SET_KEEPALIVE 0x0f
#define KEEPALIVE_LEN 5
#define SET_KEEPALIVE_LEN 10
#define RETRY_MIN_MS 100U
#define RETRY_MAX_MS (2U * UNIFYING_KEEPALIVE_DEFAULT_MS)
#define CONNECT_SHORT_LEN 10
#define HIDPP_SHORT_FRAME_LEN 10

void unifying_link_reset(struct unifying_link *l)
{
	*l = (struct unifying_link){.keepalive_ms = UNIFYING_KEEPALIVE_DEFAULT_MS};
}

static bool is_connect_frame(const struct unifying_frame *f, uint8_t device_octet)
{
	const uint8_t *frame = f->bytes;
	bool shape = (f->len == UNIFYING_FRAME_MAX && frame[1] == 0x51 && frame[3] == 0x04) ||
		     (f->len == CONNECT_SHORT_LEN && frame[1] == 0x4f && frame[3] == 0x00);

	return shape && frame[2] == 0x07 && frame[0] == device_octet;
}

static bool keys_held(const struct unifying_link *l)
{
	return l->keyboard_down || l->media_down || l->divert_down;
}

static bool any_held(const struct unifying_link *l)
{
	return keys_held(l) || l->buttons_down;
}

static void forget_keys(struct unifying_link *l)
{
	l->keyboard_down = false;
	l->media_down = false;
	l->divert_down = false;
}

static void forget_held(struct unifying_link *l)
{
	forget_keys(l);
	l->buttons_down = false;
}

bool unifying_link_reconnect(struct unifying_link *l, uint8_t device_octet,
			     const struct unifying_frame *f)
{
	bool held = any_held(l);

	if (!is_connect_frame(f, device_octet)) {
		return false;
	}
	l->synced = false;
	l->next_counter = 0;
	l->has_candidate = false;
	forget_held(l);
	return held;
}

static void counter_block(const uint8_t *frame, uint8_t block[UNIFYING_AES_BLOCK_LEN])
{
	static const uint8_t head[7] = {0x04, 0x14, 0x1d, 0x1f, 0x27, 0x28, 0x0d};
	static const uint8_t tail[5] = {0x0a, 0x0d, 0x13, 0x26, 0x0e};

	memcpy(block, head, sizeof(head));
	memcpy(&block[sizeof(head)], &frame[10], 4);
	memcpy(&block[sizeof(head) + 4], tail, sizeof(tail));
}

static bool beyond_window(const struct unifying_link *l, uint64_t counter)
{
	return counter >= l->next_counter + UNIFYING_COUNTER_WINDOW;
}

enum verdict {
	REFUSE,
	HOLD,
	TYPE,
};

struct classified {
	enum verdict verdict;
	bool types_candidate;
};

/* A held jump is never typed itself; only the frame that confirms it is. */
static struct classified classify(const struct unifying_link *l, uint64_t counter, bool release,
				  bool attack)
{
	bool confirms = l->has_candidate && counter == l->candidate.counter + 1;

	if (l->synced && !attack) {
		return (struct classified){
			.verdict = confirms || !beyond_window(l, counter) ? TYPE : HOLD};
	}
	if (attack && (l->synced ? !confirms && beyond_window(l, counter) : !release)) {
		return (struct classified){.verdict = REFUSE};
	}
	return (struct classified){
		.verdict = release || (confirms && !attack) ? TYPE : HOLD,
		.types_candidate = confirms,
	};
}

static void type(struct unifying_link *l, const struct report *r, uint64_t next_counter,
		 struct report *out)
{
	l->synced = true;
	l->next_counter = next_counter;
	l->keyboard_down = !reports_keys_empty(r);
	*out = *r;
}

size_t unifying_keystroke(struct unifying_link *l, const uint8_t key[UNIFYING_KEY_LEN],
			  const struct unifying_frame *f, uint64_t now_ms, unifying_aes_fn aes,
			  struct report out[UNIFYING_KEYSTROKE_REPORTS])
{
	const uint8_t *frame = f->bytes;
	uint8_t block[UNIFYING_AES_BLOCK_LEN], stream[UNIFYING_AES_BLOCK_LEN];
	uint8_t p[REPORT_KEYBOARD_LEN];
	struct report r;
	bool attack = now_ms < l->attack_until_ms;
	struct classified c;
	uint64_t counter;
	size_t n = 0;

	if (!unifying_is_encrypted_keyboard(f)) {
		return 0;
	}
	if (!attack && l->candidate.held_in_attack) {
		l->has_candidate = false;
	}
	counter = (uint64_t)frame[10] << 24 | (uint64_t)frame[11] << 16 | (uint64_t)frame[12] << 8 |
		  frame[13];
	if (counter < l->next_counter || counter >= UNIFYING_COUNTER_LIMIT) {
		/* Only a jump, held with a counter known and no attack, survives a refused frame. */
		if (!l->synced || attack) {
			l->has_candidate = false;
		}
		l->refused++;
		return 0;
	}
	counter_block(frame, block);
	aes(key, block, stream);
	for (size_t i = 0; i < sizeof(p); i++) {
		p[i] = frame[2 + i] ^ stream[i];
	}
	if (p[7] != PLAINTEXT_MARKER) {
		l->has_candidate = false;
		l->attack_until_ms = now_ms + UNIFYING_ATTACK_MS;
		l->refused++;
		return 0;
	}
	r = reports_held_keys(p[0], &p[1]);
	c = classify(l, counter, reports_keys_empty(&r), attack);
	if (c.verdict == REFUSE) {
		l->refused++;
	}
	if (c.types_candidate) {
		type(l, &l->candidate.report, counter, &out[n++]);
	}
	l->has_candidate = c.verdict == HOLD;
	if (c.verdict == HOLD) {
		l->candidate = (struct unifying_candidate){
			.counter = counter, .report = r, .held_in_attack = attack};
	} else if (c.verdict == TYPE) {
		type(l, &r, counter + 1, &out[n++]);
	}
	return n;
}

bool unifying_media_report(struct unifying_link *l, const struct unifying_frame *f,
			   struct report *out)
{
	uint16_t usage;

	if (!unifying_frame_shaped(f, MEDIA_FRAME_LEN, REPORT_MEDIA)) {
		return false;
	}
	usage = f->bytes[2] | f->bytes[3] << 8;
	*out = (struct report){.tag = REPORT_CONSUMER, .consumer = usage};
	out->consumer = report_usage_declared(out) ? usage : 0;
	l->media_down = out->consumer != 0;
	return true;
}

static int16_t signed_12_bit(unsigned value)
{
	return (int16_t)((int)(value ^ 0x800) - 0x800);
}

bool unifying_pointer_report(const struct unifying_frame *f, struct report *out)
{
	const uint8_t *b = f->bytes;

	if (!unifying_frame_shaped(f, POINTER_FRAME_LEN, REPORT_POINTER)) {
		return false;
	}
	*out = (struct report){
		.tag = REPORT_MOUSE,
		.mouse = {.buttons = b[2],
			  .x = signed_12_bit(b[4] | (b[5] & 0x0fu) << 8),
			  .y = signed_12_bit(b[5] >> 4 | (unsigned)b[6] << 4),
			  .wheel = (int8_t)b[7],
			  .pan = (int8_t)b[8]}};
	return true;
}

static bool is_hidpp(const struct unifying_frame *f)
{
	return unifying_frame_shaped(f, HIDPP_SHORT_FRAME_LEN, HIDPP_SHORT_REPORT_ID) ||
	       unifying_frame_shaped(f, UNIFYING_FRAME_MAX, HIDPP_LONG_REPORT_ID);
}

/* A frame carries the message from byte 2 up to its checksum. */
#define HIDPP_FRAME_OVERHEAD 3

static size_t hidpp_frame(const struct hidpp_msg *m, uint8_t out[UNIFYING_FRAME_MAX])
{
	size_t len = m->is_long ? UNIFYING_FRAME_MAX : HIDPP_SHORT_FRAME_LEN;

	memset(out, 0, UNIFYING_FRAME_MAX);
	out[1] = m->is_long ? HIDPP_LONG_REPORT_ID : HIDPP_SHORT_REPORT_ID;
	hidpp_msg_write(m, &out[2], len - HIDPP_FRAME_OVERHEAD);
	return unifying_frame_seal(out, len);
}

static size_t hidpp_request_frame(struct hidchan *c, uint8_t device_index, uint64_t now_ms,
				  uint8_t out[UNIFYING_FRAME_MAX])
{
	struct hidpp_msg m;

	return hidchan_next(c, device_index, now_ms, &m) ? hidpp_frame(&m, out) : 0;
}

static void hidpp_rx_frame(struct unifying_place *k, uint8_t place,
			   const struct unifying_frame *f, struct unifying_frame_out *out)
{
	struct hidpp_msg m;
	struct hidchan_rx rx;

	if (!is_hidpp(f)) {
		return;
	}
	hidpp_msg_read(&f->bytes[2], f->len - HIDPP_FRAME_OVERHEAD, f->len == UNIFYING_FRAME_MAX,
		       &m);
	hidchan_rx(&k->chan, &k->battery, &m, &rx);
	if (rx.for_host) {
		out->for_host = (struct unifying_host_msg){receiver_number_of(place), rx.host};
	}
	if (!rx.diverted) {
		return;
	}
	k->link.divert_down = rx.usage != 0;
	out->diverted = true;
	out->diverted_usage = rx.usage;
}

void unifying_led_want(struct unifying_led *led, uint8_t leds)
{
	led->wanted = leds;
	if (!led->has_sent) {
		led->resend = true;
	}
}

void unifying_led_resend(struct unifying_led *led)
{
	led->resend = true;
}

bool unifying_led_due(const struct unifying_led *led, uint8_t *leds)
{
	if (!led->resend && led->wanted == led->sent) {
		return false;
	}
	*leds = led->wanted;
	return true;
}

void unifying_led_sent(struct unifying_led *led, uint8_t leds)
{
	led->sent = leds;
	led->has_sent = true;
	led->resend = false;
}

static uint16_t keepalive_timeout(const struct unifying_frame *f)
{
	const uint8_t *frame = f->bytes;

	if (f->len == KEEPALIVE_LEN && frame[1] == REPORT_KEEPALIVE) {
		return (uint16_t)(frame[2] << 8 | frame[3]);
	}
	if (unifying_frame_shaped(f, SET_KEEPALIVE_LEN, REPORT_SET_KEEPALIVE) && frame[2] == 0x00) {
		return (uint16_t)(frame[3] << 8 | frame[4]);
	}
	return 0;
}

void unifying_link_heard(struct unifying_link *l, uint64_t now_ms)
{
	l->last_ms = now_ms;
}

void unifying_link_keepalive(struct unifying_link *l, const struct unifying_frame *f)
{
	uint16_t timeout = keepalive_timeout(f);

	if (timeout != 0) {
		l->keepalive_ms = timeout;
	}
}

bool unifying_link_silent(struct unifying_link *l, uint64_t now_ms)
{
	bool silent = keys_held(l) && now_ms - l->last_ms > 2 * (uint64_t)l->keepalive_ms;

	if (silent) {
		forget_keys(l);
	}
	return silent;
}

/* A keyboard heard after the last move, which search_until_ms dates, has found the receiver. */
static bool found_after_move(const struct unifying_session *s, const struct unifying_place *k)
{
	return k->link.last_ms + UNIFYING_MOVE_SEARCH_MS > s->search_until_ms;
}

/* A busy keyboard shortens its keep-alive to tens of milliseconds, too short to judge silence by. */
static bool quiet_too_long(const struct unifying_session *s, uint8_t place, uint64_t now_ms)
{
	const struct unifying_place *k = &s->places[place];
	uint64_t since = k->link.last_ms;
	uint16_t keepalive = k->link.keepalive_ms;

	if (keepalive < UNIFYING_KEEPALIVE_DEFAULT_MS) {
		keepalive = UNIFYING_KEEPALIVE_DEFAULT_MS;
	}

	if (!found_after_move(s, k)) {
		since = s->search_until_ms;
	}

	/* search_until_ms can lie after now_ms. */
	if (now_ms <= since) {
		return false;
	}
	return now_ms - since >= 2 * (uint64_t)keepalive;
}

/* An idle keyboard takes a request only with its next keep-alive frame. A moving M720's keep-alive
 * of 8 ms is shorter than a device needs to answer, and a forged one, sent in the clear, can set any
 * value. */
static uint32_t link_retry_ms(const struct unifying_link *l)
{
	uint32_t retry = 2U * l->keepalive_ms;

	if (retry < RETRY_MIN_MS) {
		return RETRY_MIN_MS;
	}
	return retry > RETRY_MAX_MS ? RETRY_MAX_MS : retry;
}

/* Hands a host request the channel holds to the caller, to be answered with an error. */
static void drop_host(struct unifying_place *k, uint8_t place, struct unifying_host_msg *out)
{
	if (hidchan_drop(&k->chan, &out->m)) {
		out->number = receiver_number_of(place);
	}
}

static void place_reset(struct unifying_session *s, uint8_t place)
{
	struct unifying_place *k = &s->places[place];

	*k = (struct unifying_place){0};
	unifying_link_reset(&k->link);
	hidchan_init(&k->chan, unifying_session_kind(s, place), link_retry_ms(&k->link));
	k->battery = DEVICE_BATTERY_UNKNOWN;
}

void unifying_session_init(struct unifying_session *s, const struct unifying_receiver *r)
{
	memset(s, 0, sizeof(*s));
	s->receiver = *r;
	for (uint8_t place = 0; place < UNIFYING_PLACES; place++) {
		place_reset(s, place);
	}
	s->channel = diag_unifying_channels[s->sweep.index];
}

void unifying_session_restore(struct unifying_session *s, uint8_t place,
			      const uint8_t record[UNIFYING_RECORD_LEN])
{
	if (place >= UNIFYING_PLACES) {
		return;
	}
	unifying_record_restore(&s->pairing, place, record);
	place_reset(s, place);
}

void unifying_session_forget(struct unifying_session *s, uint8_t place,
			     struct unifying_forget_out *out)
{
	uint8_t channel = s->channel;

	*out = (struct unifying_forget_out){0};
	out->pipes = unifying_listen_pipes(&s->pairing);
	if (place >= UNIFYING_PLACES) {
		return;
	}
	out->release = any_held(&s->places[place].link);
	unifying_pairing_forget(&s->pairing, place);
	drop_host(&s->places[place], place, &out->unanswered);
	place_reset(s, place);
	if (!unifying_has_device(&s->pairing)) {
		struct unifying_receiver r = s->receiver;
		struct unifying_refusals refusals = s->pairing.refusals;
		struct pairwin window;
		uint8_t leds = s->leds;

		out->window_closed = unifying_pairing_end_attempt(&s->pairing);
		window = s->pairing.window;
		unifying_session_init(s, &r);
		s->pairing.window = window;
		s->pairing.refusals = refusals;
		s->leds = leds;
	}
	out->set_channel = s->channel != channel;
	out->channel = s->channel;
	out->pipes = unifying_listen_pipes(&s->pairing);
}

bool unifying_session_open_pairing(struct unifying_session *s, uint64_t now_ms)
{
	return unifying_pairing_open(&s->pairing, now_ms);
}

bool unifying_session_open_pairing_at_start(struct unifying_session *s, uint64_t now_ms)
{
	return !unifying_has_device(&s->pairing) && unifying_session_open_pairing(s, now_ms);
}

static void mark_heard(struct unifying_session *s, uint8_t place, int8_t rssi, uint64_t now_ms,
		       struct unifying_frame_out *out)
{
	struct unifying_place *k = &s->places[place];

	if (!k->heard) {
		out->heard = UNIFYING_HEARD_FIRST;
		out->down_ms = (uint32_t)now_ms;
	} else if (k->silent) {
		out->heard = k->reconnecting ? UNIFYING_HEARD_WOKE : UNIFYING_HEARD_AGAIN;
		out->down_ms = (uint32_t)(now_ms - k->silent_since_ms);
	}
	/* The keyboard forgets a divert whenever it reconnects, which a silence can hide. */
	if (out->heard != UNIFYING_HEARD_NONE) {
		hidpp_start(&k->chan.run);
	}
	/* A connect frame already asked for a resend. */
	if (out->heard == UNIFYING_HEARD_AGAIN) {
		unifying_led_resend(&k->led);
	}
	k->silent = false;
	k->reconnecting = false;
	k->heard = true;
	k->rssi = rssi;
}

/* f is NULL for a frame that failed its checksum. */
static bool place_frame(struct unifying_session *s, uint8_t place, const struct unifying_frame *f,
			int8_t rssi, uint64_t now_ms, unifying_aes_fn aes,
			struct unifying_frame_out *out)
{
	struct unifying_place *k = &s->places[place];
	struct unifying_link *l = &k->link;
	uint32_t refused = l->refused;
	bool attack = now_ms < l->attack_until_ms;
	struct report typed[UNIFYING_KEYSTROKE_REPORTS];
	size_t n;

	if (!s->pairing.stored[place]) {
		/* Requests 2 and 3 arrive on the place the attempt targets. */
		return unifying_pairing_attempting(&s->pairing) &&
		       s->pairing.attempt.place == place;
	}
	out->place = place;
	unifying_link_heard(l, now_ms);
	if (!f) {
		out->invalid = true;
		mark_heard(s, place, rssi, now_ms, out);
		return true;
	}
	unifying_link_keepalive(l, f);
	n = unifying_keystroke(l, s->pairing.devices[place].key, f, now_ms, aes, typed);
	if (n == 0 && unifying_media_report(l, f, &typed[0])) {
		n = 1;
	}
	if (n == 0 && unifying_device_points(&s->pairing.devices[place]) &&
	    unifying_pointer_report(f, &typed[0])) {
		l->buttons_down = typed[0].mouse.buttons != 0;
		n = 1;
	}
	out->invalid = l->refused != refused;
	out->attack_started = !attack && now_ms < l->attack_until_ms;
	mark_heard(s, place, rssi, now_ms, out);
	if (n == 0) {
		hidpp_rx_frame(k, place, f, out);
	}
	if (reports_pressed(typed, n) || (out->diverted && out->diverted_usage != 0)) {
		k->pressed = ++s->presses;
	}
	out->reports = n;
	memcpy(out->report, typed, n * sizeof(typed[0]));
	return true;
}

/* f is NULL for a frame that failed its checksum. */
static bool receiver_frame(struct unifying_session *s, const struct unifying_frame *f,
			   struct unifying_frame_out *out)
{
	uint8_t place = f ? unifying_octet_place(f->bytes[0]) : UNIFYING_NO_PLACE;

	if (!unifying_has_device(&s->pairing)) {
		return false;
	}
	if (place != UNIFYING_NO_PLACE && s->pairing.stored[place] &&
	    is_connect_frame(f, unifying_place_octet(place))) {
		struct unifying_place *k = &s->places[place];

		out->place = place;
		out->release = unifying_link_reconnect(&k->link, unifying_place_octet(place), f);
		out->reconnected = out->release || (k->heard && !k->silent && !k->reconnecting);
		k->reconnecting = true;
		/* Until then the pairing's last reply may still be queued, and closing a pipe drops
		 * every queued reply. */
		if (k->newly_paired) {
			k->newly_paired = false;
			out->earlier = unifying_earlier_pairings(&s->pairing, place);
		}
		hidpp_start(&k->chan.run);
		unifying_led_resend(&k->led);
	}
	return true;
}

bool unifying_session_frame(struct unifying_session *s, uint8_t pipe, const uint8_t *frame,
			    size_t len, int8_t rssi, uint64_t now_ms,
			    const uint8_t nonce[UNIFYING_NONCE_LEN], unifying_aes_fn aes,
			    struct unifying_frame_out *out)
{
	uint8_t pipes = unifying_listen_pipes(&s->pairing);
	uint8_t place = unifying_pipe_place(pipe);
	struct unifying_frame checked;
	const struct unifying_frame *f =
		unifying_frame_checked(frame, len, &checked) ? &checked : NULL;
	bool handled = true;

	*out = (struct unifying_frame_out){.place = UNIFYING_NO_PLACE};
	if (f) {
		out->reply_len = unifying_pairing_rx(&s->pairing, &s->receiver, nonce, f, now_ms,
						     out->reply, &out->event);
	}
	out->reply_pipe = pipe;
	if (out->event == UNIFYING_RX_PAIRED) {
		struct unifying_place *k = &s->places[s->pairing.attempt.place];

		out->paired_place = s->pairing.attempt.place;
		out->place = out->paired_place;
		place_reset(s, out->paired_place);
		unifying_link_heard(&k->link, now_ms);
		unifying_link_keepalive(&k->link, f);
		unifying_led_want(&k->led, s->leds);
		mark_heard(s, out->paired_place, rssi, now_ms, out);
	} else if (place != UNIFYING_NO_PLACE) {
		handled = place_frame(s, place, f, rssi, now_ms, aes, out);
	} else if (pipe == UNIFYING_PIPE_RECEIVER) {
		handled = receiver_frame(s, f, out);
	}
	out->pipes = unifying_listen_pipes(&s->pairing);
	out->listen = out->pipes != pipes;
	if (out->place != UNIFYING_NO_PLACE) {
		hidpp_take_event(&s->places[out->place].chan.run, &out->hidpp_event);
	}
	return handled;
}

/* Gives the place's next frame, for a keyboard an LED change before a HID++ request, while none
 * waits on its pipe. */
static void queue_next(struct unifying_session *s, uint8_t place, uint64_t now_ms,
		       struct unifying_send *send)
{
	struct unifying_place *k = &s->places[place];
	uint8_t leds;

	if (k->queue.frame != UNIFYING_QUEUED_NONE) {
		return;
	}
	*send = (struct unifying_send){.place = place};
	if (unifying_session_kind(s, place) == DEVICE_KIND_KEYBOARD &&
	    unifying_led_due(&k->led, &leds)) {
		send->frame = UNIFYING_QUEUED_LED;
		send->leds = leds;
		send->len = unifying_led_frame(leds, send->bytes);
	} else {
		hidchan_set_retry(&k->chan, link_retry_ms(&k->link));
		send->frame = UNIFYING_QUEUED_HIDPP;
		send->len = hidpp_request_frame(&k->chan, unifying_place_octet(place), now_ms,
						send->bytes);
	}
}

void unifying_session_want_hires(struct unifying_session *s, bool on)
{
	for (uint8_t place = 0; place < UNIFYING_PLACES; place++) {
		hidpp_want_hires(&s->places[place].chan.run, on);
	}
}

int8_t unifying_session_wheel(struct unifying_session *s, uint8_t place, int8_t wheel,
			      uint8_t host_steps)
{
	struct unifying_place *k = &s->places[place];

	return reports_scale_wheel(&k->wheel_carry, wheel, hidpp_wheel_steps(&k->chan.run),
				   host_steps);
}

void unifying_session_tick(struct unifying_session *s, uint64_t now_ms, bool leds_changed,
			   uint8_t host_leds, struct unifying_tick_out *out)
{
	uint8_t step = (uint8_t)s->pairing.attempt.state;
	uint8_t pipes = unifying_listen_pipes(&s->pairing);
	uint8_t next;

	*out = (struct unifying_tick_out){0};
	if (leds_changed) {
		s->leds = host_leds;
		for (uint8_t place = 0; place < UNIFYING_PLACES; place++) {
			if (s->pairing.stored[place]) {
				unifying_led_want(&s->places[place].led, host_leds);
			}
		}
	}
	out->attempt_expired = unifying_pairing_expired(&s->pairing, now_ms);
	if (out->attempt_expired) {
		_Static_assert(UNIFYING_ANSWERED_1 == 1 && UNIFYING_ANSWERED_2 == 2,
			       "expired_step is the state");
		out->expired_step = step;
	}
	out->window_closed =
		out->attempt_expired || unifying_pairing_ran_out(&s->pairing, now_ms);
	next = unifying_sweep_channel(&s->sweep, &s->pairing, s->channel, now_ms);
	if (next != s->channel) {
		out->set_channel = true;
		out->channel = next;
		s->channel = next;
	}
	out->pipes = unifying_listen_pipes(&s->pairing);
	out->listen = out->pipes != pipes;
}

void unifying_session_tick_place(struct unifying_session *s, uint8_t place, uint64_t now_ms,
				 uint32_t frames_count, struct unifying_place_out *out)
{
	struct unifying_place *k;

	*out = (struct unifying_place_out){0};
	if (place >= UNIFYING_PLACES) {
		return;
	}
	k = &s->places[place];
	if (s->pairing.stored[place]) {
		if (k->heard && !k->silent && quiet_too_long(s, place, now_ms)) {
			k->silent = true;
			k->silent_since_ms = now_ms;
			out->went_silent = true;
			out->silent_ms = (uint32_t)(now_ms - k->link.last_ms);
			drop_host(k, place, &out->unanswered);
			if (k->link.buttons_down) {
				forget_held(&k->link);
				out->release = UNIFYING_RELEASE_ALL;
			}
		}
		if ((found_after_move(s, k) || now_ms >= s->search_until_ms) &&
		    unifying_link_silent(&k->link, now_ms)) {
			out->release = UNIFYING_RELEASE_KEYS;
		}
	}
	unifying_session_taken(s, place, frames_count, now_ms);
	/* The ACK payloads of a pairing attempt share the radio's queue. */
	if (s->pairing.stored[place] && !unifying_pairing_attempting(&s->pairing)) {
		queue_next(s, place, now_ms, &out->send);
	}
	hidpp_take_event(&k->chan.run, &out->hidpp_event);
}

void unifying_session_saved(struct unifying_session *s, uint8_t place)
{
	if (place < UNIFYING_PLACES) {
		s->places[place].newly_paired = true;
	}
}

void unifying_session_led_queued(struct unifying_session *s, uint8_t place, uint8_t leds,
				 uint32_t frames_count)
{
	if (place >= UNIFYING_PLACES) {
		return;
	}
	unifying_led_sent(&s->places[place].led, leds);
	s->places[place].queue =
		(struct unifying_queue){.frame = UNIFYING_QUEUED_LED, .frames_count = frames_count};
}

void unifying_session_hidpp_queued(struct unifying_session *s, uint8_t place,
				   uint32_t frames_count)
{
	if (place >= UNIFYING_PLACES) {
		return;
	}
	s->places[place].queue =
		(struct unifying_queue){.frame = UNIFYING_QUEUED_HIDPP, .frames_count = frames_count};
}

void unifying_session_hidpp_unqueued(struct unifying_session *s, uint8_t place)
{
	if (place >= UNIFYING_PLACES) {
		return;
	}
	hidchan_untaken(&s->places[place].chan);
}

void unifying_session_replies_dropped(struct unifying_session *s,
				      const uint32_t frames[UNIFYING_PLACES], uint64_t now_ms)
{
	for (uint8_t place = 0; place < UNIFYING_PLACES; place++) {
		struct unifying_place *k = &s->places[place];

		if (k->queue.frame == UNIFYING_QUEUED_LED) {
			unifying_led_resend(&k->led);
		} else if (k->queue.frame == UNIFYING_QUEUED_HIDPP) {
			/* The keyboard may have the request, and answers each copy it takes. */
			if (frames[place] != k->queue.frames_count) {
				hidchan_taken(&k->chan, now_ms);
			} else {
				hidchan_untaken(&k->chan);
			}
		}
		k->queue.frame = UNIFYING_QUEUED_NONE;
	}
}

void unifying_session_taken(struct unifying_session *s, uint8_t place, uint32_t frames_count,
			    uint64_t now_ms)
{
	struct unifying_place *k;

	if (place >= UNIFYING_PLACES) {
		return;
	}
	k = &s->places[place];
	if (k->queue.frame != UNIFYING_QUEUED_NONE && frames_count - k->queue.frames_count >= 2) {
		if (k->queue.frame == UNIFYING_QUEUED_HIDPP) {
			hidchan_taken(&k->chan, now_ms);
		}
		k->queue.frame = UNIFYING_QUEUED_NONE;
	}
}

void unifying_session_view(const struct unifying_session *s, uint64_t now_ms,
			   struct receiver_view *v)
{
	_Static_assert(sizeof(v->devices[0].unit_id) == UNIFYING_SERIAL_LEN,
		       "a keyboard's serial is its unit ID");
	_Static_assert(RECEIVER_SLOTS >= UNIFYING_PLACES, "every place has a number");
	for (uint8_t place = 0; place < UNIFYING_PLACES; place++) {
		const struct unifying_device *d = &s->pairing.devices[place];
		struct receiver_device *out = &v->devices[place];

		*out = (struct receiver_device){0};
		if (!s->pairing.stored[place]) {
			continue;
		}
		out->listed = true;
		out->online = unifying_session_place_connected(s, place, now_ms);
		out->kind = unifying_device_kind(d);
		out->wpid = (uint16_t)(d->wpid[0] << 8 | d->wpid[1]);
		memcpy(out->unit_id, d->serial, sizeof(out->unit_id));
		receiver_copy_name(out->name, (const char *)d->name, sizeof(d->name));
	}
}

enum hidchan_host_result unifying_session_from_host(struct unifying_session *s, uint8_t number,
						    const struct hidpp_msg *request,
						    uint64_t now_ms, struct hidpp_msg *reply)
{
	uint8_t place;

	if (!receiver_index_of(number, &place) ||
	    !unifying_session_place_connected(s, place, now_ms)) {
		return HIDCHAN_REFUSED;
	}
	return hidchan_from_host(&s->places[place].chan, request, now_ms, reply);
}

enum device_kind unifying_session_kind(const struct unifying_session *s, uint8_t place)
{
	return place < UNIFYING_PLACES && s->pairing.stored[place]
		       ? unifying_device_kind(&s->pairing.devices[place])
		       : DEVICE_KIND_KEYBOARD;
}

bool unifying_session_place_connected(const struct unifying_session *s, uint8_t place,
				      uint64_t now_ms)
{
	return place < UNIFYING_PLACES && s->pairing.stored[place] && s->places[place].heard &&
	       !quiet_too_long(s, place, now_ms);
}

static bool used_after(const struct unifying_place *a, const struct unifying_place *b)
{
	return a->pressed != b->pressed ? a->pressed > b->pressed
					: a->link.last_ms > b->link.last_ms;
}

/* The lowest place breaks a tie. */
static uint8_t used_last_place(const struct unifying_session *s, enum device_kind kind,
			       uint64_t now_ms)
{
	uint8_t last = UNIFYING_NO_PLACE;

	for (uint8_t place = 0; place < UNIFYING_PLACES; place++) {
		if (unifying_session_place_connected(s, place, now_ms) &&
		    unifying_session_kind(s, place) == kind &&
		    (last == UNIFYING_NO_PLACE ||
		     used_after(&s->places[place], &s->places[last]))) {
			last = place;
		}
	}
	return last;
}

bool unifying_session_used_last(const struct unifying_session *s, uint8_t place, uint64_t now_ms)
{
	return place < UNIFYING_PLACES &&
	       used_last_place(s, unifying_session_kind(s, place), now_ms) == place;
}

int unifying_session_home(const struct unifying_session *s)
{
	return unifying_has_device(&s->pairing) ? s->channel : CHANMOVE_NO_HOME;
}

int unifying_session_movable(const struct unifying_session *s)
{
	return unifying_pairing_attempting(&s->pairing) ? CHANMOVE_NO_HOME : unifying_session_home(s);
}

size_t unifying_session_channels(const uint8_t **out)
{
	*out = diag_unifying_channels;
	return UNIFYING_PAIRING_CHANNELS;
}

enum chanmove_result unifying_session_move(struct unifying_session *s, uint8_t channel,
					   uint64_t now_ms)
{
	const uint8_t *channels;
	size_t n = unifying_session_channels(&channels);

	if (memchr(channels, channel, n) == NULL) {
		return CHANMOVE_NOT_A_CHANNEL;
	}
	if (unifying_session_movable(s) == CHANMOVE_NO_HOME) {
		return CHANMOVE_NOT_MOVABLE;
	}
	if (channel != s->channel) {
		s->channel = channel;
		s->search_until_ms = now_ms + UNIFYING_MOVE_SEARCH_MS;
	}
	return CHANMOVE_DONE;
}
