#ifndef UNIFYING_PAIRING_H
#define UNIFYING_PAIRING_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include "diagwire.h"
#include "pairwin.h"

#define UNIFYING_FRAME_MAX 22
#define UNIFYING_KEY_LEN 16
#define UNIFYING_NAME_MAX 16
#define UNIFYING_NONCE_LEN 4
#define UNIFYING_PAIRING_TIMEOUT_MS 5000
#define UNIFYING_ADDRESS_LEN 5
#define UNIFYING_SWEEP_DWELL_MS 20
#define UNIFYING_LED_FRAME_LEN 10
#define UNIFYING_SERIAL_LEN 4
#define UNIFYING_PLACES 6
#define UNIFYING_REFUSALS_MAX 8
#define UNIFYING_NO_PLACE UNIFYING_PLACES
#define UNIFYING_PIPE_PAIRING 0
#define UNIFYING_PIPE_RECEIVER 7
#define UNIFYING_PIPES 8

/* Addresses are written in the order the Unifying sources print them, the device octet last. */
extern const uint8_t unifying_pairing_address[UNIFYING_ADDRESS_LEN];

/* What the receiver hands out in Pairing Response 1; base and wpid also enter the key. */
struct unifying_receiver {
	uint8_t base[4];
	uint8_t wpid[2];
};

enum unifying_state {
	UNIFYING_IDLE,
	UNIFYING_ANSWERED_1,
	UNIFYING_ANSWERED_2,
};

/* The flash record is these bytes in this order. */
struct unifying_device {
	uint8_t wpid[2];
	uint8_t key[UNIFYING_KEY_LEN];
	uint8_t serial[UNIFYING_SERIAL_LEN];
	uint8_t type;
	/* Padded with zeros. */
	uint8_t name[UNIFYING_NAME_MAX];
};

#define UNIFYING_RECORD_LEN sizeof(struct unifying_device)

struct unifying_attempt {
	enum unifying_state state;
	uint8_t id;
	/* An empty place while the attempt runs; the place it paired once it completes. */
	uint8_t place;
	uint64_t last_ms;
	struct unifying_device dev;
	uint8_t caps;
	uint8_t device_nonce[UNIFYING_NONCE_LEN];
	uint8_t dongle_nonce[UNIFYING_NONCE_LEN];
};

struct unifying_refusal {
	uint8_t wpid[2];
	uint8_t type;
	/* An enum history_unifying_refused. */
	uint8_t why;
};

struct unifying_refusals {
	struct unifying_refusal list[UNIFYING_REFUSALS_MAX];
	uint8_t count;
};

struct unifying_pairing {
	bool stored[UNIFYING_PLACES];
	struct unifying_device devices[UNIFYING_PLACES];
	struct unifying_attempt attempt;
	struct pairwin window;
	/* The devices refused since the window was last opened. */
	struct unifying_refusals refusals;
};

enum unifying_rx_event {
	UNIFYING_RX_NONE,
	UNIFYING_RX_REFUSED,
	UNIFYING_RX_ANSWERED_1,
	UNIFYING_RX_ANSWERED_2,
	UNIFYING_RX_PAIRED,
};

struct unifying_sweep {
	uint8_t index;
	uint64_t last_ms;
};

/* A frame whose checksum held, which only unifying_frame_checked fills in. */
struct unifying_frame {
	const uint8_t *bytes;
	size_t len;
};

uint8_t unifying_checksum(const uint8_t *buf, size_t len);
size_t unifying_frame_seal(uint8_t *frame, size_t len);
/* The last byte is the checksum of the rest; keyboards sometimes send its low bit wrong. */
bool unifying_frame_checked(const uint8_t *bytes, size_t len, struct unifying_frame *out);
bool unifying_frame_shaped(const struct unifying_frame *f, size_t want_len, uint8_t want_type);

void unifying_derive_key(uint8_t key[UNIFYING_KEY_LEN], const uint8_t base[4],
			 const uint8_t device_wpid[2], const uint8_t dongle_wpid[2],
			 const uint8_t device_nonce[UNIFYING_NONCE_LEN],
			 const uint8_t dongle_nonce[UNIFYING_NONCE_LEN]);

uint8_t unifying_place_pipe(uint8_t place);
uint8_t unifying_place_octet(uint8_t place);
uint8_t unifying_pipe_place(uint8_t pipe);
void unifying_prefixes(uint8_t out[UNIFYING_PIPES]);
uint8_t unifying_octet_place(uint8_t octet);

