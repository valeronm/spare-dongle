#include <zephyr/init.h>
#include <zephyr/kernel.h>
#include <zephyr/sys/reboot.h>
#include <hal/nrf_power.h>
#include <hal/nrf_timer.h>
#include "boot.h"
#include "bootinfo.h"

static volatile uint32_t *const boot_count =
	(volatile uint32_t *)DT_REG_ADDR(DT_NODELABEL(boot_count));

/* The bootloader counts failed starts in boot_count, and reads a word without its mark as none. */
#define BOOT_COUNT_CLEARED 0x00000000u

static void keep(uint32_t value)
{
	*boot_count = value;
}

#define HEALTHY_AFTER K_SECONDS(10)

static atomic_t failed;

void boot_failed(void)
{
	atomic_set(&failed, 1);
}

static void healthy(struct k_work *work)
{
	ARG_UNUSED(work);
	if (atomic_get(&failed)) {
		sys_reboot(SYS_REBOOT_COLD);
	}
	keep(BOOT_COUNT_CLEARED);
}

static K_WORK_DELAYABLE_DEFINE(healthy_work, healthy);

static int start_healthy_timer(void)
{
	k_work_schedule(&healthy_work, HEALTHY_AFTER);
	return 0;
}

SYS_INIT(start_healthy_timer, APPLICATION, 0);

void boot_restart(void)
{
	keep(BOOT_COUNT_CLEARED);
	sys_reboot(SYS_REBOOT_COLD);
}

/* The Adafruit nRF52 bootloader waits for an upload when it finds one of these values. */
#define BOOTLOADER_DRIVE_MAGIC 0x57
#define BOOTLOADER_SERIAL_MAGIC 0x4e

/* The SoftDevice sits above the 4 kB MBR and keeps its information structure 0x2000 into itself. */
#define SD_INFO_ADDRESS 0x3000

static uint32_t bootloader_version_register;

/* TIMER2's CC[0] holds the bootloader's version only until a driver or radio stack reuses the
 * timer, and PRE_KERNEL_1 runs before any of them start. */
static int capture_bootloader_version(void)
{
	bootloader_version_register = nrf_timer_cc_get(NRF_TIMER2, NRF_TIMER_CC_CHANNEL0);
	return 0;
}

SYS_INIT(capture_bootloader_version, PRE_KERNEL_1, 0);

void boot_read(struct bootinfo *out)
{
	bootinfo_read(out, bootloader_version_register,
		      (const uint8_t *)SD_INFO_ADDRESS);
	out->loader = BOOTLOADER_ADAFRUIT;
}

void boot_to_bootloader(enum diag_entry entry)
{
	nrf_power_gpregret_set(NRF_POWER, 0,
			       entry == DIAG_ENTRY_SERIAL ? BOOTLOADER_SERIAL_MAGIC
							  : BOOTLOADER_DRIVE_MAGIC);
	sys_reboot(SYS_REBOOT_COLD);
}
