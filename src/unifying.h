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
	uint32_t refused;
};

void unifying_link_reset(struct unifying_link *l);

/*
 * A connect frame is what a keyboard sends on the receiver's own address after it boots. The
 * keyboard picks a new counter on every boot, so a connect frame from the keyboard with
 * device_octet, received on the receiver's own address, forgets the known counter and drops any
 * held frame. Returns true when keys were held, which are then to be released.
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

struct unifying_led {
	uint8_t wanted;
	uint8_t sent;
	bool has_sent;
	bool resend;
};

void unifying_led_want(struct unifying_led *led, uint8_t leds);

void unifying_led_resend(struct unifying_led *led);

/*
 * Returns true, with *leds to send, while a device is paired and either a resend is requested or
 * the wanted state differs from the last one queued.
 */
bool unifying_led_due(const struct unifying_led *led, bool has_device, uint8_t *leds);

void unifying_led_sent(struct unifying_led *led, uint8_t leds);

enum unifying_queued {
	UNIFYING_QUEUED_NONE,
	UNIFYING_QUEUED_LED,
	UNIFYING_QUEUED_HIDPP,
};

/*
 * At most one of the dongle's own frames waits on the active keyboard's pipe, and pairing replies
 * share its taken count. The frame counts as taken once the taken count moves past taken_count,
 * which is sampled before queueing, as the frame can be taken at once.
 */
struct unifying_queue {
	enum unifying_queued frame;
	uint32_t taken_count;
	/* The radio's count of frames on pipe, sampled before queueing: a frame after it carried
	 * the queued frame on its acknowledgment. */
	uint32_t frames_count;
	uint8_t pipe;
};

/* Records any frame from the keyboard, including one that failed its checksum. */
void unifying_link_heard(struct unifying_link *l, uint64_t now_ms);

/* Keep-alive and set-keep-alive frames carry the keyboard's timeout. */
void unifying_link_keepalive(struct unifying_link *l, const struct unifying_frame *f);

/*
 * Returns true once when a key is held and nothing was heard for twice the keep-alive timeout; the
 * held state is then cleared.
 */
bool unifying_link_silent(struct unifying_link *l, uint64_t now_ms);

struct unifying_host_msg {
	/* The keyboard's receiver number, or 0 when there is no message. */
	uint8_t number;
	struct hidpp_msg m;
};

struct unifying_session {
	struct unifying_receiver receiver;
	struct unifying_pairing pairing;
	struct unifying_link links[UNIFYING_PLACES];
	/* A stored place while any is stored, else UNIFYING_NO_PLACE. */
	uint8_t active;
	struct unifying_led led;
	struct hidchan chan;
	struct device_battery battery;
	struct unifying_queue queue;
	struct unifying_sweep sweep;
	uint8_t channel;
	bool heard;
	uint64_t heard_ms;
	int8_t rssi;
	bool silent;
	uint64_t silent_since_ms;
	bool connect_in_silence;
	/* After a move, silence detection and the release of held keys wait until this time or
	 * until the keyboard is heard. */
	uint64_t search_until_ms;
	/* A host request the keyboard left unanswered, waiting for the main loop. */
	struct unifying_host_msg unanswered;
};

enum unifying_heard {
	UNIFYING_HEARD_NONE,
	UNIFYING_HEARD_FIRST,
	UNIFYING_HEARD_AGAIN,
	/* Heard again after a connect frame arrived during the silence. */
	UNIFYING_HEARD_WOKE,
};

/* What the caller must do after a frame; zeroed by the call. */
struct unifying_frame_out {
	enum unifying_rx_event event;
	uint8_t reply_pipe;
	size_t reply_len;
	uint8_t reply[UNIFYING_FRAME_MAX];
	/* Meaningful only for UNIFYING_RX_PAIRED. */
	uint8_t paired_place;
	size_t reports;
	struct report report[UNIFYING_KEYSTROKE_REPORTS];
	bool release_all;
	/* A diverted control's usage, carried apart from the media reports. */
	bool diverted;
	uint16_t diverted_usage;
	/* A device-address frame that fails its checksum or a refused keystroke. */
	bool invalid;
	/* The frame came from the active keyboard and counts as its packet. */
	bool from_active;
	enum unifying_heard heard;
	/* The clock reading at the frame for UNIFYING_HEARD_FIRST; otherwise the time since the
	 * silence was noticed. */
	uint32_t down_ms;
	bool reconnected;
	bool attack_started;
	/* The active keyboard was heard for the first time or took over from another. */
	bool active_identified;
	/* Listening on pipes drops the queued replies, so it precedes any reply this call queues. */
	bool listen;
	uint8_t pipes;
	struct hidpp_event hidpp_event;
	struct unifying_host_msg for_host;
};

