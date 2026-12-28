#include <string.h>
#include "unifying_pairing.h"

#define MARKER_REQUEST 0x5f
#define MARKER_RESPONSE 0x1f
#define MARKER_FINAL 0x0f
#define STEP_FINAL 0x06
#define CAP_UNIFYING 0x04
#define TYPE_KEYBOARD 0x01
#define TYPE_MOUSE 0x02
#define TYPE_TRACKBALL 0x08
#define TYPE_TOUCHPAD 0x09
#define REPORT_TYPE_MASK 0x1f
#define REPORT_ENCRYPTED_KEYBOARD 0x13
#define REPORT_LEDS 0x0e
#define FINAL_LEN 10
#define FIRST_OCTET 0x07

const uint8_t unifying_pairing_address[UNIFYING_ADDRESS_LEN] = {0xbb, 0x0a, 0xdc, 0xa5, 0x75};

uint8_t unifying_place_pipe(uint8_t place)
{
	return place + 1;
}

uint8_t unifying_place_octet(uint8_t place)
{
	return FIRST_OCTET + place;
}

uint8_t unifying_pipe_place(uint8_t pipe)
{
	return pipe >= 1 && pipe <= UNIFYING_PLACES ? pipe - 1 : UNIFYING_NO_PLACE;
}

uint8_t unifying_octet_place(uint8_t octet)
{
	return octet >= FIRST_OCTET && octet < FIRST_OCTET + UNIFYING_PLACES ? octet - FIRST_OCTET
									      : UNIFYING_NO_PLACE;
}

void unifying_prefixes(uint8_t out[UNIFYING_PIPES])
{
	out[UNIFYING_PIPE_PAIRING] = unifying_pairing_address[UNIFYING_ADDRESS_LEN - 1];
	out[UNIFYING_PIPE_RECEIVER] = 0x00;
	for (uint8_t place = 0; place < UNIFYING_PLACES; place++) {
		out[unifying_place_pipe(place)] = unifying_place_octet(place);
	}
}

bool unifying_pairing_attempting(const struct unifying_pairing *p)
{
	return p->attempt.state != UNIFYING_IDLE;
}

static uint8_t first_place(const struct unifying_pairing *p, bool stored)
{
	for (uint8_t place = 0; place < UNIFYING_PLACES; place++) {
		if (p->stored[place] == stored) {
			return place;
		}
	}
	return UNIFYING_NO_PLACE;
}

uint8_t unifying_first_stored(const struct unifying_pairing *p)
{
	return first_place(p, true);
}

bool unifying_has_device(const struct unifying_pairing *p)
{
	return unifying_first_stored(p) != UNIFYING_NO_PLACE;
}

static bool type_points(uint8_t type)
{
	return type == TYPE_MOUSE || type == TYPE_TRACKBALL || type == TYPE_TOUCHPAD;
}

static bool type_pairs(uint8_t type)
{
	return type == TYPE_KEYBOARD || type_points(type);
}

enum device_kind unifying_device_kind(const struct unifying_device *d)
{
	return type_points(d->type) ? DEVICE_KIND_MOUSE : DEVICE_KIND_KEYBOARD;
}

bool unifying_device_points(const struct unifying_device *d)
{
	return type_points(d->type);
}

_Static_assert(DIAG_ADDR_LEN >= 2 + UNIFYING_SERIAL_LEN + 1, "device list address");

static void device_address(const struct unifying_device *d, uint8_t place,
			   uint8_t out[DIAG_ADDR_LEN])
{
	memcpy(out, d->wpid, sizeof(d->wpid));
	memcpy(&out[sizeof(d->wpid)], d->serial, sizeof(d->serial));
	out[sizeof(d->wpid) + sizeof(d->serial)] = unifying_place_octet(place);
}

