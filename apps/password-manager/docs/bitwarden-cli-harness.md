# Bitwarden CLI transfer harness

Run these commands from `apps/password-manager`. Build once with `pnpm build`. Install Chromium with `pnpm exec playwright install chromium` if needed.

## No Bitwarden server

```sh
OF_BW_MODE=seed pnpm exec playwright test --config tests/playwright.bitwarden.config.ts
```

This imports the checked-in synthetic JSON seed into an offline browser vault and compares the export with that seed. It does not run Bitwarden. The seed is hand-authored; it is not a released-client export.

## Released CLI

Use the official npm package `@bitwarden/cli@2026.11.0`. The harness checks `bw --version` before using the server. The command below can fetch the pinned package from npm.

Provision a dedicated **HTTPS loopback** Bitwarden test server and two empty disposable personal accounts. Use only synthetic credentials, with addresses ending in `@example.invalid`. Configure the server so those accounts can log in without prompts for email verification, CAPTCHA, or two-step login. Use `NODE_EXTRA_CA_CERTS` if the local HTTPS server uses a private CA. Do not use real accounts or profiles.

Set these environment variables before running:

- `OF_BW_SERVER`: loopback server origin, for example `https://127.0.0.1:8443`.
- `OF_BW_DISPOSABLE=1`: explicit permission to write synthetic data to the test accounts.
- `OF_BW_SOURCE_EMAIL` and `OF_BW_SOURCE_PASSWORD`: synthetic source credentials.
- `OF_BW_DESTINATION_EMAIL` and `OF_BW_DESTINATION_PASSWORD`: different synthetic destination credentials. Not needed for `generate`.

```sh
OF_BW_MODE=json npm exec --yes --package=@bitwarden/cli@2026.11.0 -- \
  pnpm exec playwright test --config tests/playwright.bitwarden.config.ts
```

Run again with `OF_BW_MODE=csv` for plaintext CSV or `OF_BW_MODE=encrypted` for password-protected JSON. Use a fresh pair of accounts for each run. Each run checks that both vaults are empty before writing. It imports the seed into the source, transfers a released CLI export through the offline `of` browser, imports the `of` download into the destination, and compares a fresh destination JSON export with the synthetic seed. The comparison covers the sample folder, login, note text, favorite, URI, username, and password. It does not compare generated IDs or timestamps.

The harness creates separate private CLI profiles and removes them and the temporary transfer files when the test ends normally, including on assertion failure. It does **not** delete server-side data. Discard the accounts or server after each run, including failed runs. Errors with CLI output suppressed can mean a missing CLI, a login prompt, a server problem, or a client operation failure. Each CLI command has an 8-second timeout; the test has a 3-minute timeout and no retries.

In `encrypted` mode, the CLI exports with `--format encrypted_json --password` and imports with `bitwardenjson --passwordenv`. The pinned release routes `bitwardenjson` through its password-protected importer. The harness checks both downloads for a password-protected envelope before importing them. It uses only the public synthetic file password.

## Generate released fixtures only

Use the same command with `OF_BW_MODE=generate` and a fresh source account. This needs a test server but does not use the `of` transfer UI. It prints a private temporary directory with released plaintext JSON, CSV, and password-protected JSON fixtures. The public synthetic file password is `synthetic-bitwarden-file-password`. Delete that directory after use. Generation checks only the password-protected envelope type. Use `encrypted` mode to test the full round trip.
