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

The Device service drives `data_node::NodeGroup` in the process that also runs its Node. Every change is a commit to `group.redb` on that Node. Other Nodes get it through the group exchange that 03 added. `unified-server` keeps the Node in its data directory. A standalone `device-server` keeps one in `<data_dir>/node`.

The API is `GET` and `POST /devices`, `POST /devices/{id}/confirm`, `PATCH` and `DELETE /devices/{id}`, and `PUT /devices/{id}/rule`. Deleting an open invitation cancels it or rejects the Node that waits on it. Each operation has its own Installation permission: read, enroll (invite and confirm), rename, set rule and revoke. Storage reads the list with the service scope `management.device.list` and does not see invitations.

A new Node runs `data-node join DIRECTORY INVITATION NAME`. It prints its public key and waits. The administrator compares the key in Management and confirms it. The Node becomes a member only if it saved the group. Otherwise the inviting Node removes it again.

Native replication in Unified follows the group. Selection stays in Storage for 05 but no longer decides what a Node gets. A commit to the control database does not fence replication, because only the group decides access.

