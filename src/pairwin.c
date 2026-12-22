#include "pairwin.h"

void pairwin_open(struct pairwin *w, uint32_t length_ms, uint64_t now_ms)
{
	w->open = true;
	w->opened_ms = now_ms;
	w->length_ms = length_ms;
}

bool pairwin_is_open(const struct pairwin *w, bool attempting, uint64_t now_ms)
{
	return w->open && (attempting || now_ms - w->opened_ms < w->length_ms);
}

bool pairwin_close(struct pairwin *w)
{
	bool was_open = w->open;

	w->open = false;
	return was_open;
}

enum diag_window pairwin_window(const struct pairwin *w, bool attempting, uint64_t now_ms)
{
	if (!pairwin_is_open(w, attempting, now_ms)) {
		return DIAG_WINDOW_CLOSED;
	}
	return attempting ? DIAG_WINDOW_PAIRING : DIAG_WINDOW_OPEN;
}

uint16_t pairwin_left_s(const struct pairwin *w, bool attempting, uint64_t now_ms)
{
	if (pairwin_window(w, attempting, now_ms) != DIAG_WINDOW_OPEN) {
		return 0;
	}
	return pairwin_seconds_up(w->length_ms - (now_ms - w->opened_ms));
}

void pairwin_status(const struct pairwin *w, bool attempting, uint64_t now_ms,
		    struct diag_status *st)
{
	st->pairing_window = pairwin_window(w, attempting, now_ms);
	st->pairing_left_s = pairwin_left_s(w, attempting, now_ms);
}

bool pairwin_ran_out(struct pairwin *w, bool attempting, uint64_t now_ms)
{
	return !pairwin_is_open(w, attempting, now_ms) && pairwin_close(w);
}
