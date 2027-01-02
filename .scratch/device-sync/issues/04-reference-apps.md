# 04: Keep Logger and Password Manager sync independent

Status: ready-for-agent

Work status: blocked

Blocked by: [01 Run both sync paths on the same local stores](01-independent-lifecycles.md) and [02 Keep reachable devices syncing and report failures per peer](02-peer-recovery.md)

Spec: [Independent Device Sync and Server Sync](../spec.md)

## What to build

Bind a Room to an explicitly selected local workspace or vault. Give Logger independent Storage and Device Sync lifecycles. Preserve Password Manager linking and encrypted exchange. Update shared settings, app guides and tests. Do not add account requirements to pairing.

## Acceptance checks

- [ ] In Logger, pair before and after sign-in. Explain which records and images can reach peers and Storage before allowing a new data route. Require consent before linking previously local data. No silent merge on account change.
- [ ] Switch accounts and return with two tabs open. The original Room never follows the new workspace. Verify record and image isolation. Sign-out stops Storage while authorized direct sync continues. Leaving a Room leaves Storage active.
- [ ] In Password Manager, exchange encrypted changes while locked and while Storage is unavailable. An unlinked vault stays off Storage. Linking, restore and existing shared vault permissions still work.
- [ ] Show each path separately and preserve failures in the summary. Explain group-wide approval, local labels and removal after propagation. A Room code alone grants no membership.
- [ ] Replace mutually exclusive tests and guidance. Remove unused unpaired lifecycle code after migrating callers. Run both apps’ browser suites and shared UI checks.

## Current evidence and limits

Logger blocks sign-in while paired. Its tests expect a Room to stop Storage. Password Manager describes manual approval as local even though group membership propagates.

## Comments
