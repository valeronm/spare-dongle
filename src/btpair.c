#include <string.h>

#include "btpair.h"

enum btpair_state {
	BTPAIR_CLOSED,
	/* The new devices heard are listed until the user picks one. */
	BTPAIR_PICKING,
	BTPAIR_PICKED,
	BTPAIR_PASSKEY,
};

void btpair_init(struct btpair *p)
{
	*p = (struct btpair){0};
}

void btpair_open_to_pick(struct btpair *p, uint64_t now_ms)
{
	pairwin_open(&p->window, DIAG_PICK_WINDOW_MS, now_ms);
	p->passkey.awaited = false;
	p->has_pick = false;
	btseen_clear(&p->seen);
}

static enum btpair_state btpair_state(const struct btpair *p, uint64_t now_ms)
{
	if (!pairwin_is_open(&p->window, p->passkey.awaited, now_ms)) {
		return BTPAIR_CLOSED;
	}
	if (p->passkey.awaited) {
		return BTPAIR_PASSKEY;
	}
	return p->has_pick ? BTPAIR_PICKED : BTPAIR_PICKING;
}

bool btpair_is_open(const struct btpair *p, uint64_t now_ms)
{
	return btpair_state(p, now_ms) != BTPAIR_CLOSED;
}

struct btpolicy_choice btpair_wants(struct btpair *p, const struct btpolicy *policy,
				    const struct btpolicy_advert *a, uint64_t now_ms)
{
	enum btpair_state state = btpair_state(p, now_ms);
	struct btpolicy_choice choice = btpolicy_wants(policy, a, state != BTPAIR_CLOSED, now_ms);

	if (a->stored || choice.want == BTPOLICY_IGNORE) {
		return choice;
	}
	if (state == BTPAIR_PICKING) {
		btseen_heard(&p->seen, a, now_ms);
		return BTPOLICY_CHOICE_IGNORE;
	}
	if (!p->has_pick || memcmp(p->picked.addr, a->addr, BTPOLICY_ADDR_LEN) != 0) {
		return BTPOLICY_CHOICE_IGNORE;
	}
	return choice;
}

size_t btpair_heard(const struct btpair *p, uint64_t now_ms, struct diag_heard out[BTSEEN_MAX])
{
	return btpair_state(p, now_ms) == BTPAIR_PICKING ? btseen_fresh(&p->seen, now_ms, out) : 0;
}

static const struct diag_heard *sole_heard(const struct btpair *p, uint64_t now_ms,
					   uint64_t *left_ms)
{
	const struct diag_heard *heard;
	uint64_t alone_ms;

	if (btpair_state(p, now_ms) != BTPAIR_PICKING) {
		return NULL;
	}
	heard = btseen_sole(&p->seen, now_ms, &alone_ms);
	if (heard != NULL) {
		*left_ms = alone_ms < DIAG_SOLE_PICK_MS ? DIAG_SOLE_PICK_MS - alone_ms : 0;
	}
	return heard;
}

bool btpair_pick(struct btpair *p, const uint8_t addr[BTPOLICY_ADDR_LEN], uint64_t now_ms)
{
	enum btpair_state state = btpair_state(p, now_ms);
	const struct diag_heard *heard;

	/* The dongle may have picked it on its own before a host that was told of it asks. */
	if (state == BTPAIR_PICKED) {
		return memcmp(p->picked.addr, addr, BTPOLICY_ADDR_LEN) == 0;
	}
	heard = btseen_find(&p->seen, addr, now_ms);
	if (state != BTPAIR_PICKING || heard == NULL) {
		return false;
	}
	p->picked = *heard;
	p->has_pick = true;
	return true;
}

bool btpair_pick_sole(struct btpair *p, uint64_t now_ms)
{
	uint64_t left_ms;
	const struct diag_heard *heard = sole_heard(p, now_ms, &left_ms);

	return heard != NULL && left_ms == 0 && btpair_pick(p, heard->addr, now_ms);
}

