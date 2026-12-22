#include <string.h>
#include "hidpp_transport.h"

#define HIDPP_ROOT 0x00
#define HIDPP_REPROG_CONTROLS 0x1b04
#define HIDPP_BATTERY_STATUS 0x1000
#define HIDPP_UNIFIED_BATTERY 0x1004
#define HIDPP_HIRES_WHEEL 0x2121
#define HIDPP_DEVICE_INFO 0x0003
#define HIDPP_REQUEST(function) (((function) << 4) | HIDPP_SOFTWARE_ID)
#define HIDPP_FUNCTION(f) ((f) & 0xf0)
#define HIDPP_GET_FEATURE HIDPP_REQUEST(0)
#define HIDPP_PING HIDPP_REQUEST(1)
#define HIDPP_SET_CID_REPORTING HIDPP_REQUEST(3)
#define HIDPP_GET_BATTERY HIDPP_REQUEST(0)
#define HIDPP_GET_UNIFIED_BATTERY HIDPP_REQUEST(1)
#define HIDPP_GET_WHEEL_CAPABILITY HIDPP_REQUEST(0)
#define HIDPP_SET_WHEEL_MODE HIDPP_REQUEST(2)
#define HIDPP_GET_DEVICE_INFO HIDPP_REQUEST(0)
/* A device with both transports lists the Bluetooth classic ID before the low energy one. */
#define HIDPP_TRANSPORT_BT 0x01
#define HIDPP_TRANSPORT_BTLE 0x02
/* Bit 0 of the wheel mode would send the wheel over HID++ instead of the HID report. */
#define HIDPP_WHEEL_MODE_HIRES_BIT 0x02
#define HIDPP_BATTERY_EVENT 0x00
#define HIDPP_DIVERTED_EVENT 0x00
#define HIDPP_DIVERT_VALID 0x02
/* The divert bit and the bit that says it is valid; the persist bits stay clear. */
#define HIDPP_DIVERT_FLAGS (HIDPP_DIVERT_VALID | 0x01)

/* Logitech's control IDs mean the same key on every device; one a device lacks is refused. */
static const struct {
	uint16_t cid;
	uint16_t usage;
} diverted[] = {
	{0x00c7, HIDPP_BRIGHTNESS_DOWN},
	{0x00c8, HIDPP_BRIGHTNESS_UP},
};

#define DIVERTED_COUNT (sizeof(diverted) / sizeof(diverted[0]))

static size_t params_len(size_t len)
{
	size_t n = len > HIDPP_HEADER_LEN ? len - HIDPP_HEADER_LEN : 0;

	return n < HIDPP_PARAMS_MAX ? n : HIDPP_PARAMS_MAX;
}

void hidpp_msg_read(const uint8_t *bytes, size_t len, bool is_long, struct hidpp_msg *m)
{
	*m = (struct hidpp_msg){.is_long = is_long};
	if (len < HIDPP_HEADER_LEN) {
		return;
	}
	m->device = bytes[0];
	m->feature = bytes[1];
	m->function = bytes[2];
	memcpy(m->params, &bytes[HIDPP_HEADER_LEN], params_len(len));
}

struct hidpp_request hidpp_answers(const struct hidpp_msg *m)
{
	if (m->feature == HIDPP_ERROR) {
		return (struct hidpp_request){m->function, m->params[0]};
	}
	return (struct hidpp_request){m->feature, m->function};
}

uint8_t hidpp_software_id(const struct hidpp_msg *m)
{
	return hidpp_answers(m).function & 0x0f;
}

void hidpp_msg_write(const struct hidpp_msg *m, uint8_t *bytes, size_t len)
{
	if (len < HIDPP_HEADER_LEN) {
		return;
	}
	bytes[0] = m->device;
	bytes[1] = m->feature;
	bytes[2] = m->function;
	memcpy(&bytes[HIDPP_HEADER_LEN], m->params, params_len(len));
}

static uint16_t be16(const uint8_t *p)
{
	return (uint16_t)(p[0] << 8 | p[1]);
}

static uint16_t diverted_usage(uint16_t cid)
{
	for (size_t i = 0; i < DIVERTED_COUNT; i++) {
		if (cid != 0 && diverted[i].cid == cid) {
			return diverted[i].usage;
		}
	}
	return 0;
}

