#include <string.h>

#include "hidpp.h"
#include "receiver.h"

_Static_assert(RECEIVER_DATA_LEN == HIDPP_LONG_LEN, "a long message is the same length in both");

#define RECEIVER_INDEX 0xff
#define DEVICE_INDEX 0xff

#define SET_SHORT 0x80
#define GET_SHORT 0x81
#define SET_LONG 0x82
#define GET_LONG 0x83
#define ERROR_REPLY 0x8f

#define REG_NOTIFICATIONS 0x00
#define REG_CONNECTION 0x02
#define REG_PENDING 0x03
#define REG_FIRMWARE 0xf1
#define REG_INFO 0xb5
#define REG_UNIQUE_ID 0xfb
#define REG_DISCOVERY 0xc0
#define REG_PAIRING 0xc1
#define DISCOVERY_START 0x01
#define DISCOVERY_CANCEL 0x02
#define PAIRING_PAIR 0x01
#define PAIRING_CANCEL 0x02
#define PAIRING_UNPAIR 0x03
#define INFO_PAIRING 0x50
#define INFO_NAME 0x60
#define LIST_DEVICES 0x02
#define NAME_PART 0x01

#define ERR_INVALID_SUBID 0x01
#define ERR_INVALID_ADDRESS 0x02
#define ERR_INVALID_VALUE 0x03
#define ERR_BUSY 0x07
#define ERR_UNKNOWN_DEVICE 0x08
#define ERR_RESOURCE 0x09

#define NOTICE_UNPAIRED 0x40
#define NOTICE_CONNECTION 0x41
#define NOTICE_PASSKEY 0x4d
#define NOTICE_FOUND 0x4f
#define NOTICE_DISCOVERY 0x53
#define NOTICE_PAIRING 0x54
#define DISCOVERY_ON 0x00
#define DISCOVERY_OFF 0x01
#define PAIRING_OPEN 0x00
#define PAIRING_CLOSED 0x01
#define PAIRING_DONE 0x02
#define PAIRING_ERR_TIMEOUT 0x01
#define PAIRING_ERR_FAILED 0x02
#define PASSKEY_DIGITS 6
#define FOUND_ADDRESS 0x00
#define FOUND_NAME 0x01
#define PASSKEY_TYPED 0x01
#define UNPAIRED_ADDRESS 0x02
#define BOLT_PROTOCOL 0x10
#define LINK_ENCRYPTED 0x20
#define LINK_DOWN 0x40
/* In the flags' middle byte. */
#define FLAG_WIRELESS 0x01

/* Version bytes read as decimal when printed in hex; above 99 only the last two digits fit. */
static uint8_t bcd(uint8_t n)
{
	return (uint8_t)(((n / 10 % 10) << 4) | (n % 10));
}

static struct receiver_msg message(uint8_t report, uint8_t device, uint8_t subid, uint8_t address)
{
	struct receiver_msg m = {
		.len = report == HIDPP_LONG_REPORT_ID ? RECEIVER_LONG_LEN : RECEIVER_SHORT_LEN,
		.bytes = {report, device, subid, address},
	};

	return m;
}

static void push(struct receiver_out *out, struct receiver_msg m)
{
	if (out->count < RECEIVER_OUT_MAX) {
		out->msgs[out->count++] = m;
	}
}

static struct receiver_msg error(uint8_t device, uint8_t subid, uint8_t address, uint8_t code)
{
	struct receiver_msg m = message(HIDPP_SHORT_REPORT_ID, device, ERROR_REPLY, subid);

	m.bytes[4] = address;
	m.bytes[5] = code;
	return m;
}

static uint8_t bolt_kind(enum device_kind kind)
{
	return kind == DEVICE_KIND_MOUSE ? 0x02 : 0x01;
}

static struct receiver_msg connection_notice(uint8_t number, const struct receiver_device *d)
{
	struct receiver_msg m = message(HIDPP_SHORT_REPORT_ID, number, NOTICE_CONNECTION, BOLT_PROTOCOL);

