#include <string.h>
#include "btlist.h"
#include "test.h"

static const uint8_t mx[BTPOLICY_ADDR_LEN] = {1, 0xd9, 0x9a, 0xa6, 0x49, 0xbb, 0xeb};
static const uint8_t air[BTPOLICY_ADDR_LEN] = {1, 0x24, 0xa8, 0x4b, 0x3c, 0x7d, 0xd6};
static const uint8_t old[BTPOLICY_ADDR_LEN] = {1, 0xd8, 0x9a, 0xa6, 0x49, 0xbb, 0xeb};

static bool is(const struct btlist_entry *e, const uint8_t *addr, const char *name)
{
	char want[BTLIST_NAME_LEN] = {0};

	strncpy(want, name, sizeof(want));
	return memcmp(e->addr, addr, BTPOLICY_ADDR_LEN) == 0 &&
	       memcmp(e->name, want, sizeof(want)) == 0;
}

static void a_connecting_keyboard_moves_to_the_front_with_its_name(void)
{
	struct btlist l = {0};

	CHECK(btlist_connected(&l, mx, "MX Keys"));
	CHECK(btlist_connected(&l, air, "NuPhy Air75 V2-1"));
	CHECK_EQ(l.count, 2);
	CHECK(is(&l.entries[0], air, "NuPhy Air75 V2-1"));
	CHECK(is(&l.entries[1], mx, "MX Keys"));
	CHECK(btlist_connected(&l, mx, "MX Keys"));
	CHECK(is(&l.entries[0], mx, "MX Keys"));
	CHECK(is(&l.entries[1], air, "NuPhy Air75 V2-1"));
	CHECK_EQ(l.count, 2);
}

static void connecting_again_unchanged_changes_nothing(void)
{
	struct btlist l = {0};

	btlist_connected(&l, mx, "MX Keys");
	CHECK(!btlist_connected(&l, mx, "MX Keys"));
	CHECK(btlist_connected(&l, mx, "MX Keys S"));
	CHECK(is(&l.entries[0], mx, "MX Keys S"));
}

static void a_long_name_is_cut_to_the_field(void)
{
	struct btlist l = {0};

	btlist_connected(&l, mx, "A keyboard with a very long name indeed");
	CHECK(memcmp(l.entries[0].name, "A keyboard with a very l", BTLIST_NAME_LEN) == 0);
}

static void pairing_records_whether_a_passkey_was_typed(void)
{
	struct btlist l = {0};

	CHECK(btlist_paired(&l, air, DEVICE_KIND_KEYBOARD, false, false, ""));
	CHECK(btlist_paired(&l, mx, DEVICE_KIND_KEYBOARD, true, false, ""));
	CHECK_EQ(l.count, 2);
	CHECK(is(&l.entries[0], mx, ""));
	CHECK(!(l.entries[0].flags & BTLIST_NO_PASSKEY));
	CHECK(l.entries[1].flags & BTLIST_NO_PASSKEY);
	CHECK(!btlist_paired(&l, mx, DEVICE_KIND_KEYBOARD, true, false, ""));
	btlist_connected(&l, air, "NuPhy Air75 V2-1");
	CHECK(l.entries[0].flags & BTLIST_NO_PASSKEY);
}

static void pairing_records_the_name_the_device_gave(void)
{
	struct btlist l = {0};

	CHECK(btlist_paired(&l, mx, DEVICE_KIND_KEYBOARD, true, false, "MX Keys"));
	CHECK(is(&l.entries[0], mx, "MX Keys"));
	CHECK(!btlist_paired(&l, mx, DEVICE_KIND_KEYBOARD, true, false, "MX Keys"));
	CHECK(btlist_paired(&l, mx, DEVICE_KIND_KEYBOARD, true, false, "MX Keys S"));
	CHECK(is(&l.entries[0], mx, "MX Keys S"));
}

static void pairing_with_no_name_keeps_the_stored_one(void)
{
	struct btlist l = {0};

	btlist_paired(&l, mx, DEVICE_KIND_KEYBOARD, true, false, "MX Keys");
	CHECK(!btlist_paired(&l, mx, DEVICE_KIND_KEYBOARD, true, false, ""));
	CHECK(is(&l.entries[0], mx, "MX Keys"));
}

