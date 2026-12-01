#ifndef HIDPP_TRANSPORT_H
#define HIDPP_TRANSPORT_H

#include "hidpp.h"

/* Not for callers outside the channel: the dongle's requests and the host's must take turns. */

/* Writes the request due now and returns true; a request unanswered within retry_ms is sent again,
 * up to HIDPP_TRIES times. */
bool hidpp_request(struct hidpp *x, uint8_t device, uint64_t now_ms, uint32_t retry_ms,
		   struct hidpp_msg *out);
/* Records that the device took the request hidpp_request wrote. */
void hidpp_taken(struct hidpp *x, uint64_t now_ms);
/* Whether a request the device took is still within its retry time. */
bool hidpp_awaiting(const struct hidpp *x, uint64_t now_ms, uint32_t retry_ms);
/* Takes a message from the device, updating the battery it reports and following a wheel mode
 * another requester set. Returns true for a diverted-controls event, with the usage of the first
 * held control in the table, or 0. */
bool hidpp_rx(struct hidpp *x, struct device_battery *b, const struct hidpp_msg *m,
	      uint16_t *usage);
/* Whether to answer a request from the host as done instead of sending it to the device, because
 * it would clear the divert of a control the dongle diverts; writes the reply to send the host. */
bool hidpp_answered(const struct hidpp *x, const struct hidpp_msg *request,
		    struct hidpp_msg *reply);
/* Takes a message from the device for the host, removing the controls the dongle diverts from a
 * diverted-controls event. Returns false when the host is not to see it. */
bool hidpp_shown(struct hidpp *x, struct hidpp_msg *m);

#endif
