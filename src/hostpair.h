#ifndef HOSTPAIR_H
#define HOSTPAIR_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include "btpolicy.h"
#include "receiver.h"

/* A pairing the host asked for through its receiver, as Bluetooth mode carries it out. */
enum hostpair_phase {
	HOSTPAIR_IDLE,
	/* The pick window is open for the host. */
	HOSTPAIR_DISCOVERING,
	/* The host was told of the device at addr, which it may ask to pair. */
	HOSTPAIR_REPORTED,
	/* The device at addr bonded and waits for the number its HID++ IDs give it. */
	HOSTPAIR_WAITING,
};

struct hostpair {
	enum hostpair_phase phase;
	uint8_t addr[BTPOLICY_ADDR_LEN];
};

enum hostpair_outcome {
	HOSTPAIR_PENDING,
	HOSTPAIR_PAIRED,
	HOSTPAIR_FAILED,
};

void hostpair_discovering(struct hostpair *h);
void hostpair_end(struct hostpair *h);
/* Picks the first named device of heard to tell a discovering host of; false when there is none
 * or the host was already told of one. */
bool hostpair_report(struct hostpair *h, const struct diag_heard *heard, size_t n,
		     struct receiver_found *out);
/* The address of the device the host was told of, or NULL. */
const uint8_t *hostpair_reported(const struct hostpair *h);
void hostpair_bonded(struct hostpair *h, const uint8_t addr[BTPOLICY_ADDR_LEN]);
/* number is the receiver number the device at addr has, or 0; over is whether it will get none on
 * this connection. */
enum hostpair_outcome hostpair_settled(struct hostpair *h, const uint8_t addr[BTPOLICY_ADDR_LEN],
				       uint8_t number, bool over);

#endif
