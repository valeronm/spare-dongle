#include <string.h>
#include <zephyr/init.h>
#include <zephyr/kernel.h>
#include <zephyr/sys/reboot.h>
#include <zephyr/usb/usbd.h>
#include <hal/nrf_ficr.h>
#include <hal/nrf_nvmc.h>
#include <hal/nrf_power.h>
#include <hal/nrf_timer.h>
#include <hal/nrf_wdt.h>
#include "boot.h"
#include "bootcount.h"
#include "bootinfo.h"

#if defined(CONFIG_BOARD_HAS_NRF5_BOOTLOADER)

/* Nordic's USB bootloader checks the firmware's CRC at every reset and waits for an upload when
 * it fails, and it offers no other way in but its reset pin. It does not feed a watchdog left
 * running, which would reset it mid-upload. A soft reset leaves the watchdog running and a
 * watchdog reset stops it, so the firmware enters the bootloader through a watchdog reset. */

#define HEALTHY_AFTER K_SECONDS(10)

/* Part of the image, so clearing it breaks the checksum. */
static const volatile uint32_t dfu_marker __attribute__((used, aligned(4))) = 0xffffffffu;

/* A watchdog reset clears GPREGRET, so the count is kept in RAM the firmware does not use. */
static volatile uint32_t *const boot_count =
	(volatile uint32_t *)DT_REG_ADDR(DT_NODELABEL(boot_count));

static void keep(uint32_t value)
{
	*boot_count = value;
}

/* With the driver's settings: running in sleep, paused under a debugger. */
static void start_watchdog(void)
{
	if (nrf_wdt_started_check(NRF_WDT)) {
		return;
	}
	NRF_WDT->CONFIG = (WDT_CONFIG_SLEEP_Run << WDT_CONFIG_SLEEP_Pos) |
			  (WDT_CONFIG_HALT_Pause << WDT_CONFIG_HALT_Pos);
	NRF_WDT->CRV = WATCHDOG_TIMEOUT_MS * 32768u / 1000u;
	NRF_WDT->RREN = WDT_RREN_RR0_Msk;
	NRF_WDT->TASKS_START = 1;
}

/* Before any driver starts, so a boot that hangs or crashes in one is still counted. */
static int count_boot(void)
{
	struct bootcount b = bootcount_next(*boot_count);

	start_watchdog();
	if (b.give_up) {
		boot_to_bootloader();
	}
	keep(b.kept);
	return 0;
}

SYS_INIT(count_boot, EARLY, 0);

static void healthy(struct k_work *work)
{
	ARG_UNUSED(work);
	keep(BOOTCOUNT_CLEARED);
}

static K_WORK_DELAYABLE_DEFINE(healthy_work, healthy);

static int start_healthy_timer(void)
{
	k_work_schedule(&healthy_work, HEALTHY_AFTER);
	return 0;
}

SYS_INIT(start_healthy_timer, APPLICATION, 0);

static char serial[BOOTINFO_NORDIC_SERIAL_LEN];

static struct usbd_desc_node serial_descriptor = {
	.str = {.utype = USBD_DUT_STRING_SERIAL_NUMBER, .ascii7 = true},
	.ptr = serial,
	.bLength = 2 + 2 * BOOTINFO_NORDIC_SERIAL_LEN,
	.bDescriptorType = USB_DESC_STRING,
};

struct usbd_desc_node *boot_serial_descriptor(void)
{
	bootinfo_nordic_serial(serial, nrf_ficr_deviceaddr_get(NRF_FICR, 0),
			       nrf_ficr_deviceaddr_get(NRF_FICR, 1));
	return &serial_descriptor;
}

void boot_read(struct bootinfo *out, uint32_t reset_cause)
{
	/* Nordic's bootloader leaves no version behind, and no SoftDevice sits below the firmware. */
	memset(out, 0, sizeof(*out));
	out->reset_cause = reset_cause;
	out->loader = BOOTLOADER_NORDIC;
}

void boot_restart(void)
{
	keep(BOOTCOUNT_CLEARED);
	sys_reboot(SYS_REBOOT_COLD);
}

void boot_to_bootloader(void)
{
	(void)irq_lock();
	keep(BOOTCOUNT_CLEARED);
	nrf_nvmc_mode_set(NRF_NVMC, NRF_NVMC_MODE_WRITE);
	while (!nrf_nvmc_ready_check(NRF_NVMC)) {
	}
	*(volatile uint32_t *)&dfu_marker = 0;
	while (!nrf_nvmc_ready_check(NRF_NVMC)) {
	}
	nrf_nvmc_mode_set(NRF_NVMC, NRF_NVMC_MODE_READONLY);
	/* The watchdog count_boot started makes the reset. */
	for (;;) {
	}
}

#else

/* The Adafruit nRF52 bootloader stays in UF2 and serial DFU mode when it finds this value. */
#define BOOTLOADER_DFU_MAGIC 0x57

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

/* The Adafruit bootloader shows the same serial as Zephyr makes from the device ID. */
USBD_DESC_SERIAL_NUMBER_DEFINE(serial_descriptor);

struct usbd_desc_node *boot_serial_descriptor(void)
{
	return &serial_descriptor;
}

void boot_read(struct bootinfo *out, uint32_t reset_cause)
{
	bootinfo_read(out, reset_cause, bootloader_version_register,
		      (const uint8_t *)SD_INFO_ADDRESS);
	out->loader = BOOTLOADER_ADAFRUIT;
}

void boot_restart(void)
{
	sys_reboot(SYS_REBOOT_COLD);
}

void boot_to_bootloader(void)
{
	nrf_power_gpregret_set(NRF_POWER, 0, BOOTLOADER_DFU_MAGIC);
	sys_reboot(SYS_REBOOT_COLD);
}

#endif
