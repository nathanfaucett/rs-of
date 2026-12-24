# GitHub Pages releases

`.github/workflows/pages.yml` builds the applications in `apps/` and publishes
them to GitHub Pages. The Pages root is an index page that lists each
published application with a short summary and its downloads (web build,
browser extension, release links). The list is generated, not hard coded.

## App manifests

Each application owns the data shown for it. `apps/<app>/pages.json`:

| Field       | Meaning                                                                                                                                                                                         |
| ----------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `title`     | Display name.                                                                                                                                                                                   |
| `summary`   | One-line summary. No HTML.                                                                                                                                                                      |
| `web`       | Optional object with `build` (build output directory, relative to the app) and `path` (URL path segment; defaults to the app directory name). The web build must exist when the assembler runs. |
| `downloads` | Optional array. Each entry is `source` + `file` (a directory zipped into `downloads/<file>`) or `href` (external link; `{repo}` expands to `GITHUB_REPOSITORY`).                                |

A missing `source` directory is skipped with a warning. A missing web build
fails the run. `{repo}` requires `GITHUB_REPOSITORY` or `--repo`.

Keep the base path configured for each app in the Pages workflow (`VITE_BASE_PATH`) equal to the manifest's `web.path` under the Pages base path.

## Direct links and reloads

Each published app uses the [SvelteKit GitHub Pages setup](https://svelte.dev/docs/kit/adapter-static#github-pages): a Pages base path and an `adapter-static` fallback named `404.html`. Because this site hosts multiple apps, the site-wide `404.html` loads the matching app’s generated fallback when GitHub Pages cannot find a static file. SvelteKit routes the original path, query, and fragment. This requires JavaScript. GitHub Pages still returns HTTP 404 for the initial request; it does not support SPA rewrites to HTTP 200.

## Assembly

The index page is `apps/pages`, a SvelteKit application like the others. It renders the
shared `@ofsdk/ui` components and follows the system color scheme.

`pnpm pages:build` (or `node scripts/generate-pages-index.mjs <outDir>`) scans `apps/*/pages.json`, copies each web build into the output directory, packages declared download sources into zip files, writes `apps.json`, and copies the `apps/pages` build. The index page reads `apps.json` at runtime and links to the web builds and downloads. It writes `.nojekyll` (required so Jekyll does not hide `_app` asset directories). Build `@ofsdk/pages` first, like every other app.

The Pages index always builds a SvelteKit `404.html`. Build the other published web apps with `OF_PAGES_BUILD=true` before assembly. If a build has no prerendered `index.html`, the assembler copies its fallback there so its root opens normally. The assembled site replaces the root `404.html` with the shared fallback. For local assembly under a URL prefix, set `VITE_BASE_PATH` to the same prefix used to build the Pages index.

The workflow builds the Pages index with the Pages base path, builds the management, password-manager, and Logger web builds and the password-manager Chrome extension, then runs the assembler. To publish a new app, add `apps/<app>/pages.json` and a build step in the workflow. To publish a new download for an existing app, build it in the workflow and declare it in that app's `pages.json`.

Desktop installers are not built by the Pages workflow yet; the index page links to GitHub Releases instead.