static uint16_t looked_up(enum hidpp_step step)
{
	switch (step) {
	case HIDPP_FIND_CONTROLS:
		return HIDPP_REPROG_CONTROLS;
	case HIDPP_FIND_BATTERY:
		return HIDPP_BATTERY_STATUS;
	case HIDPP_FIND_UNIFIED_BATTERY:
		return HIDPP_UNIFIED_BATTERY;
	case HIDPP_FIND_WHEEL:
		return HIDPP_HIRES_WHEEL;
	case HIDPP_FIND_INFO:
		return HIDPP_DEVICE_INFO;
	default:
		return 0;
	}
}

static bool looks_up(enum hidpp_step step)
{
	return looked_up(step) != 0;
}

static bool pings(const struct hidpp *x)
{
	return x->lookups_out && looks_up(x->step);
}

static void hidpp_step(struct hidpp *x, enum hidpp_step step)
{
	if (looks_up(x->step) && x->tries > 0 && !x->lookups_out) {
		x->lookups_out = true;
		x->ping_mark++;
	}
	x->step = step;
	x->tries = 0;
	x->awaiting = false;
}

static bool feature_present(uint8_t index)
{
	return index != 0 && index != HIDPP_ERROR;
}

static uint8_t found_feature(bool error, uint8_t index)
{
	return error || index == HIDPP_ERROR ? 0 : index;
}

static bool wanted(const struct hidpp *x, enum hidpp_step step)
{
	switch (step) {
	case HIDPP_FIND_CONTROLS:
		return x->kind == DEVICE_KIND_KEYBOARD && x->controls == HIDPP_ERROR;
	case HIDPP_DIVERT:
		return feature_present(x->controls);
	case HIDPP_FIND_BATTERY:
		return x->battery == HIDPP_ERROR && !x->no_battery_status;
	case HIDPP_FIND_UNIFIED_BATTERY:
		return x->battery == HIDPP_ERROR && x->no_battery_status;
	case HIDPP_READ_BATTERY:
		return feature_present(x->battery);
	case HIDPP_FIND_WHEEL:
		return x->kind == DEVICE_KIND_MOUSE && x->wheel == HIDPP_ERROR;
	case HIDPP_READ_WHEEL:
		return feature_present(x->wheel) && x->wheel_multiplier == 0;
	case HIDPP_SET_WHEEL:
		return feature_present(x->wheel) && x->wheel_multiplier != 0 &&
		       !x->wheel_set_by_other &&
		       x->wheel_mode != (x->hires_wanted ? HIDPP_WHEEL_HIRES : HIDPP_WHEEL_NOTCHES);
	case HIDPP_FIND_INFO:
		return x->ids_wanted && x->info == HIDPP_ERROR;
	case HIDPP_READ_INFO:
		return feature_present(x->info) && !x->ids_known;
	default:
		return false;
	}
}

static void hidpp_advance(struct hidpp *x)
{
	enum hidpp_step next = x->step + 1;

	while (next < HIDPP_STEPS && !wanted(x, next)) {
		next++;
	}
	x->control_index = 0;
	hidpp_step(x, next < HIDPP_STEPS ? next : HIDPP_IDLE);
}

static void divert_end(struct hidpp *x, enum history_divert outcome, uint16_t cid)
{
	x->event = (struct hidpp_event){
		.pending = true,
		.detail = {.tag = DIAG_DETAIL_KEYS_DIVERTED,
			   .KEYS_DIVERTED = {.outcome = outcome,
					     .diverted = x->diverted,
					     .refused = x->refused,
					     .control = cid}}};
}

static void wheel_end(struct hidpp *x, enum history_wheel outcome)
{
	bool hires = outcome == HISTORY_WHEEL_HIRES ||
		     (outcome == HISTORY_WHEEL_BY_OTHER && x->wheel_mode == HIDPP_WHEEL_HIRES);

	x->event = (struct hidpp_event){
		.pending = true,
		.detail = {.tag = DIAG_DETAIL_WHEEL_SET,
			   .WHEEL_SET = {.outcome = outcome, .steps = hires ? x->wheel_multiplier : 0}}};
}

