# One way to handle devices

Status: ready-for-agent

Work status: in progress

Milestones: M2 (applications) and M4 (Nodes) in the [product goal](../../docs/goal.md)

## Goal

A User or administrator adds a trusted device and decides what syncs to it. Applications and Nodes follow the same protocol, use the same words, and show the same workflow. The default is always "everything".

## Problem

Applications and the backend each have their own idea of a device:

|                     | Applications                    | Backend                                               |
| ------------------- | ------------------------------- | ----------------------------------------------------- |
| Approval is held by | Each device, in IndexedDB       | Device service, `devices` table                       |
| Others learn of it  | They do not; each pair approves | From the Device service                               |
| What syncs          | Every store the app lists       | Nothing, until each Resource is selected (Storage)    |
| Code                | `packages/sdk`, TypeScript      | Device service, server, and client; Storage Selection |

Both already identify a device by an Ed25519 public key.

## Model

- A **Device Group** is a set of devices that trust each other and sync. Each application has its own group on a User's devices. An Installation has one group of Nodes. A device in one group is not a member of another.
- A **Device** is a member of a group, identified by its public key.
- A **Sync Rule** says what a device gets. Without a rule, it gets everything, including data created later.

|                      | Application group                 | Node group                                                   |
| -------------------- | --------------------------------- | ------------------------------------------------------------ |
| Who adds and removes | Any member                        | A User with the admin permission, through the Device service |
| Everything means     | Every store the application syncs | All data, including accounts and keys                        |
| Rule                 | None; always everything           | Limit to chosen Applications, chosen Users, or both          |
| Transport            | WebRTC and the signaling server   | Iroh                                                         |

## Protocol

The group is a small SQL database that every member holds and syncs with SQL history, like any other store. SQL is the choice because Rust and TypeScript can both declare its record rules and validate incoming history before it is applied. The protocol is the schema, the validity rules, and shared test cases. Each side can implement the checks in its own language.

Sync order: connect, check that the peer's key is a trusted member, sync the group database, check the peer again, then sync the other stores under the Sync Rule. A change to the group stops exchanges that are no longer allowed.

### Records

| Table      | Contents                                  | Changes                  |
| ---------- | ----------------------------------------- | ------------------------ |
| `devices`  | ID, public key, name, Applications, Users | Name and rule can change |
| `removals` | Device ID                                 | Rows are only added      |

The first device adds itself. Empty `Applications` and `Users` mean everything.

### Validity

1. A device is trusted if it is in `devices` and not in `removals`.
2. Reject an exchange that changes a public key or deletes a removal.
3. Removal wins over any concurrent change to that device. Adding it again creates a new ID.
4. Removing a device removes only that device. The group does not record who added whom.
5. In a Node group, the Device service writes, after it checks the administrator's permission. Nodes do not accept group changes from a Node that has a Sync Rule.

Devices that hold the same records must agree on who is trusted, in any sync order.

### Pairing

Keep the invitation flow of the SDK: a one-time invitation, then the person compares the key on the inviting device and confirms. The inviting device adds the new device and gives the new device the group database. For a Node, the invitation is created and confirmed in the Management UI, through the Device service. The Sync Rule is chosen there before approval, with "everything" preselected.

### Limits to state in the UI

- A removed device keeps the data it has.
- A device that has not synced since a removal can still sync with the removed device, and can still accept changes to the group from it.
- Any member of an application group can remove the others. If that is abused, start a new group. Local data stays.

## Nodes and services

**Nodes** hold data and sync it with each other. **Services** (IdP, Management, Device, and Storage) hold no data and connect to a Node.

```text
applications --> ingress --> services --> Node A <-- sync --> Node B
                 (one address)            (data)              (data)
```

- A Node runs no IdP, signs no tokens, and has no public address. It checks the group and its Sync Rules without any service.
- Services do not know that other Nodes exist and contain no sync code.
- Services connect to one Node at a time. If it fails, the operator points them to another Node that holds everything. Because all state is in the data, sign-in continues with the same accounts and keys. Writes that had not synced are missing until the first Node returns.
- `unified-server` can still run the services and one Node in one process for development and small deployments.

### What a Node holds

| Data                                                      | Goes to                         |
| --------------------------------------------------------- | ------------------------------- |
| Devices and Sync Rules                                    | Every Node                      |
| Application data (SQL, KV, and File System Resources)     | Every Node, limited by its rule |
| Resource catalog and Resource Grants                      | Every Node, limited by its rule |
| Accounts, Clients, password hashes, refresh token records | Nodes without a rule            |
| Roles and permissions                                     | Nodes without a rule            |
| Signing keys (KV, encrypted)                              | Nodes without a rule            |

