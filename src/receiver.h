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

/* devices[n] has number n + 1. */
struct receiver_view {
	uint8_t serial[16];
	uint8_t version[3];
	struct receiver_device devices[RECEIVER_SLOTS];
};

struct receiver {
	uint8_t flags[3];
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
	/* 0 when nothing is forwarded. */
	uint8_t forward_number;
	/* Addressed to device index 0xff. */
	uint8_t forward[RECEIVER_DATA_LEN];
};

void receiver_from_host(struct receiver *r, const struct receiver_view *v, const uint8_t *report,
			size_t len, struct receiver_out *out);
/* The error answering a forwarded request the device cannot be sent. */
void receiver_unreachable(uint8_t number, const uint8_t forward[RECEIVER_DATA_LEN],
			  struct receiver_msg *out);
/* False for a reply to the dongle's own request. */
bool receiver_from_device(uint8_t number, const uint8_t data[RECEIVER_DATA_LEN],
			  struct receiver_msg *out);
/* Writes a notice for each number that changed since the host was last told. */
void receiver_sync(struct receiver *r, const struct receiver_view *v, struct receiver_out *out);

#endif
