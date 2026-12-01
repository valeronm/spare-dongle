#include "hidchan.h"
#include "hidpp_transport.h"

static uint8_t software_of(const struct hidpp_msg *m)
{
	return (m->feature == HIDPP_ERROR ? m->params[0] : m->function) & 0x0f;
}

void hidchan_init(struct hidchan *c, enum device_kind kind, uint32_t retry_ms)
{
	*c = (struct hidchan){.retry_ms = retry_ms};
	hidpp_init(&c->run, kind);
}

void hidchan_set_retry(struct hidchan *c, uint32_t retry_ms)
{
	c->retry_ms = retry_ms;
}

/* The host times out on its own. */
static void expire_host(struct hidchan *c, uint64_t now_ms)
{
	if (c->host_state == HIDCHAN_HOST_OUT && now_ms - c->host_out_ms >= c->retry_ms) {
		c->host_state = HIDCHAN_HOST_NONE;
	}
}

bool hidchan_from_host(struct hidchan *c, const struct hidpp_msg *m, uint64_t now_ms)
{
	expire_host(c, now_ms);
	if (c->host_state != HIDCHAN_HOST_NONE) {
		return false;
	}
	c->host = *m;
	c->host_state = HIDCHAN_HOST_WAITING;
	return true;
}

static bool give_host(struct hidchan *c, uint8_t device, struct hidpp_msg *out)
{
	*out = c->host;
	out->device = device;
	c->handed = HIDCHAN_HOST;
	return true;
}

bool hidchan_next(struct hidchan *c, uint8_t device, uint64_t now_ms, struct hidpp_msg *out)
{
	expire_host(c, now_ms);
	if (c->handed != HIDCHAN_NONE || c->host_state == HIDCHAN_HOST_OUT ||
	    hidpp_awaiting(&c->run, now_ms, c->retry_ms)) {
		return false;
	}
	if (c->host_state == HIDCHAN_HOST_WAITING && c->host_turn) {
		return give_host(c, device, out);
	}
	if (hidpp_request(&c->run, device, now_ms, c->retry_ms, out)) {
		c->handed = HIDCHAN_RUN;
		return true;
	}
	return c->host_state == HIDCHAN_HOST_WAITING && give_host(c, device, out);
}

void hidchan_taken(struct hidchan *c, uint64_t now_ms)
{
	if (c->handed == HIDCHAN_RUN) {
		hidpp_taken(&c->run, now_ms);
		c->host_turn = true;
	} else if (c->handed == HIDCHAN_HOST) {
		c->host_state = HIDCHAN_HOST_OUT;
		c->host_out_ms = now_ms;
		c->host_turn = false;
	}
	c->handed = HIDCHAN_NONE;
}

void hidchan_untaken(struct hidchan *c)
{
	c->handed = HIDCHAN_NONE;
}

bool hidchan_rx(struct hidchan *c, struct device_battery *b, const struct hidpp_msg *m,
		uint16_t *usage)
{
	uint8_t software = software_of(m);

	if (c->host_state == HIDCHAN_HOST_OUT && software != 0 &&
	    software == software_of(&c->host)) {
		c->host_state = HIDCHAN_HOST_NONE;
	}
	return hidpp_rx(&c->run, b, m, usage);
}

bool hidchan_drop(struct hidchan *c, struct hidpp_msg *unanswered)
{
	bool held = c->host_state != HIDCHAN_HOST_NONE;

	if (held) {
		*unanswered = c->host;
	}
	c->host_state = HIDCHAN_HOST_NONE;
	c->handed = HIDCHAN_NONE;
	return held;
}
