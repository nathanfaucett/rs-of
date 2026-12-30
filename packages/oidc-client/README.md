# Aicacia OIDC Client

This package provides a lightweight OpenID Connect client with
support for dynamic client registration and both popup/redirect
sign‑in flows.

Use the built workspace package from this checkout.

## Basic usage

Build with `pnpm --filter @ofsdk/oidc-client build` from the repository root. Use a disposable Client with a registered callback URL. Call `signin()` from a user action. Run the callback code on the redirect route. After sign-in, a verified User has a subject. Clear this Client’s local state with `clearStoredTokenResponse()` when you finish the test.

```ts
import { OidcClient } from "@ofsdk/oidc-client";

const client = new OidcClient({
  clientConfig: {
    authority: "https://provider.example.com",
    redirectUri: "https://app.example.com/callback",
    registration: { redirectUris: ["https://app.example.com/callback"] },
    // optional: clientId may be omitted if the provider supports
    // dynamic registration
    clientId: "myclient",
  },
});

client.on("registered", (registration) => {
  console.log("dynamic registration client id", registration.client_id);
});

export function signIn() {
  return client.signin();
}

export async function completeSignIn() {
  const tokenResponse = await client.handleSigninCallback();
  return tokenResponse ? client.getVerifiedIdentity() : null;
}
```

## Project-owned IdP APIs

Set `projectOwned: true` in `OidcClient` options when `clientConfig.authority` is the complete project IdP API base (including its configured prefix). Discovery, userinfo, and token acquisition/refresh then use the generated IdP SDK. Discovered credential recipients must match the generated operation on that owner base; redirects are refused. The supplied fetch implementation and configured request timeout still apply.

Without a configured or previously issued `clientId`, authorization goes directly to the UI with `application_id=registration.application.uri` and registration metadata without `client_id`. There is no unauthenticated registration POST: the UI registers on Accept with the permitted User's authentication, then uses the returned ID for consent/code issuance. The callback must include `client_id` and `iss` alongside `code` and PKCE-bound `state`. Destination, state, issuer, and any known Client ID are validated before exchange. After exchange, the obtained access token authenticates the generated `getClient({ clientId })` request to the configured owner's `GET /oauth2/client/{client_id}` endpoint (redirects refused). Both the returned `clientId` and server-owned `application.uri` must match the selected Client ID and configured Application URI before either the issued ID or tokens are persisted. Fixed-ID callbacks and regular refreshes use the same validation; verified identity establishment rechecks metadata for reload and Storage access. Metadata failures reject the operation, and a confirmed mismatch retires SDK authentication rather than labeling another Application with the configured URI. The issued ID is persisted only after successful exchange and metadata validation in the immutable configuration namespace and exposed as `registeredClientId: string | undefined`; refresh and subsequent authorization reuse it. Local sign-out removes credentials and pending transactions but retains this non-secret registration identity. Fixed-ID callbacks may omit `client_id`/`iss`, but supplied values must match. External-provider dynamic registration is unchanged.

The management app opts into `projectOwnedPasswordLogin` only for its fixed public login Client established by onboarding. The IdP does not publish authorization-code consent metadata for that Client. For renewal, the SDK uses the generated token operation and identifies the Client with a Basic header with an empty password. The IdP checks that ID against the signed refresh grant, and the SDK requires the expected issuer in the response. This option does not change callback or verified identity checks.

Both project applications select this mode. The default external-provider mode retains arbitrary OIDC endpoint layouts and native-protocol support; it is not a fallback for failed project-owned operations.

## Session storage

The default `storage: 'local'` persists tokens and state-bound PKCE transactions in browser localStorage, preserving full-page redirect and reload continuity. Namespaces bind authority service base, OAuth Client identity/configuration, redirect URI, and registration metadata (including Application). Legacy authority-only keys are ignored, not read or migrated; sign in again. Old plaintext entries can be removed manually through browser site-data controls.

`storage: 'memory'` writes no credentials or PKCE verifiers to browser storage and does not purge other clients' credentials. Reloading or constructing another client loses the session; it cannot continue a full-page redirect. `clearStoredTokenResponse()` clears only this client's credentials and pending transactions. Browser-persisted credentials are exposed to same-origin JavaScript/XSS, extensions, and local inspection; they are not an encrypted vault.

Sign-out clears local state before provider discovery/logout. Provider failure can still reject but cannot restore the local session. Local deletion is not remote revocation or proof of provider logout. Concurrent refresh is coalesced; callback/refresh results cannot persist credentials after local termination.

`getVerifiedIdentity()` obtains/renews an access token, loads userinfo, requires a nonempty subject and unchanged credentials, and returns the discovered canonical issuer, subject, and userinfo. This is a trusted discovery/token/userinfo workflow, not independent ID-token signature verification. Project-owned mode binds credential recipients to generated owner endpoints and refuses redirects. Issuer and service base are unambiguous HTTP(S) URLs, not necessarily the same URL.

Only state-bound authorization-code callbacks are accepted; no-code callbacks return `null`, and token-bearing callbacks are rejected instead of accepting substituted credentials. Sign-in no longer logs authorization URLs or options; userinfo errors do not retain provider response bodies. Applications should expose bounded error messages, never credential-bearing request/response objects.

## Features

- Automatically fetches and caches the provider's
  `/.well-known/openid-configuration`.
- Builds the authorization URL with sensible defaults and
  configuration-driven parameters.
- Handles external-provider dynamic registration when `clientId` is missing
  and the provider exposes a `registration_endpoint`; project-owned onboarding
  is authenticated by the authorization UI instead.
- Emitted `error` events for unexpected issues.

See the `src` directory for more API details and tests.

Run `pnpm --filter @ofsdk/oidc-client check` and `pnpm --filter @ofsdk/oidc-client test` from the repository root.
