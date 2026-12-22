#ifndef HIDCHAN_H
#define HIDCHAN_H

#include <stdbool.h>
#include <stdint.h>

#include "hidpp.h"

enum hidchan_client {
	HIDCHAN_NONE,
	HIDCHAN_RUN,
	HIDCHAN_HOST,
};

enum hidchan_host {
	HIDCHAN_HOST_NONE,
	HIDCHAN_HOST_WAITING,
	HIDCHAN_HOST_OUT,
};

enum hidchan_host_result {
	/* The dongle answers in the device's place; the reply goes to the host now. */
	HIDCHAN_ANSWERED,
	HIDCHAN_ACCEPTED,
	HIDCHAN_REFUSED,
};

struct hidchan_rx {
	/* A diverted-controls event, with the usage of the first held control, or 0. */
	bool diverted;
	uint16_t usage;
	/* The message as the host is to see it, when it is to see it. */
	bool for_host;
	struct hidpp_msg host;
};

/* A device keeps only the later of two requests it is sent at once, so the dongle's run and the
 * host's request take turns with one out at a time. */
struct hidchan {
	struct hidpp run;
	struct hidpp_msg host;
	enum hidchan_host host_state;
	uint64_t host_out_ms;
	/* A request out or handed to the transport when it was dropped, whose late answer the host
	 * was already told it would not get. */
	bool has_abandoned;
	struct hidpp_request abandoned;
	/* Given to the transport by hidchan_next and not yet taken or untaken. */
	enum hidchan_client handed;
	bool host_turn;
	uint32_t retry_ms;
};

/* Clears the channel for a newly paired device; see hidpp_init. */
void hidchan_init(struct hidchan *c, enum device_kind kind, uint32_t retry_ms);
/* The time a request out is given before it is sent again or, for the host's, given up. */
void hidchan_set_retry(struct hidchan *c, uint32_t retry_ms);
/* Takes a request from the host, or writes the reply when it is answered in the device's place;
 * refused while another of the host's waits to be sent or is out within the retry time. */
enum hidchan_host_result hidchan_from_host(struct hidchan *c, const struct hidpp_msg *m,
					   uint64_t now_ms, struct hidpp_msg *reply);
/* Writes the request to send now and returns true; false while one is out or handed to the
 * transport. The transport answers each one it is given with hidchan_taken or hidchan_untaken. */
bool hidchan_next(struct hidchan *c, uint8_t device, uint64_t now_ms, struct hidpp_msg *out);
/* Records that the transport took the request hidchan_next last wrote. */
void hidchan_taken(struct hidchan *c, uint64_t now_ms);
/* The transport could not send the request hidchan_next last wrote, which is given again. */
void hidchan_untaken(struct hidchan *c);
/* Takes a message from the device, updating the battery it reports. The host is not given a reply
 * to the dongle's own request or the late answer to a dropped one. */
void hidchan_rx(struct hidchan *c, struct device_battery *b, const struct hidpp_msg *m,
		struct hidchan_rx *out);
/* The device disconnected or went silent. Returns true, with the request in unanswered, when a
 * host request was waiting or out; the answer to one out or handed to the transport is kept from
 * the host if it comes. */
bool hidchan_drop(struct hidchan *c, struct hidpp_msg *unanswered);

#endif
