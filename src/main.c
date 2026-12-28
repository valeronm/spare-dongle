#include <zephyr/drivers/hwinfo.h>
#include <zephyr/sys/printk.h>
#include "boot.h"
#include "core.h"
#include "elsewhere.h"
#include "store.h"

int main(void)
{
	uint32_t reset_cause = 0;
	uint8_t stored = 0;
	bool loaded = false;
	bool save;
	enum protocol active;
	struct bootinfo boot;
	int store_err;

	hwinfo_get_reset_cause(&reset_cause);
	hwinfo_clear_reset_cause();
	boot_read(&boot);
	store_err = store_init();
	if (store_err) {
		printk("store init failed: %d\n", store_err);
	} else {
		loaded = store_load_protocol(&stored);
	}
	active = protocol_from_stored(loaded, stored, &save);
	if (!store_err && save) {
		int save_err = store_save_protocol(active);

		if (save_err) {
			printk("protocol save failed: %d\n", save_err);
		}
	}
	if (!store_err) {
		elsewhere_load(active);
	}
	core_start(active, &boot, reset_cause);
	if (active == PROTOCOL_BLUETOOTH) {
		bluetooth_run(store_err);
	}
	if (active == PROTOCOL_UNIFYING) {
		unifying_run(store_err);
	}
	nuphy_run(store_err);
	return 0;
}