static void removing_closes_the_gap(void)
{
	struct btlist l = {0};

	btlist_connected(&l, old, "MX Keys");
	btlist_connected(&l, air, "NuPhy Air75 V2-1");
	btlist_connected(&l, mx, "MX Keys");
	CHECK(btlist_remove(&l, air));
	CHECK_EQ(l.count, 2);
	CHECK(is(&l.entries[0], mx, "MX Keys"));
	CHECK(is(&l.entries[1], old, "MX Keys"));
	CHECK(!btlist_remove(&l, air));
}

static void reconciling_drops_entries_without_a_bond_and_adds_bonds_without_an_entry(void)
{
	const uint8_t bonded[][BTPOLICY_ADDR_LEN] = {
		{1, 0xd9, 0x9a, 0xa6, 0x49, 0xbb, 0xeb},
		{1, 0xd8, 0x9a, 0xa6, 0x49, 0xbb, 0xeb},
	};
	struct btlist l = {0};

	btlist_connected(&l, mx, "MX Keys");
	btlist_connected(&l, air, "NuPhy Air75 V2-1");
	CHECK(btlist_reconcile(&l, bonded, 2));
	CHECK_EQ(l.count, 2);
	CHECK(is(&l.entries[0], mx, "MX Keys"));
	CHECK(is(&l.entries[1], old, ""));
	CHECK(!btlist_reconcile(&l, bonded, 2));
}

static void a_full_list_takes_no_more_devices(void)
{
	struct btlist l = {0};
	uint8_t addr[BTPOLICY_ADDR_LEN] = {1};

	for (uint8_t i = 0; i < BTPOLICY_STORED_MAX; i++) {
		addr[1] = i;
		CHECK(btlist_connected(&l, addr, "k"));
	}
	addr[1] = 99;
	CHECK(!btlist_connected(&l, addr, "k"));
	CHECK(!btlist_paired(&l, addr, DEVICE_KIND_KEYBOARD, true, false, ""));
	CHECK_EQ(l.count, BTPOLICY_STORED_MAX);
}

static void only_a_listed_keyboard_is_in_the_list(void)
{
	struct btlist l = {0};
	const uint8_t mx[BTPOLICY_ADDR_LEN] = {1, 1};
	const uint8_t air[BTPOLICY_ADDR_LEN] = {1, 2};

	btlist_connected(&l, mx, "MX Keys");
	CHECK(btlist_has(&l, mx));
	CHECK(!btlist_has(&l, air));
	btlist_remove(&l, mx);
	CHECK(!btlist_has(&l, mx));
}

static const uint8_t mouse[BTPOLICY_ADDR_LEN] = {1, 0x17, 0x3e, 0xff, 0x26, 0x33, 0xd4};

static void pairing_records_the_kind(void)
{
	struct btlist l = {0};

	CHECK(btlist_paired(&l, mouse, DEVICE_KIND_MOUSE, false, false, ""));
	CHECK(btlist_paired(&l, mx, DEVICE_KIND_KEYBOARD, true, false, ""));
	CHECK_EQ(btlist_kind(&l, mouse), DEVICE_KIND_MOUSE);
	CHECK_EQ(btlist_kind(&l, mx), DEVICE_KIND_KEYBOARD);
	CHECK_EQ(btlist_kind(&l, air), DEVICE_NO_KIND);
	CHECK(btlist_connected(&l, mouse, "MX Master 3S"));
	CHECK_EQ(btlist_kind(&l, mouse), DEVICE_KIND_MOUSE);
}

static bool never_secure(const uint8_t addr[BTPOLICY_ADDR_LEN])
{
	(void)addr;
	return false;
}

static bool always_secure(const uint8_t addr[BTPOLICY_ADDR_LEN])
{
	(void)addr;
	return true;
}

static bool only_the_mouse_is_secure(const uint8_t addr[BTPOLICY_ADDR_LEN])
{
	return memcmp(addr, mouse, BTPOLICY_ADDR_LEN) == 0;
}

