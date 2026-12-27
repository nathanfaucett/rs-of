# 03: Efficient first file restore

**What to build:** Measure first signed-in restore and explicit verification. Reduce session setup work if it dominates the measured restore cost. See the [spec](../spec.md).

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

Work status: resolved

- [x] Use a large small-file corpus and the existing large-byte corpus. Record entries visited, sessions, bytes, time, and peak memory.
- [x] If setup dominates, demonstrate a reduction with bounded work in flight and per-revision validation and acknowledgments. Otherwise record the measurements and leave the transport as is.
- [x] Interrupt and retry a restore. Verify the actual bytes, the effect of partial completion, and the final completion signal. Keep the existing SDK call.

## Comments

Measured signed-in Chromium against a local debug Unified Node. The small
corpus contains 256 three-byte files. The JPEG corpus contains 20 files and
more than 100 MiB of content. Session counts and bytes cover content sockets
only, in both directions, without WebSocket headers. Setup time is the union
of token request and content socket opening intervals. It includes two
round-level token requests and can overlap transfer work. Memory is the
File System WASM linear-memory high-water mark, not total process memory.

| Baseline round | Entries | Sessions | Frame bytes | Time (s) | Setup (s) | WASM MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Small restore | 257 | 256 | 75,556 | 171.8 | 53.2 | 4.81 |
| Small verification | 257 | 256 | 256 | 87.9 | 67.7 | 4.81 |
| JPEG restore | 22 | 20 | 110,280,159 | 81.7 | 3.3 | 47.81 |
| JPEG verification | 22 | 20 | 20 | 4.0 | 3.1 | 47.81 |

Setup occupied 77–79% of the explicit verification rounds. The SDK now
shares one in-flight token exchange per content batch of up to four sessions.
Each socket keeps its authorization checks, revision validation, bounded
frames, and acknowledgments. The SDK entry point, persisted data, and wire
format stay the same.

The baseline disconnect left four verified files. The next attachment
downloaded the other 252, checked all file bytes, and reported completion.
The JPEG test also checked file digests after offline edits, merge, and reopen.
An earlier run stopped on a local-policy error during source upload. A later
run completed both tests.

| Batched round | Entries | Sessions | Frame bytes | Time (s) | Setup (s) | WASM MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Small restore | 257 | 256 | 75,556 | 43.9 | 6.1 | 4.81 |
| Small verification | 257 | 256 | 256 | 11.2 | 6.1 | 4.81 |
| Small retry | 257 | 256 | 74,386 | 45.1 | 7.8 | 4.81 |
| JPEG restore | 22 | 20 | 110,280,159 | 60.5 | 0.5 | 46.00 |
| JPEG verification | 22 | 20 | 20 | 1.2 | 0.5 | 46.00 |

Small restore and verification each used 66 token requests, down from 258.
The disconnect again left four files. Retry downloaded 252 files and
verified the four retained files. All bytes matched and the SDK reported
completion. The request counts show the reduction in setup work. Elapsed
times are single-run observations under different host load and browser
WASM builds. They do not isolate the effect of the change.

JPEG restore and verification each used seven token requests, down from
22. One optimized run lost a socket during upload. A separate run with
the rebuilt Unified Node passed restore, verification, offline merge,
and reopen. The SDK and Storage client tests, Logger type check, and
Unified Node build passed. The measurements cover local Chromium only.