	m.bytes[4] = bolt_kind(d->kind) | (d->online ? LINK_ENCRYPTED : LINK_DOWN);
	m.bytes[5] = (uint8_t)d->wpid;
	m.bytes[6] = (uint8_t)(d->wpid >> 8);
	return m;
}

static struct receiver_msg unpaired_notice(uint8_t number)
{
	return message(HIDPP_SHORT_REPORT_ID, number, NOTICE_UNPAIRED, UNPAIRED_ADDRESS);
}

static struct receiver_msg discovery_notice(uint8_t state, uint8_t err)
{
	struct receiver_msg m =
		message(HIDPP_SHORT_REPORT_ID, RECEIVER_INDEX, NOTICE_DISCOVERY, state);

	m.bytes[4] = err;
	return m;
}

static struct receiver_msg pairing_notice(uint8_t state, uint8_t err, uint8_t number)
{
	struct receiver_msg m =
		message(HIDPP_LONG_REPORT_ID, RECEIVER_INDEX, NOTICE_PAIRING, state);

	m.bytes[4] = err;
	m.bytes[11] = number;
	return m;
}

static bool notices_on(const struct receiver *r)
{
	return r->flags[1] & FLAG_WIRELESS;
}

static void tell(struct receiver *r, uint8_t i, const struct receiver_device *d)
{
	r->told[i].listed = d->listed;
	r->told[i].online = d->online;
	r->told[i].kind = d->kind;
	r->told[i].wpid = d->wpid;
}

/* A device found by the host's discovery stays unknown to the host until its pairing is done:
 * Solaar registers a device on the first message it gets under its number, and then fails its
 * pairing on registering the number again. */
static bool hidden(const struct receiver *r, uint8_t number)
{
	return r->pairing == RECEIVER_FOUND && r->found.number == number;
}

static const struct receiver_device *listed(const struct receiver *r, const struct receiver_view *v,
					    uint8_t number)
{
	uint8_t index;

	if (!receiver_index_of(number, &index) || hidden(r, number)) {
		return NULL;
	}
	return v->devices[index].listed ? &v->devices[index] : NULL;
}

static void read_info(const struct receiver *r, const struct receiver_view *v,
		      const uint8_t *params, struct receiver_out *out)
{
	uint8_t param = params[0];
	uint8_t group = param & 0xf0;
	const struct receiver_device *d = listed(r, v, param & 0x0f);
	struct receiver_msg m = message(HIDPP_LONG_REPORT_ID, RECEIVER_INDEX, GET_LONG, REG_INFO);
	uint8_t *p = &m.bytes[4];

	if (d == NULL || (group != INFO_PAIRING && group != INFO_NAME) ||
	    (group == INFO_NAME && params[1] != NAME_PART)) {
		bool known = group == INFO_PAIRING || group == INFO_NAME;

		push(out, error(RECEIVER_INDEX, GET_LONG, REG_INFO,
				known && d == NULL ? ERR_UNKNOWN_DEVICE : ERR_INVALID_VALUE));
		return;
	}
	p[0] = param;
	if (group == INFO_PAIRING) {
		p[1] = bolt_kind(d->kind);
		p[2] = (uint8_t)d->wpid;
		p[3] = (uint8_t)(d->wpid >> 8);
		memcpy(&p[4], d->unit_id, sizeof(d->unit_id));
	} else {
		size_t len = strlen(d->name);

		p[1] = NAME_PART;
		p[2] = (uint8_t)len;
		memcpy(&p[3], d->name, len);
	}
	push(out, m);
}

/* Solaar's pairing window takes a closed lock for a failure unless the new device shows within
 * about a second, and discovery told on keeps the window waiting while Solaar sets the device up. */
