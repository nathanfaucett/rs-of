# 03: List persisted Application Clients

Status: ready-for-agent
Work status: resolved

## User outcome

Application detail shows existing authorized OAuth Clients after reload, including the provisioned operator Client.

## Scope

Add a paginated Application Client list through the IdP repository, service, OpenAPI route, generated client, and application detail UI. Preserve Application-scoped public Client and Installation-scoped infrastructure Client authorization.

## Non-goals

No Client secret disclosure. No new Client provisioning.

## Acceptance checks

- Only Clients in the requested Application are returned.
- Public and infrastructure Client reads require their respective permissions.
- The operator Client appears after a fresh application detail load.
- Client creation refreshes the persisted list.

## Dependencies

Existing `ClientRepo` list support and Client registration response schema.

## Current evidence

The IdP now filters and serves Application Client registrations with collection-read authorization. The UI merges that list with the existing session-created fallback.

## Comments

Focused IdP tests and the seeded persisted-list and cross-Application browser scenarios pass. A separate real-backend scenario loads 101 persisted Clients across pages. The fresh Create scenario passed the provisioned operator Client assertion before a later unrelated merge failure.