static void the_security_is_unknown_until_it_is_learned(void)
{
	const uint8_t unknown = DIAG_PAIRING_KNOWN | DIAG_PAIRING_SECURITY_UNKNOWN;
	struct btlist l = {0};

	btlist_paired(&l, mx, DEVICE_KIND_KEYBOARD, true, false, "");
	btlist_paired(&l, mouse, DEVICE_KIND_MOUSE, false, true, "");
	CHECK_EQ(btlist_pairing(btlist_entry(&l, mouse)), unknown | DIAG_PAIRING_BOLT);
	CHECK_EQ(btlist_pairing(btlist_entry(&l, mx)), unknown | DIAG_PAIRING_PASSKEY);
	CHECK(btlist_learned_security(&l, only_the_mouse_is_secure));
	CHECK_EQ(btlist_pairing(btlist_entry(&l, mouse)),
		 DIAG_PAIRING_KNOWN | DIAG_PAIRING_SECURE | DIAG_PAIRING_BOLT);
	CHECK_EQ(btlist_pairing(btlist_entry(&l, mx)), DIAG_PAIRING_KNOWN | DIAG_PAIRING_PASSKEY);
	CHECK(!btlist_learned_security(&l, only_the_mouse_is_secure));
}

static void a_device_paired_again_another_way_has_its_new_security(void)
{
	struct btlist l = {0};

	btlist_paired(&l, mouse, DEVICE_KIND_MOUSE, false, false, "");
	btlist_learned_security(&l, always_secure);
	btlist_learned_kind(&l, mouse, DEVICE_KIND_MOUSE);
	btlist_connected(&l, mouse, "MX Master 3S");
	CHECK_EQ(btlist_pairing(&l.entries[0]), DIAG_PAIRING_KNOWN | DIAG_PAIRING_SECURE);
	CHECK(btlist_learned_security(&l, never_secure));
	CHECK_EQ(btlist_pairing(&l.entries[0]), DIAG_PAIRING_KNOWN);
}

static void pairing_in_bolt_mode_reports_it(void)
{
	struct btlist l = {0};

	CHECK(btlist_paired(&l, mouse, DEVICE_KIND_MOUSE, true, true, ""));
	btlist_learned_security(&l, always_secure);
	CHECK_EQ(btlist_pairing(&l.entries[0]),
		 DIAG_PAIRING_KNOWN | DIAG_PAIRING_SECURE | DIAG_PAIRING_PASSKEY | DIAG_PAIRING_BOLT);
	CHECK(btlist_paired(&l, mouse, DEVICE_KIND_MOUSE, false, false, ""));
	btlist_learned_security(&l, always_secure);
	CHECK_EQ(btlist_pairing(&l.entries[0]), DIAG_PAIRING_KNOWN | DIAG_PAIRING_SECURE);
}

static void a_bond_without_an_entry_has_no_kind_until_it_is_learned(void)
{
	const uint8_t bonded[][BTPOLICY_ADDR_LEN] = {{1, 0x17, 0x3e, 0xff, 0x26, 0x33, 0xd4}};
	struct btlist l = {0};

	CHECK(btlist_reconcile(&l, bonded, 1));
	CHECK_EQ(btlist_kind(&l, mouse), DEVICE_NO_KIND);
	CHECK(btlist_learned_kind(&l, mouse, DEVICE_KIND_MOUSE));
	CHECK_EQ(btlist_kind(&l, mouse), DEVICE_KIND_MOUSE);
	CHECK(!btlist_learned_kind(&l, mouse, DEVICE_KIND_MOUSE));
	CHECK(!btlist_learned_kind(&l, mx, DEVICE_KIND_MOUSE));
}

static void an_unlisted_device_that_connects_has_no_kind(void)
{
	struct btlist l = {0};

	CHECK(btlist_connected(&l, mouse, "MX Master 3S"));
	CHECK_EQ(btlist_kind(&l, mouse), DEVICE_NO_KIND);
}

static void a_device_that_tells_no_kind_is_marked_until_it_pairs_again(void)
{
	const uint8_t bonded[][BTPOLICY_ADDR_LEN] = {{1, 0x17, 0x3e, 0xff, 0x26, 0x33, 0xd4}};
	struct btlist l = {0};

	btlist_reconcile(&l, bonded, 1);
	CHECK(btlist_learned_kind(&l, mouse, DEVICE_NO_KIND));
	CHECK(l.entries[0].flags & BTLIST_KINDLESS);
	btlist_paired(&l, mouse, DEVICE_KIND_MOUSE, false, false, "");
	CHECK(!(l.entries[0].flags & BTLIST_KINDLESS));
}

