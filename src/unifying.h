#ifndef UNIFYING_H
#define UNIFYING_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include "chanmove.h"
#include "hidchan.h"
#include "history.h"
#include "receiver.h"
#include "reports.h"
#include "unifying_pairing.h"

#define UNIFYING_AES_BLOCK_LEN 16
#define UNIFYING_KEEPALIVE_DEFAULT_MS 1100
/* An idle keyboard found a moved receiver within one keep-alive, at most about 1 s. */
#define UNIFYING_MOVE_SEARCH_MS 1000
#define UNIFYING_COUNTER_WINDOW 16
#define UNIFYING_ATTACK_MS 5000
#define UNIFYING_KEYSTROKE_REPORTS 2
#define UNIFYING_COUNTER_LIMIT (0x100000000ULL - (1ULL << 20))

typedef void (*unifying_aes_fn)(const uint8_t key[UNIFYING_KEY_LEN],
				const uint8_t in[UNIFYING_AES_BLOCK_LEN],
				uint8_t out[UNIFYING_AES_BLOCK_LEN]);

struct unifying_candidate {
	uint64_t counter;
	struct report report;
	bool held_in_attack;
};

struct unifying_link {
	bool synced;
	uint64_t next_counter;
	bool has_candidate;
	struct unifying_candidate candidate;
	uint64_t attack_until_ms;
	uint16_t keepalive_ms;
	uint64_t last_ms;
	bool keyboard_down;
	bool media_down;
	bool divert_down;
	bool buttons_down;
	uint32_t refused;
};

void unifying_link_reset(struct unifying_link *l);

/*
 * A connect frame is what a keyboard sends on the receiver's own address after it boots. The
 * keyboard picks a new counter on every boot, so a connect frame from the keyboard with
 * device_octet, received on the receiver's own address, forgets the known counter and drops any
 * held frame. Returns true when keys or buttons were held, which are then to be released.
 */
bool unifying_link_reconnect(struct unifying_link *l, uint8_t device_octet,
			     const struct unifying_frame *f);

/*
 * Decrypts an encrypted keystroke and writes up to UNIFYING_KEYSTROKE_REPORTS reports to out,
 * returning their number, to be typed in order. A counter below next_counter or from
 * UNIFYING_COUNTER_LIMIT up is refused before aes is called; a plaintext without 0xc9 is refused
 * and starts an attack lasting UNIFYING_ATTACK_MS.
 *
 * A release is typed at once. A press is typed at once only with a counter known, no attack and a
 * counter within UNIFYING_COUNTER_WINDOW of next_counter; otherwise it is held and typed when the
 * next frame carries its counter + 1. Beyond the window with a counter known and no attack, the
 * held press is a jump whose own report is never typed, only the confirming frame's. During an
 * attack a press with no counter known is refused, as is any frame beyond the window that
 * confirms nothing.
 */
size_t unifying_keystroke(struct unifying_link *l, const uint8_t key[UNIFYING_KEY_LEN],
			  const struct unifying_frame *f, uint64_t now_ms, unifying_aes_fn aes,
			  struct report out[UNIFYING_KEYSTROKE_REPORTS]);

/* The usage's high byte (frame byte 3) is unconfirmed: every key seen used a usage below 0x100. */
bool unifying_media_report(struct unifying_link *l, const struct unifying_frame *f,
			   struct report *out);

/* The layout comes from a Logitech M720 capture, as Logitech does not document it, and wheel and
 * pan stay in the mouse's own steps. */
bool unifying_pointer_report(const struct unifying_frame *f, struct report *out);

struct unifying_led {
	uint8_t wanted;
	uint8_t sent;
	bool has_sent;
	bool resend;
};

void unifying_led_want(struct unifying_led *led, uint8_t leds);

void unifying_led_resend(struct unifying_led *led);

/*
 * Returns true, with *leds to send, while either a resend is requested or the wanted state differs
 * from the last one queued.
 */
bool unifying_led_due(const struct unifying_led *led, uint8_t *leds);

void unifying_led_sent(struct unifying_led *led, uint8_t leds);

enum unifying_queued {
	UNIFYING_QUEUED_NONE,
	UNIFYING_QUEUED_LED,
	UNIFYING_QUEUED_HIDPP,
};

struct unifying_queue {
	enum unifying_queued frame;
	/* radio_frames_received on the place's pipe, sampled before queueing: ESB hands a queued
	 * frame to the next packet on the pipe and drops it at the one after. */
	uint32_t frames_count;
};

/* Records any frame from the keyboard, including one that failed its checksum. */
void unifying_link_heard(struct unifying_link *l, uint64_t now_ms);

/* Keep-alive and set-keep-alive frames carry the keyboard's timeout. */
void unifying_link_keepalive(struct unifying_link *l, const struct unifying_frame *f);

