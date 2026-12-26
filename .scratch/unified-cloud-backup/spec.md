# Unified Sync Server backup and recovery

Status: ready-for-agent

## Problem Statement

A User can recover synced data on a clean browser while the original Sync Server remains available. They also need a copy that survives loss of the Sync Server. Logger records and files can advance independently. A cloud bucket for file bytes also depends on a separate metadata store. Password Manager's item export has its own limited scope.

## Solution

Provide one operator procedure to make, retain, and restore a verified recovery point for a single Unified Installation with local Resource storage. Start with a clean stop and a copy to a private cloud destination the operator already controls. Recover on a replacement Node and prove that supported apps can open the recovered data.

## User Stories

1. As a self-hosting User, I want a recovery point outside the Sync Server, so that a failed disk or host does not destroy my synced data.
2. As an operator, I want to know which paths and settings belong to one recovery point, so that a separate Replica root is included.
3. As a Logger User, I want to know which recovery point contains both my records and their images.
4. As a Password Manager User, I want to unlock my restored vault with the original password, so that a backup does not require exporting decrypted items.

## Implementation Decisions

- Document a cold backup using existing operator tools first. Include the Node control and key state, configuration, the exact configured Replica root, SQL and KV data, filesystem metadata, and retained Content Revisions as one set. Record the cutoff, compatible build, required paths, and file ownership and permissions. Stop every writer to the covered roots during capture. Restart the live Node after the snapshot is safe.
- Protect the backup as private data because it contains credentials and keys. Keep a prior successful recovery point when a new copy fails. Verify the copied set before replacing a retained recovery point. Use one supported restore procedure with a clean destination and the original published origins. Activate the recovered authority only after the old authority is stopped or unavailable.
- Treat browser data still pending sync as outside the server cutoff. A byte-complete copy can also contain a Logger record whose image had not reached Storage. Demonstrate the complete recovery case after Logger has reported both attachments synced. Document the limits of restoring an earlier cutoff or using Password Manager item export.
- Use a tested, compatible build to restore the captured data layout. No conversion, API, wire, or new persisted application format is needed for this procedure.

## Testing Decisions

- Extend the Unified system process workflow. Use an external Replica root, complete SQL, KV, and filesystem sync, and capture a backup. Stop the original Node and use only the backup on a clean destination. Verify sign-in, a decrypted vault read through Password Manager, a Logger image read, and KV data through the existing public interface.
- Verify that an incomplete copy cannot pass recovery verification. Show that the earlier recovery point still restores after a later deletion or failed backup. Check the recovered cutoff before reconnecting live peers that may carry newer history.

## Out of Scope

Live snapshots, an app-level backup wizard or cross-Resource transaction, built-in cloud credentials or provider integration, external content adapters, and restoration of data that never reached the server.

## Further Notes

Extends the restore outcomes in [M2](../../docs/goal.md#m2--single-node-encrypted-synchronization) and [M4](../../docs/goal.md#m4--additional-resource-and-client-support). Use the [Logger status spec](../logger-sync-status/spec.md) for the user signal before a complete image recovery test. Current restart and clean-browser restore tests reuse the original Node data. This spec requires recovery from a separately retained copy.
