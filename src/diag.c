#include <zephyr/kernel.h>
#include "boot.h"
#include "diag.h"
#include "store.h"
#include "usb.h"

#define DIAG_PART_SLOTS 16

struct diag_part {
	uint8_t report[DIAG_REPORT_LEN];
	uint8_t after;
	uint32_t arg;
};

BUILD_ASSERT(DIAG_PART_SLOTS * DIAG_CHUNK >= DIAG_PAYLOAD_MAX);

K_MSGQ_DEFINE(diag_requests, sizeof(struct diag_request), DIAG_REQUEST_SLOTS, 4);
K_MSGQ_DEFINE(diag_parts, sizeof(struct diag_part), DIAG_PART_SLOTS, 4);

void diag_on_request(const uint8_t *buf, size_t len)
{
	struct diag_request req;

	if (diag_parse_request(buf, len, &req)) {
		k_msgq_put(&diag_requests, &req, K_NO_WAIT);
	}
}

bool diag_take_request(struct diag_request *out)
{
	return k_msgq_get(&diag_requests, out, K_NO_WAIT) == 0;
}

bool diag_reply_fits(size_t len)
{
	return k_msgq_num_free_get(&diag_parts) >= diag_part_count(len);
}

void diag_reply(const struct diag_request *req, const uint8_t *payload, size_t len,
		enum diag_after after)
{
	size_t count = diag_part_count(len);

	if (!diag_reply_fits(len)) {
		return;
	}
	for (size_t i = 0; i < count; i++) {
		struct diag_part p = {
			.after = i + 1 == count ? after : DIAG_AFTER_NONE,
			.arg = req->arg,
		};

		diag_part(p.report, req, payload, len, i);
		k_msgq_put(&diag_parts, &p, K_NO_WAIT);
	}
}

void diag_reply_error(const struct diag_request *req, enum diag_error code, uint8_t detail)
{
	struct diag_part p = {.after = DIAG_AFTER_NONE};

	diag_error_report(p.report, req, code, detail);
	k_msgq_put(&diag_parts, &p, K_NO_WAIT);
}

static void diag_thread(void *a, void *b, void *c)
{
	for (;;) {
		struct diag_part p;

		k_msgq_get(&diag_parts, &p, K_FOREVER);
		usb_diag_send(p.report);
		switch (p.after) {
		case DIAG_AFTER_REBOOT:
			store_flush();
			boot_restart();
			break;
		case DIAG_AFTER_RESET:
			store_erase();
			boot_restart();
			break;
		case DIAG_AFTER_BOOTLOADER:
			usb_reboot_to_bootloader(p.arg == DIAG_ENTRY_SERIAL ? DIAG_ENTRY_SERIAL
									    : DIAG_ENTRY_DRIVE);
			break;
		case DIAG_AFTER_NONE:
			break;
		}
	}
}

K_THREAD_DEFINE(diag_tid, 1024, diag_thread, NULL, NULL, NULL, 7, 0, 0);
