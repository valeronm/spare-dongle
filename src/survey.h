#ifndef SURVEY_H
#define SURVEY_H

#include <stdbool.h>
#include <stdint.h>
#include "chanpick.h"

#define SURVEY_PIECE_MAX 20

enum survey_caller {
	SURVEY_FOR_NOISE = 1u << 0,
	SURVEY_FOR_LOOP = 1u << 1,
};

enum survey_step_kind { SURVEY_IDLE, SURVEY_WAIT, SURVEY_READ };

struct survey_step {
	enum survey_step_kind kind;
	/* SURVEY_READ: channel indexes first .. first + count - 1, counted from CHAN_FIRST. */
	uint8_t first;
	uint8_t count;
};

struct survey {
	struct chan_survey result;
	/* The survey_caller bits waiting; none while no survey runs. */
	uint8_t callers;
	uint8_t round;
	uint8_t next;
	uint64_t round_started_ms;
};

bool survey_running(const struct survey *s);
/* Starts a survey, or joins the one running. */
void survey_start(struct survey *s, enum survey_caller caller);
struct survey_step survey_next(const struct survey *s, uint64_t now_ms);
/* Stores the readings of the step survey_next gave last. Returns the callers once the last round is
 * read, with s->result complete, and 0 before. */
uint8_t survey_read(struct survey *s, const int8_t *dbm, uint64_t now_ms);
/* Ends the survey and returns its callers. */
uint8_t survey_fail(struct survey *s);

#endif
