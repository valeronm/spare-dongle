#include "hidchan.h"
#include "hidpp_transport.h"

void hidchan_init(struct hidchan *c, enum device_kind kind, uint32_t retry_ms)
{
	*c = (struct hidchan){.retry_ms = retry_ms};
	hidpp_init(&c->run, kind);
}

void hidchan_set_retry(struct hidchan *c, uint32_t retry_ms)
{
	c->retry_ms = retry_ms;
}

static struct hidpp_request request_of(const struct hidpp_msg *m)
{
	return (struct hidpp_request){m->feature, m->function};
}

static bool same_request(struct hidpp_request a, struct hidpp_request b)
{
	return a.feature == b.feature && a.function == b.function;
}

/* The host times out on its own. */
static void expire_host(struct hidchan *c, uint64_t now_ms)
{
	if (c->host_state == HIDCHAN_HOST_OUT && now_ms - c->host_out_ms >= c->retry_ms) {
		c->host_state = HIDCHAN_HOST_NONE;
	}
}

enum hidchan_host_result hidchan_from_host(struct hidchan *c, const struct hidpp_msg *m,
					   uint64_t now_ms, struct hidpp_msg *reply)
{
	if (hidpp_answered(&c->run, m, reply)) {
		return HIDCHAN_ANSWERED;
	}
	expire_host(c, now_ms);
	if (c->host_state != HIDCHAN_HOST_NONE) {
		return HIDCHAN_REFUSED;
	}
	if (c->has_abandoned && same_request(request_of(m), c->abandoned)) {
		c->has_abandoned = false;
	}
	c->host = *m;
	c->host_state = HIDCHAN_HOST_WAITING;
	return HIDCHAN_ACCEPTED;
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

void hidchan_rx(struct hidchan *c, struct device_battery *b, const struct hidpp_msg *m,
		struct hidchan_rx *out)
{
	struct hidpp_request answers = hidpp_answers(m);
	bool late = c->has_abandoned && same_request(answers, c->abandoned);

	*out = (struct hidchan_rx){.host = *m};
	out->for_host =
		hidpp_shown(&c->run, &out->host) && hidpp_software_id(m) != HIDPP_SOFTWARE_ID && !late;
	if (late) {
		c->has_abandoned = false;
	}
	if (c->host_state == HIDCHAN_HOST_OUT && same_request(answers, request_of(&c->host))) {
		c->host_state = HIDCHAN_HOST_NONE;
	}
	out->diverted = hidpp_rx(&c->run, b, m, &out->usage);
}

bool hidchan_drop(struct hidchan *c, struct hidpp_msg *unanswered)
{
	bool held = c->host_state != HIDCHAN_HOST_NONE;

	if (held) {
		*unanswered = c->host;
	}
	/* A host request handed to the transport can still reach the device. */
	if (c->host_state == HIDCHAN_HOST_OUT || c->handed == HIDCHAN_HOST) {
		c->has_abandoned = true;
		c->abandoned = request_of(&c->host);
	}
	c->host_state = HIDCHAN_HOST_NONE;
	c->handed = HIDCHAN_NONE;
	return held;
}