/*
 * Returns true once when a key is held and nothing was heard for twice the keep-alive timeout; the
 * held keys are then forgotten, and a held mouse button is left as it is.
 */
bool unifying_link_silent(struct unifying_link *l, uint64_t now_ms);

struct unifying_host_msg {
	/* The keyboard's receiver number, or 0 when there is no message. */
	uint8_t number;
	struct hidpp_msg m;
};

/* One stored place's device; the place is its slot. */
struct unifying_place {
	struct unifying_link link;
	bool heard;
	int8_t rssi;
	bool silent;
	uint64_t silent_since_ms;
	/* A connect frame came and no other frame since; a device sends it twice. */
	bool reconnecting;
	/* Its pairing was saved since boot, with no connect frame since. */
	bool newly_paired;
	/* The session's press order at its last press; 0 before any. */
	uint32_t pressed;
	struct unifying_led led;
	struct hidchan chan;
	struct device_battery battery;
	/* What reports_scale_wheel carries to the next report. */
	int wheel_carry;
	/* The dongle's own frame waiting on the place's pipe, LED or HID++. */
	struct unifying_queue queue;
};

struct unifying_session {
	struct unifying_receiver receiver;
	struct unifying_pairing pairing;
	struct unifying_place places[UNIFYING_PLACES];
	uint32_t presses;
	/* The host's LED state, which every stored keyboard is sent. */
	uint8_t leds;
	struct unifying_sweep sweep;
	uint8_t channel;
	/* After a move, each keyboard's silence detection and the release of its held keys wait
	 * until this time or until that keyboard is heard. */
	uint64_t search_until_ms;
};

enum unifying_heard {
	UNIFYING_HEARD_NONE,
	UNIFYING_HEARD_FIRST,
	UNIFYING_HEARD_AGAIN,
	/* Heard again after the silence, a connect frame first. */
	UNIFYING_HEARD_WOKE,
};

/* What the caller must do after a frame; zeroed by the call. */
struct unifying_frame_out {
	enum unifying_rx_event event;
	/* The place the frame came from, on its own pipe or as a connect frame; else
	 * UNIFYING_NO_PLACE. */
	uint8_t place;
	/* What that place holds is to be released (a connect frame). */
	bool release;
	uint8_t reply_pipe;
	size_t reply_len;
	uint8_t reply[UNIFYING_FRAME_MAX];
	/* Meaningful only for UNIFYING_RX_PAIRED. */
	uint8_t paired_place;
	size_t reports;
	struct report report[UNIFYING_KEYSTROKE_REPORTS];
	/* A diverted control's usage, carried apart from the media reports. */
	bool diverted;
	uint16_t diverted_usage;
	/* A device-address frame that fails its checksum or a refused keystroke. */
	bool invalid;
	enum unifying_heard heard;
	/* The clock reading at the frame for UNIFYING_HEARD_FIRST; otherwise the time since the
	 * silence was noticed. */
	uint32_t down_ms;
	/* Set at the first connect frame of a device heard since boot and not silent, or at any
	 * that released what the place held. */
	bool reconnected;
	/* One bit per place that holds the device from an earlier pairing, set only at its first
	 * connect frame after a new one. */
	uint8_t earlier;
	bool attack_started;
	/* Listening on pipes drops the queued replies, so it precedes any reply this call queues. */
	bool listen;
	uint8_t pipes;
	struct hidpp_event hidpp_event;
	struct unifying_host_msg for_host;
};

/* What the tick asks the caller to queue on one place's pipe. */
struct unifying_send {
	uint8_t place;
	enum unifying_queued frame;
	/* Meaningful only for UNIFYING_QUEUED_LED. */
	uint8_t leds;
	size_t len;
	uint8_t bytes[UNIFYING_FRAME_MAX];
};

/* What the caller must do after a tick; zeroed by the call. */
struct unifying_tick_out {
	bool attempt_expired;
	/* The handshake step an expired attempt had answered, 1 or 2. */
	uint8_t expired_step;
	bool window_closed;
	bool set_channel;
	uint8_t channel;
	bool listen;
	uint8_t pipes;
};

enum unifying_release {
	UNIFYING_RELEASE_NONE,
	/* The keys and usages the place holds; its mouse buttons stay down. */
	UNIFYING_RELEASE_KEYS,
	UNIFYING_RELEASE_ALL,
};

/* What the caller must do for one place after the tick; zeroed by the call. */
struct unifying_place_out {
	bool went_silent;
	/* Time since the place's last frame when its silence was noticed. */
	uint32_t silent_ms;
	enum unifying_release release;
	/* Nothing to queue when send.len is 0. */
	struct unifying_send send;
	struct hidpp_event hidpp_event;
	/* The host request the keyboard left unanswered when it went silent. */
	struct unifying_host_msg unanswered;
};

