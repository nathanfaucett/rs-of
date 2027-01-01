# 19: Choose which shared vault to accept

Status: ready-for-agent

Work status: open

Blocked by: None

Spec: [Make Password Manager safe and fast for daily use](../spec.md)

## What to build

A recipient sees who sent each invite and accepts one without joining the others.

## Acceptance checks

- [ ] Each invite shows the owner's sharing ID, the access level, and the next step.
- [ ] Each invite has its own Accept action. It submits a key, claims a grant, and opens a vault for that invite only.
- [ ] The app explains the wait for the owner after the first acceptance.
- [ ] A failure on one invite does not affect the others.
- [ ] A real-Node test uses two waiting invites and accepts one.

## Scope and evidence

The current action processes every invite. The grant already has the owner's subject. It does not have the vault name.

## Comments