static void a_device_without_a_kind_is_reported_as_a_keyboard(void)
{
	const uint8_t bonded[][BTPOLICY_ADDR_LEN] = {{1, 0x17, 0x3e, 0xff, 0x26, 0x33, 0xd4}};
	const uint8_t *connected[BT_LINKS] = {0};
	struct diag_device out[BTPOLICY_STORED_MAX];
	struct btlist l = {0};

	btlist_reconcile(&l, bonded, 1);
	CHECK_EQ(btlist_devices(&l, connected, out), 1);
	CHECK_EQ(out[0].kind, DEVICE_KIND_KEYBOARD);
}

static void eight_devices_are_stored(void)
{
	struct btlist l = {0};
	uint8_t addr[BTPOLICY_ADDR_LEN] = {1};

	for (uint8_t i = 0; i < 8; i++) {
		addr[1] = i;
		btlist_connected(&l, addr, "d");
	}
	CHECK_EQ(l.count, 8);
	CHECK(btlist_has(&l, (const uint8_t[BTPOLICY_ADDR_LEN]){1, 0}));
}

static void an_entry_is_found_by_its_address(void)
{
	struct btlist l = {0};

	btlist_connected(&l, mx, "MX Keys");
	btlist_paired(&l, air, DEVICE_KIND_KEYBOARD, false, false, "");
	const struct btlist_entry *keys = btlist_entry(&l, mx);
	const struct btlist_entry *air75 = btlist_entry(&l, air);

	CHECK(keys && is(keys, mx, "MX Keys"));
	CHECK(air75 && air75->flags & BTLIST_NO_PASSKEY);
	CHECK(btlist_entry(&l, old) == NULL);
}

static void no_address_is_not_in_the_list(void)
{
	struct btlist l = {0};

	btlist_connected(&l, mx, "MX Keys");
	CHECK(btlist_entry(&l, NULL) == NULL);
	CHECK(!btlist_has(&l, NULL));
}

static void stored(struct btlist *l, const uint8_t *addr, enum device_kind kind, const char *name)
{
	btlist_paired(l, addr, kind, false, false, name);
}

static const uint8_t keys_d6[BTPOLICY_ADDR_LEN] = {1, 0xd6, 0x9a, 0xa6, 0x49, 0xbb, 0xeb};
static const uint8_t keys_06[BTPOLICY_ADDR_LEN] = {1, 0x06, 0x9b, 0xa6, 0x49, 0xbb, 0xeb};
static const uint8_t keys_07[BTPOLICY_ADDR_LEN] = {1, 0x07, 0x9b, 0xa6, 0x49, 0xbb, 0xeb};

static void a_device_paired_again_finds_its_earlier_pairings(void)
{
	struct btlist l = {0};
	uint8_t found[BTPOLICY_STORED_MAX][BTPOLICY_ADDR_LEN];

	stored(&l, keys_d6, DEVICE_KIND_KEYBOARD, "MX Keys");
	stored(&l, mouse, DEVICE_KIND_MOUSE, "MX Master 3S");
	stored(&l, keys_06, DEVICE_KIND_KEYBOARD, "MX Keys");
	stored(&l, keys_07, DEVICE_KIND_KEYBOARD, "MX Keys");
	CHECK_EQ(btlist_earlier_pairings(&l, keys_07, found), 2);
	CHECK(memcmp(found[0], keys_06, BTPOLICY_ADDR_LEN) == 0);
	CHECK(memcmp(found[1], keys_d6, BTPOLICY_ADDR_LEN) == 0);
}

