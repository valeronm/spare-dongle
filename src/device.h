#ifndef DEVICE_H
#define DEVICE_H

#include <stdint.h>

#include "diagwire.h"

#define DEVICE_KINDS (DEVICE_KIND_MOUSE + 1)

#define DEVICE_BATTERY_UNKNOWN                                                                    \
	((struct device_battery){.level = DEVICE_NO_BATTERY, .charging = DEVICE_CHARGING_UNKNOWN})

/* The tool refuses a device of no kind. */
static inline enum device_kind device_kind_told(enum device_kind kind)
{
	return kind == DEVICE_NO_KIND ? DEVICE_KIND_KEYBOARD : kind;
}

static inline const char *device_kind_name(enum device_kind kind)
{
	return kind == DEVICE_KIND_MOUSE ? "mouse" : "keyboard";
}

#endif