/*
 * Feeds one frame received on the pairing address or the attempt's place address, since Requests 2
 * and 3 arrive on the place address. Returns the length of the response to queue as the next ACK
 * payload, written to reply (UNIFYING_FRAME_MAX bytes), or 0 when there is none, and sets *event to
 * what the frame did.
 * nonce is copied in when Request 1 starts an attempt, so it must be one no earlier attempt used.
 * A repeat of an answered request gets 0, since ESB keeps its reply queued until the device moves
 * on. Request 1 is ignored while the window is closed or no place is empty; Requests 2 and 3 are
 * taken with the window closed. A Request 1 from anything but a Unifying-compatible keyboard,
 * mouse, trackball or touchpad is refused and leaves any attempt in progress as it was. Any other
 * starts an attempt on the lowest empty place, and Request 3 stores the device there.
 * UNIFYING_RX_REFUSED comes once per window for each WPID, type and reason, and for at most
 * UNIFYING_REFUSALS_MAX of them, since any device in range can send requests.
 */
size_t unifying_pairing_rx(struct unifying_pairing *p, const struct unifying_receiver *r,
			   const uint8_t nonce[UNIFYING_NONCE_LEN], const struct unifying_frame *f,
			   uint64_t now_ms, uint8_t *reply, enum unifying_rx_event *event);

/* Meaningful only right after UNIFYING_RX_REFUSED. */
const struct unifying_refusal *unifying_last_refusal(const struct unifying_pairing *p);

/*
 * Discards an attempt that has heard no request for UNIFYING_PAIRING_TIMEOUT_MS and returns true;
 * the stored devices are kept.
 */
bool unifying_pairing_expired(struct unifying_pairing *p, uint64_t now_ms);

/*
 * Returns the channel to listen on: while pairing is open with no device stored and no attempt
 * running it steps through the pairing channels every UNIFYING_SWEEP_DWELL_MS, since the pairing
 * device hops them too; otherwise it is current.
 */
uint8_t unifying_sweep_channel(struct unifying_sweep *s, const struct unifying_pairing *p,
			       uint8_t current, uint64_t now_ms);

/* False, with the window left closed, when every place is stored. */
bool unifying_pairing_open(struct unifying_pairing *p, uint64_t now_ms);

/* Closes the window and drops a running attempt. */
void unifying_pairing_close(struct unifying_pairing *p);
/* Drops a running attempt and closes its window, and does nothing when none runs; returns whether
 * it closed an open window. */
bool unifying_pairing_end_attempt(struct unifying_pairing *p);
/* Returns true once when a window that was open has passed its length, and closes it. */
bool unifying_pairing_ran_out(struct unifying_pairing *p, uint64_t now_ms);
/* True past the window's time while a device pairs. */
bool unifying_pairing_window_open(const struct unifying_pairing *p, uint64_t now_ms);
/* The window is DIAG_WINDOW_PAIRING while a device pairs, even past the window's time. */
void unifying_pairing_status(const struct unifying_pairing *p, uint64_t now_ms,
			     struct diag_status *st);

bool unifying_pairing_attempting(const struct unifying_pairing *p);

bool unifying_has_device(const struct unifying_pairing *p);
/* The lowest stored place, else UNIFYING_NO_PLACE. */
uint8_t unifying_first_stored(const struct unifying_pairing *p);

/* DEVICE_KIND_MOUSE for a mouse, a trackball or a touchpad; every other type is a keyboard. */
enum device_kind unifying_device_kind(const struct unifying_device *d);
bool unifying_device_points(const struct unifying_device *d);

void unifying_pairing_restore(struct unifying_pairing *p, uint8_t place,
			      const struct unifying_device *d);
void unifying_pairing_forget(struct unifying_pairing *p, uint8_t place);
/* One bit per other place whose device has the serial and WPID of the one stored in place; 0 when
 * that device gave no serial. */
uint8_t unifying_earlier_pairings(const struct unifying_pairing *p, uint8_t place);
/* One bit per pipe: the pairing and receiver pipes, each stored place and the place of a running
 * attempt. */
uint8_t unifying_listen_pipes(const struct unifying_pairing *p);

/* The address a device list shows for the place: product ID, serial, then the place's octet. */
void unifying_list_address(const struct unifying_pairing *p, uint8_t place,
			   uint8_t out[DIAG_ADDR_LEN]);
/* One entry per stored place, in place order; a place is its device's slot, heard or not.
 * Returns the number written. */
size_t unifying_list(const struct unifying_pairing *p, struct diag_device out[UNIFYING_PLACES]);
/* The stored place whose list address is addr, else UNIFYING_NO_PLACE. */
uint8_t unifying_find_place(const struct unifying_pairing *p, const uint8_t addr[DIAG_ADDR_LEN]);

bool unifying_is_encrypted_keyboard(const struct unifying_frame *f);
size_t unifying_led_frame(uint8_t leds, uint8_t out[UNIFYING_LED_FRAME_LEN]);

void unifying_record_of(const struct unifying_pairing *p, uint8_t place,
			uint8_t out[UNIFYING_RECORD_LEN]);
void unifying_record_restore(struct unifying_pairing *p, uint8_t place,
			     const uint8_t in[UNIFYING_RECORD_LEN]);
/* The device unifying_list gives once the record is restored in place, but in no slot. */
void unifying_record_device(const uint8_t in[UNIFYING_RECORD_LEN], uint8_t place,
			    struct diag_device *out);

#endif
