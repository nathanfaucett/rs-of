# 02. Switch IdP to ES256 OIDC JWTs and add a local JWKS verifier

Status: ready-for-agent

Work status: open

Blocked by: None (can start immediately)

Milestone: [M3](../../../docs/goal.md#m3--server-sync-and-management)

Spec: [Storage-backed services and standard OIDC](../spec.md)

## What to build

Replace non-standard `ES256K` (`secp256k1`) JWT signing and standard-Base64 JWK encoding in `services/key` and `services/idp-service` with standard `ES256` (NIST P-256, `p256` `no_std`, HKDF-SHA256 key derivation) and RFC 7517 `base64url` (`URL_SAFE_NO_PAD`) JWKs.

Standardize access JWT claims (`iss`, `sub`, `aud`, `exp`, `nbf`, `iat`, `client_id`, `application_id`, `scope` with `storage:read` and `storage:write`) uniformly across User authorization-code tokens and `client_credentials` service-account tokens.

Serve cacheable `/.well-known/jwks.json` headers. Add a reusable OIDC discovery and cached JWKS verifier (with rate-limited `kid`-miss refresh) in `services/server-common` for `Storage` and `Management`.

## Acceptance checks

- [ ] `/.well-known/openid-configuration` advertises `ES256`. `/.well-known/jwks.json` emits valid RFC 7517 `EC` `P-256` `base64url` JWKs with cache headers. Both browser WebCrypto (`crypto.subtle`) and the Rust verifier validate issued tokens.
- [ ] Both `authorization_code` User grants and `client_credentials` service-account grants mint `ES256` access JWTs with `iss`, `sub`, `aud`, `exp`, `nbf`, `iat`, `client_id`, `application_id`, and granted `storage:read` / `storage:write` scopes.
- [ ] The `server-common` OIDC verifier validates warm `kid` tokens locally with zero HTTP calls. It refreshes JWKS once on an unknown `kid`, rate-limits refresh attempts against floods, and rejects retired `kid` tokens after refresh.
- [ ] `k256`, `bip32` `secp256k1` JWT signing, `ES256K`, and `STANDARD_NO_PAD` JWK coordinate encoding are deleted.
- [ ] Focused tests in `services/key`, `services/idp-service`, `services/idp-server`, and `services/server-common` pass.

## Scope and non-goals

- **Owns:** `services/key`, `services/model`, `services/idp-service` (JWT, key, and claims modules), `services/idp-server` (`well_known.rs`), and `services/server-common` (OIDC JWKS verifier).
- **Compatibility:** Replace `ES256K` and JWK formats directly in place at version 1. Do not keep dual signing algorithms or legacy decoders.
- **Non-goals:** Removing `idp-server` admin routes (Ticket 07), changing `Storage` authorization (Ticket 03), or updating browser packages (Ticket 05).

## Current evidence and qualification limits

`services/idp-service/src/oauth2/jwt.rs` hardcodes `ES256K` and encodes JWK `x`, `y`, and `d` coordinates with `STANDARD_NO_PAD`. `services/idp-server/src/router/routes/well_known.rs` sends `Cache-Control: no-store`. `services/storage-server/src/router/storage_authorization.rs` rejects `PrincipalType::Client` and requires custom RAR `AuthorizationDetail::Storage`.

## Comments
