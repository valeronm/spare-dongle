#ifndef BLE_H
#define BLE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include <zephyr/kernel.h>

#include "btpolicy.h"
#include "hidpp.h"
#include "noise.h"

#define BLE_REPORT_MAX 64
#define BLE_MAP_MAX 1024
#define BLE_NAME_MAX BTPOLICY_NAME_MAX
#define BLE_ADDRESS_MAX 30
#define BLE_REASON_NOT_ESTABLISHED 0x3e

enum ble_event_type {
	BLE_ADVERT,
	BLE_CONNECTED,
	BLE_DISCONNECTED,
	BLE_FAILED,
	BLE_PAIRED,
	/* The device waits for the offered passkey to be typed on it. */
	BLE_PASSKEY_AWAITED,
	/* The device reported a key or click of the passkey. */
	BLE_KEYPRESS,
	BLE_NAME,
	BLE_PARAMS,
	BLE_ASKED,
	BLE_MAP_READ,
	BLE_APPEARANCE,
	BLE_REPORT,
	BLE_BATTERY,
	BLE_FORGOTTEN,
};

enum ble_stage {
	BLE_STAGE_CONNECT,
	BLE_STAGE_SECURITY,
	BLE_STAGE_DISCOVERY,
	BLE_STAGE_HID_SETUP,
	BLE_STAGE_MAP,
	BLE_STAGE_SUBSCRIBE,
};

struct ble_event {
	enum ble_event_type type;
	/* The slot the event is about; unset for BLE_ADVERT, and DEVICE_NO_SLOT for a BLE_FORGOTTEN
	 * device no slot held. */
	uint8_t slot;
	union {
		/* BLE_ADVERT: from a stored device or one offering the HID service. */
		struct btpolicy_advert advert;
		/* BLE_CONNECTED */
		struct {
			char address[BLE_ADDRESS_MAX];
			uint8_t addr[BTPOLICY_ADDR_LEN];
			bool auto_connected;
		} connected;
		/* BLE_DISCONNECTED: the stack's reason code, BLE_REASON_NOT_ESTABLISHED when the
		 * device never joined the connection. */
		uint8_t reason;
		/* BLE_FAILED */
		struct {
			enum ble_stage stage;
			int error;
			enum btpolicy_failure why;
		} failed;
		/* BLE_PAIRED: whether the device was typed the offered passkey and took the Bolt mode write. */
		struct {
			bool passkey_used;
			bool bolt_mode;
		} paired;
		/* BLE_PASSKEY_AWAITED: the passkey the device was given. */
		struct {
			uint32_t value;
			bool clicked;
		} passkey;
		enum btpolicy_keypress keypress;
		/* BLE_NAME: GAP Device Name read from the connected device. */
		char name[BLE_NAME_MAX + 1];
		struct diag_link_params params;
		struct diag_asked_params asked;
		/* BLE_REPORT: the bytes exclude the report ID. */
		struct {
			uint32_t received_us;
			uint8_t id;
			uint8_t len;
			uint8_t data[BLE_REPORT_MAX];
		} report;
		/* BLE_APPEARANCE: value is 0 for a device that has none or refuses the read, and
		 * answered is false for one that never replied. */
		struct {
			uint16_t value;
			bool answered;
		} appearance;
		/* BLE_BATTERY: the level is unknown once it cannot be read. */
		struct device_battery battery;
		/* BLE_FORGOTTEN: the stack's error, and the tag ble_forget was given. */
		struct {
			uint8_t addr[BTPOLICY_ADDR_LEN];
			uint8_t tag;
			int error;
		} forgotten;
	};
};

/* Starts the Bluetooth stack; a second call fails with -EALREADY once the first has run. */
int ble_start(void);
/* Runs an active scan, stopping ble_auto_connect when turned on; does nothing when already in
 * that state. */
int ble_scan(bool on);
/* Stops when count is 0 or a ble_forget is pending, stops ble_scan when starting, and does
 * nothing while the target list is unchanged. */
int ble_auto_connect(const struct btpolicy_target *targets, size_t count);
/* Every call that returns 0 ends in one BLE_DISCONNECTED for the slot, after a BLE_FAILED when a
 * stage failed. */
int ble_connect(uint8_t slot, const uint8_t addr[BTPOLICY_ADDR_LEN], bool clicks);
/* While on, a keyboard able to take a passkey is asked for this six-digit one as it pairs, and a
 * device connected with clicks is told it pairs with a Bolt receiver and asked for its low
 * DIAG_CLICK_PASSKEY_BITS. */
int ble_offer_passkey(bool on, uint32_t value);
uint8_t ble_stored_count(void);
/* Copies up to cap bonded addresses and returns how many bonds there are. */
uint8_t ble_stored(uint8_t addrs[][BTPOLICY_ADDR_LEN], uint8_t cap);
/* Deletes the device's bond through store_run, disconnecting it first if it is connected, and
 * reports BLE_FORGOTTEN; the device's adverts are dropped until then. Returns -ENOMEM while too
 * many deletes wait. */
int ble_forget(uint8_t slot, const uint8_t addr[BTPOLICY_ADDR_LEN], uint8_t tag);
/* Returns false when the wait ran out or ble_wake cut it short, and never blocks while an event
 * waits. */
bool ble_take_event(struct ble_event *ev, k_timeout_t wait);
/* Ends the wait in ble_take_event, now or at its next call, without an event; calls made before
 * that one count once. Safe from any thread. */
void ble_wake(void);
/* Copies the report map read at the slot's connection and returns its length, 0 before its
 * BLE_MAP_READ. */
size_t ble_copy_map(uint8_t slot, uint8_t *out, size_t cap);
/* Reads the connected device's GAP Appearance; a call that returns 0 ends in BLE_APPEARANCE. */
int ble_read_appearance(uint8_t slot);
void ble_disconnect(uint8_t slot);
/* Disconnects as a host that is powering off does. */
void ble_power_off(uint8_t slot);
/* Queues a HID++ long report for the device; -EBUSY while the last one waits to be written,
 * -ENOTCONN without a connection, -ENOENT when the device has no such report. */
int ble_send_hidpp(uint8_t slot, const uint8_t data[HIDPP_LONG_LEN]);
/* Queues the keyboard LED value, replacing one not yet written. */
int ble_send_leds(uint8_t slot, uint8_t report_id, uint8_t leds);
/* Reads the slot's signal from the controller; fails with -ENOTCONN without a device and -ENODATA
 * when the controller has no reading yet. */
int ble_rssi(uint8_t slot, int8_t *dbm);
/* Whether the bond with the device was made by LE Secure Connections, not legacy pairing; false
 * for an address without a bond. */
bool ble_bond_secure(const uint8_t addr[BTPOLICY_ADDR_LEN]);
const char *ble_stage_name(enum ble_stage stage);
/* Takes the energy read on the data channels since the last call; it always counts toward the
 * minute, since the links hop over every data channel; *home is always CHANMOVE_NO_HOME. */
bool ble_take_noise(struct noise_tally *t, int *home);

#endif
