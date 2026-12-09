#include "bootcount.h"

/* The upper bits mark a word this count wrote, so whatever else the word holds starts it afresh. */
#define MARK 0xb007c000u
#define MARK_MASK 0xffffff00u
#define COUNT_MASK 0x000000ffu

_Static_assert(BOOTCOUNT_LIMIT <= COUNT_MASK, "the count fits below the mark");
_Static_assert((BOOTCOUNT_CLEARED & MARK_MASK) != MARK, "a cleared word carries no mark");

struct bootcount bootcount_next(uint32_t kept)
{
	uint32_t boots = (kept & MARK_MASK) == MARK ? (kept & COUNT_MASK) + 1u : 1u;

	return (struct bootcount){
		.kept = MARK | boots,
		.give_up = boots >= BOOTCOUNT_LIMIT,
	};
}
