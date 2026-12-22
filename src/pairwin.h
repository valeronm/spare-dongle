#ifndef PAIRWIN_H
#define PAIRWIN_H

#include <stdbool.h>
#include <stdint.h>

#include "diagwire.h"

struct pairwin {
	uint64_t opened_ms;
	uint32_t length_ms;
	bool open;
};

/* attempting: a device that started pairing in the window is still pairing, which keeps an open
 * window open past its length. The caller closes the window when that attempt ends. */

void pairwin_open(struct pairwin *w, uint32_t length_ms, uint64_t now_ms);
bool pairwin_is_open(const struct pairwin *w, bool attempting, uint64_t now_ms);
/* Returns false for a window already closed. */
bool pairwin_close(struct pairwin *w);
/* DIAG_WINDOW_PAIRING for an open window while a device pairs, otherwise open or closed. */
enum diag_window pairwin_window(const struct pairwin *w, bool attempting, uint64_t now_ms);
/* Rounds up, so a countdown still running never reads 0. */
static inline uint16_t pairwin_seconds_up(uint64_t ms)
{
	return (uint16_t)((ms + 999) / 1000);
}

/* Seconds before an open window closes; zero for a closed one or while a device pairs. */
uint16_t pairwin_left_s(const struct pairwin *w, bool attempting, uint64_t now_ms);
void pairwin_status(const struct pairwin *w, bool attempting, uint64_t now_ms,
		    struct diag_status *st);
/* Returns true once when a window that was open has passed its length, and closes it. */
bool pairwin_ran_out(struct pairwin *w, bool attempting, uint64_t now_ms);

#endif
