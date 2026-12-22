#ifndef HIDPP_H
#define HIDPP_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include "device.h"
#include "history.h"

#define HIDPP_TRIES 3
#define HIDPP_SHORT_REPORT_ID 0x10
/* The software ID of the dongle's own requests. */
#define HIDPP_SOFTWARE_ID 0x01
/* The feature of an error reply, which carries the request's feature and function after it. */
#define HIDPP_ERROR 0xff
#define HIDPP_BRIGHTNESS_DOWN 0x70
#define HIDPP_BRIGHTNESS_UP 0x6f
#define HIDPP_HELD_LEN 8

/* A request's feature and its function byte, the software ID included. */
struct hidpp_request {
	uint8_t feature;
	uint8_t function;
};

/* A HID++ 2.0 message without its report ID; a short one carries the first parameters only. */
struct hidpp_msg {
	uint8_t device;
	uint8_t feature;
	/* The function in the high nibble, the software ID in the low one. */
	uint8_t function;
	uint8_t params[HIDPP_PARAMS_MAX];
	bool is_long;
};

enum hidpp_step {
	HIDPP_IDLE,
	HIDPP_FIND_CONTROLS,
	HIDPP_DIVERT,
	HIDPP_FIND_BATTERY,
	HIDPP_FIND_UNIFIED_BATTERY,
	HIDPP_READ_BATTERY,
	HIDPP_FIND_WHEEL,
	HIDPP_READ_WHEEL,
	HIDPP_SET_WHEEL,
	HIDPP_FIND_INFO,
	HIDPP_READ_INFO,
	HIDPP_STEPS,
};

enum hidpp_wheel_mode {
	HIDPP_WHEEL_UNKNOWN,
	HIDPP_WHEEL_NOTCHES,
	HIDPP_WHEEL_HIRES,
};

/* A run settles one feature: a keyboard's divert or a mouse's wheel. */
struct hidpp_event {
	bool pending;
	struct diag_detail detail;
};

/*
 * The HID++ run at each connect. A keyboard's controls in hidpp.c's table are diverted over
 * feature 0x1B04 for the device's session only, since a persistent divert would also silence them
 * on the device's other hosts. The battery is read once, because a device can send its connect
 * battery event before the run can know the feature's index. A mouse's wheel is set to the
 * resolution the host wants.
 */
struct hidpp {
	enum device_kind kind;
	enum hidpp_step step;
	/* Feature indices: HIDPP_ERROR while unknown, 0 when absent. Fixed by the device's
	 * firmware, so kept until another device pairs. */
	/* Feature 0x1B04. */
	uint8_t controls;
	uint8_t control_index;
	/* Feature 0x1000, or 0x1004 on a device without it. */
	uint8_t battery;
	/* The device answered that it has no feature 0x1000. */
	bool no_battery_status;
	/* Feature 0x2121. */
	uint8_t wheel;
	/* High-resolution steps per notch; 0 until the mouse reports it. */
	uint8_t wheel_multiplier;
	bool hires_wanted;
	/* The mode the mouse last confirmed; a mouse can come back from a disconnect in either. */
	enum hidpp_wheel_mode wheel_mode;
	/* Another requester set the wheel since this connect. */
	bool wheel_set_by_other;
	/* The last wheel outcome hidpp_take_event gave, kept across connects. */
	struct diag_detail wheel_reported;
	/* Requests of this step, or pings before it, that the device took without answering. */
	uint8_t tries;
	/* A lookup's reply does not tell which feature it answers. While one from an earlier lookup
	 * may still come, a ping goes before the next lookup: a device answers in order, so every
	 * reply to an earlier request arrives before the one with ping_mark. */
	bool lookups_out;
	uint8_t ping_mark;
	bool awaiting;
	/* Still on the first step of the run hidpp_start began. */
	bool at_start;
	uint64_t taken_ms;
	/* The divert's controls so far this run. */
	uint8_t diverted;
	uint8_t refused;
	/* Feature 0x0003 is looked up once, then read at each start until a read succeeds. */
	bool ids_wanted;
	bool ids_known;
	uint8_t info;
	uint16_t product;
	uint8_t unit_id[4];
	/* The held controls of the last diverted-controls event the host was shown, without the
	 * dongle's own; the event lists up to four. */
	uint8_t host_held[HIDPP_HELD_LEN];
	struct hidpp_event event;
};

/* Reads a message from the len bytes after its report ID. */
void hidpp_msg_read(const uint8_t *bytes, size_t len, bool is_long, struct hidpp_msg *m);
/* Writes the message into the len bytes after its report ID, which the caller zeroed. */
void hidpp_msg_write(const struct hidpp_msg *m, uint8_t *bytes, size_t len);
/* The request a reply or an error reply answers; for an event, its own feature and function. */
struct hidpp_request hidpp_answers(const struct hidpp_msg *m);
/* The software ID of the request a message answers, or 0 for an event. */
uint8_t hidpp_software_id(const struct hidpp_msg *m);

/* Clears the run for a newly paired device: a keyboard has its controls diverted, a mouse its
 * wheel set to the resolution the host wants. */
void hidpp_init(struct hidpp *x, enum device_kind kind);
/* Starts the run at a connect; a run still on its first step is kept, since one connect can
 * call this several times. */
void hidpp_start(struct hidpp *x);
/* Sets the wheel resolution the host wants; the run sets the mouse's wheel to it. */
void hidpp_want_hires(struct hidpp *x, bool on);
/* Makes the run also read the device's product and unit IDs, until the next hidpp_init. */
void hidpp_want_ids(struct hidpp *x);
/* The mouse's wheel steps per notch: its multiplier once it confirms high resolution, else 1. */
uint8_t hidpp_wheel_steps(const struct hidpp *x);
/* Copies out the event the run settled, once; a wheel outcome only when it differs from the last
 * one copied out. */
bool hidpp_take_event(struct hidpp *x, struct hidpp_event *out);

#endif