static void wheel_end_confirmed(struct hidpp *x)
{
	wheel_end(x, x->wheel_mode == HIDPP_WHEEL_HIRES ? HISTORY_WHEEL_HIRES : HISTORY_WHEEL_NOTCHES);
}

void hidpp_init(struct hidpp *x, enum device_kind kind)
{
	*x = (struct hidpp){
		.kind = kind,
		.controls = HIDPP_ERROR,
		.battery = HIDPP_ERROR,
		.wheel = HIDPP_ERROR,
		.info = HIDPP_ERROR,
	};
}

void hidpp_start(struct hidpp *x)
{
	if (x->at_start) {
		return;
	}
	x->event = (struct hidpp_event){0};
	x->diverted = 0;
	x->refused = 0;
	x->wheel_mode = HIDPP_WHEEL_UNKNOWN;
	x->wheel_set_by_other = false;
	hidpp_step(x, HIDPP_IDLE);
	if (x->controls == 0) {
		divert_end(x, HISTORY_DIVERT_NO_FEATURE, 0);
	}
	if (x->wheel == 0) {
		wheel_end(x, HISTORY_WHEEL_NO_FEATURE);
	}
	hidpp_advance(x);
	x->at_start = x->step != HIDPP_IDLE;
}

static void hidpp_next(struct hidpp *x)
{
	x->at_start = false;
	if (x->step == HIDPP_DIVERT && (size_t)x->control_index + 1 < DIVERTED_COUNT) {
		x->control_index++;
		hidpp_step(x, HIDPP_DIVERT);
		return;
	}
	if (x->step == HIDPP_DIVERT) {
		divert_end(x, HISTORY_DIVERT_FINISHED, 0);
	} else if (x->step == HIDPP_FIND_CONTROLS && x->controls == 0) {
		divert_end(x, HISTORY_DIVERT_NO_FEATURE, 0);
	}
	hidpp_advance(x);
}

static void hidpp_give_up(struct hidpp *x)
{
	x->at_start = false;
	if (x->step == HIDPP_FIND_CONTROLS) {
		divert_end(x, HISTORY_DIVERT_UNANSWERED, 0);
	} else if (x->step == HIDPP_DIVERT) {
		divert_end(x, HISTORY_DIVERT_UNANSWERED, diverted[x->control_index].cid);
	} else if (x->step == HIDPP_SET_WHEEL && x->wheel_mode != HIDPP_WHEEL_UNKNOWN) {
		wheel_end_confirmed(x);
	} else if (x->step == HIDPP_FIND_WHEEL || x->step == HIDPP_READ_WHEEL ||
		   x->step == HIDPP_SET_WHEEL) {
		wheel_end(x, HISTORY_WHEEL_UNANSWERED);
	}
	hidpp_advance(x);
}

static void ping_unanswered(struct hidpp *x)
{
	x->at_start = false;
	if (x->step == HIDPP_FIND_CONTROLS) {
		divert_end(x, HISTORY_DIVERT_UNANSWERED, 0);
	} else if (x->kind == DEVICE_KIND_MOUSE && x->step <= HIDPP_FIND_WHEEL && x->wheel != 0) {
		wheel_end(x, HISTORY_WHEEL_UNANSWERED);
	}
	hidpp_step(x, HIDPP_IDLE);
}

static void get_feature(struct hidpp_msg *out, uint16_t feature)
{
	out->feature = HIDPP_ROOT;
	out->function = HIDPP_GET_FEATURE;
	out->params[0] = (uint8_t)(feature >> 8);
	out->params[1] = (uint8_t)feature;
}

static void set_cid_reporting(struct hidpp_msg *out, uint8_t feature, uint16_t cid)
{
	out->feature = feature;
	out->function = HIDPP_SET_CID_REPORTING;
	out->params[0] = (uint8_t)(cid >> 8);
	out->params[1] = (uint8_t)cid;
	out->params[2] = HIDPP_DIVERT_FLAGS;
	out->is_long = true;
}

static uint8_t battery_function(const struct hidpp *x)
{
	return x->no_battery_status ? HIDPP_GET_UNIFIED_BATTERY : HIDPP_GET_BATTERY;
}

