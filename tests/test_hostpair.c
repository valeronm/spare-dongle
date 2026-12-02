#include <string.h>
#include "hostpair.h"
#include "test.h"

static struct diag_heard heard_device(uint8_t last, enum device_kind kind, bool bolt,
				      const char *name)
{
	struct diag_heard h = {
		.addr = {1, 9, 9, 9, 9, 9, last},
		.kind = kind,
		.flags = bolt ? DIAG_HEARD_BOLT : 0,
	};

	strncpy((char *)h.name, name, sizeof(h.name));
	return h;
}

static bool reports(const struct hostpair *p, const uint8_t addr[BTPOLICY_ADDR_LEN])
{
	const uint8_t *r = hostpair_reported(p);

	return r != NULL && memcmp(r, addr, BTPOLICY_ADDR_LEN) == 0;
}

static struct hostpair reported(const struct diag_heard *h)
{
	struct hostpair p = {0};
	struct receiver_found f;

	hostpair_discovering(&p);
	hostpair_report(&p, h, 1, &f);
	return p;
}

static struct hostpair waiting(const struct diag_heard *h)
{
	struct hostpair p = reported(h);

	hostpair_bonded(&p, h->addr);
	return p;
}

static void test_the_first_named_device_is_reported(void)
{
	struct diag_heard heard[] = {
		heard_device(1, DEVICE_KIND_KEYBOARD, false, ""),
		heard_device(2, DEVICE_KIND_KEYBOARD, false, "MX Keys"),
		heard_device(3, DEVICE_KIND_MOUSE, true, "MX Master 3S"),
	};
	const uint8_t addr[RECEIVER_ADDR_LEN] = {9, 9, 9, 9, 9, 2};
	struct hostpair p = {0};
	struct receiver_found f;

	hostpair_discovering(&p);
	CHECK(hostpair_report(&p, heard, 3, &f));
	CHECK_MEM(f.addr, addr, RECEIVER_ADDR_LEN);
	CHECK_EQ(f.kind, DEVICE_KIND_KEYBOARD);
	CHECK(f.typed_passkey);
	CHECK(strcmp(f.name, "MX Keys") == 0);
	CHECK_EQ(f.number, 0);
	CHECK(reports(&p, heard[1].addr));
}

static void test_a_bolt_mouse_is_reported_as_clicking_its_passkey(void)
{
	struct diag_heard h = heard_device(3, DEVICE_KIND_MOUSE, true, "MX Master 3S");
	struct hostpair p = {0};
	struct receiver_found f;

	hostpair_discovering(&p);
	CHECK(hostpair_report(&p, &h, 1, &f));
	CHECK(!f.typed_passkey);
}

static void test_nothing_is_reported_without_a_named_device(void)
{
	struct diag_heard h = heard_device(1, DEVICE_KIND_KEYBOARD, false, "");
	struct hostpair p = {0};
	struct receiver_found f;

	hostpair_discovering(&p);
	CHECK(!hostpair_report(&p, &h, 1, &f));
	CHECK(hostpair_reported(&p) == NULL);
}

static void test_only_one_device_is_reported(void)
{
	struct diag_heard first = heard_device(1, DEVICE_KIND_KEYBOARD, false, "MX Keys");
	struct diag_heard second = heard_device(2, DEVICE_KIND_KEYBOARD, false, "Air75");
	struct hostpair p = reported(&first);
	struct receiver_found f;

	CHECK(!hostpair_report(&p, &second, 1, &f));
	CHECK(reports(&p, first.addr));
}

static void test_nothing_is_reported_unless_the_host_discovers(void)
{
	struct diag_heard h = heard_device(1, DEVICE_KIND_KEYBOARD, false, "MX Keys");
	struct hostpair p = {0};
	struct receiver_found f;

	CHECK(!hostpair_report(&p, &h, 1, &f));
}

static void test_a_bonded_report_pairs_once_it_has_a_number(void)
{
	struct diag_heard h = heard_device(1, DEVICE_KIND_KEYBOARD, false, "MX Keys");
	struct hostpair p = waiting(&h);

	CHECK_EQ(hostpair_settled(&p, h.addr, 0, false), HOSTPAIR_PENDING);
	CHECK_EQ(hostpair_settled(&p, h.addr, 2, false), HOSTPAIR_PAIRED);
	CHECK_EQ(hostpair_settled(&p, h.addr, 2, false), HOSTPAIR_PENDING);
}

static void test_a_bonded_report_without_a_number_fails_when_over(void)
{
	struct diag_heard h = heard_device(1, DEVICE_KIND_KEYBOARD, false, "Air75");
	struct hostpair p = waiting(&h);

	CHECK_EQ(hostpair_settled(&p, h.addr, 0, true), HOSTPAIR_FAILED);
	CHECK_EQ(hostpair_settled(&p, h.addr, 0, true), HOSTPAIR_PENDING);
}

static void test_another_device_settling_changes_nothing(void)
{
	struct diag_heard h = heard_device(1, DEVICE_KIND_KEYBOARD, false, "MX Keys");
	struct diag_heard other = heard_device(2, DEVICE_KIND_MOUSE, false, "Mouse");
	struct hostpair p = waiting(&h);

	CHECK_EQ(hostpair_settled(&p, other.addr, 3, true), HOSTPAIR_PENDING);
	CHECK_EQ(hostpair_settled(&p, h.addr, 2, false), HOSTPAIR_PAIRED);
}

static void test_another_device_bonding_is_not_waited_for(void)
{
	struct diag_heard h = heard_device(1, DEVICE_KIND_KEYBOARD, false, "MX Keys");
	struct diag_heard other = heard_device(2, DEVICE_KIND_MOUSE, false, "Mouse");
	struct hostpair p = reported(&h);

	hostpair_bonded(&p, other.addr);
	CHECK_EQ(hostpair_settled(&p, other.addr, 3, false), HOSTPAIR_PENDING);
	CHECK_EQ(hostpair_settled(&p, h.addr, 2, false), HOSTPAIR_PENDING);
}

static void test_an_ended_pairing_forgets_its_device(void)
{
	struct diag_heard h = heard_device(1, DEVICE_KIND_KEYBOARD, false, "MX Keys");
	struct hostpair p = reported(&h);

	hostpair_end(&p);
	CHECK(hostpair_reported(&p) == NULL);
	hostpair_bonded(&p, h.addr);
	CHECK_EQ(hostpair_settled(&p, h.addr, 2, false), HOSTPAIR_PENDING);
}

static void test_a_new_discovery_reports_again(void)
{
	struct diag_heard h = heard_device(1, DEVICE_KIND_KEYBOARD, false, "MX Keys");
	struct hostpair p = reported(&h);
	struct receiver_found f;

	hostpair_discovering(&p);
	CHECK(hostpair_reported(&p) == NULL);
	CHECK(hostpair_report(&p, &h, 1, &f));
}

int main(void)
{
	RUN(test_the_first_named_device_is_reported);
	RUN(test_a_bolt_mouse_is_reported_as_clicking_its_passkey);
	RUN(test_nothing_is_reported_without_a_named_device);
	RUN(test_only_one_device_is_reported);
	RUN(test_nothing_is_reported_unless_the_host_discovers);
	RUN(test_a_bonded_report_pairs_once_it_has_a_number);
	RUN(test_a_bonded_report_without_a_number_fails_when_over);
	RUN(test_another_device_settling_changes_nothing);
	RUN(test_another_device_bonding_is_not_waited_for);
	RUN(test_an_ended_pairing_forgets_its_device);
	RUN(test_a_new_discovery_reports_again);
	return TEST_EXIT();
}
