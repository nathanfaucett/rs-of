# 07: Grouping control into the history results header

**What to build:** the grouping choice reads as a view filter, not a page section. It moves from its own full-width card into the results header as a labeled select beside a result count, and an active temporary override is clearly marked with a way to restore the Log's saved default.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent
**Work status:** resolved

- [x] The grouping select renders in the history results header beside a result count, not in a separate card.
- [x] The select shows the Log's saved default with a marker, as today.
- [x] Choosing a different grouping applies the override immediately, as today, and the selection survives navigation inside the Log's history until the user restores it.
- [x] While an override is active, the header shows a marker and a restore action that returns the Log's default grouping.
- [x] Reloading the Log shows the Log's saved default grouping, not the last override.
- [x] The control keeps its accessible name and keyboard operation.
- [x] The marker and result count do not crowd the header on a 390 px-wide viewport.