bool hidpp_awaiting(const struct hidpp *x, uint64_t now_ms, uint32_t retry_ms)
{
	return x->step != HIDPP_IDLE && x->awaiting && now_ms - x->taken_ms < retry_ms;
}

bool hidpp_request(struct hidpp *x, uint8_t device, uint64_t now_ms, uint32_t retry_ms,
		   struct hidpp_msg *out)
{
	if (x->step == HIDPP_IDLE || hidpp_awaiting(x, now_ms, retry_ms)) {
		return false;
	}
	if (x->tries >= HIDPP_TRIES) {
		if (pings(x)) {
			ping_unanswered(x);
		} else {
			hidpp_give_up(x);
		}
		return false;
	}
	*out = (struct hidpp_msg){.device = device};
	if (pings(x)) {
		out->feature = HIDPP_ROOT;
		out->function = HIDPP_PING;
		out->params[2] = x->ping_mark;
		return true;
	}
	switch (x->step) {
	case HIDPP_IDLE:
	case HIDPP_STEPS:
		break;
	case HIDPP_FIND_CONTROLS:
	case HIDPP_FIND_BATTERY:
	case HIDPP_FIND_UNIFIED_BATTERY:
	case HIDPP_FIND_WHEEL:
	case HIDPP_FIND_INFO:
		get_feature(out, looked_up(x->step));
		return true;
	case HIDPP_DIVERT:
		set_cid_reporting(out, x->controls, diverted[x->control_index].cid);
		return true;
	case HIDPP_READ_BATTERY:
		out->feature = x->battery;
		out->function = battery_function(x);
		return true;
	case HIDPP_READ_WHEEL:
		out->feature = x->wheel;
		out->function = HIDPP_GET_WHEEL_CAPABILITY;
		return true;
	case HIDPP_SET_WHEEL:
		out->feature = x->wheel;
		out->function = HIDPP_SET_WHEEL_MODE;
		out->params[0] = x->hires_wanted ? HIDPP_WHEEL_MODE_HIRES_BIT : 0;
		return true;
	case HIDPP_READ_INFO:
		out->feature = x->info;
		out->function = HIDPP_GET_DEVICE_INFO;
		return true;
	}
	return false;
}

/* A level of 0 is unknown, in either battery feature. */
static void read_battery(struct device_battery *b, const struct hidpp_msg *m)
{
	uint8_t status = m->params[2];

	b->level = m->params[0] != 0 ? m->params[0] : DEVICE_NO_BATTERY;
	if (status == 0) {
		b->charging = DEVICE_CHARGING_DISCHARGING;
	} else if (status == 3) {
		b->charging = DEVICE_CHARGING_CHARGED;
	} else if (status == 1 || status == 2 || status == 4) {
		b->charging = DEVICE_CHARGING_CHARGING;
	} else if (status <= 7) {
		b->charging = DEVICE_CHARGING_BATTERY_FAULT;
	} else {
		b->charging = DEVICE_CHARGING_UNKNOWN;
	}
}

void hidpp_taken(struct hidpp *x, uint64_t now_ms)
{
	if (x->step != HIDPP_IDLE) {
		x->tries++;
		x->awaiting = true;
		x->taken_ms = now_ms;
	}
}

static void read_ids(struct hidpp *x, const struct hidpp_msg *m)
{
	uint8_t transports = m->params[6];
	bool both = (transports & HIDPP_TRANSPORT_BT) && (transports & HIDPP_TRANSPORT_BTLE);
	size_t at = both ? 9 : 7;

	memcpy(x->unit_id, &m->params[1], sizeof(x->unit_id));
	x->product = be16(&m->params[at]);
}

static enum hidpp_wheel_mode wheel_mode_of(uint8_t mode)
{
	return mode & HIDPP_WHEEL_MODE_HIRES_BIT ? HIDPP_WHEEL_HIRES : HIDPP_WHEEL_NOTCHES;
}