struct unifying_forget_out {
	/* The forgotten place held keys or buttons; release its slot. */
	bool release;
	bool window_closed;
	bool set_channel;
	uint8_t channel;
	uint8_t pipes;
	/* The host request the forgotten keyboard left unanswered. */
	struct unifying_host_msg unanswered;
};

void unifying_session_init(struct unifying_session *s, const struct unifying_receiver *r);
/* For each stored record after unifying_session_init, lowest place first. */
void unifying_session_restore(struct unifying_session *s, uint8_t place,
			      const uint8_t record[UNIFYING_RECORD_LEN]);
/* Drops the place's keyboard and keeps the pairing window unless it cuts a pairing short; out tells
 * the caller to release the place's keys, to set the channel when it changed, to log a closed
 * window, to listen on pipes, and to answer the host request the keyboard held. */
void unifying_session_forget(struct unifying_session *s, uint8_t place,
			     struct unifying_forget_out *out);

/* False for a frame the session ignores. Frames on a place's pipe come from that place's
 * keyboard. */
bool unifying_session_frame(struct unifying_session *s, uint8_t pipe, const uint8_t *frame,
			    size_t len, int8_t rssi, uint64_t now_ms,
			    const uint8_t nonce[UNIFYING_NONCE_LEN], unifying_aes_fn aes,
			    struct unifying_frame_out *out);

/* The caller applies the result before ticking each place: listening on new pipes drops every
 * queued frame. */
void unifying_session_tick(struct unifying_session *s, uint64_t now_ms, bool leds_changed,
			   uint8_t host_leds, struct unifying_tick_out *out);
/* frames_count is radio_frames_received on the place's pipe. */
void unifying_session_tick_place(struct unifying_session *s, uint8_t place, uint64_t now_ms,
				 uint32_t frames_count, struct unifying_place_out *out);

/* Moves a paired session with pairing closed to channel, one of the pairing channels; the caller
 * retunes the radio. */
enum chanmove_result unifying_session_move(struct unifying_session *s, uint8_t channel,
					   uint64_t now_ms);

/* The record of the pairing just completed in place is in flash. */
void unifying_session_saved(struct unifying_session *s, uint8_t place);

void unifying_session_led_queued(struct unifying_session *s, uint8_t place, uint8_t leds,
				 uint32_t frames_count);
void unifying_session_hidpp_queued(struct unifying_session *s, uint8_t place,
				   uint32_t frames_count);
/* The HID++ frame the last tick gave the place could not be queued; it is given again. */
void unifying_session_hidpp_unqueued(struct unifying_session *s, uint8_t place);

/* Every queued frame was dropped; frames[place] as for the tick. */
void unifying_session_replies_dropped(struct unifying_session *s,
				      const uint32_t frames[UNIFYING_PLACES], uint64_t now_ms);

/* False when every place is stored. */
bool unifying_session_open_pairing(struct unifying_session *s, uint64_t now_ms);
/* Opens pairing only while no device is stored; returns whether it did. */
bool unifying_session_open_pairing_at_start(struct unifying_session *s, uint64_t now_ms);

/* The kind of the place's stored device; DEVICE_KIND_KEYBOARD for an empty place. */
enum device_kind unifying_session_kind(const struct unifying_session *s, uint8_t place);
bool unifying_session_place_connected(const struct unifying_session *s, uint8_t place,
				      uint64_t now_ms);
/* The connected device of the place's kind pressed or moved last, or else the one heard last. */
bool unifying_session_used_last(const struct unifying_session *s, uint8_t place, uint64_t now_ms);

/* Asks each stored mouse for a high-resolution wheel, or for notches. */
void unifying_session_want_hires(struct unifying_session *s, bool on);
/* The wheel of one of the place's mouse reports, in the host's steps. */
int8_t unifying_session_wheel(struct unifying_session *s, uint8_t place, int8_t wheel,
			      uint8_t host_steps);

/* Call before each frame from place, with radio_frames_received on its pipe: the frame that
 * proves a HID++ request was taken may carry its reply. */
void unifying_session_taken(struct unifying_session *s, uint8_t place, uint32_t frames_count,
			    uint64_t now_ms);
/* Fills the stored devices, numbered by place plus one. */
void unifying_session_view(const struct unifying_session *s, uint64_t now_ms,
			   struct receiver_view *v);
enum hidchan_host_result unifying_session_from_host(struct unifying_session *s, uint8_t number,
						    const struct hidpp_msg *request,
						    uint64_t now_ms, struct hidpp_msg *reply);

/* Points *out at the channels unifying_session_move accepts and returns how many. */
size_t unifying_session_channels(const uint8_t **out);

/* The channel whose noise counts as home's; CHANMOVE_NO_HOME while no keyboard is stored. */
int unifying_session_home(const struct unifying_session *s);

/* The home channel while a noise move may leave it; CHANMOVE_NO_HOME also while a handshake
 * runs. */
int unifying_session_movable(const struct unifying_session *s);

#endif
