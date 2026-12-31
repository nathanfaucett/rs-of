# 02 — Make setup and navigation reproducible

Status: ready-for-agent
Work status: resolved

**Blocked by** 01

**What to build** — A new reader can run the reference workflow and find the correct subsystem guide.

Follow the [M1 specification](../spec.md) for scope, exclusions and verification. Keep product behavior unchanged.

## Current evidence and limits

The root counts two apps, breaks a Docker command and starts both compositions in one example. Unified links to a missing heading. Recheck against the implementation checkout.

## Acceptance checks

- [x] Shorten the root and subsystem indexes. Cover configuration and system test guides. Link the persistence guide. Move detailed deployment instructions to the owning guide and repair inbound links.
- [x] Follow installation, preparation, startup, offline vault creation, linking and clean-profile restore in order. Check app names and URLs against workspace scripts and Pages manifests.
- [x] Run the repaired container example and each composition separately with documented prerequisites. Verify liveness, readiness and cleanup. Check all relative links and anchors.
- [x] Complete the specification’s example and API checks for this scope. Record results and remaining limits.

## Comments

- Shortened the root and subsystem indexes. Moved deployment instructions to `docs/deployment.md`, PostgreSQL wire detail to `db/postgres-wire.md`, and File System behavior to `fs/behavior.md`.
- `node scripts/check-docs.mjs --no-examples` passed: README coverage, links, anchors, and documented command names. It found one stale anchor, now fixed.
- Ran both Unified examples verbatim on Linux x86-64 with Docker. They failed first: the image has no built-in configuration, and `/setup/node` returns 503 during startup. The guide now mounts the sample configuration and retries. Both then passed and were cleaned up. The local `unified-server:main` image was used, not a fresh registry pull.
- The separate composition needs a provisioned Installation and its secrets. Only its required-variable interpolation was observed. Startup, liveness, and readiness stay open.
- Ran `just unified --data-dir .tmp/local-node` and `pnpm apps:dev`. Unified `/setup/node`, Management, Password Manager, Logger, and Pages returned 200 on their Portless URLs. The manual browser steps were not repeated by hand; the Password Manager sync suite covers linking and restore.
- On resume, the frozen install and repository link and anchor checks passed. The first frontend preparation failed with `wasm-pack` error `ETXTBSY`. The version command succeeded after the failure. An earlier retry completed frontend preparation. The [clean clone replay](05-verification.md#verification) also passed preparation and all three Password Manager sync cases. The manual browser replay remains open.
- Retried separate Compose startup in an isolated project. Compose stopped before it created containers or volumes because the required credentials were absent. It still needs matching provisioned volumes and credentials to verify readiness.
- The install steps now run `pnpm rebuild wasm-pack` before frontend preparation, as CI does. This replaces the retry workaround.

### Final results

- Started the separate composition with the published images built from `d6d6c08a`. The Device service did not start, because `config/separate/device.yaml` had no `expected_issuer`. With that field, all seven services ran, discovery returned the expected issuer, the four HTTP services reported a healthy database, and protected routes returned 401. The check used placeholder credentials.
- The composition does not provision an Installation, so its signed-in readiness was not checked in containers. The six independent-process scenarios in `tests/system_create.rs` provision separate services and pass. They were stale and now match the current permission rule for Users.
- The published images are public. A stale registry login causes `denied`; the guide now says so.
- Browser tests cover vault creation, linking, and clean-profile restore. Nobody repeated these steps by hand.
