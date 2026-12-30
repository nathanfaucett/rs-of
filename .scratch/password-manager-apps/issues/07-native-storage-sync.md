# 07. Sync a native client through Storage

Status: ready-for-agent

Blocked by: [04](04-cross-platform-sql-staging.md), [05](05-desktop-app-and-native-store.md), [SQL sync 05](../../sql-sync/issues/05-unified-delta-staging-migrations-and-publication.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

Let a desktop User sign in to a Sync Server and sync the same vaults as the web app.

## Acceptance checks

- [ ] Sign-in opens the system browser and returns to the app with Authorization Code and PKCE. The webview never shows the IdP password form.
- [ ] The return uses a method that the IdP validates and that another local app cannot redeem without the PKCE verifier.
- [ ] Tokens are in the OS credential store. They are not in the webview or a plaintext file.
- [ ] The native client uses the existing Storage WebSocket contract and the `ofdb-sql` exchange. It does not register as an Installation Device.
- [ ] The app syncs on a local commit, start, resume, and network return. Retry limits match the SDK.
- [ ] Desktop and web edit the same vault offline and converge after reconnect against a fresh Unified Node.
- [ ] Sign-out stops sync, removes tokens, and keeps local vaults.
- [ ] Denied access and capacity errors show in sync status. They do not retry without limit.

## Scope and non-goals

Owns the native Storage client and sign-in. Reuse generated Rust clients. If no Storage sync client exists in Rust, put it in a reusable crate, not in the app. Non-goal: native Device replication.

## Current evidence

The Storage attachment and OIDC flow exist only in `@ofsdk/sdk` and `packages/oidc-client`. IdP acceptance of a native redirect was not verified for this ticket. Check it first.