void unifying_list_address(const struct unifying_pairing *p, uint8_t place,
			   uint8_t out[DIAG_ADDR_LEN])
{
	memset(out, 0, DIAG_ADDR_LEN);
	if (place < UNIFYING_PLACES) {
		device_address(&p->devices[place], place, out);
	}
}

static void listed(const struct unifying_device *d, uint8_t place, struct diag_device *out)
{
	_Static_assert(DIAG_NAME_MAX >= UNIFYING_NAME_MAX, "device list name");

	*out = (struct diag_device){.kind = unifying_device_kind(d), .slot = place};
	device_address(d, place, out->addr);
	memcpy(out->name, d->name, sizeof(d->name));
}

size_t unifying_list(const struct unifying_pairing *p, struct diag_device out[UNIFYING_PLACES])
{
	size_t n = 0;

	for (uint8_t place = 0; place < UNIFYING_PLACES; place++) {
		if (p->stored[place]) {
			listed(&p->devices[place], place, &out[n++]);
		}
	}
	return n;
}

uint8_t unifying_find_place(const struct unifying_pairing *p, const uint8_t addr[DIAG_ADDR_LEN])
{
	for (uint8_t place = 0; place < UNIFYING_PLACES; place++) {
		uint8_t listed[DIAG_ADDR_LEN];

		unifying_list_address(p, place, listed);
		if (p->stored[place] && memcmp(addr, listed, sizeof(listed)) == 0) {
			return place;
		}
	}
	return UNIFYING_NO_PLACE;
}

bool unifying_pairing_open(struct unifying_pairing *p, uint64_t now_ms)
{
	if (first_place(p, false) == UNIFYING_NO_PLACE) {
		return false;
	}
	p->refusals.count = 0;
	pairwin_open(&p->window, DIAG_PAIR_WINDOW_MS, now_ms);
	return true;
}

void unifying_pairing_close(struct unifying_pairing *p)
{
	p->attempt = (struct unifying_attempt){0};
	pairwin_close(&p->window);
}

bool unifying_pairing_end_attempt(struct unifying_pairing *p)
{
	if (!unifying_pairing_attempting(p)) {
		return false;
	}
	p->attempt = (struct unifying_attempt){0};
	return pairwin_close(&p->window);
}

bool unifying_pairing_ran_out(struct unifying_pairing *p, uint64_t now_ms)
{
	return pairwin_ran_out(&p->window, unifying_pairing_attempting(p), now_ms);
}

uint8_t unifying_listen_pipes(const struct unifying_pairing *p)
{
	uint8_t pipes = 1u << UNIFYING_PIPE_PAIRING | 1u << UNIFYING_PIPE_RECEIVER;

	for (uint8_t place = 0; place < UNIFYING_PLACES; place++) {
		if (p->stored[place] ||
		    (unifying_pairing_attempting(p) && p->attempt.place == place)) {
			pipes |= 1u << unifying_place_pipe(place);
		}
	}
	return pipes;
}

void unifying_pairing_restore(struct unifying_pairing *p, uint8_t place,
			      const struct unifying_device *d)
{
	if (place >= UNIFYING_PLACES) {
		return;
	}
	p->stored[place] = true;
	p->devices[place] = *d;
}

void unifying_pairing_forget(struct unifying_pairing *p, uint8_t place)
{
	if (place >= UNIFYING_PLACES) {
		return;
	}
	p->stored[place] = false;
	p->devices[place] = (struct unifying_device){0};
}

uint8_t unifying_earlier_pairings(const struct unifying_pairing *p, uint8_t place)
{
	static const uint8_t no_serial[UNIFYING_SERIAL_LEN];
	const struct unifying_device *now = &p->devices[place];
	uint8_t places = 0;

	if (memcmp(now->serial, no_serial, sizeof(no_serial)) == 0) {
		return 0;
	}
	for (uint8_t i = 0; i < UNIFYING_PLACES; i++) {
		const struct unifying_device *d = &p->devices[i];

		if (i != place && p->stored[i] &&
		    memcmp(d->serial, now->serial, sizeof(d->serial)) == 0 &&
		    memcmp(d->wpid, now->wpid, sizeof(d->wpid)) == 0) {
			places |= 1u << i;
		}
	}
	return places;
}