static bool hidpp_reply(struct hidpp *x, struct device_battery *b, const struct hidpp_msg *m)
{
	bool error = m->feature == HIDPP_ERROR;
	struct hidpp_request answers = hidpp_answers(m);
	uint8_t feature = answers.feature;
	uint8_t function = answers.function;

	bool find = feature == HIDPP_ROOT && function == HIDPP_GET_FEATURE;

	if (pings(x)) {
		if (feature != HIDPP_ROOT || function != HIDPP_PING ||
		    (!error && m->params[2] != x->ping_mark)) {
			return false;
		}
		x->lookups_out = false;
		x->tries = 0;
		x->awaiting = false;
		return true;
	}
	if (looks_up(x->step) && find && x->tries > 0) {
		x->tries--;
	}
	if (x->step == HIDPP_FIND_CONTROLS && find) {
		x->controls = found_feature(error, m->params[0]);
	} else if (x->step == HIDPP_FIND_BATTERY && find) {
		uint8_t index = found_feature(error, m->params[0]);

		if (index == 0) {
			x->no_battery_status = true;
		} else {
			x->battery = index;
		}
	} else if (x->step == HIDPP_FIND_UNIFIED_BATTERY && find) {
		x->battery = found_feature(error, m->params[0]);
	} else if (x->step == HIDPP_READ_BATTERY && feature == x->battery &&
		   function == battery_function(x)) {
		if (!error) {
			read_battery(b, m);
		}
	} else if (x->step == HIDPP_FIND_WHEEL && find) {
		x->wheel = found_feature(error, m->params[0]);
		if (x->wheel == 0) {
			wheel_end(x, HISTORY_WHEEL_NO_FEATURE);
		}
	} else if (x->step == HIDPP_READ_WHEEL && feature == x->wheel &&
		   function == HIDPP_GET_WHEEL_CAPABILITY) {
		if (error || m->params[0] == 0) {
			x->wheel = 0;
			wheel_end(x, HISTORY_WHEEL_REFUSED);
		} else {
			x->wheel_multiplier = m->params[0];
			if (x->wheel_set_by_other && x->wheel_mode == HIDPP_WHEEL_HIRES) {
				wheel_end(x, HISTORY_WHEEL_BY_OTHER);
			}
		}
	} else if (x->step == HIDPP_SET_WHEEL && feature == x->wheel &&
		   function == HIDPP_SET_WHEEL_MODE) {
		if (error) {
			x->wheel_mode = HIDPP_WHEEL_UNKNOWN;
			wheel_end(x, HISTORY_WHEEL_REFUSED);
		} else {
			x->wheel_mode = wheel_mode_of(m->params[0]);
			/* The resend is a try of the same step, so a mouse that ignores the mode
			 * cannot loop. */
			if (wanted(x, HIDPP_SET_WHEEL)) {
				x->awaiting = false;
				return true;
			}
			wheel_end_confirmed(x);
		}
	} else if (x->step == HIDPP_DIVERT && feature == x->controls &&
		   function == HIDPP_SET_CID_REPORTING &&
		   (error || be16(m->params) == diverted[x->control_index].cid)) {
		if (error) {
			x->refused++;
		} else {
			x->diverted++;
		}
	} else if (x->step == HIDPP_FIND_INFO && find) {
		x->info = found_feature(error, m->params[0]);
	} else if (x->step == HIDPP_READ_INFO && feature == x->info &&
		   function == HIDPP_GET_DEVICE_INFO) {
		if (!error) {
			read_ids(x, m);
			x->ids_known = true;
		}
	} else {
		return false;
	}
	hidpp_next(x);
	return true;
}

static void follow_wheel_set(struct hidpp *x, const struct hidpp_msg *m)
{
	uint8_t software = hidpp_software_id(m);
	enum hidpp_wheel_mode mode;
	bool changed;

	if (!feature_present(x->wheel) || m->feature != x->wheel ||
	    HIDPP_FUNCTION(m->function) != HIDPP_FUNCTION(HIDPP_SET_WHEEL_MODE) || software == 0 ||
	    software == HIDPP_SOFTWARE_ID) {
		return;
	}
	/* The reply to the dongle's own request in flight settles the mode, since the device applies
	 * the two in the order their replies come. */
	if (x->step == HIDPP_SET_WHEEL && x->awaiting) {
		return;
	}
	mode = wheel_mode_of(m->params[0]);
	changed = mode != x->wheel_mode;
	x->wheel_mode = mode;
	if (changed && !(mode == HIDPP_WHEEL_HIRES && x->wheel_multiplier == 0)) {
		wheel_end(x, HISTORY_WHEEL_BY_OTHER);
	}
	x->wheel_set_by_other = true;
	x->at_start = false;
	if (x->step == HIDPP_SET_WHEEL) {
		hidpp_next(x);
	}
}

