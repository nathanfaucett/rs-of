# OF Management navigation and setup

Status: ready-for-agent

## Outcome

Manage an Installation from a consistent desktop or mobile interface. Choose a setup path before entering the protected Node code.

## Scope

- Desktop sidebar, mobile bottom navigation, and a task-based Dashboard.
- Dedicated service settings available before sign-in. Device approval stays in Devices; Resource Selection stays in Storage.
- Keep existing Node setup, account, persistence, and sync contracts. No templates: the app administers an Installation rather than creating a personal workspace.

## Acceptance checks

- Open all primary views at desktop and mobile widths. Check the active link, keyboard focus, and overflow.
- From the setup screen, retry an unavailable Node. Exercise both setup choices and confirm the protected code is not in the URL or browser storage.
- Detect unified services, save addresses, return to the app, and sign out.

## Dependencies and qualification

The browser workflow requires the app and an HTTPS Node. Browser fixtures can check the UI and routing but do not qualify real authorization, Device pairing, or replication.