bool unifying_pairing_window_open(const struct unifying_pairing *p, uint64_t now_ms)
{
	return pairwin_is_open(&p->window, unifying_pairing_attempting(p), now_ms);
}

void unifying_pairing_status(const struct unifying_pairing *p, uint64_t now_ms,
			     struct diag_status *st)
{
	pairwin_status(&p->window, unifying_pairing_attempting(p), now_ms, st);
}

uint8_t unifying_sweep_channel(struct unifying_sweep *s, const struct unifying_pairing *p,
			       uint8_t current, uint64_t now_ms)
{
	/* A stored device sends on current, and a pairing device hops until it finds it. */
	if (!unifying_pairing_window_open(p, now_ms) || unifying_pairing_attempting(p) ||
	    unifying_has_device(p) || now_ms - s->last_ms < UNIFYING_SWEEP_DWELL_MS) {
		return current;
	}
	s->index = (s->index + 1) % UNIFYING_PAIRING_CHANNELS;
	s->last_ms = now_ms;
	return diag_unifying_channels[s->index];
}

uint8_t unifying_checksum(const uint8_t *buf, size_t len)
{
	uint8_t sum = 0;

	for (size_t i = 0; i < len; i++) {
		sum += buf[i];
	}
	return (uint8_t)(0 - sum);
}

bool unifying_frame_checked(const uint8_t *bytes, size_t len, struct unifying_frame *out)
{
	uint8_t want;

	if (len < 2) {
		return false;
	}
	want = unifying_checksum(bytes, len - 1);
	if ((bytes[len - 1] | 0x01) != (want | 0x01)) {
		return false;
	}
	*out = (struct unifying_frame){.bytes = bytes, .len = len};
	return true;
}

void unifying_derive_key(uint8_t key[UNIFYING_KEY_LEN], const uint8_t base[4],
			 const uint8_t device_wpid[2], const uint8_t dongle_wpid[2],
			 const uint8_t device_nonce[UNIFYING_NONCE_LEN],
			 const uint8_t dongle_nonce[UNIFYING_NONCE_LEN])
{
	static const uint8_t index[UNIFYING_KEY_LEN] = {7,  1, 0, 3,  10, 2,  9, 14,
							8,  6, 12, 5, 13, 15, 4, 11};
	static const uint8_t flip[UNIFYING_KEY_LEN] = {0x00, 0xff, 0x00, 0x00, 0x00, 0xff,
						       0x55, 0x00, 0x00, 0x00, 0xff, 0x00,
						       0x00, 0x55, 0x00, 0x00};
	uint8_t data[UNIFYING_KEY_LEN];

	memcpy(&data[0], base, 4);
	memcpy(&data[4], device_wpid, 2);
	memcpy(&data[6], dongle_wpid, 2);
	memcpy(&data[8], device_nonce, UNIFYING_NONCE_LEN);
	memcpy(&data[12], dongle_nonce, UNIFYING_NONCE_LEN);
	for (size_t i = 0; i < UNIFYING_KEY_LEN; i++) {
		key[i] = data[index[i]] ^ flip[i];
	}
}

size_t unifying_frame_seal(uint8_t *frame, size_t len)
{
	frame[len - 1] = unifying_checksum(frame, len - 1);
	return len;
}

static size_t response_1(const struct unifying_attempt *a, const struct unifying_receiver *r,
			 uint8_t *out)
{
	memset(out, 0, UNIFYING_FRAME_MAX);
	out[0] = a->id;
	out[1] = MARKER_RESPONSE;
	out[2] = 0x01;
	memcpy(&out[3], r->base, 4);
	out[7] = unifying_place_octet(a->place);
	out[8] = 0x08;
	memcpy(&out[9], r->wpid, 2);
	out[13] = a->dev.type;
	out[14] = a->caps;
	return unifying_frame_seal(out, UNIFYING_FRAME_MAX);
}