static bool diverted_event(const struct hidpp *x, const struct hidpp_msg *m)
{
	return feature_present(x->controls) && m->feature == x->controls &&
	       m->function == HIDPP_DIVERTED_EVENT && m->is_long;
}

bool hidpp_rx(struct hidpp *x, struct device_battery *b, const struct hidpp_msg *m,
	      uint16_t *usage)
{
	if (hidpp_reply(x, b, m)) {
		return false;
	}
	follow_wheel_set(x, m);
	if (feature_present(x->battery) && m->feature == x->battery &&
	    m->function == HIDPP_BATTERY_EVENT) {
		read_battery(b, m);
		return false;
	}
	if (!diverted_event(x, m)) {
		return false;
	}
	*usage = 0;
	for (size_t i = 0; i < HIDPP_HELD_LEN && *usage == 0; i += 2) {
		*usage = diverted_usage(be16(&m->params[i]));
	}
	return true;
}

static bool wheel_repeated(const struct hidpp *x, const struct diag_detail *d)
{
	const struct diag_detail *last = &x->wheel_reported;

	return last->tag == DIAG_DETAIL_WHEEL_SET &&
	       last->WHEEL_SET.outcome == d->WHEEL_SET.outcome &&
	       last->WHEEL_SET.steps == d->WHEEL_SET.steps;
}

bool hidpp_take_event(struct hidpp *x, struct hidpp_event *out)
{
	struct hidpp_event event = x->event;

	x->event.pending = false;
	if (!event.pending) {
		return false;
	}
	if (event.detail.tag == DIAG_DETAIL_WHEEL_SET) {
		if (wheel_repeated(x, &event.detail)) {
			return false;
		}
		x->wheel_reported = event.detail;
	}
	*out = event;
	return true;
}

void hidpp_want_hires(struct hidpp *x, bool on)
{
	if (on == x->hires_wanted) {
		return;
	}
	x->hires_wanted = on;
	if ((x->step == HIDPP_IDLE || x->step > HIDPP_SET_WHEEL) && wanted(x, HIDPP_SET_WHEEL)) {
		hidpp_step(x, HIDPP_SET_WHEEL);
	}
}

uint8_t hidpp_wheel_steps(const struct hidpp *x)
{
	return x->wheel_mode == HIDPP_WHEEL_HIRES && x->wheel_multiplier != 0 ? x->wheel_multiplier : 1;
}

void hidpp_want_ids(struct hidpp *x)
{
	x->ids_wanted = true;
}

bool hidpp_answered(const struct hidpp *x, const struct hidpp_msg *request, struct hidpp_msg *reply)
{
	uint8_t flags = request->params[2];

	if (!feature_present(x->controls) || request->feature != x->controls ||
	    HIDPP_FUNCTION(request->function) != HIDPP_FUNCTION(HIDPP_SET_CID_REPORTING) ||
	    diverted_usage(be16(request->params)) == 0 ||
	    (flags & HIDPP_DIVERT_FLAGS) != HIDPP_DIVERT_VALID) {
		return false;
	}
	/* Solaar applies its saved diverts in one batch that an error would end, leaving the keys
	 * after these unset. */
	*reply = *request;
	reply->is_long = true;
	return true;
}

bool hidpp_shown(struct hidpp *x, struct hidpp_msg *m)
{
	uint8_t kept[HIDPP_HELD_LEN] = {0};
	size_t n = 0;

	if (!diverted_event(x, m)) {
		return true;
	}
	for (size_t i = 0; i < sizeof(kept); i += 2) {
		uint16_t cid = be16(&m->params[i]);

		if (cid != 0 && diverted_usage(cid) == 0) {
			kept[n++] = m->params[i];
			kept[n++] = m->params[i + 1];
		}
	}
	memcpy(m->params, kept, sizeof(kept));
	if (memcmp(kept, x->host_held, sizeof(kept)) == 0) {
		return false;
	}
	memcpy(x->host_held, kept, sizeof(kept));
	return true;
}
