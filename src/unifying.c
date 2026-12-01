#include <string.h>
#include "unifying.h"

#define REPORT_MEDIA 0x03
#define MEDIA_FRAME_LEN 10
#define PLAINTEXT_MARKER 0xc9
#define REPORT_KEEPALIVE 0x40
#define REPORT_SET_KEEPALIVE 0x0f
#define KEEPALIVE_LEN 5
#define SET_KEEPALIVE_LEN 10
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

static bool any_held(const struct unifying_link *l)
{
	return l->keyboard_down || l->media_usage != 0 || l->divert_usage != 0;
}

static void forget_held(struct unifying_link *l)
{
	l->keyboard_down = false;
	l->media_usage = 0;
	l->divert_usage = 0;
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
	l->media_usage = reports_usage_declared(REPORT_CONSUMER, usage) ? usage : 0;
	*out = reports_consumer(l->media_usage, l->divert_usage);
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

static bool hidpp_rx_frame(struct unifying_session *s, struct unifying_link *l,
			   const struct unifying_frame *f, struct unifying_host_msg *for_host,
			   struct report *out)
{
	struct hidpp_msg m;
	struct hidchan_rx rx;

	if (!is_hidpp(f)) {
		return false;
	}
	hidpp_msg_read(&f->bytes[2], f->len - HIDPP_FRAME_OVERHEAD, f->len == UNIFYING_FRAME_MAX,
		       &m);
	hidchan_rx(&s->chan, &s->battery, &m, &rx);
	if (rx.for_host) {
		*for_host = (struct unifying_host_msg){receiver_number_of(s->active), rx.host};
	}
	if (!rx.diverted || rx.usage == l->divert_usage) {
		return false;
	}
	l->divert_usage = rx.usage;
	*out = reports_consumer(rx.usage, l->media_usage);
	return true;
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

bool unifying_led_due(const struct unifying_led *led, bool has_device, uint8_t *leds)
{
	if (!has_device || !(led->resend || led->wanted != led->sent)) {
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
	bool silent = any_held(l) && now_ms - l->last_ms > 2 * (uint64_t)l->keepalive_ms;

	if (silent) {
		forget_held(l);
	}
	return silent;
}

static struct unifying_link *active_link(struct unifying_session *s)
{
	return &s->links[s->active];
}

/* A busy keyboard shortens its keep-alive to tens of milliseconds, too short to judge silence by. */
static bool quiet_too_long(const struct unifying_session *s, uint64_t now_ms)
{
	uint64_t since = s->heard_ms;
	uint16_t keepalive = s->links[s->active].keepalive_ms;

	if (keepalive < UNIFYING_KEEPALIVE_DEFAULT_MS) {
		keepalive = UNIFYING_KEEPALIVE_DEFAULT_MS;
	}

	if (s->search_until_ms > since) {
		since = s->search_until_ms;
	}

	/* search_until_ms can lie after now_ms. */
	if (now_ms <= since) {
		return false;
	}
	return now_ms - since >= 2 * (uint64_t)keepalive;
}

/* An idle keyboard takes a request only with its next keep-alive frame. */
static uint32_t link_retry_ms(const struct unifying_link *l)
{
	return 2U * l->keepalive_ms;
}

/* Hands a host request the channel holds to the main loop, to be answered with an error. */
static void drop_host(struct unifying_session *s)
{
	struct hidpp_msg request;

	if (s->active != UNIFYING_NO_PLACE && hidchan_drop(&s->chan, &request)) {
		s->unanswered = (struct unifying_host_msg){receiver_number_of(s->active), request};
	}
}

/* True when the old keyboard held keys. */
static bool activate(struct unifying_session *s, uint8_t place)
{
	bool held = s->active != UNIFYING_NO_PLACE && any_held(active_link(s));

	if (held) {
		forget_held(active_link(s));
	}
	drop_host(s);
	s->active = place;
	s->connect_in_silence = false;
	s->search_until_ms = 0;
	s->battery = DEVICE_BATTERY_UNKNOWN;
	hidchan_init(&s->chan, DEVICE_KIND_KEYBOARD, link_retry_ms(active_link(s)));
	hidpp_start(&s->chan.run);
	unifying_led_resend(&s->led);
	return held;
}

void unifying_session_init(struct unifying_session *s, const struct unifying_receiver *r)
{
	memset(s, 0, sizeof(*s));
	/* No keyboard is active yet. */
	hidchan_init(&s->chan, DEVICE_KIND_KEYBOARD, 0);
	s->receiver = *r;
	s->active = UNIFYING_NO_PLACE;
	s->battery = DEVICE_BATTERY_UNKNOWN;
	for (uint8_t place = 0; place < UNIFYING_PLACES; place++) {
		unifying_link_reset(&s->links[place]);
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
	if (s->active == UNIFYING_NO_PLACE) {
		s->active = place;
	}
}

void unifying_session_forget(struct unifying_session *s, uint8_t place,
			     struct unifying_forget_out *out)
{
	bool was_active = place == s->active;
	uint8_t channel = s->channel;

	*out = (struct unifying_forget_out){0};
	out->pipes = unifying_listen_pipes(&s->pairing);
	if (place >= UNIFYING_PLACES) {
		return;
	}
	unifying_pairing_forget(&s->pairing, place);
	unifying_link_reset(&s->links[place]);
	if (!unifying_has_device(&s->pairing)) {
		struct unifying_receiver r = s->receiver;
		struct pairwin window = s->pairing.window;
		struct unifying_host_msg unanswered;

		drop_host(s);
		unanswered = s->unanswered;
		unifying_session_init(s, &r);
		s->unanswered = unanswered;
		s->pairing.window = window;
		out->window_closed = pairwin_end_attempt(&s->pairing.window, 0);
	} else if (was_active) {
		activate(s, unifying_first_stored(&s->pairing));
		s->heard = false;
		s->silent = false;
	}
	out->release_all = was_active;
	out->set_channel = s->channel != channel;
	out->channel = s->channel;
	out->pipes = unifying_listen_pipes(&s->pairing);
}

bool unifying_session_open_pairing(struct unifying_session *s, uint64_t now_ms)
{
	return unifying_pairing_open(&s->pairing, now_ms);
}

static void take_over(struct unifying_session *s, uint8_t place, struct unifying_frame_out *out)
{
	/* A reply still queued would be taken by the old keyboard and counted as this one's. */
	out->listen = s->queue.frame != UNIFYING_QUEUED_NONE;
	out->release_all = activate(s, place);
	out->active_identified = true;
	/* A gap in the host's link began with the old keyboard. */
	if (s->heard && !s->silent) {
		s->silent = true;
		s->silent_since_ms = s->heard_ms;
	}
}

static void mark_heard(struct unifying_session *s, int8_t rssi, uint64_t now_ms,
		       struct unifying_frame_out *out)
{
	out->from_active = true;
	if (!s->heard) {
		out->heard = UNIFYING_HEARD_FIRST;
		out->down_ms = (uint32_t)now_ms;
		out->active_identified = true;
	} else if (s->silent) {
		out->heard = s->connect_in_silence ? UNIFYING_HEARD_WOKE : UNIFYING_HEARD_AGAIN;
		out->down_ms = (uint32_t)(now_ms - s->silent_since_ms);
	}
	/* The keyboard forgets a divert whenever it reconnects, which a silence can hide. */
	if (out->heard != UNIFYING_HEARD_NONE) {
		hidpp_start(&s->chan.run);
	}
	s->silent = false;
	s->connect_in_silence = false;
	s->search_until_ms = 0;
	s->heard = true;
	s->heard_ms = now_ms;
	s->rssi = rssi;
}

/* f is NULL for a frame that failed its checksum. */
static bool place_frame(struct unifying_session *s, uint8_t place, const struct unifying_frame *f,
			int8_t rssi, uint64_t now_ms, unifying_aes_fn aes,
			struct unifying_frame_out *out)
{
	struct unifying_link *l = &s->links[place];
	uint32_t refused = l->refused;
	bool attack = now_ms < l->attack_until_ms;
	struct report typed[UNIFYING_KEYSTROKE_REPORTS];
	size_t n;

	if (!s->pairing.stored[place]) {
		/* Requests 2 and 3 arrive on the place the attempt targets. */
		return unifying_pairing_attempting(&s->pairing) &&
		       s->pairing.attempt.place == place;
	}
	unifying_link_heard(l, now_ms);
	if (!f) {
		out->invalid = true;
		if (place == s->active) {
			mark_heard(s, rssi, now_ms, out);
		}
		return true;
	}
	unifying_link_keepalive(l, f);
	n = unifying_keystroke(l, s->pairing.devices[place].key, f, now_ms, aes, typed);
	if (n == 0 && unifying_media_report(l, f, &typed[0])) {
		n = 1;
	}
	out->invalid = l->refused != refused;
	out->attack_started = !attack && now_ms < l->attack_until_ms;
	if (place != s->active) {
		if (!reports_pressed(typed, n) && s->heard && !s->silent) {
			return true;
		}
		take_over(s, place, out);
	}
	mark_heard(s, rssi, now_ms, out);
	if (n == 0 && hidpp_rx_frame(s, l, f, &out->for_host, &typed[0])) {
		n = 1;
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
		bool held = unifying_link_reconnect(&s->links[place], unifying_place_octet(place), f);

		if (place == s->active) {
			out->reconnected = true;
			out->release_all = held;
			hidpp_start(&s->chan.run);
			s->connect_in_silence |= s->silent;
		}
	}
	unifying_led_resend(&s->led);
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

	*out = (struct unifying_frame_out){0};
	if (f) {
		out->reply_len = unifying_pairing_rx(&s->pairing, &s->receiver, nonce, f, now_ms,
						     out->reply, &out->event);
	}
	out->reply_pipe = pipe;
	if (out->event == UNIFYING_RX_PAIRED) {
		out->paired_place = s->pairing.attempt.place;
		unifying_link_reset(&s->links[out->paired_place]);
		take_over(s, out->paired_place, out);
		unifying_link_heard(&s->links[out->paired_place], now_ms);
		unifying_link_keepalive(&s->links[out->paired_place], f);
		mark_heard(s, rssi, now_ms, out);
	} else if (place != UNIFYING_NO_PLACE) {
		handled = place_frame(s, place, f, rssi, now_ms, aes, out);
	} else if (pipe == UNIFYING_PIPE_RECEIVER) {
		handled = receiver_frame(s, f, out);
	}
	out->pipes = unifying_listen_pipes(&s->pairing);
	out->listen |= out->pipes != pipes;
	hidpp_take_event(&s->chan.run, &out->hidpp_event);
	return handled;
}

void unifying_session_tick(struct unifying_session *s, uint64_t now_ms, bool leds_changed,
			   uint8_t host_leds, uint32_t taken_count,
			   struct unifying_tick_out *out)
{
	uint8_t step = (uint8_t)s->pairing.attempt.state;
	uint8_t pipes = unifying_listen_pipes(&s->pairing);
	uint8_t next;

	*out = (struct unifying_tick_out){0};
	if (s->heard && !s->silent && unifying_has_device(&s->pairing) &&
	    quiet_too_long(s, now_ms)) {
		s->silent = true;
		s->silent_since_ms = now_ms;
		out->went_silent = true;
		out->silent_ms = (uint32_t)(now_ms - s->heard_ms);
		drop_host(s);
	}
	out->release_all = unifying_has_device(&s->pairing) && now_ms >= s->search_until_ms &&
			   unifying_link_silent(active_link(s), now_ms);
	if (leds_changed) {
		unifying_led_want(&s->led, host_leds);
	}
	unifying_session_taken(s, taken_count, now_ms);
	if (s->queue.frame == UNIFYING_QUEUED_NONE) {
		out->send_led = unifying_led_due(&s->led, unifying_has_device(&s->pairing),
						 &out->leds);
	}
	/* The ACK payloads of a pairing attempt share the queue. */
	if (s->queue.frame == UNIFYING_QUEUED_NONE && !out->send_led &&
	    unifying_has_device(&s->pairing) && !unifying_pairing_attempting(&s->pairing)) {
		hidchan_set_retry(&s->chan, link_retry_ms(active_link(s)));
		out->hidpp_len = hidpp_request_frame(&s->chan, unifying_place_octet(s->active),
							 now_ms, out->hidpp);
	}
	hidpp_take_event(&s->chan.run, &out->hidpp_event);
	out->attempt_expired = unifying_pairing_expired(&s->pairing, now_ms);
	if (out->attempt_expired) {
		_Static_assert(UNIFYING_ANSWERED_1 == 1 && UNIFYING_ANSWERED_2 == 2,
			       "expired_step is the state");
		out->expired_step = step;
	}
	out->window_closed =
		out->attempt_expired || pairwin_ran_out(&s->pairing.window, (uint32_t)now_ms);
	next = unifying_sweep_channel(&s->sweep, &s->pairing, s->channel, now_ms);
	if (next != s->channel) {
		out->set_channel = true;
		out->channel = next;
		s->channel = next;
	}
	out->pipes = unifying_listen_pipes(&s->pairing);
	out->listen = out->pipes != pipes;
}

void unifying_session_led_queued(struct unifying_session *s, uint8_t leds, uint32_t taken_count)
{
	unifying_led_sent(&s->led, leds);
	s->queue = (struct unifying_queue){.frame = UNIFYING_QUEUED_LED, .taken_count = taken_count};
}

void unifying_session_hidpp_queued(struct unifying_session *s, uint32_t taken_count,
				   uint32_t frames_count)
{
	s->queue = (struct unifying_queue){.frame = UNIFYING_QUEUED_HIDPP,
					   .taken_count = taken_count,
					   .frames_count = frames_count,
					   .pipe = unifying_place_pipe(s->active)};
}

void unifying_session_hidpp_unqueued(struct unifying_session *s)
{
	hidchan_untaken(&s->chan);
}

void unifying_session_replies_dropped(struct unifying_session *s, uint32_t frames_count,
				      uint64_t now_ms)
{
	if (s->queue.frame == UNIFYING_QUEUED_LED) {
		unifying_led_resend(&s->led);
	} else if (s->queue.frame == UNIFYING_QUEUED_HIDPP) {
		/* The keyboard may have the request, and answers each copy it takes. */
		if (frames_count != s->queue.frames_count) {
			hidchan_taken(&s->chan, now_ms);
		} else {
			hidchan_untaken(&s->chan);
		}
	}
	s->queue.frame = UNIFYING_QUEUED_NONE;
}

void unifying_session_taken(struct unifying_session *s, uint32_t taken_count, uint64_t now_ms)
{
	if (s->queue.frame != UNIFYING_QUEUED_NONE && taken_count != s->queue.taken_count) {
		if (s->queue.frame == UNIFYING_QUEUED_HIDPP) {
			hidchan_taken(&s->chan, now_ms);
		}
		s->queue.frame = UNIFYING_QUEUED_NONE;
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
		out->online = place == s->active && unifying_session_connected(s, now_ms);
		out->kind = DEVICE_KIND_KEYBOARD;
		out->wpid = (uint16_t)(d->wpid[0] << 8 | d->wpid[1]);
		memcpy(out->unit_id, d->serial, sizeof(out->unit_id));
		receiver_copy_name(out->name, (const char *)d->name, sizeof(d->name));
	}
}

enum hidchan_host_result unifying_session_from_host(struct unifying_session *s, uint8_t number,
						    const struct hidpp_msg *request,
						    uint64_t now_ms, struct hidpp_msg *reply)
{
	if (s->active == UNIFYING_NO_PLACE || number != receiver_number_of(s->active) ||
	    !unifying_session_connected(s, now_ms)) {
		return HIDCHAN_REFUSED;
	}
	return hidchan_from_host(&s->chan, request, now_ms, reply);
}

bool unifying_session_take_unanswered(struct unifying_session *s, uint8_t *number,
				      struct hidpp_msg *request)
{
	if (s->unanswered.number == 0) {
		return false;
	}
	*number = s->unanswered.number;
	*request = s->unanswered.m;
	s->unanswered = (struct unifying_host_msg){0};
	return true;
}

bool unifying_session_connected(const struct unifying_session *s, uint64_t now_ms)
{
	return unifying_has_device(&s->pairing) && s->heard && !quiet_too_long(s, now_ms);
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
