#include "test.h"
#include "rcvtable.h"

static const uint8_t mouse[BTPOLICY_ADDR_LEN] = {1, 0xaa};
static const uint8_t keys[BTPOLICY_ADDR_LEN] = {1, 0xbb};
static const uint8_t unit[4] = {1, 2, 3, 4};

static void test_a_device_keeps_its_number(void)
{
	struct rcvtable t = {0};
	struct btlist l = {0};

	btlist_connected(&l, mouse, "");
	btlist_connected(&l, keys, "");

	CHECK(rcvtable_learned(&t, &l, mouse, 0xb034, unit));
	CHECK(rcvtable_learned(&t, &l, keys, 0xb35b, unit));
	CHECK(!rcvtable_learned(&t, &l, mouse, 0xb034, unit));
	CHECK_EQ(rcvtable_number(&t, mouse), 1);
	CHECK_EQ(rcvtable_number(&t, keys), 2);
}

static void test_a_forgotten_device_frees_its_number(void)
{
	struct rcvtable t = {0};
	struct btlist l = {0};

	btlist_connected(&l, mouse, "");
	btlist_connected(&l, keys, "MX Keys");
	rcvtable_learned(&t, &l, mouse, 0xb034, unit);
	rcvtable_learned(&t, &l, keys, 0xb35b, unit);
	btlist_remove(&l, mouse);
	CHECK(rcvtable_reconcile(&t, &l));
	CHECK_EQ(rcvtable_number(&t, mouse), 0);
	CHECK_EQ(rcvtable_number(&t, keys), 2);
	CHECK(!rcvtable_reconcile(&t, &l));
	btlist_connected(&l, mouse, "");
	CHECK(rcvtable_learned(&t, &l, mouse, 0xb034, unit));
	CHECK_EQ(rcvtable_number(&t, mouse), 1);
}

static void test_a_seventh_device_gets_no_number(void)
{
	struct rcvtable t = {0};
	struct btlist l = {0};
	uint8_t addr[BTPOLICY_ADDR_LEN] = {1};

	for (uint8_t i = 1; i <= RECEIVER_SLOTS + 1; i++) {
		addr[1] = i;
		btlist_connected(&l, addr, "");
	}
	for (uint8_t i = 1; i <= RECEIVER_SLOTS; i++) {
		addr[1] = i;
		CHECK(rcvtable_learned(&t, &l, addr, 0xb034, unit));
	}
	addr[1] = 7;
	CHECK(!rcvtable_learned(&t, &l, addr, 0xb034, unit));
	CHECK_EQ(rcvtable_number(&t, addr), 0);
}

static void test_a_device_without_a_product_gets_no_number(void)
{
	struct rcvtable t = {0};
	struct btlist l = {0};

	btlist_connected(&l, mouse, "");
	CHECK(!rcvtable_learned(&t, &l, mouse, 0, unit));
	CHECK_EQ(rcvtable_number(&t, mouse), 0);
}

static void test_the_view_lists_stored_devices_and_marks_connected_ones(void)
{
	struct rcvtable t = {0};
	struct btlist l = {0};
	const uint8_t *connected[DEVICE_SLOTS] = {mouse};
	struct receiver_view v = {0};

	btlist_connected(&l, mouse, "MX Master 3S Mac");
	btlist_connected(&l, keys, "MX Keys");
	rcvtable_learned(&t, &l, mouse, 0xb034, unit);
	rcvtable_learned(&t, &l, keys, 0xb35b, unit);
	rcvtable_view(&t, &l, connected, &v);
	CHECK(v.devices[0].listed);
	CHECK(v.devices[0].online);
	CHECK_EQ(v.devices[0].wpid, 0xb034);
	CHECK(strcmp(v.devices[0].name, "MX Master 3S ") == 0);
	CHECK(v.devices[1].listed);
	CHECK(!v.devices[1].online);
	CHECK(strcmp(v.devices[1].name, "MX Keys") == 0);
	CHECK(!v.devices[2].listed);
}

static void test_a_device_the_list_lacks_gets_no_number(void)
{
	struct rcvtable t = {0};
	struct btlist l = {0};

	CHECK(!rcvtable_learned(&t, &l, mouse, 0xb034, unit));
	CHECK_EQ(rcvtable_number(&t, mouse), 0);
}

static void test_the_view_hides_a_device_the_list_dropped(void)
{
	struct rcvtable t = {0};
	struct btlist l = {0};
	const uint8_t *connected[DEVICE_SLOTS] = {0};
	struct receiver_view v = {0};

	btlist_connected(&l, mouse, "");
	rcvtable_learned(&t, &l, mouse, 0xb034, unit);
	btlist_remove(&l, mouse);
	rcvtable_view(&t, &l, connected, &v);
	CHECK(!v.devices[0].listed);
}