static size_t response_2(const struct unifying_attempt *a, const uint8_t *request, uint8_t *out)
{
	memset(out, 0, UNIFYING_FRAME_MAX);
	out[0] = a->id;
	out[1] = MARKER_RESPONSE;
	out[2] = 0x02;
	memcpy(&out[3], a->dongle_nonce, UNIFYING_NONCE_LEN);
	memcpy(&out[7], a->dev.serial, UNIFYING_SERIAL_LEN);
	memcpy(&out[11], &request[11], 2);
	return unifying_frame_seal(out, UNIFYING_FRAME_MAX);
}

static size_t response_final(const struct unifying_attempt *a, uint8_t *out)
{
	memset(out, 0, FINAL_LEN);
	out[0] = a->id;
	out[1] = MARKER_FINAL;
	out[2] = STEP_FINAL;
	memcpy(&out[3], a->device_nonce, UNIFYING_NONCE_LEN);
	memcpy(&out[7], a->dongle_nonce, 2);
	return unifying_frame_seal(out, FINAL_LEN);
}

static uint8_t request_step(const struct unifying_frame *f)
{
	const uint8_t *frame = f->bytes;

	if (f->len != UNIFYING_FRAME_MAX || (frame[1] & 0x7f) != MARKER_REQUEST || frame[2] < 1 ||
	    frame[2] > 3) {
		return 0;
	}
	return frame[2];
}

static bool note_refusal(struct unifying_refusals *seen, const struct unifying_refusal *r)
{
	for (uint8_t i = 0; i < seen->count; i++) {
		if (memcmp(&seen->list[i], r, sizeof(*r)) == 0) {
			return false;
		}
	}
	if (seen->count == UNIFYING_REFUSALS_MAX) {
		return false;
	}
	seen->list[seen->count++] = *r;
	return true;
}

const struct unifying_refusal *unifying_last_refusal(const struct unifying_pairing *p)
{
	const struct unifying_refusals *seen = &p->refusals;

	return &seen->list[seen->count > 0 ? seen->count - 1 : 0];
}

static size_t start(struct unifying_pairing *p, const struct unifying_receiver *r, uint8_t place,
		    const uint8_t nonce[UNIFYING_NONCE_LEN], const uint8_t *frame, uint64_t now_ms,
		    uint8_t *reply, enum unifying_rx_event *event)
{
	struct unifying_attempt *a = &p->attempt;
	bool unifying = frame[14] & CAP_UNIFYING;

	if (!unifying || !type_pairs(frame[13])) {
		struct unifying_refusal refusal = {
			.wpid = {frame[9], frame[10]},
			.type = frame[13],
			.why = unifying ? HISTORY_UNIFYING_REFUSED_DEVICE_TYPE
					: HISTORY_UNIFYING_REFUSED_NOT_UNIFYING,
		};

		if (note_refusal(&p->refusals, &refusal)) {
			*event = UNIFYING_RX_REFUSED;
		}
		return 0;
	}
	*a = (struct unifying_attempt){
		.state = UNIFYING_ANSWERED_1,
		.id = frame[0],
		.place = place,
		.last_ms = now_ms,
		.dev = {.wpid = {frame[9], frame[10]}, .type = frame[13]},
		.caps = frame[14],
	};
	memcpy(a->dongle_nonce, nonce, UNIFYING_NONCE_LEN);
	*event = UNIFYING_RX_ANSWERED_1;
	return response_1(a, r, reply);
}

