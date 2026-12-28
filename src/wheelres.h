#ifndef WHEELRES_H
#define WHEELRES_H

#include <stdbool.h>
#include <stdint.h>

/* The nRF USB peripheral reports a resume on any bus activity, a reset included, so only a reset
 * this long after a resume shows that the host that suspended the bus came back. */
#define WHEELRES_SAME_HOST_MS 1000

enum wheelres_event {
	WHEELRES_BUS_SUSPENDED,
	WHEELRES_BUS_RESUMED,
	WHEELRES_BUS_RESET,
	/* The host selected configuration 0. */
	WHEELRES_DECONFIGURED,
	WHEELRES_SET_HIRES,
	WHEELRES_SET_NOTCHES,
};

enum wheelres_bus {
	WHEELRES_RUNNING,
	WHEELRES_SUSPENDED,
	WHEELRES_RESUMED,
};

/*
 * Linux resets the port after transfer errors and does not set the resolution again, while a
 * monitor switched to another computer suspends the bus before that computer resets it, and macOS
 * never sets the resolution. So a reset clears the resolution only when the host may have changed.
 *
 * Starts zeroed, in notches.
 */
struct wheelres {
	bool hires;
	enum wheelres_bus bus;
	uint64_t resumed_ms;
};

/* Returns whether the wheel is in high resolution after the event. */
bool wheelres_event(struct wheelres *w, enum wheelres_event event, uint64_t now_ms);

#endif
