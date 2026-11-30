#include "test.h"
#include "survey.h"

static struct survey s;

static uint8_t run(uint64_t *now, int *pieces)
{
	int8_t dbm[SURVEY_PIECE_MAX];
	uint8_t done = 0;
	uint64_t give_up = *now + 60000;

	*pieces = 0;
	while (!done && *now < give_up) {
		struct survey_step st = survey_next(&s, *now);

		if (st.kind == SURVEY_READ) {
			for (int i = 0; i < st.count; i++) {
				dbm[i] = (int8_t)(-(st.first + i) - s.round);
			}
			(*pieces)++;
			done = survey_read(&s, dbm, *now);
		}
		*now += 1;
	}
	return done;
}

static void test_idle_until_started(void)
{
	s = (struct survey){0};
	CHECK(!survey_running(&s));
	CHECK_EQ(survey_next(&s, 0).kind, SURVEY_IDLE);
}

static void test_each_round_reads_every_channel_once_in_pieces_of_at_most_20(void)
{
	struct survey_step st;
	int read[CHAN_COUNT] = {0};
	int8_t dbm[SURVEY_PIECE_MAX] = {0};

	s = (struct survey){0};
	survey_start(&s, SURVEY_FOR_NOISE);
	CHECK(survey_running(&s));
	for (int piece = 0; piece < 4; piece++) {
		st = survey_next(&s, 0);
		CHECK_EQ(st.kind, SURVEY_READ);
		CHECK(st.count > 0 && st.count <= SURVEY_PIECE_MAX);
		for (int i = 0; i < st.count && st.first + i < CHAN_COUNT; i++) {
			read[st.first + i]++;
		}
		CHECK_EQ(survey_read(&s, dbm, 0), 0);
	}
	for (int i = 0; i < CHAN_COUNT; i++) {
		CHECK_EQ(read[i], 1);
	}
	CHECK_EQ(s.round, 1);
}

static void test_rounds_start_40_ms_apart(void)
{
	int8_t dbm[SURVEY_PIECE_MAX] = {0};

	s = (struct survey){0};
	survey_start(&s, SURVEY_FOR_NOISE);
	for (int piece = 0; piece < 4; piece++) {
		survey_read(&s, dbm, 100 + piece);
	}
	CHECK_EQ(survey_next(&s, 139).kind, SURVEY_WAIT);
	CHECK_EQ(survey_next(&s, 140).kind, SURVEY_READ);
	CHECK_EQ(survey_next(&s, 140).first, 0);
}

static void test_a_round_slower_than_40_ms_is_followed_at_once(void)
{
	int8_t dbm[SURVEY_PIECE_MAX] = {0};

	s = (struct survey){0};
	survey_start(&s, SURVEY_FOR_NOISE);
	for (int piece = 0; piece < 4; piece++) {
		survey_read(&s, dbm, 100 + 20 * piece);
	}
	CHECK_EQ(survey_next(&s, 160).kind, SURVEY_READ);
}

static void test_32_rounds_fill_every_reading_then_hand_back_the_callers(void)
{
	uint64_t now = 0;
	int pieces;

	s = (struct survey){0};
	survey_start(&s, SURVEY_FOR_NOISE);
	CHECK_EQ(run(&now, &pieces), SURVEY_FOR_NOISE);
	CHECK_EQ(pieces, 4 * CHAN_SAMPLES);
	CHECK(!survey_running(&s));
	CHECK_EQ(survey_next(&s, now).kind, SURVEY_IDLE);
	for (int ch = 0; ch < CHAN_COUNT; ch++) {
		for (int r = 0; r < CHAN_SAMPLES; r++) {
			CHECK_EQ(s.result.dbm[ch][r], -ch - r);
		}
	}
}

static void test_a_caller_joining_a_running_survey_shares_its_end(void)
{
	int8_t dbm[SURVEY_PIECE_MAX] = {0};
	uint64_t now = 0;
	int pieces;

	s = (struct survey){0};
	survey_start(&s, SURVEY_FOR_LOOP);
	survey_read(&s, dbm, 0);
	survey_start(&s, SURVEY_FOR_NOISE);
	CHECK_EQ(survey_next(&s, 0).first, SURVEY_PIECE_MAX);
	CHECK_EQ(run(&now, &pieces), SURVEY_FOR_LOOP | SURVEY_FOR_NOISE);
	CHECK_EQ(pieces, 4 * CHAN_SAMPLES - 1);
}

static void test_a_failed_piece_ends_the_survey_for_every_caller(void)
{
	s = (struct survey){0};
	survey_start(&s, SURVEY_FOR_LOOP);
	survey_start(&s, SURVEY_FOR_NOISE);
	CHECK_EQ(survey_fail(&s), SURVEY_FOR_LOOP | SURVEY_FOR_NOISE);
	CHECK(!survey_running(&s));
}

static void test_a_survey_after_one_ended_starts_from_the_first_round(void)
{
	int8_t dbm[SURVEY_PIECE_MAX] = {0};
	struct survey_step st;

	s = (struct survey){0};
	survey_start(&s, SURVEY_FOR_NOISE);
	for (int piece = 0; piece < 5; piece++) {
		survey_read(&s, dbm, 0);
	}
	survey_fail(&s);
	survey_start(&s, SURVEY_FOR_NOISE);
	st = survey_next(&s, 1);
	CHECK_EQ(st.kind, SURVEY_READ);
	CHECK_EQ(st.first, 0);
	CHECK_EQ(s.round, 0);
}

int main(void)
{
	RUN(test_idle_until_started);
	RUN(test_each_round_reads_every_channel_once_in_pieces_of_at_most_20);
	RUN(test_rounds_start_40_ms_apart);
	RUN(test_a_round_slower_than_40_ms_is_followed_at_once);
	RUN(test_32_rounds_fill_every_reading_then_hand_back_the_callers);
	RUN(test_a_caller_joining_a_running_survey_shares_its_end);
	RUN(test_a_failed_piece_ends_the_survey_for_every_caller);
	RUN(test_a_survey_after_one_ended_starts_from_the_first_round);
	return TEST_EXIT();
}