size_t unifying_pairing_rx(struct unifying_pairing *p, const struct unifying_receiver *r,
			   const uint8_t nonce[UNIFYING_NONCE_LEN], const struct unifying_frame *f,
			   uint64_t now_ms, uint8_t *reply, enum unifying_rx_event *event)
{
	struct unifying_attempt *a = &p->attempt;
	const uint8_t *frame = f->bytes;
	uint8_t step = request_step(f);

	*event = UNIFYING_RX_NONE;
	if (step == 1) {
		bool repeat = unifying_pairing_attempting(p) && frame[0] == a->id;
		uint8_t place = first_place(p, false);

		if (!unifying_pairing_window_open(p, now_ms) || repeat || place == UNIFYING_NO_PLACE) {
			return 0;
		}
		return start(p, r, place, nonce, frame, now_ms, reply, event);
	}
	if (step == 2 && a->state == UNIFYING_ANSWERED_1 && frame[0] == a->id) {
		memcpy(a->device_nonce, &frame[3], UNIFYING_NONCE_LEN);
		memcpy(a->dev.serial, &frame[7], UNIFYING_SERIAL_LEN);
		unifying_derive_key(a->dev.key, r->base, a->dev.wpid, r->wpid, a->device_nonce,
				    a->dongle_nonce);
		a->state = UNIFYING_ANSWERED_2;
		a->last_ms = now_ms;
		*event = UNIFYING_RX_ANSWERED_2;
		return response_2(a, frame, reply);
	}
	/* Request 3 carries 0x00 in the id byte, not the attempt's id. */
	if (step == 3 && a->state == UNIFYING_ANSWERED_2) {
		memcpy(a->dev.name, &frame[5],
		       frame[4] < UNIFYING_NAME_MAX ? frame[4] : UNIFYING_NAME_MAX);
		a->state = UNIFYING_IDLE;
		unifying_pairing_restore(p, a->place, &a->dev);
		pairwin_close(&p->window);
		*event = UNIFYING_RX_PAIRED;
		return response_final(a, reply);
	}
	return 0;
}

bool unifying_pairing_expired(struct unifying_pairing *p, uint64_t now_ms)
{
	if (unifying_pairing_attempting(p) &&
	    now_ms - p->attempt.last_ms > UNIFYING_PAIRING_TIMEOUT_MS) {
		unifying_pairing_end_attempt(p);
		return true;
	}
	return false;
}

bool unifying_frame_shaped(const struct unifying_frame *f, size_t want_len, uint8_t want_type)
{
	return f->len == want_len && (f->bytes[1] & REPORT_TYPE_MASK) == want_type;
}

bool unifying_is_encrypted_keyboard(const struct unifying_frame *f)
{
	return unifying_frame_shaped(f, UNIFYING_FRAME_MAX, REPORT_ENCRYPTED_KEYBOARD);
}

size_t unifying_led_frame(uint8_t leds, uint8_t out[UNIFYING_LED_FRAME_LEN])
{
	memset(out, 0, UNIFYING_LED_FRAME_LEN);
	out[1] = REPORT_LEDS;
	out[2] = leds;
	return unifying_frame_seal(out, UNIFYING_LED_FRAME_LEN);
}

void unifying_record_of(const struct unifying_pairing *p, uint8_t place,
			uint8_t out[UNIFYING_RECORD_LEN])
{
	memset(out, 0, UNIFYING_RECORD_LEN);
	if (place < UNIFYING_PLACES) {
		memcpy(out, &p->devices[place], UNIFYING_RECORD_LEN);
	}
}

void unifying_record_restore(struct unifying_pairing *p, uint8_t place,
			     const uint8_t in[UNIFYING_RECORD_LEN])
{
	struct unifying_device d;

	memcpy(&d, in, UNIFYING_RECORD_LEN);
	unifying_pairing_restore(p, place, &d);
}

void unifying_record_device(const uint8_t in[UNIFYING_RECORD_LEN], uint8_t place,
			    struct diag_device *out)
{
	struct unifying_device d;

	memcpy(&d, in, UNIFYING_RECORD_LEN);
	listed(&d, place, out);
	out->slot = DEVICE_NO_SLOT;
}
