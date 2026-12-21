#ifndef REPORTS_H
#define REPORTS_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include "device.h"
#include "diagwire.h"

#define REPORTS_QUEUE_LEN 64
#define REPORT_KEYBOARD_LEN 8
#define REPORT_MODIFIER_FIRST 0xe0
#define REPORT_KEY_SLOTS 6
/* The NKRO report covers the keyboard-page usages below the modifiers. */
#define REPORT_NKRO_KEYS REPORT_MODIFIER_FIRST
#define REPORT_NKRO_LEN (REPORT_NKRO_KEYS / 8)
#define REPORT_MOUSE_LEN 8
/* The wheel steps per notch the USB mouse offers a host that turns on high resolution. */
#define REPORT_WHEEL_HIRES_STEPS 8
#define REPORT_MOUSE_BOOT_LEN 3
/* The extra interface's report lengths count the report ID byte. */
#define REPORT_EXTRA_ID_CONSUMER 1
#define REPORT_EXTRA_ID_SYSTEM 2
#define REPORT_EXTRA_ID_KEYS 3
#define REPORT_EXTRA_USAGE_LEN 3
#define REPORT_EXTRA_LEN (1 + REPORT_NKRO_LEN)
#define REPORT_USB_MAX_LEN REPORT_EXTRA_LEN

enum report_usb_kind {
	REPORT_USB_BOOT,
	REPORT_USB_NKRO,
	REPORT_USB_CONSUMER,
	REPORT_USB_SYSTEM,
	REPORT_USB_MOUSE,
};

struct report_usb {
	enum report_usb_kind kind;
	union {
		uint8_t boot[REPORT_KEYBOARD_LEN];
		uint8_t nkro[REPORT_NKRO_LEN];
		uint16_t usage;
		struct report_mouse mouse;
	};
};

struct report_stamp {
	/* DEVICE_NO_SLOT on a report the dongle makes up itself, such as a release or a resend of
	 * the state. */
	uint8_t slot;
	uint32_t received_us;
};

#define REPORT_UNSTAMPED ((struct report_stamp){.slot = DEVICE_NO_SLOT})

struct report_entry {
	struct report_usb report;
	struct report_stamp stamp;
};

/* The delay from each stamped report's receipt to its delivery to the host. */
struct report_latency {
	uint32_t count;
	uint32_t max_us;
	uint32_t untaken_max_us;
	uint64_t sum_us;
};

enum report_iface {
	REPORT_IFACE_KEYBOARD,
	REPORT_IFACE_EXTRA,
	REPORT_IFACE_MOUSE,
	REPORT_IFACES,
};

struct report_queue {
	struct report_entry items[REPORTS_QUEUE_LEN];
	uint8_t head;
	uint8_t count;
};

/* What one device holds; motion is sent once and not held. */
struct report_held {
	uint8_t keys[REPORT_KEYS_LEN];
	uint16_t buttons;
	uint16_t consumer;
	/* The consumer usage of its diverted controls, apart from its own reports. */
	uint16_t diverted;
	uint16_t system;
};

struct reports {
	struct report_queue queues[REPORT_IFACES];
	/* What the host was last sent of each kind, all devices together. */
	struct report current[REPORT_KINDS];
	/* What each device holds, by the slot that sent it. */
	struct report_held held[DEVICE_SLOTS];
	/* The last boot and NKRO reports; a held key keeps its place in them until released. */
	struct report_usb boot, nkro;
	bool live;
	uint32_t merges;
	struct report_latency latency[DEVICE_SLOTS];
};

void reports_init(struct reports *r);
/* Converts wheel steps of from_steps per notch into to_steps per notch, keeping the part of a step
 * not yet sent in carry; a result beyond -INT8_MAX..INT8_MAX is clamped, and the excess is not
 * carried. */
int8_t reports_scale_wheel(int *carry, int value, int from_steps, int to_steps);

/* A boot report's modifier byte and key slots as held keys; usages below REPORT_KEY_FIRST are
 * not keys. */
struct report reports_held_keys(uint8_t modifiers, const uint8_t slots[REPORT_KEY_SLOTS]);
bool reports_key_held(const struct report *r, uint8_t usage);
bool reports_keys_empty(const struct report *r);

/* Whether any report holds a key, a consumer or system usage, a mouse button or movement. */
bool reports_pressed(const struct report *r, size_t n);

/*
 * Returns one bit per enum report_iface whose report changed, mouse motion counting as a change,
 * whether or not it was queued. A keyboard report's held keys are split into the boot report and
 * the NKRO report: a held key keeps its place, a newly held key takes the first empty boot slot in
 * usage order or else the NKRO report, and a key 0xe0 or above with no free slot is dropped. A
 * consumer or system usage the USB report descriptors do not declare is sent as released.
 * Each slot holds its own state, and the host is sent all of them together: the keys and buttons
 * any slot holds, and of the consumer and system usages the one just pressed, or else the one shown
 * while a slot still holds it, or else any slot's.
 */
unsigned reports_update(struct reports *r, uint8_t slot, const struct report *next,
			struct report_stamp stamp);
unsigned reports_update_diverted(struct reports *r, uint8_t slot, uint16_t usage,
				 struct report_stamp stamp);
/* Releases what the slot holds, and returns the interfaces whose report changed. */
unsigned reports_release_device(struct reports *r, uint8_t slot);
/* Releases what the slot holds except its mouse buttons, and returns the interfaces whose report
 * changed. */
unsigned reports_release_device_keys(struct reports *r, uint8_t slot);
void reports_release_all(struct reports *r);
/* Returns true while the host sees any key, modifier or media usage down. */
bool reports_any_held(const struct reports *r);

/*
 * While not live (USB suspended or unconfigured) only the current state is kept; going live
 * queues the current state of every report kind so the host resynchronizes.
 */
void reports_set_live(struct reports *r, bool live);
bool reports_peek(const struct reports *r, enum report_iface iface, struct report_entry *out);
void reports_pop(struct reports *r, enum report_iface iface);
/* Counts a stamped entry's delay toward its slot's latency once the host has it. */
void reports_delivered(struct reports *r, const struct report_entry *sent, uint32_t now_us);
/* The slot's longest delay since this was last called; 0 when nothing was delivered. */
uint32_t reports_take_latency_max_us(struct reports *r, uint8_t slot);
/* UINT32_MAX before any stamped report is delivered. */
uint32_t reports_latency_average_us(const struct report_latency *l);
enum report_iface reports_iface(enum report_usb_kind kind);
/* Returns the length written. */
size_t reports_encode(const struct report_usb *r, bool mouse_boot,
		      uint8_t out[REPORT_USB_MAX_LEN]);

/* While *muted, clears a mouse report's buttons; a report with no button down ends it. */
void reports_mute_buttons(bool *muted, struct report *r);

#endif