If a rule names both Applications and Users, a Resource must match both. "User" means the Resource's owner. Both Nodes check the rule before they send or apply data.

Each Node keeps only its own device key outside the synced data.

### Keys and tokens

- Signing keys are in a KV database, not a key store tied to one host.
- The IdP encrypts the keys before it writes them. Only the services deployment has the secret that decrypts them, so a Node stores and syncs keys that it cannot read. The operator must back up the secret. If it is lost, the IdP needs a new issuer key and everyone signs in again.
- Rotation creates a new issuer key and deletes the old one at once. Every token signed with the old key stops working, so everyone signs in again. `/issuer-keys/rotate` keeps the old key valid today; that overlap is removed.
- The IdP creates a key only during setup and rotation. If the key is missing, for example before the first sync completes, it reports that it is not ready.
- Refresh tokens stay tracked in the identity database, as hashes, and can be revoked one by one. A revoked or used record wins over an older one.

### Removing a Node

Removal stops sync with that Node. Nobody is signed out. The removed Node keeps the data it has. A stolen Node cannot sign tokens, because it cannot read the signing keys. It does have password hashes and any data that applications did not encrypt. The UI says this when a Node without a rule is removed. Rotate the issuer key only if the services secret may also be exposed, for example when the services and the Node ran on one host.

This replaces the [IdP security invariants](../../services/idp-service/docs/local-security.md) that keep private keys, password hashes, and Client secret hashes out of sync.

### Changing a rule

- **Wider:** the Node syncs the added data. Removing the rule adds accounts and keys, so the UI warns first.
- **Narrower:** the Node stops sync of the removed data at once. It deletes its copy only after another trusted Node confirms that it holds the same history, and for filesystems the same content. Until then it keeps the copy, and the UI shows a warning.

At least one Node must hold everything. The Node that the services use cannot be narrowed or removed.

## What is removed

- Enrollment, pairing, trusted-device, and endpoint-list variants in the Device service. It keeps one API: list, invite, confirm, rename, set rule, and remove.
- Joining an Installation as a second server. A new Node only joins the group.
- Replication code in the Storage service. It moves to the Node.
- Selection in Storage: three tables, the `/selections` API, and its UI. Nodes apply Sync Rules themselves.
- `admin_allowed` device restrictions. Remove the device or set a rule instead.
- The approvals list and pairwise approval in `packages/sdk`.

## Decisions

- Application groups and Node groups stay separate. Applications reach an Installation by signing in, not by pairing.
- Trust belongs to the group, not the pair.
- Two transports stay. The protocol does not depend on either.
- Data and services are separate. Nodes sync data. Services are deployed once, behind one public address.
- The Device service stays separate and owns the Node group and its Sync Rules.
- Signing keys are data, in KV, encrypted with a secret that only the services have. Removing a Node does not sign anyone out.
- Rotating the issuer key deletes the old key at once.
- Refresh tokens are tracked in the database and can be revoked one by one.
- Removing a device affects only that device.
- Rules use Applications and Users, not single Resources.
- No migration. Development data and pairings are reset.

## Out of scope

Pairing an application with a Node, one pairing for several applications, limiting which stores an application device gets, erasing data remotely, relays, and changes to filesystem Residency. A Passthrough copy does not count as holding the content when another Node is narrowed.

## Work

1. [Define and test the group protocol](issues/01-group-protocol.md)
2. [Use one group for each application](issues/02-application-groups.md), after 01
3. [Run a Node that only holds and syncs data](issues/03-data-node.md), after 01
4. [Let the Device service own the Node group](issues/04-device-service.md), after 01 and 03
5. [Replace Selection with Sync Rules](issues/05-sync-rules.md), after 04
6. [Keep signing keys in KV](issues/06-signing-keys.md), can start now
7. [Connect services to a Node](issues/07-services-use-a-node.md), after 03
8. [Sync accounts and keys](issues/08-sync-service-data.md), after 05, 06, and 07
9. [Delete data when a Node is narrowed](issues/09-narrow-a-node.md), after 05

01 and 02 serve M2 and do not wait for the backend work.

## Evidence

- IdP, Management, and Device can use a remote SQL database today.
- Storage opens Resource files in its own process and runs the native replication. This is the largest change.
- SQL and KV have remote query interfaces, but these do not carry history exchange. The File System has no remote interface outside Storage.

The findings above describe the starting point. See the individual tickets for implementation and validation evidence.