static void push_done(struct receiver_out *out, uint8_t number)
{
	push(out, discovery_notice(DISCOVERY_ON, 0));
	push(out, pairing_notice(PAIRING_DONE, 0, number));
}

static void queue_action(struct receiver *r, enum receiver_action action, uint8_t subid,
			 uint8_t address, struct receiver_out *out)
{
	if (r->action != RECEIVER_ACT_NONE) {
		push(out, error(RECEIVER_INDEX, subid, address, ERR_BUSY));
		return;
	}
	r->action = action;
}

/* Solaar asks to pair a found device on each of its checks while it sees discovery on. */
static void pair(struct receiver *r, const uint8_t *addr, struct receiver_out *out)
{
	if (r->pairing != RECEIVER_FOUND || memcmp(addr, r->found.addr, RECEIVER_ADDR_LEN) != 0) {
		push(out, error(RECEIVER_INDEX, SET_LONG, REG_PAIRING, ERR_INVALID_VALUE));
		return;
	}
	if (r->found.number == 0) {
		queue_action(r, RECEIVER_ACT_PAIR, SET_LONG, REG_PAIRING, out);
		return;
	}
	push(out, message(HIDPP_SHORT_REPORT_ID, RECEIVER_INDEX, SET_LONG, REG_PAIRING));
	push(out, discovery_notice(DISCOVERY_OFF, 0));
	push(out, pairing_notice(PAIRING_OPEN, 0, 0));
	push_done(out, r->found.number);
	r->pairing = RECEIVER_IDLE;
}

static void receiver_register(struct receiver *r, const struct receiver_view *v, uint8_t subid,
			      uint8_t address, const uint8_t *params, struct receiver_out *out)
{
	struct receiver_msg m = message(HIDPP_SHORT_REPORT_ID, RECEIVER_INDEX, subid, address);

	if (subid == SET_SHORT && address == REG_NOTIFICATIONS) {
		memcpy(r->flags, params, sizeof(r->flags));
	} else if (subid == GET_SHORT && address == REG_NOTIFICATIONS) {
		memcpy(&m.bytes[4], r->flags, sizeof(r->flags));
	} else if (subid == GET_SHORT && address == REG_CONNECTION) {
		for (uint8_t i = 0; i < RECEIVER_SLOTS; i++) {
			m.bytes[5] += listed(r, v, receiver_number_of(i)) != NULL;
		}
		/* Byte 6 stays 0: Solaar reads it as the remaining pairings plus 5, and one below 5
		 * as unknown. It caches the count and reads it again only after its own pairing, so
		 * a count of free slots would go stale on the first unpair. */
	} else if (subid == SET_SHORT && address == REG_CONNECTION && params[0] == LIST_DEVICES) {
		push(out, m);
		for (uint8_t i = 0; i < RECEIVER_SLOTS; i++) {
			uint8_t number = receiver_number_of(i);

			if (hidden(r, number)) {
				continue;
			}
			if (v->devices[i].listed) {
				push(out, connection_notice(number, &v->devices[i]));
			}
			tell(r, i, &v->devices[i]);
		}
		return;
	} else if (subid == SET_SHORT && address == REG_PENDING) {
		/* Nothing is ever pending; the write is only acknowledged. */
	} else if (subid == GET_SHORT && address == REG_FIRMWARE && params[0] == 0x01) {
		m.bytes[4] = params[0];
		m.bytes[5] = bcd(v->version[0]);
		m.bytes[6] = bcd(v->version[1]);
	} else if (subid == GET_SHORT && address == REG_FIRMWARE && params[0] == 0x02) {
		m.bytes[4] = params[0];
		m.bytes[6] = bcd(v->version[2]);
	} else if (subid == GET_LONG && address == REG_UNIQUE_ID) {
		m = message(HIDPP_LONG_REPORT_ID, RECEIVER_INDEX, subid, address);
		memcpy(&m.bytes[4], v->serial, sizeof(v->serial));
	} else if (subid == GET_LONG && address == REG_INFO) {
		read_info(r, v, params, out);
		return;
	} else if (subid == SET_SHORT && address == REG_DISCOVERY &&
		   (params[1] == DISCOVERY_START || params[1] == DISCOVERY_CANCEL)) {
		queue_action(r,
			     params[1] == DISCOVERY_START ? RECEIVER_ACT_DISCOVER
							  : RECEIVER_ACT_STOP_DISCOVERY,
			     subid, address, out);
		return;
	} else if (subid == SET_LONG && address == REG_PAIRING && params[0] == PAIRING_PAIR) {
		pair(r, &params[2], out);
		return;
	} else if (subid == SET_LONG && address == REG_PAIRING && params[0] == PAIRING_CANCEL) {
		queue_action(r, RECEIVER_ACT_STOP_PAIRING, subid, address, out);
		return;
	} else if (subid == SET_LONG && address == REG_PAIRING && params[0] == PAIRING_UNPAIR) {
		if (r->unpairing != 0) {
			m = error(RECEIVER_INDEX, subid, address, ERR_BUSY);
		} else if (listed(r, v, params[1]) != NULL) {
			r->unpairing = params[1];
			return;
		} else {
			m = error(RECEIVER_INDEX, subid, address, ERR_UNKNOWN_DEVICE);
		}
	} else {
		m = error(RECEIVER_INDEX, subid, address,
			  subid < SET_SHORT ? ERR_INVALID_SUBID : ERR_INVALID_ADDRESS);
	}
	push(out, m);
}

