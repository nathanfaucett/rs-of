# 04. Use the project's signaling server by default

Status: ready-for-agent

Work status: resolved

Blocked by: None

Spec: [Apps that sync without a server to run](../spec.md)

## Outcome

A User pairs two devices by scanning a code or opening a link. They never see a server URL unless they want to use their own.

## Scope

- Set `wss://of.nathanfaucett.com/signaling` as the default signaling URL in the published web and extension builds. Keep it in one build setting, not in each app's source. Use this order: URL saved by the User, configured Node, project default.
- Pair with the default immediately. Move the URL and credential fields under advanced settings and add **Use default server**.
- Document the default, how to override it, and what its operator can see.

Non-goal: changing the signaling server. It only lets peers meet in a Room and exchange messages. It does not identify, limit, or judge clients; the peers and each use case decide trust.

Forks and other SDK apps can set their own default. Self-hosting and the Unified Node endpoint stay supported.

## Acceptance

- [x] On a clean profile, the published build pairs with no URL, account, or credentials.
- [x] A saved custom URL overrides the default, survives reload, and can be reset.
- [x] An invitation from a device using a custom server works on a device using the default.
- [x] When the server is down, connected devices stay connected, new connections retry, and local editing works.
- [x] CI uses a local signaling server, not the public one.

## Current evidence

- The server is live. On 2026-12-30, two test clients joined one Room and saw each other without credentials. Its configured limits were not checked.
- Published builds name no server, so device settings ask the User for one.
- The server keeps no data and does not carry application data. It can see Room IDs, addresses, timing, and setup messages.
- [`signaling-server`](../../../services/signaling-server/README.md) supports one instance only.

## Comments

Device suites use a local signaling server for the default, the saved custom server, and the invitation override.
