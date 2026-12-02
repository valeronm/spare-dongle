#include <string.h>

#include "hostpair.h"

void hostpair_discovering(struct hostpair *h)
{
	*h = (struct hostpair){.phase = HOSTPAIR_DISCOVERING};
}

void hostpair_end(struct hostpair *h)
{
	*h = (struct hostpair){0};
}

/* The host pairs the first device it is told of, so only one is told. */
bool hostpair_report(struct hostpair *h, const struct diag_heard *heard, size_t n,
		     struct receiver_found *out)
{
	if (h->phase != HOSTPAIR_DISCOVERING) {
		return false;
	}
	for (size_t i = 0; i < n; i++) {
		const struct diag_heard *d = &heard[i];
		enum device_kind kind = (enum device_kind)d->kind;

		if (d->name[0] == 0) {
			continue;
		}
		*out = (struct receiver_found){
			.kind = kind,
			.typed_passkey = !btpolicy_pairs_by_clicks(kind, d->flags & DIAG_HEARD_BOLT),
		};
		/* The address's first byte is its type. */
		memcpy(out->addr, &d->addr[1], sizeof(out->addr));
		receiver_copy_name(out->name, (const char *)d->name, sizeof(d->name));
		memcpy(h->addr, d->addr, sizeof(h->addr));
		h->phase = HOSTPAIR_REPORTED;
		return true;
	}
	return false;
}

const uint8_t *hostpair_reported(const struct hostpair *h)
{
	return h->phase == HOSTPAIR_REPORTED ? h->addr : NULL;
}

void hostpair_bonded(struct hostpair *h, const uint8_t addr[BTPOLICY_ADDR_LEN])
{
	if (h->phase == HOSTPAIR_REPORTED && memcmp(addr, h->addr, sizeof(h->addr)) == 0) {
		h->phase = HOSTPAIR_WAITING;
	}
}

enum hostpair_outcome hostpair_settled(struct hostpair *h, const uint8_t addr[BTPOLICY_ADDR_LEN],
				       uint8_t number, bool over)
{
	if (h->phase != HOSTPAIR_WAITING || memcmp(addr, h->addr, sizeof(h->addr)) != 0 ||
	    (number == 0 && !over)) {
		return HOSTPAIR_PENDING;
	}
	hostpair_end(h);
	return number != 0 ? HOSTPAIR_PAIRED : HOSTPAIR_FAILED;
}