static void a_device_that_changed_a_high_byte_finds_its_earlier_pairing(void)
{
	const uint8_t mi_25[BTPOLICY_ADDR_LEN] = {1, 0xa7, 0x61, 0x83, 0x38, 0x25, 0xd1};
	const uint8_t mi_26[BTPOLICY_ADDR_LEN] = {1, 0xa7, 0x61, 0x83, 0x38, 0x26, 0xd1};
	struct btlist l = {0};
	uint8_t found[BTPOLICY_STORED_MAX][BTPOLICY_ADDR_LEN];

	stored(&l, mi_25, DEVICE_KIND_MOUSE, "Mi Silent Mouse");
	stored(&l, mi_26, DEVICE_KIND_MOUSE, "Mi Silent Mouse");
	CHECK_EQ(btlist_earlier_pairings(&l, mi_26, found), 1);
	CHECK(memcmp(found[0], mi_25, BTPOLICY_ADDR_LEN) == 0);
}

static void another_device_is_not_an_earlier_pairing(void)
{
	const uint8_t three_off[BTPOLICY_ADDR_LEN] = {1, 0x08, 0x9c, 0xa7, 0x49, 0xbb, 0xeb};
	const uint8_t public_07[BTPOLICY_ADDR_LEN] = {0, 0x07, 0x9b, 0xa6, 0x49, 0xbb, 0xeb};
	const uint8_t named_05[BTPOLICY_ADDR_LEN] = {1, 0x05, 0x9b, 0xa6, 0x49, 0xbb, 0xeb};
	const uint8_t mouse_04[BTPOLICY_ADDR_LEN] = {1, 0x04, 0x9b, 0xa6, 0x49, 0xbb, 0xeb};
	struct btlist l = {0};
	uint8_t found[BTPOLICY_STORED_MAX][BTPOLICY_ADDR_LEN];

	stored(&l, three_off, DEVICE_KIND_KEYBOARD, "MX Keys");
	stored(&l, public_07, DEVICE_KIND_KEYBOARD, "MX Keys");
	stored(&l, named_05, DEVICE_KIND_KEYBOARD, "MX Keys S");
	stored(&l, mouse_04, DEVICE_KIND_MOUSE, "MX Keys");
	stored(&l, keys_07, DEVICE_KIND_KEYBOARD, "MX Keys");
	CHECK_EQ(btlist_earlier_pairings(&l, keys_07, found), 0);
}

static void a_device_without_a_name_has_no_earlier_pairing(void)
{
	struct btlist l = {0};
	uint8_t found[BTPOLICY_STORED_MAX][BTPOLICY_ADDR_LEN];

	stored(&l, keys_06, DEVICE_KIND_KEYBOARD, "");
	stored(&l, keys_07, DEVICE_KIND_KEYBOARD, "");
	CHECK_EQ(btlist_earlier_pairings(&l, keys_07, found), 0);
	CHECK_EQ(btlist_earlier_pairings(&l, old, found), 0);
}

int main(void)
{
	RUN(a_connecting_keyboard_moves_to_the_front_with_its_name);
	RUN(connecting_again_unchanged_changes_nothing);
	RUN(a_long_name_is_cut_to_the_field);
	RUN(pairing_records_whether_a_passkey_was_typed);
	RUN(removing_closes_the_gap);
	RUN(reconciling_drops_entries_without_a_bond_and_adds_bonds_without_an_entry);
	RUN(a_full_list_takes_no_more_devices);
	RUN(only_a_listed_keyboard_is_in_the_list);
	RUN(eight_devices_are_stored);
	RUN(pairing_records_the_kind);
	RUN(pairing_in_bolt_mode_reports_it);
	RUN(the_security_is_unknown_until_it_is_learned);
	RUN(a_device_paired_again_another_way_has_its_new_security);
	RUN(a_bond_without_an_entry_has_no_kind_until_it_is_learned);
	RUN(an_unlisted_device_that_connects_has_no_kind);
	RUN(a_device_that_tells_no_kind_is_marked_until_it_pairs_again);
	RUN(a_device_without_a_kind_is_reported_as_a_keyboard);
	RUN(an_entry_is_found_by_its_address);
	RUN(no_address_is_not_in_the_list);
	RUN(pairing_records_the_name_the_device_gave);
	RUN(pairing_with_no_name_keeps_the_stored_one);
	RUN(a_device_paired_again_finds_its_earlier_pairings);
	RUN(a_device_that_changed_a_high_byte_finds_its_earlier_pairing);
	RUN(another_device_is_not_an_earlier_pairing);
	RUN(a_device_without_a_name_has_no_earlier_pairing);
	return TEST_EXIT();
}
