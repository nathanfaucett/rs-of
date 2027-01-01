# 17: Show a calm state without a server

Status: ready-for-agent

Work status: resolved

Blocked by: 16

Spec: [Make Password Manager safe and fast for daily use](../spec.md)

## What to build

A User who does not use a server sees "Not connected" and a field to add one, with no warning.

## Acceptance checks

- [x] Without a saved or built-in server, Settings makes no server request and shows no error.
- [x] The local development address is not shown in a published build.
- [x] The User can enter a URL, check it, save it, and sign in.
- [x] A saved server that does not answer still gives an error and a retry.
- [x] Logger still works with the shared control.

## Scope and evidence

A local build showed a warning about a `localhost` server that the User never chose. Keep local development working.

## Comments

- The SDK has no default address now. `nodeOrigin()` is undefined without a saved or built-in server, and the apps then do not create a sign-in client. `vite dev` supplies the local address, with or without Portless.
- **Try again** repeats the check, restores the saved sign-in, and clears the old error. **Remove saved server** replaces **Reset to default**.
- `tests/no-server.ts` runs in the offline suites of both apps on production builds: no request, no warning, and no `localhost` text; a failed and a good URL check; a lost server; retry; sign-in start; and removal. The sign-in step proves only that the app calls the identity service of the saved server, which is a test route.
- Passed: lint, check, and unit tests (SDK, UI, Password Manager, Logger); both full offline suites; the extension sign-in test; the connection-server device tests of both apps; `check:docs`. Checked the card in light at 1280 px and dark at 375 px.
- Not run: the real-Node suites (`test:sync`, `test:share`, `test:extension-sync`, `test:native-vault`, Logger `test:sync`), SDK browser tests, and the other device and extension tests.