/* What the caller must do after a tick; zeroed by the call. */
struct unifying_tick_out {
	bool went_silent;
	/* Time since the last frame when the silence was noticed. */
	uint32_t silent_ms;
	bool release_all;
	bool send_led;
	uint8_t leds;
	size_t hidpp_len;
	uint8_t hidpp[UNIFYING_FRAME_MAX];
	struct hidpp_event hidpp_event;
	bool attempt_expired;
	/* The handshake step an expired attempt had answered, 1 or 2. */
	uint8_t expired_step;
	bool window_closed;
	bool set_channel;
	uint8_t channel;
	bool listen;
	uint8_t pipes;
};

struct unifying_forget_out {
	bool release_all;
	bool window_closed;
	bool set_channel;
	uint8_t channel;
	uint8_t pipes;
};

void unifying_session_init(struct unifying_session *s, const struct unifying_receiver *r);
/* For each stored record after unifying_session_init, lowest place first. */
void unifying_session_restore(struct unifying_session *s, uint8_t place,
			      const uint8_t record[UNIFYING_RECORD_LEN]);
/* Drops the place's keyboard and keeps the pairing window unless it cuts a pairing short; out tells
 * the caller to release the keys when it was the active one, to set the channel when it changed, to
 * log a closed window, and to listen on pipes. */
void unifying_session_forget(struct unifying_session *s, uint8_t place,
			     struct unifying_forget_out *out);

/* False for a frame the session ignores. Frames on a place's pipe come from that place's
 * keyboard. */
bool unifying_session_frame(struct unifying_session *s, uint8_t pipe, const uint8_t *frame,
			    size_t len, int8_t rssi, uint64_t now_ms,
			    const uint8_t nonce[UNIFYING_NONCE_LEN], unifying_aes_fn aes,
			    struct unifying_frame_out *out);

void unifying_session_tick(struct unifying_session *s, uint64_t now_ms, bool leds_changed,
			   uint8_t host_leds, uint32_t taken_count,
			   struct unifying_tick_out *out);

/* Moves a paired session with pairing closed to channel, one of the pairing channels; the caller
 * retunes the radio. */
enum chanmove_result unifying_session_move(struct unifying_session *s, uint8_t channel,
					   uint64_t now_ms);

void unifying_session_led_queued(struct unifying_session *s, uint8_t leds, uint32_t taken_count);

void unifying_session_hidpp_queued(struct unifying_session *s, uint32_t taken_count,
				   uint32_t frames_count);
/* The HID++ frame the last tick gave could not be queued; it is given again. */
void unifying_session_hidpp_unqueued(struct unifying_session *s);

/* The replies queued on the radio were dropped. */
void unifying_session_replies_dropped(struct unifying_session *s, uint32_t frames_count,
				      uint64_t now_ms);

/* False when every place is stored. */
bool unifying_session_open_pairing(struct unifying_session *s, uint64_t now_ms);

bool unifying_session_connected(const struct unifying_session *s, uint64_t now_ms);

/* Call before each frame: the frame that proves a HID++ request was taken may carry its reply. */
void unifying_session_taken(struct unifying_session *s, uint32_t taken_count, uint64_t now_ms);
/* Fills the stored keyboards, numbered by place plus one. */
void unifying_session_view(const struct unifying_session *s, uint64_t now_ms,
			   struct receiver_view *v);
enum hidchan_host_result unifying_session_from_host(struct unifying_session *s, uint8_t number,
						    const struct hidpp_msg *request,
						    uint64_t now_ms, struct hidpp_msg *reply);
/* Takes the host request the keyboard left unanswered, with its receiver number. */
bool unifying_session_take_unanswered(struct unifying_session *s, uint8_t *number,
				      struct hidpp_msg *request);

/* Points *out at the channels unifying_session_move accepts and returns how many. */
size_t unifying_session_channels(const uint8_t **out);

/* The channel whose noise counts as home's; CHANMOVE_NO_HOME while no keyboard is stored. */
int unifying_session_home(const struct unifying_session *s);

/* The home channel while a noise move may leave it; CHANMOVE_NO_HOME also while a handshake
 * runs. */
int unifying_session_movable(const struct unifying_session *s);

#endif
