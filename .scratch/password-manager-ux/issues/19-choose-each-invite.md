# 19: Choose which shared vault to accept

Status: ready-for-agent

Work status: resolved

Blocked by: None

Spec: [Make Password Manager safe and fast for daily use](../spec.md)

## What to build

A recipient sees who sent each invite and accepts one without joining the others.

## Acceptance checks

- [x] Each invite shows the owner's sharing ID, the access level, and the next step.
- [x] Each invite has its own Accept action. It submits a key, claims a grant, and opens a vault for that invite only.
- [x] The app explains the wait for the owner after the first acceptance.
- [x] A failure on one invite does not affect the others.
- [x] A real-Node test uses two waiting invites and accepts one.

## Scope and evidence

The current action processes every invite. The grant already has the owner's subject. It does not have the vault name.

## Comments

- Each invite row shows the owner's sharing ID, access, next step, and its own action: **Accept**, **Check again**, then **Open vault**. Invites from the same owner also show an invite ID, because the grant has no vault name.
- Unit tests cover one of two invites, an isolated failure, a withdrawn invite, and a key that the account cannot open.
- `test:share` uses a real Node and two waiting invites. It fails one, accepts and opens the other with the keyboard for the first step, and checks that the first grant stays pending with no key. It also checks phone and desktop widths in light and dark mode.
- `test:share` is intermittent in a later step, "merge the two Users' offline writes": 4 of 6 items reach Storage, with "Another SQL sync changed the publication journal". It failed in 2 of 3 runs here and in 1 of 2 runs of the integration branch (`00b2c0011`) without this change. All invite steps passed in every run.
