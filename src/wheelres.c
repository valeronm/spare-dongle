#include "wheelres.h"

static bool host_may_be_new(const struct wheelres *w, uint64_t now_ms)
{
	return w->bus == WHEELRES_SUSPENDED ||
	       (w->bus == WHEELRES_RESUMED && now_ms - w->resumed_ms < WHEELRES_SAME_HOST_MS);
}

bool wheelres_event(struct wheelres *w, enum wheelres_event event, uint64_t now_ms)
{
	switch (event) {
	case WHEELRES_BUS_SUSPENDED:
		w->bus = WHEELRES_SUSPENDED;
		break;
	case WHEELRES_BUS_RESUMED:
		if (w->bus == WHEELRES_SUSPENDED) {
			w->bus = WHEELRES_RESUMED;
			w->resumed_ms = now_ms;
		}
		break;
	case WHEELRES_BUS_RESET:
		if (host_may_be_new(w, now_ms)) {
			w->hires = false;
		}
		w->bus = WHEELRES_RUNNING;
		break;
	case WHEELRES_DECONFIGURED:
	case WHEELRES_SET_NOTCHES:
		w->hires = false;
		break;
	case WHEELRES_SET_HIRES:
		w->hires = true;
		break;
	}
	return w->hires;
}
