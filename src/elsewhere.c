#include <zephyr/sys/util.h>
#include "btlist.h"
#include "elsewhere.h"
#include "link.h"
#include "store.h"
#include "unifying_pairing.h"

#define NUPHY_KEYBOARDS 1

static struct diag_device devices[NUPHY_KEYBOARDS + UNIFYING_PLACES + BTPOLICY_STORED_MAX];
static struct {
	uint8_t first;
	uint8_t count;
} lists[PROTOCOL_BLUETOOTH + 1];

static size_t load_nuphy(struct diag_device *out)
{
	struct link_record record;

	return store_load_nuphy(&record, sizeof(record)) && link_record_device(&record, out);
}

static size_t load_unifying(struct diag_device *out)
{
	uint8_t record[UNIFYING_RECORD_LEN];
	size_t n = 0;

	for (uint8_t place = 0; place < UNIFYING_PLACES; place++) {
		if (store_load_unifying(place, record, sizeof(record))) {
			unifying_record_device(record, place, &out[n++]);
		}
	}
	return n;
}

static size_t load_bluetooth(struct diag_device *out)
{
	static const uint8_t *const connected[BT_LINKS];
	struct btlist list;

	if (!store_load_bluetooth(&list)) {
		return 0;
	}
	return btlist_devices(&list, connected, out);
}

void elsewhere_load(enum protocol active)
{
	static size_t (*const load[])(struct diag_device *out) = {
		[PROTOCOL_NUPHY] = load_nuphy,
		[PROTOCOL_UNIFYING] = load_unifying,
		[PROTOCOL_BLUETOOTH] = load_bluetooth,
	};
	size_t n = 0;

	BUILD_ASSERT(ARRAY_SIZE(load) == ARRAY_SIZE(lists));
	for (size_t p = PROTOCOL_NUPHY; p < ARRAY_SIZE(load); p++) {
		if (p != active) {
			lists[p].first = n;
			lists[p].count = load[p](&devices[n]);
			n += lists[p].count;
		}
	}
}

size_t elsewhere_devices(enum protocol p, const struct diag_device **out)
{
	*out = &devices[lists[p].first];
	return lists[p].count;
}