static void test_the_view_carries_a_devices_kind_and_unit_id(void)
{
	struct rcvtable t = {0};
	struct btlist l = {0};
	const uint8_t *connected[DEVICE_SLOTS] = {0};
	struct receiver_view v = {0};

	btlist_paired(&l, keys, DEVICE_KIND_KEYBOARD, true, false, "MX Keys");
	btlist_paired(&l, mouse, DEVICE_KIND_MOUSE, true, false, "MX Master");
	rcvtable_learned(&t, &l, keys, 0xb35b, unit);
	rcvtable_learned(&t, &l, mouse, 0xb034, (const uint8_t[4]){9, 8, 7, 6});
	connected[DEVICE_SLOTS - 1] = mouse;
	rcvtable_view(&t, &l, connected, &v);
	CHECK_EQ(v.devices[0].kind, DEVICE_KIND_KEYBOARD);
	CHECK_EQ(v.devices[1].kind, DEVICE_KIND_MOUSE);
	CHECK(memcmp(v.devices[0].unit_id, unit, 4) == 0);
	CHECK(memcmp(v.devices[1].unit_id, (const uint8_t[4]){9, 8, 7, 6}, 4) == 0);
	CHECK(!v.devices[0].online);
	CHECK(v.devices[1].online);
}

static void test_a_name_keeps_only_printable_ascii(void)
{
	struct rcvtable t = {0};
	struct btlist l = {0};
	const uint8_t *connected[DEVICE_SLOTS] = {0};
	struct receiver_view v = {0};

	btlist_connected(&l, mouse, "MX\x1b[2J\xff" "Keys");
	rcvtable_learned(&t, &l, mouse, 0xb034, unit);
	rcvtable_view(&t, &l, connected, &v);
	CHECK(strcmp(v.devices[0].name, "MX?[2J?Keys") == 0);
}

static void test_a_name_cut_inside_a_character_has_no_stray_byte(void)
{
	struct rcvtable t = {0};
	struct btlist l = {0};
	const uint8_t *connected[DEVICE_SLOTS] = {0};
	struct receiver_view v = {0};

	btlist_connected(&l, mouse, "Twelve chars\xc3\xa9!");
	rcvtable_learned(&t, &l, mouse, 0xb034, unit);
	rcvtable_view(&t, &l, connected, &v);
	CHECK(strcmp(v.devices[0].name, "Twelve chars?") == 0);
	CHECK_EQ(v.devices[0].name[RECEIVER_NAME_MAX], 0);
}

static void test_a_name_filling_its_field_is_cut_and_terminated(void)
{
	struct rcvtable t = {0};
	struct btlist l = {0};
	const uint8_t *connected[DEVICE_SLOTS] = {0};
	struct receiver_view v = {0};

	btlist_connected(&l, mouse, "A name that fills the whole stored field");
	rcvtable_learned(&t, &l, mouse, 0xb034, unit);
	rcvtable_view(&t, &l, connected, &v);
	CHECK(strcmp(v.devices[0].name, "A name that f") == 0);
}

static void test_a_number_gives_back_its_address(void)
{
	struct rcvtable t = {0};
	struct btlist l = {0};

	btlist_connected(&l, mouse, "");
	btlist_connected(&l, keys, "");
	rcvtable_learned(&t, &l, mouse, 0xb034, unit);
	rcvtable_learned(&t, &l, keys, 0xb35b, unit);
	CHECK(memcmp(rcvtable_address(&t, 1), mouse, BTPOLICY_ADDR_LEN) == 0);
	CHECK(memcmp(rcvtable_address(&t, 2), keys, BTPOLICY_ADDR_LEN) == 0);
	CHECK(rcvtable_address(&t, 3) == NULL);
	CHECK(rcvtable_address(&t, 0) == NULL);
	CHECK(rcvtable_address(&t, RECEIVER_SLOTS + 1) == NULL);
}

int main(void)
{
	RUN(test_a_number_gives_back_its_address);
	RUN(test_a_device_keeps_its_number);
	RUN(test_a_forgotten_device_frees_its_number);
	RUN(test_a_seventh_device_gets_no_number);
	RUN(test_a_device_without_a_product_gets_no_number);
	RUN(test_the_view_lists_stored_devices_and_marks_connected_ones);
	RUN(test_a_device_the_list_lacks_gets_no_number);
	RUN(test_the_view_hides_a_device_the_list_dropped);
	RUN(test_the_view_carries_a_devices_kind_and_unit_id);
	RUN(test_a_name_keeps_only_printable_ascii);
	RUN(test_a_name_cut_inside_a_character_has_no_stray_byte);
	RUN(test_a_name_filling_its_field_is_cut_and_terminated);
	return TEST_EXIT();
}
