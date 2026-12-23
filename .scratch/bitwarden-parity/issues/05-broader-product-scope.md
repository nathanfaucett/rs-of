# Sharing, reports, TOTP, and platform scope

Status: needs-triage

## User outcome

Set clear boundaries for broader password-manager features and supported platforms.

## Scope and non-goals

Review sharing and member workflows, vault health reports, TOTP use beyond transfer, and web, extension, desktop, and mobile scope. Do not promise full Bitwarden parity.

## Acceptance checks

Publish the chosen scope and non-goals. For each included feature, validate named platforms and workflows, including sharing roles and revocation, report results, or TOTP behavior as applicable.

## Dependencies

Product decisions, the existing Storage grant workflow, and a named platform matrix.

## Current evidence and limits

Published [scope and non-goals](../../../apps/password-manager/bitwarden-scope.md). TOTP is transfer-only. Reports and native desktop and mobile apps are outside this scope. Focused sharing tests cover the existing role and revocation behavior. The local Unified Node browser run did not reach the sharing assertions; end-to-end qualification remains open.