void receiver_from_host(struct receiver *r, const struct receiver_view *v, const uint8_t *report,
			size_t len, struct receiver_out *out)
{
	uint8_t data[RECEIVER_DATA_LEN] = {0};
	const struct receiver_device *d;
	uint8_t number;
	size_t want;

	*out = (struct receiver_out){0};
	if (len < 1 || (report[0] != HIDPP_SHORT_REPORT_ID && report[0] != HIDPP_LONG_REPORT_ID)) {
		return;
	}
	want = report[0] == HIDPP_LONG_REPORT_ID ? RECEIVER_LONG_LEN : RECEIVER_SHORT_LEN;
	if (len < want) {
		return;
	}
	memcpy(data, &report[1], want - 1);
	number = data[0];
	if (number == RECEIVER_INDEX) {
		receiver_register(r, v, data[1], data[2], &data[3], out);
		return;
	}
	d = listed(r, v, number);
	if (d == NULL || !d->online) {
		push(out, error(number, data[1], data[2], d ? ERR_RESOURCE : ERR_UNKNOWN_DEVICE));
		return;
	}
	if ((data[2] & 0x0f) == HIDPP_SOFTWARE_ID || (data[2] & 0x0f) == 0) {
		push(out, error(number, data[1], data[2], ERR_INVALID_VALUE));
		return;
	}
	if (r->waiting.number != 0) {
		push(out, error(number, data[1], data[2], ERR_BUSY));
		return;
	}
	r->waiting.number = number;
	memcpy(r->waiting.data, data, sizeof(data));
	r->waiting.data[0] = DEVICE_INDEX;
}

const struct receiver_forward *receiver_waiting(const struct receiver *r)
{
	return r->waiting.number != 0 ? &r->waiting : NULL;
}

uint8_t receiver_unpairing(const struct receiver *r)
{
	return r->unpairing;
}

void receiver_forgot(struct receiver *r, enum receiver_forget result, struct receiver_out *out)
{
	*out = (struct receiver_out){0};
	if (r->unpairing == 0) {
		return;
	}
	if (result == RECEIVER_FORGOTTEN) {
		uint8_t index;

		/* Solaar takes a device out of its window only on this notice, and ignores it once
		 * the acknowledgment has made Solaar drop the device. */
		if (notices_on(r)) {
			push(out, unpaired_notice(r->unpairing));
		}
		if (receiver_index_of(r->unpairing, &index)) {
			r->told[index].listed = false;
		}
		push(out, message(HIDPP_SHORT_REPORT_ID, RECEIVER_INDEX, SET_LONG, REG_PAIRING));
	} else {
		push(out, error(RECEIVER_INDEX, SET_LONG, REG_PAIRING,
				result == RECEIVER_FORGET_BUSY ? ERR_BUSY : ERR_RESOURCE));
	}
	r->unpairing = 0;
}

