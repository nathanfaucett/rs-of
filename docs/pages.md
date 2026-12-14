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

## Assembly

`pnpm pages:build` (or `node scripts/generate-pages-index.mjs <outDir>`) scans `apps/*/pages.json`, copies each web build into the output directory, writes `apps.json`, and copies the design-system index build from `packages/ui/build`. The index page is a SvelteKit page in `@ofsdk/ui` that reads `apps.json` at runtime and uses the shared UI components and tokens. It writes `.nojekyll` (required so Jekyll does not hide `_app` asset directories).

The workflow builds the Pages index with the Pages base path, builds the management, password-manager, and Logger web builds and the password-manager Chrome extension, then runs the assembler. To publish a new app, add `apps/<app>/pages.json` and a build step in the workflow. To publish a new download for an existing app, build it in the workflow and declare it in that app's `pages.json`.

Desktop installers are not built by the Pages workflow yet; the index page links to GitHub Releases instead.
