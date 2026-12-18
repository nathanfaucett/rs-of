Status: needs-triage
Work status: resolved — implemented on branch `better-sync-ux`

# 02 Compose examples for the runtime images

## User outcome

A person runs the images in Docker the way they run in production, in both
deployment shapes, and can watch the applications report a signaling server that
stops.

## Implementation

- `docker-compose.separate.yml`: the independent services. The IdP and
  Management share one redb file and the Device service shares another, so two
  ofdb SQL servers built from `Dockerfile.server` serve them. The four
  configurations in `docker/separate/` reach each other by compose service name
  and advertise loopback origins. The standalone signaling server is a separate
  service, so `docker compose stop signal` shows the failure.
- `docker-compose.unified.yml`: one unified Node. No separate signaling service:
  the Node serves `/v1/ws` on its own origin, which `first_run.rs::serve`
  merges into its listener.
- Both compositions run plain HTTP on the host ports. Deployments put their own
  TLS proxy in front, so no image terminates TLS.
- `README.md` documents both compositions, the host ports, and the signaling
  stop test.

## Scope and non-goals

- Scope: compose wiring, the four example service configurations, and the
  container image documentation.
- Non-goals: TLS termination, the owner setup ceremony, and any published image
  change. The browser applications are not in these images.

## Acceptance checks

- `docker compose -f docker-compose.separate.yml config`
- `docker compose -f docker-compose.unified.yml config`

## Dependencies

- Docker with Compose v2 and a Chromium browser for the applications.

## Current evidence or qualification limits

- Both files pass `docker compose config`. The images were not pulled or started
  in this environment; the ports and the shared SQL wiring follow the
  configurations in `config/container/` and `db/design.md`.
