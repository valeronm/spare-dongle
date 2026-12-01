#include "hidchan.h"

static uint8_t software_of(const struct hidpp_msg *m)
{
	return (m->feature == HIDPP_ERROR ? m->params[0] : m->function) & 0x0f;
}

void hidchan_init(struct hidchan *c, enum device_kind kind)
{
	*c = (struct hidchan){0};
	hidpp_init(&c->run, kind);
}

/* The host times out on its own. */
static void expire_host(struct hidchan *c, uint64_t now_ms, uint32_t retry_ms)
{
	if (c->host_out && now_ms - c->host_out_ms >= retry_ms) {
		c->host_out = false;
	}
}

bool hidchan_from_host(struct hidchan *c, const struct hidpp_msg *m, uint64_t now_ms,
		       uint32_t retry_ms)
{
	expire_host(c, now_ms, retry_ms);
	if (c->host_waiting || c->host_out) {
		return false;
	}
	c->host = *m;
	c->host_waiting = true;
	return true;
}

static bool give_host(struct hidchan *c, uint8_t device, struct hidpp_msg *out)
{
	*out = c->host;
	out->device = device;
	c->handed = HIDCHAN_HOST;
	return true;
}

bool hidchan_next(struct hidchan *c, uint8_t device, uint64_t now_ms, uint32_t retry_ms,
		  struct hidpp_msg *out)
{
	c->handed = HIDCHAN_NONE;
	expire_host(c, now_ms, retry_ms);
	if (c->host_out || hidpp_awaiting(&c->run, now_ms, retry_ms)) {
		return false;
	}
	if (c->host_waiting && c->host_turn) {
		return give_host(c, device, out);
	}
	if (hidpp_request(&c->run, device, now_ms, retry_ms, out)) {
		c->handed = HIDCHAN_RUN;
		return true;
	}
	return c->host_waiting && give_host(c, device, out);
}

void hidchan_taken(struct hidchan *c, uint64_t now_ms)
{
	if (c->handed == HIDCHAN_RUN) {
		hidpp_taken(&c->run, now_ms);
		c->host_turn = true;
	} else if (c->handed == HIDCHAN_HOST) {
		c->host_waiting = false;
		c->host_out = true;
		c->host_out_ms = now_ms;
		c->host_turn = false;
	}
	c->handed = HIDCHAN_NONE;
}

bool hidchan_rx(struct hidchan *c, struct device_battery *b, const struct hidpp_msg *m,
		uint16_t *usage)
{
	uint8_t software = software_of(m);

	if (c->host_out && software != 0 && software == software_of(&c->host)) {
		c->host_out = false;
	}
	return hidpp_rx(&c->run, b, m, usage);
}

bool hidchan_for_host(const struct hidpp_msg *m)
{
	return software_of(m) != HIDPP_SOFTWARE_ID;
}

bool hidchan_drop(struct hidchan *c, struct hidpp_msg *unanswered)
{
	bool held = c->host_waiting || c->host_out;

	if (held) {
		*unanswered = c->host;
	}
	c->host_waiting = false;
	c->host_out = false;
	c->handed = HIDCHAN_NONE;
	return held;
}
