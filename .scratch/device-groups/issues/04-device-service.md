# 04: Let the Device service own the Node group

Status: ready-for-agent

Work status: open

Blocked by: 01 and 03

Spec: [One way to handle devices](../spec.md)

## What to build

An administrator invites, confirms, names, and removes Nodes in the Management UI. The Device service does this through one small API.

## Acceptance checks

- [ ] The Device service writes the group database on the Node it uses. Other Nodes learn of the change by sync.
- [ ] Every write needs the admin permission. Reads needed by the UI need a read permission.
- [ ] The API covers list, invite, confirm, rename, set rule, and remove. The other enrollment, pairing, and endpoint routes and `adminAllowed` are deleted.
- [ ] The pairing workflow and words match the applications.
- [ ] Joining an Installation as a second server is deleted from Setup. A new Node joins with an invitation.
- [ ] Removing a Node stops its live sync. The Node that the services use cannot be removed.

## Scope and evidence

Update the Device glossary, OpenAPI, generated clients, and the context map in the same change.

## Comments
