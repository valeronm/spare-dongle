#ifndef CORE_H
#define CORE_H

#include <stdbool.h>
#include <stdint.h>
#include <zephyr/kernel.h>
#include "chanmove.h"
#include "chanpick.h"
#include "chanwatch.h"
#include "diagwire.h"
#include "hidchan.h"
#include "history.h"
#include "protocol.h"
#include "radio.h"
#include "receiver.h"
#include "reports.h"

enum core_counter {
	CORE_INVALID,
	CORE_SURVEYS,
	CORE_COUNTERS,
};

/* What the core asks of the running protocol loop. Optional and ESB-only hooks may be NULL. */
struct core_loop {
	/* ESB-only: the channel the channel watch follows, or CHANMOVE_NO_HOME. */
	int (*home)(void);
	/* Takes the noise read since the last call and returns whether it counts toward the
	 * minute; *home is the home channel it was read on, or CHANMOVE_NO_HOME. */
	bool (*take_noise)(struct noise_tally *t, int *home);
	/* Optional: takes the survey core_survey_start began, or NULL when the radio failed. */
	void (*surveyed)(const struct chan_survey *s, uint64_t now_ms);
	/* At most DEVICE_SLOTS. */
	uint8_t slot_count;
	/* Fills the kind, stored, ready and used last of each of the slot_count slots. */
	void (*slots)(struct diag_slot *out, uint64_t now_ms);
	/* Fills the protocol's link-wide fields and the slot's signal, last packet and name. */
	void (*fill_status)(struct diag_status *st, uint8_t slot, uint64_t now_ms);
	/* ESB-only: the home channel while a noise move is allowed, or CHANMOVE_NO_HOME. */
	int (*movable)(uint64_t now_ms);
	/* ESB-only: points *channels at the channels a noise move may go to and returns how many;
	 * a change in them drops the noise heard so far. */
	size_t (*candidates)(const uint8_t **channels);
	/* ESB-only: runs after each channel change, change of pipes, scan round or survey piece,
	 * which drops the replies queued on the radio. */
	void (*replies_dropped)(uint64_t now_ms);
	/* ESB-only: moves the protocol state for a requested or noise move; *from is the channel
	 * before it. */
	enum chanmove_result (*move)(uint8_t channel, uint8_t *from, uint64_t now_ms);
	/* Optional: runs on each change of the USB suspend state, which starts as awake. */
	void (*host_suspended)(bool suspended);
	/* Whether pairing is open or an attempt is in progress. */
	bool (*pairing)(uint64_t now_ms);
	/* Optional: fills the devices the receiver lists. */
	void (*receiver_view)(struct receiver_view *v, uint64_t now_ms);
	/* Optional: hands the request to the channel of the device with this receiver number;
	 * refused when the device cannot be reached. */
	enum hidchan_host_result (*receiver_forward)(uint8_t number,
						     const struct hidpp_msg *request,
						     struct hidpp_msg *reply, uint64_t now_ms);
	/* Optional: starts the forget of the listed device with this receiver number, which the
	 * loop answers through core_receiver_forgotten, at once or later. */
	void (*receiver_forget)(uint8_t number);
	/* Optional: does what the host's pairing asks and returns whether it did; the device to
	 * pair is the one last given to core_receiver_found. */
	bool (*receiver_act)(enum receiver_action action, uint64_t now_ms);
	/* Optional: ends the loop's wait so core_poll runs now. Called on the USB stack thread when
	 * a receiver request arrives, possibly before the loop has started. */
	void (*wake)(void);
};

struct rx_item {
	uint32_t received_us;
	uint8_t len;
	uint8_t pipe;
	int8_t rssi;
	uint8_t data[RADIO_MAX_PAYLOAD];
};

/* Starts USB, the report senders and the watchdog for the protocol this boot runs. */
void core_start(enum protocol active, const struct bootinfo *boot, uint32_t reset_cause);
uint32_t core_reset_cause(void);
/* Blocks until the radio starts, retrying each second; the board restarts if it has not started by
 * the time the boot count would be cleared. */
void core_start_radio(const struct radio_config *rc);
bool core_take_rx(struct rx_item *out, k_timeout_t wait);
uint32_t core_rx_dropped(void);
/* Counts a received packet or event lost to a full queue. */
void core_count_dropped(void);
/* Returns true when the report changed what the host sees; a change wakes a suspended host.
 * received_us is when the packet carrying the report arrived, from clock_now_us, and NULL for a
 * report the dongle makes up. */
bool core_submit(uint8_t slot, const struct report *r, const uint32_t *received_us);
/* core_submit for the consumer usage of the slot's diverted controls. */
bool core_submit_diverted(uint8_t slot, uint16_t usage, const uint32_t *received_us);
void core_release_keys(void);
/* Releases what the slot's device holds without waking the host or counting as input. */
void core_release_device(uint8_t slot);
/* Releases what the slot's device holds except its mouse buttons, without waking the host or
 * counting as input. */
