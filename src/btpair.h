#ifndef BTPAIR_H
#define BTPAIR_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include "btpolicy.h"
#include "btseen.h"
#include "pairwin.h"

struct btpair {
	struct pairwin window;
	struct btseen seen;
	bool has_pick;
	/* Holds the picked device from the pick until the window opens again. */
	struct diag_heard picked;
	struct {
		/* Set only while the window is open. */
		bool awaited;
		uint8_t slot;
		uint32_t value;
		bool clicked;
		uint8_t entered;
		uint8_t name[DIAG_NAME_MAX];
	} passkey;
};

void btpair_init(struct btpair *p);
/* Stays open for DIAG_PICK_WINDOW_MS, or while a device it took waits for its passkey. */
void btpair_open_to_pick(struct btpair *p, uint64_t now_ms);
bool btpair_is_open(const struct btpair *p, uint64_t now_ms);
/* btpolicy_wants with the window's rules for a new device: one heard while picking is listed, and
 * only the picked one is wanted. */
struct btpolicy_choice btpair_wants(struct btpair *p, const struct btpolicy *policy,
				    const struct btpolicy_advert *a, uint64_t now_ms);
/* Writes the devices listed while picking, in the order they were first heard, and returns how
 * many. */
size_t btpair_heard(const struct btpair *p, uint64_t now_ms, struct diag_heard out[BTSEEN_MAX]);
/* Picks a device listed within BTSEEN_FRESH_MS, or takes the one already picked; false outside
 * picking and for any other device. */
bool btpair_pick(struct btpair *p, const uint8_t addr[BTPOLICY_ADDR_LEN], uint64_t now_ms);
/* Picks the only device listed once it has been alone for DIAG_SOLE_PICK_MS, and returns whether
 * it picked. */
bool btpair_pick_sole(struct btpair *p, uint64_t now_ms);
/* Returns false and does nothing in a closed window. */
bool btpair_passkey_awaited(struct btpair *p, uint8_t slot, uint32_t passkey, bool clicked,
			    const char *name, uint64_t now_ms);
/* Counts a click of the device that waits for a clicked passkey, and returns whether it did. */
bool btpair_keypress(struct btpair *p, uint8_t slot, enum btpolicy_keypress keypress);
void btpair_close(struct btpair *p);
/* Returns true once when a window that was open has passed its length, and closes it. */
bool btpair_ran_out(struct btpair *p, uint64_t now_ms);
/* Closes the window and tells the policy. */
void btpair_paired(struct btpair *p, struct btpolicy *policy, uint8_t slot);
/* Closes the window when the picked device refused or the device in slot waits for its passkey;
 * returns whether it closed an open window. */
bool btpair_attempt_failed(struct btpair *p, uint8_t slot, bool refused, uint64_t now_ms);
/* Fills the status's pairing window, passkey, entered clicks and device name. */
void btpair_status(const struct btpair *p, uint64_t now_ms, struct diag_status *st);

#endif
