#ifndef ELSEWHERE_H
#define ELSEWHERE_H

#include <stddef.h>
#include "diagwire.h"

/* Reads the devices stored under every protocol but active, which are fixed until the next boot,
 * since only a running protocol changes its own. Later reads would wait for the settings lock,
 * which a slow flash write holds for seconds. */
void elsewhere_load(enum protocol active);
/* Points *out at the devices and returns how many; 0 for the active protocol and before a load. */
size_t elsewhere_devices(enum protocol p, const struct diag_device **out);

#endif