enum receiver_action receiver_action(const struct receiver *r)
{
	return r->action;
}

void receiver_acted(struct receiver *r, bool done, struct receiver_out *out)
{
	bool discovery = r->action == RECEIVER_ACT_DISCOVER ||
			 r->action == RECEIVER_ACT_STOP_DISCOVERY;
	uint8_t subid = discovery ? SET_SHORT : SET_LONG;
	uint8_t address = discovery ? REG_DISCOVERY : REG_PAIRING;

	*out = (struct receiver_out){0};
	if (r->action == RECEIVER_ACT_NONE) {
		return;
	}
	if (!done) {
		push(out, error(RECEIVER_INDEX, subid, address, ERR_RESOURCE));
		r->action = RECEIVER_ACT_NONE;
		return;
	}
	push(out, message(HIDPP_SHORT_REPORT_ID, RECEIVER_INDEX, subid, address));
	switch (r->action) {
	case RECEIVER_ACT_NONE:
		break;
	case RECEIVER_ACT_DISCOVER:
		push(out, discovery_notice(DISCOVERY_ON, 0));
		r->pairing = RECEIVER_DISCOVERING;
		break;
	case RECEIVER_ACT_PAIR:
		push(out, discovery_notice(DISCOVERY_OFF, 0));
		push(out, pairing_notice(PAIRING_OPEN, 0, 0));
		r->pairing = RECEIVER_PAIRING;
		break;
	case RECEIVER_ACT_STOP_DISCOVERY:
		push(out, discovery_notice(DISCOVERY_OFF, 0));
		r->pairing = RECEIVER_IDLE;
		break;
	case RECEIVER_ACT_STOP_PAIRING:
		push(out, pairing_notice(PAIRING_CLOSED, 0, 0));
		r->pairing = RECEIVER_IDLE;
		break;
	}
	r->action = RECEIVER_ACT_NONE;
}

void receiver_tick(struct receiver *r, uint64_t now_ms, struct receiver_out *out)
{
	*out = (struct receiver_out){0};
	if (r->pairing != RECEIVER_FOUND || r->found.number == 0 ||
	    now_ms - r->found_ms < DIAG_PAIR_WINDOW_MS) {
		return;
	}
	push(out, discovery_notice(DISCOVERY_OFF, PAIRING_ERR_TIMEOUT));
	r->pairing = RECEIVER_IDLE;
}

void receiver_found(struct receiver *r, const struct receiver_found *f, uint64_t now_ms,
		    struct receiver_out *out)
{
	struct receiver_msg m = message(HIDPP_LONG_REPORT_ID, RECEIVER_INDEX, NOTICE_FOUND, 0);
	size_t len = strnlen(f->name, RECEIVER_NAME_MAX);

	*out = (struct receiver_out){0};
	if (r->pairing != RECEIVER_DISCOVERING) {
		return;
	}
	r->found = *f;
	r->found_ms = now_ms;
	r->pairing = RECEIVER_FOUND;
	m.bytes[5] = FOUND_ADDRESS;
	m.bytes[7] = bolt_kind(f->kind);
	memcpy(&m.bytes[10], f->addr, RECEIVER_ADDR_LEN);
	m.bytes[18] = f->typed_passkey ? PASSKEY_TYPED : 0;
	push(out, m);
	m = message(HIDPP_LONG_REPORT_ID, RECEIVER_INDEX, NOTICE_FOUND, 0);
	m.bytes[5] = FOUND_NAME;
	m.bytes[6] = (uint8_t)len;
	memcpy(&m.bytes[7], f->name, len);
	push(out, m);
}

