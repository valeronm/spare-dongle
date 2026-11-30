#include "survey.h"

/* Spreads the rounds over time, so Wi-Fi that sends in bursts shows in some of them. */
#define ROUND_PERIOD_MS 40

static uint8_t piece_count(const struct survey *s)
{
	uint8_t left = CHAN_COUNT - s->next;

	return left < SURVEY_PIECE_MAX ? left : SURVEY_PIECE_MAX;
}

bool survey_running(const struct survey *s)
{
	return s->callers != 0;
}

void survey_start(struct survey *s, enum survey_caller caller)
{
	if (s->callers == 0) {
		s->round = 0;
		s->next = 0;
	}
	s->callers |= caller;
}

struct survey_step survey_next(const struct survey *s, uint64_t now_ms)
{
	if (s->callers == 0) {
		return (struct survey_step){.kind = SURVEY_IDLE};
	}
	if (s->next == 0 && s->round > 0 && now_ms - s->round_started_ms < ROUND_PERIOD_MS) {
		return (struct survey_step){.kind = SURVEY_WAIT};
	}
	return (struct survey_step){.kind = SURVEY_READ, .first = s->next, .count = piece_count(s)};
}

uint8_t survey_read(struct survey *s, const int8_t *dbm, uint64_t now_ms)
{
	uint8_t count = piece_count(s);
	uint8_t callers;

	if (s->next == 0) {
		s->round_started_ms = now_ms;
	}
	for (uint8_t i = 0; i < count; i++) {
		s->result.dbm[s->next + i][s->round] = dbm[i];
	}
	s->next += count;
	if (s->next < CHAN_COUNT) {
		return 0;
	}
	s->next = 0;
	if (++s->round < CHAN_SAMPLES) {
		return 0;
	}
	callers = s->callers;
	s->callers = 0;
	return callers;
}

uint8_t survey_fail(struct survey *s)
{
	uint8_t callers = s->callers;

	s->callers = 0;
	return callers;
}
