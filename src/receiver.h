#ifndef RECEIVER_H
#define RECEIVER_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include "device.h"

#define RECEIVER_SLOTS 6
#define RECEIVER_NAME_MAX 13
#define RECEIVER_SHORT_LEN 7
#define RECEIVER_LONG_LEN 20
#define RECEIVER_DATA_LEN 19
#define RECEIVER_OUT_MAX (1 + RECEIVER_SLOTS)

/* A whole HID report, its ID first. */
struct receiver_msg {
	uint8_t len;
	uint8_t bytes[RECEIVER_LONG_LEN];
};

struct receiver_device {
	bool listed;
	bool online;
	enum device_kind kind;
	uint16_t wpid;
	uint8_t unit_id[4];
	char name[RECEIVER_NAME_MAX + 1];
};

struct receiver_view {
	uint8_t serial[16];
	uint8_t version[3];
	struct receiver_device devices[RECEIVER_SLOTS];
};

static inline uint8_t receiver_number_of(uint8_t index)
{
	return (uint8_t)(index + 1);
}

/* Writes the index in devices of a receiver number; false for a number no device can have. */
static inline bool receiver_index_of(uint8_t number, uint8_t *index)
{
	if (number < 1 || number > RECEIVER_SLOTS) {
		return false;
	}
	*index = (uint8_t)(number - 1);
	return true;
}

/* A request for a device, addressed to device index 0xff. */
struct receiver_forward {
	uint8_t number;
	uint8_t data[RECEIVER_DATA_LEN];
};

/* How the forget of a device the host asked to unpair ended. */
enum receiver_forget {
	RECEIVER_FORGOTTEN,
	RECEIVER_FORGET_FAILED,
	/* Another forget was still running. */
	RECEIVER_FORGET_BUSY,
};

#define RECEIVER_ADDR_LEN 6

/* A device the loop found while the host discovers. */
struct receiver_found {
	uint8_t addr[RECEIVER_ADDR_LEN];
	enum device_kind kind;
	/* Whether the device takes its passkey typed rather than clicked. */
	bool typed_passkey;
	char name[RECEIVER_NAME_MAX + 1];
	/* The number the device is already listed under, or 0 when it still has to pair. */
	uint8_t number;
};

/* What the host's pairing asks of the loop. */
enum receiver_action {
	RECEIVER_ACT_NONE,
	RECEIVER_ACT_DISCOVER,
	RECEIVER_ACT_STOP_DISCOVERY,
	/* Pairs the device last found. */
	RECEIVER_ACT_PAIR,
	RECEIVER_ACT_STOP_PAIRING,
};

enum receiver_pairing {
	RECEIVER_IDLE,
	RECEIVER_DISCOVERING,
	RECEIVER_FOUND,
	/* The found device pairs; it has no number yet. */
	RECEIVER_PAIRING,
};

struct receiver {
	uint8_t flags[3];
	/* Number 0 when no request waits. */
	struct receiver_forward waiting;
	/* The number of the device whose unpair waits for its forget, else 0. */
	uint8_t unpairing;
	enum receiver_action action;
	enum receiver_pairing pairing;
	/* Set while pairing is RECEIVER_FOUND. */
	struct receiver_found found;
	uint64_t found_ms;
	struct {
		bool listed;
		bool online;
		enum device_kind kind;
		uint16_t wpid;
	} told[RECEIVER_SLOTS];
};

struct receiver_out {
	struct receiver_msg msgs[RECEIVER_OUT_MAX];
	size_t count;
};

/* A request for an online device, an unpair of a listed one, or a pairing action starts waiting;
 * a second of the same kind while one waits is answered with ERR_BUSY in out. */
void receiver_from_host(struct receiver *r, const struct receiver_view *v, const uint8_t *report,
			size_t len, struct receiver_out *out);
/* The request to send to its device, or NULL when none waits. */
const struct receiver_forward *receiver_waiting(const struct receiver *r);
/* Takes the outcome of sending the waiting request, which stops waiting. One that did not reach
 * its device is answered with an error in out. */
void receiver_sent(struct receiver *r, bool reached, struct receiver_out *out);
uint8_t receiver_unpairing(const struct receiver *r);
/* Answers the waiting unpair with how its forget ended, which stops waiting. */
void receiver_forgot(struct receiver *r, enum receiver_forget result, struct receiver_out *out);
enum receiver_action receiver_action(const struct receiver *r);
/* Answers the action with whether the loop did it, which ends it. */
void receiver_acted(struct receiver *r, bool done, struct receiver_out *out);
/* Tells the host of the first device found while it discovers. */
void receiver_found(struct receiver *r, const struct receiver_found *f, uint64_t now_ms,
		    struct receiver_out *out);
/* Ends the discovery once a found device with a number has waited DIAG_PAIR_WINDOW_MS for the host
 * to pair it: that device is stored, and would stay hidden from the host. */
void receiver_tick(struct receiver *r, uint64_t now_ms, struct receiver_out *out);
/* Tells the host its discovery or pairing ended without a pairing. */
void receiver_pairing_ended(struct receiver *r, struct receiver_out *out);
/* Tells the host the passkey the pairing device waits for. */
void receiver_passkey(struct receiver *r, uint32_t passkey, struct receiver_out *out);
/* Tells the host the pairing device paired under this number. */
void receiver_paired(struct receiver *r, uint8_t number, struct receiver_out *out);
/* The error a host request gets when its device leaves before answering. */
struct receiver_msg receiver_unanswered(uint8_t number, uint8_t feature, uint8_t function);
/* Copies up to len bytes of name, ending at a zero, into a zeroed out. */
void receiver_copy_name(char out[RECEIVER_NAME_MAX + 1], const char *name, size_t len);
/* False for a device found but not yet paired. */
bool receiver_from_device(const struct receiver *r, uint8_t number,
			  const uint8_t data[RECEIVER_DATA_LEN], struct receiver_msg *out);
/* Writes a notice for each number that changed since the host was last told. */
void receiver_sync(struct receiver *r, const struct receiver_view *v, struct receiver_out *out);

#endif
