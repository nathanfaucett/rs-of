# 16. Sign in from desktop

Status: ready-for-agent

Blocked by: [10](10-desktop-local-vault.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A desktop User signs in to a Sync Server through the system browser and can sign out.

## Acceptance checks

- [ ] Sign-in uses Authorization Code with PKCE. The webview never shows the password form.
- [ ] The IdP accepts the native redirect. Another local app cannot redeem the code without the verifier.
- [ ] Tokens are in the OS credential store and never reach the webview.
- [ ] Cancel, timeout, wrong server, and retry return the User to local work.
- [ ] Sign-out removes tokens and keeps local vaults.
- [ ] The flow passes against a fresh Unified Node.

## Scope and non-goals

Reuse the generated clients. Non-goal: vault sync.

## Current evidence

IdP acceptance of a native redirect was not checked. Check it first.
