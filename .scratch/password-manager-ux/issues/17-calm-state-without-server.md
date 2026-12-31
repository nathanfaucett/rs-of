# 17: Show a calm state without a server

Status: ready-for-agent

Work status: open

Blocked by: 16

Spec: [Make Password Manager safe and fast for daily use](../spec.md)

## What to build

A User who does not use a server sees "Not connected" and a field to add one, with no warning.

## Acceptance checks

- [ ] Without a saved or built-in server, Settings makes no server request and shows no error.
- [ ] The local development address is not shown in a published build.
- [ ] The User can enter a URL, check it, save it, and sign in.
- [ ] A saved server that does not answer still gives an error and a retry.
- [ ] Logger still works with the shared control.

## Scope and evidence

A local build showed a warning about a `localhost` server that the User never chose. Keep local development working.

## Comments
