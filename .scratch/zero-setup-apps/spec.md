# Apps that sync without a server to run

Status: ready-for-agent

Work status: in progress

Milestones: [M3](../../docs/goal.md#m3--two-device-offline-use-and-administration) and [M4](../../docs/goal.md#m4--additional-resource-and-client-support)

## Goal

SQL, KV, and File System should be all a developer needs to build an offline-first app. A User should open an app, pair a second device, and sync. Neither should have to run a server or enter a server address.

Password Manager and Logger are the test: if they need infrastructure or their own sync plumbing, the SDK is not done.

## Problem

### 1. Apps on one domain share state

Management, Password Manager, and Logger publish to one GitHub Pages origin. Browser storage belongs to the origin, not the path. Database names do not collide today, but these do:

- **Device settings.** Both apps use one `ofsdk-peer-store` record for the Room and signaling URL. Joining a Room in Logger replaces Password Manager's Room. When Password Manager next loads those settings, it finds a Room that does not match its binding and silently stops device sync (`syncDirectSettings`).
- **Device approvals.** Approving a device in one app approves its key in the other.
- **Application identity.** The SDK's default Application URI is the origin. Without an override, both apps ask the same Node for the same Application and therefore the same Resource namespace.

Names also follow no rule: `password-manager`, `password-manager-vault-<id>`, `password-manager-devices`, `logger`, `logger-attachments`, `ofsdk-peer-store`.

### 2. Apps keep too many databases

| App              | User data                                      | Hand-written IndexedDB for small settings             |
| ---------------- | ---------------------------------------------- | ----------------------------------------------------- |
| Password Manager | One SQL database per vault, one per identity   | Four databases, plus vault bindings in `localStorage` |
| Logger           | One SQL database and File System per workspace | Two databases                                         |

Each settings database repeats the same open, read, and commit code. Neither app uses `@ofsdk/kv`, which exists for this.

### 3. Device sync needs a server and app plumbing

Devices find each other through the [signaling server](../../services/signaling-server/README.md), then connect browser to browser over WebRTC. That design stays. Three things make it hard to use:

- **No default server.** The published builds name no signaling server, so the User must run one and enter its URL.
- **No help crossing networks.** The SDK creates its WebRTC connection with no STUN server. Only loopback is tested, and devices on different networks are not expected to connect.
- **App code.** Each app coordinates Rooms, approvals, transports, retries, and status. The two coordinators total about 1,900 lines, including sign-in and sharing code. Logger also adds cross-tab locking.

## Solution

1. Each app declares one ID. The SDK derives every local name and the Application URI from it.
2. Each app keeps small local settings in one KV database.
3. Device sync keeps WebRTC and the signaling server. The SDK ships working defaults: the project's signaling server, `wss://of.nathanfaucett.com/signaling`, and public STUN servers.
4. The SDK owns device sync. An app passes its stores, validation, and consent text.

### Names

Use `<app-id>.<purpose>[.<key>]`. An app ID contains only lowercase letters, digits, and hyphens, so the first `.` always ends it.

| Data                | Password Manager                      | Logger                    |
| ------------------- | ------------------------------------- | ------------------------- |
| SQL                 | `password-manager.vault[.<vault id>]` | `logger.records[.<hash>]` |
| SQL, identity       | `password-manager.identity.<hash>`    | none                      |
| File System         | none                                  | `logger.images[.<hash>]`  |
| KV, local settings  | `password-manager.local`              | `logger.local`            |
| SDK device identity | `password-manager.peer`               | `logger.peer`             |

SQL, KV, and File System keep their own physical prefixes (`ofdb:`, `offs:`). Web Locks, broadcast channels, and `localStorage` keys use the same app ID.

## Decisions

- **Keep one SQL database per vault.** A vault is the unit that is synced and shared. Merging vaults would share all of them with every member. The reduction comes from the settings databases.
- **Pair devices per app.** Approving a device for a log must not approve it for passwords. The cost is one pairing per app.
- **Breaking changes are fine.** The maintainer confirmed there is no data to keep. Do not add migration code.
- **WebRTC and `signaling-server` only.** Browser device sync does not use Iroh.
- **Defaults, not requirements.** Anyone can use their own signaling or STUN server.
- **Storage sync stays optional.** A Node adds accounts, sharing, and sync when devices are not online together. Device sync must work without one.
- This replaces the [shared app experience](../shared-app-experience/spec.md) decision not to share a sync coordinator.

## What "no server to run" means here

Browsers need a meeting point before they can connect directly. The project already runs a signaling server at `wss://of.nathanfaucett.com/signaling`. It stores nothing, and app data does not pass through it. App developers and Users run nothing.

| Service   | Purpose                           | Default                                |
| --------- | --------------------------------- | -------------------------------------- |
| Signaling | Lets two devices find each other  | `wss://of.nathanfaucett.com/signaling` |
| STUN      | Tells a device its public address | Public servers                         |

There is no TURN relay, so devices on some restrictive networks will not connect. The app must say so clearly.

## Out of scope

TURN servers and any other traffic relay, delivery while the other device is offline, automatic approval between a User's devices, native Device replication, and changes to vault encryption or history formats.

## Work

1. [Give every app its own names](issues/01-app-scoped-names.md)
2. [Keep local settings in one KV database](issues/02-one-local-settings-store.md), after 01
3. [Connect devices across networks](issues/03-connect-across-networks.md), can start now
4. [Use the project's signaling server by default](issues/04-use-default-signaling-server.md), can start now
5. [Move device sync into the SDK](issues/05-sdk-owned-device-sync.md), after 02
6. [Check the published apps end to end](issues/06-published-apps-acceptance.md), after 03, 04, and 05

## Evidence

Findings come from reading source. On 2026-12-30, two test clients joined one Room on the project's signaling server and saw each other, with no credentials. The collisions and the network limits were not reproduced in a browser.