bool btpair_passkey_awaited(struct btpair *p, uint8_t slot, uint32_t passkey, bool clicked,
			    const char *name, uint64_t now_ms)
{
	if (!btpair_is_open(p, now_ms)) {
		return false;
	}
	p->passkey.awaited = true;
	p->passkey.slot = slot;
	p->passkey.value = passkey;
	p->passkey.clicked = clicked;
	p->passkey.entered = 0;
	strncpy((char *)p->passkey.name, name, sizeof(p->passkey.name));
	return true;
}

/* A device may send its keypress notifications in any order. */
static uint8_t entered(uint8_t n, enum btpolicy_keypress keypress)
{
	switch (keypress) {
	case BTPOLICY_KEY_ENTERED:
		return n < DIAG_CLICK_PASSKEY_BITS ? n + 1 : DIAG_CLICK_PASSKEY_BITS;
	case BTPOLICY_KEY_ERASED:
		return n > 0 ? n - 1 : 0;
	case BTPOLICY_ENTRY_COMPLETED:
		return DIAG_CLICK_PASSKEY_BITS;
	case BTPOLICY_ENTRY_STARTED:
	case BTPOLICY_ENTRY_CLEARED:
	default:
		return 0;
	}
}

static bool awaits_passkey(const struct btpair *p, uint8_t slot)
{
	return p->passkey.awaited && p->passkey.slot == slot;
}

bool btpair_keypress(struct btpair *p, uint8_t slot, enum btpolicy_keypress keypress)
{
	if (!awaits_passkey(p, slot) || !p->passkey.clicked) {
		return false;
	}
	p->passkey.entered = entered(p->passkey.entered, keypress);
	return true;
}

void btpair_close(struct btpair *p)
{
	p->passkey.awaited = false;
	pairwin_close(&p->window);
}

bool btpair_ran_out(struct btpair *p, uint64_t now_ms)
{
	return pairwin_ran_out(&p->window, p->passkey.awaited, now_ms);
}

void btpair_paired(struct btpair *p, struct btpolicy *policy, uint8_t slot)
{
	btpair_close(p);
	btpolicy_paired(policy, slot);
}

bool btpair_attempt_failed(struct btpair *p, uint8_t slot, bool refused, uint64_t now_ms)
{
	if (awaits_passkey(p, slot) || (refused && btpair_is_open(p, now_ms))) {
		btpair_close(p);
		return true;
	}
	return false;
}

void btpair_status(const struct btpair *p, uint64_t now_ms, struct diag_status *st)
{
	const struct diag_heard *sole;
	uint64_t left_ms;

	st->passkey = 0;
	st->passkey_entered = 0;
	st->sole_left_s = 0;
	pairwin_status(&p->window, p->passkey.awaited, now_ms, st);
	memset(st->pairing_name, 0, sizeof(st->pairing_name));
	switch (btpair_state(p, now_ms)) {
	case BTPAIR_CLOSED:
		st->pairing_window = DIAG_WINDOW_CLOSED;
		break;
	case BTPAIR_PICKING:
		st->pairing_window = DIAG_WINDOW_PICKING;
		sole = sole_heard(p, now_ms, &left_ms);
		if (sole != NULL) {
			/* The pick runs after the status is built, and zero reads as no count. */
			st->sole_left_s = left_ms > 0 ? pairwin_seconds_up(left_ms) : 1;
			memcpy(st->pairing_name, sole->name, sizeof(st->pairing_name));
		}
		break;
	case BTPAIR_PICKED:
		st->pairing_window = DIAG_WINDOW_PICKED;
		memcpy(st->pairing_name, p->picked.name, sizeof(st->pairing_name));
		break;
	case BTPAIR_PASSKEY:
		st->pairing_window = p->passkey.clicked ? DIAG_WINDOW_PASSKEY_CLICKED
							: DIAG_WINDOW_PASSKEY_AWAITED;
		st->passkey = p->passkey.value;
		st->passkey_entered = p->passkey.entered;
		memcpy(st->pairing_name, p->passkey.name, sizeof(st->pairing_name));
		break;
	}
}