void receiver_pairing_ended(struct receiver *r, struct receiver_out *out)
{
	*out = (struct receiver_out){0};
	if (r->pairing == RECEIVER_DISCOVERING) {
		push(out, discovery_notice(DISCOVERY_OFF, PAIRING_ERR_TIMEOUT));
	} else if (r->pairing == RECEIVER_PAIRING) {
		push(out, pairing_notice(PAIRING_CLOSED, PAIRING_ERR_FAILED, 0));
	} else {
		return;
	}
	r->pairing = RECEIVER_IDLE;
}

void receiver_passkey(struct receiver *r, uint32_t passkey, struct receiver_out *out)
{
	struct receiver_msg m = message(HIDPP_LONG_REPORT_ID, RECEIVER_INDEX, NOTICE_PASSKEY, 0);

	*out = (struct receiver_out){0};
	if (r->pairing != RECEIVER_PAIRING) {
		return;
	}
	for (int i = PASSKEY_DIGITS - 1; i >= 0; i--) {
		m.bytes[4 + i] = (uint8_t)('0' + passkey % 10);
		passkey /= 10;
	}
	push(out, m);
}

void receiver_paired(struct receiver *r, uint8_t number, struct receiver_out *out)
{
	*out = (struct receiver_out){0};
	if (r->pairing != RECEIVER_PAIRING) {
		return;
	}
	push_done(out, number);
	r->pairing = RECEIVER_IDLE;
}

struct receiver_msg receiver_unanswered(uint8_t number, uint8_t feature, uint8_t function)
{
	return error(number, feature, function, ERR_RESOURCE);
}

void receiver_sent(struct receiver *r, bool reached, struct receiver_out *out)
{
	*out = (struct receiver_out){0};
	if (r->waiting.number == 0) {
		return;
	}
	if (!reached) {
		push(out, receiver_unanswered(r->waiting.number, r->waiting.data[1],
					      r->waiting.data[2]));
	}
	r->waiting = (struct receiver_forward){0};
}

bool receiver_from_device(const struct receiver *r, uint8_t number,
			  const uint8_t data[RECEIVER_DATA_LEN], struct receiver_msg *out)
{
	if (hidden(r, number)) {
		return false;
	}
	*out = (struct receiver_msg){.len = RECEIVER_LONG_LEN, .bytes = {HIDPP_LONG_REPORT_ID}};
	memcpy(&out->bytes[1], data, RECEIVER_DATA_LEN);
	out->bytes[1] = number;
	return true;
}

void receiver_sync(struct receiver *r, const struct receiver_view *v, struct receiver_out *out)
{
	bool notices = notices_on(r);

	*out = (struct receiver_out){0};
	for (uint8_t i = 0; i < RECEIVER_SLOTS; i++) {
		const struct receiver_device *d = &v->devices[i];
		bool same = r->told[i].listed == d->listed &&
			    (!d->listed || (r->told[i].online == d->online &&
					    r->told[i].kind == d->kind && r->told[i].wpid == d->wpid));

		if (same || hidden(r, receiver_number_of(i))) {
			continue;
		}
		if (notices) {
			uint8_t number = receiver_number_of(i);

			push(out, d->listed ? connection_notice(number, d)
					    : unpaired_notice(number));
		}
		tell(r, i, d);
	}
}

/* Solaar decodes a name as ASCII, and one other byte fails its whole listing. */
void receiver_copy_name(char out[RECEIVER_NAME_MAX + 1], const char *name, size_t len)
{
	for (size_t n = 0; n < RECEIVER_NAME_MAX && n < len && name[n]; n++) {
		out[n] = name[n] >= ' ' && name[n] <= '~' ? name[n] : '?';
	}
}