void core_release_device_keys(uint8_t slot);
/* Returns true once after each host LED change; *leds always receives the current LEDs. */
bool core_take_leds(uint8_t *leds);
void core_watchdog_feed(void);
/* A ready slot counts as a connected device, and a stored one as a paired device. */
void core_show_state(void);
/* A radio that failed to start shows on the LED from then on. */
void core_mark_radio_failed(void);
bool core_radio_has_failed(void);
/* Starts the history with a boot event; loop must stay valid for the rest of the program. */
void core_start_history(const struct core_loop *loop);
void core_count(enum core_counter c);
void core_packet(uint8_t slot);
void core_gap(uint8_t slot);
void core_link_lost(uint8_t slot);
/* Starts the slot's packets, gaps, link losses and latency in the status over from zero. */
void core_slot_paired(uint8_t slot);
/* Takes the radio's noise readings; they count toward the minute when read on the home channel,
 * which *home then holds, else CHANMOVE_NO_HOME. */
bool core_take_radio_noise(struct noise_tally *t, int *home);
/* Takes the pending noise readings first, which a gap or loss event records. kind is that of the
 * device the event is about, or DEVICE_NO_KIND. */
void core_log(uint8_t slot, enum device_kind kind, struct diag_detail d);
/* Logs d, a detail with an addr field, about the device whose list address is addr. */
void core_log_address(uint8_t slot, enum device_kind kind, struct diag_detail d,
		      const uint8_t addr[DIAG_ADDR_LEN]);
/* Logs an event about the dongle itself, of no slot and no device. */
void core_log_dongle(struct diag_detail d);
void core_log_pairing_opened(uint32_t window_ms);
/* cause is a HISTORY_FORGOTTEN_* value. */
void core_log_keyboard_forgotten(enum device_kind kind, const uint8_t addr[DIAG_ADDR_LEN],
				 uint8_t cause);
/* Logs the forget of the keyboard req names, then replies, with error unless it is 0; the caller
 * releases held keys. */
void core_keyboard_forgotten(const struct diag_request *req, enum diag_error error);
void core_log_pairing_closed(void);
/* Takes the pending noise readings first. */
void core_rssi(uint8_t slot, int8_t dbm);
/* The time since the slot's last input, a report that changed what the host sees, as an event
 * records it. */
uint16_t core_since_input_s(uint8_t slot);
/* Sends a device's HID++ message to the host under its receiver number; a reply to the dongle's
 * own request is kept back. */
void core_hidpp_to_host(uint8_t number, const struct hidpp_msg *m);
/* Sends the host the error for a request its device left unanswered. */
void core_hidpp_unanswered(uint8_t number, const struct hidpp_msg *request);
/* Answers the host's unpair that loop.receiver_forget started. */
void core_receiver_forgotten(enum receiver_forget result);
/* Reports a device found while the host discovers; one already listed carries its number. */
void core_receiver_found(const struct receiver_found *f);
/* Reports that the window loop.receiver_act opened closed without a pairing. */
void core_receiver_pairing_ended(void);
/* Reports the passkey a device paired by loop.receiver_act waits for. */
void core_receiver_passkey(uint32_t passkey);
/* Reports the number a device paired by loop.receiver_act is listed under. */
void core_receiver_paired(uint8_t number);
/* Logs USB suspend changes and closes the minutes that ended. */
void core_poll(void);
/* Takes the pending noise readings, which a channel change drops, and counts a change that
 * succeeds. */
int core_set_channel(uint8_t channel);
/* Takes the pending noise readings, which a change of pipes drops, and reports the dropped
 * replies to the loop. */
int core_listen(uint8_t pipes);
/* ESB-only: starts a noise survey whose result goes to loop.surveyed, or joins the one running. */
void core_survey_start(void);
/* Sets the fields every protocol reports and the slot table, marks the slot's signal and last
 * packet as absent and zeroes the rest; loop.fill_status adds the protocol's own. slot must be
 * below loop.slot_count. */
void core_fill_status(struct diag_status *st, uint8_t slot);
static inline uint32_t core_rx_age_ms(uint64_t now_ms, uint64_t heard_ms)
{
	return (uint32_t)MIN(now_ms - heard_ms, UINT32_MAX - 1);
}
/* Answers the requests every loop shares and refuses those the running protocol lacks; returns
 * true with the next request the loop must answer. */
bool core_take_request(struct diag_request *out);
void core_reply_devices(const struct diag_request *req, const struct diag_device *d, size_t n);
void core_reply_heard(const struct diag_request *req, const struct diag_heard *h, size_t n);

FUNC_NORETURN void nuphy_run(int store_err);
FUNC_NORETURN void unifying_run(int store_err);
FUNC_NORETURN void bluetooth_run(int store_err);

#endif
