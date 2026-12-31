# Pages index

Use this app to check the application and download links for the project’s GitHub Pages site. It reads the assembled site’s `apps.json`.

## Open a local site

Install the [development tools and workspace dependencies](../../README.md#development). Use Python 3 to serve the assembled files. Run these commands from the repository root:

```sh
pnpm frontend:prepare
OF_PAGES_BUILD=true VITE_BASE_PATH=/management pnpm --filter @ofsdk/management build
OF_PAGES_BUILD=true VITE_BASE_PATH=/password-manager pnpm --filter @ofsdk/password-manager build
OF_PAGES_BUILD=true VITE_BASE_PATH=/logger pnpm --filter @ofsdk/logger build
pnpm --filter @ofsdk/pages build
GITHUB_REPOSITORY=nathanfaucett/rs-of pnpm pages:build
python3 -m http.server 8765 --bind 127.0.0.1 --directory .pages
```

Open <http://127.0.0.1:8765/>. The index lists the assembled apps. Select **Open web app** on the Logger card. Stop the server with Ctrl+C. The assembly can omit downloads whose artifacts you did not build. This local server does not reproduce GitHub Pages fallback routing.

Run `pnpm --filter @ofsdk/pages check` and `pnpm --filter @ofsdk/pages test` from the repository root. See the [Pages guide](../../docs/pages.md) for app manifests, build prefixes, and release assembly.
