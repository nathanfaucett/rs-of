// Assembles the GitHub Pages site from apps/*/pages.json.
//
// Each app owns a `pages.json` manifest describing its published name,
// summary, web build, and downloads. This script copies each web build into
// the output directory, copies declared download files, zips download directories,
// writes `apps.json`, and copies the Pages index build from `apps/pages/build`.
// Nothing about the published app list is hard-coded here.
//
// Usage: node scripts/generate-pages-index.mjs [outDir]
//   outDir defaults to .pages in the repository root.
//   Set GITHUB_REPOSITORY (or pass --repo owner/name) to expand {repo} in
//   download hrefs. GitHub Actions sets GITHUB_REPOSITORY automatically.

import { spawnSync } from "node:child_process";
import {
  cpSync,
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  rmSync,
  statSync,
  writeFileSync,
} from "node:fs";
import path from "node:path";

const root = path.resolve(import.meta.dirname, "..");

const args = process.argv.slice(2);
const positional = [];
let repo = process.env.GITHUB_REPOSITORY;
for (let index = 0; index < args.length; index += 1) {
  if (args[index] === "--repo") {
    repo = args[index + 1];
    index += 1;
    continue;
  }
  positional.push(args[index]);
}
const outDir = path.resolve(root, positional[0] ?? ".pages");
const pagesIndex = path.join(root, "apps", "pages", "build");

const appsRoot = path.join(root, "apps");
const apps = readdirSync(appsRoot, { withFileTypes: true })
  .filter((entry) => entry.isDirectory())
  .map((entry) => entry.name)
  .sort();

/** @param {unknown} value */
function fail(value) {
  throw new Error(String(value));
}

/**
 * @param {string} appDir
 * @param {unknown} value
 * @returns {{
 *   title: string,
 *   summary: string,
 *   web: { build: string, path: string } | null,
 *   downloads: Array<
 *     | { kind: "href", label: string, href: string }
 *     | { kind: "file", label: string, source: string, file: string }
 *   >,
 * }}
 */
function parseManifest(appDir, value) {
  if (typeof value !== "object" || value === null) fail(`${appDir}/pages.json must be an object`);
  const { title, summary, web, downloads = [] } = /** @type {Record<string, unknown>} */ (value);
  if (typeof title !== "string" || title.trim() === "")
    fail(`${appDir}: "title" must be a non-empty string`);
  if (typeof summary !== "string" || summary.trim() === "")
    fail(`${appDir}: "summary" must be a non-empty string`);

  for (const field of ["title", "summary"]) {
    if (/<[^>]*>/.test(/** @type {{ [k: string]: string }} */ ({ title, summary })[field]))
      fail(`${appDir}: "${field}" must not contain HTML`);
  }

  /** @type {{ build: string, path: string } | null} */
  let parsedWeb = null;
  if (web !== undefined) {
    if (typeof web !== "object" || web === null) fail(`${appDir}: "web" must be an object`);
    const { build, path: webPath } = /** @type {Record<string, unknown>} */ (web);
    if (typeof build !== "string" || build.trim() === "")
      fail(`${appDir}: "web.build" must be a non-empty string`);
    const target = webPath === undefined ? appDir : webPath;
    if (typeof target !== "string" || !/^[A-Za-z0-9_-][A-Za-z0-9_.-]*$/.test(target))
      fail(`${appDir}: "web.path" must be a simple relative path segment, got ${String(target)}`);
    parsedWeb = { build, path: target };
  }

  if (!Array.isArray(downloads)) fail(`${appDir}: "downloads" must be an array`);
  const parsedDownloads = downloads.map((entry, index) => {
    if (typeof entry !== "object" || entry === null)
      fail(`${appDir}: download #${index + 1} must be an object`);
    const { label, source, file, href } = /** @type {Record<string, unknown>} */ (entry);
    if (typeof label !== "string" || label.trim() === "")
      fail(`${appDir}: download "${label}" needs a "label"`);
    const hasSource = source !== undefined || file !== undefined;
    if (href !== undefined && hasSource)
      fail(`${appDir}: download "${label}" sets both "href" and "source"/"file"`);
    if (href !== undefined) {
      if (typeof href !== "string" || href.trim() === "")
        fail(`${appDir}: download "${label}" has an empty "href"`);
      if (href.includes("{repo}") && !repo)
        fail(
          `${appDir}: download "${label}" uses "{repo}" but no --repo or GITHUB_REPOSITORY is set`
        );
      return {
        kind: /** @type {const} */ ("href"),
        label,
        href: href.replaceAll("{repo}", repo ?? ""),
      };
    }
    if (typeof source !== "string" || source.trim() === "")
      fail(
        `${appDir}: download "${label}" needs "source" (a file, or a directory to package) or "href"`
      );
    if (typeof file !== "string" || !/^[A-Za-z0-9_.-]+$/.test(file))
      fail(`${appDir}: download "${label}" needs a simple "file" name`);
    return { kind: /** @type {const} */ ("file"), label, source, file };
  });

  return {
    title: title.trim(),
    summary: summary.trim(),
    web: parsedWeb,
    downloads: parsedDownloads,
  };
}

/** @param {string} sourceDir @param {string} outFile */
function zipDirectory(sourceDir, outFile) {
  mkdirSync(path.dirname(outFile), { recursive: true });
  const result = spawnSync("python3", ["-m", "zipfile", "-c", outFile, "."], {
    cwd: sourceDir,
    stdio: "pipe",
  });
  if (result.error) throw result.error;
  if (result.status !== 0)
    throw new Error(`zipping ${sourceDir} failed: ${result.stderr?.toString() ?? result.status}`);
}

/** @returns {{apps: Array<object>}} */
function collect() {
  const published = [];
  for (const app of apps) {
    const manifestPath = path.join(appsRoot, app, "pages.json");
    if (!existsSync(manifestPath)) continue;
    let parsed;
    try {
      parsed = JSON.parse(readFileSync(manifestPath, "utf8"));
    } catch (error) {
      throw new Error(`${manifestPath}: ${error instanceof Error ? error.message : error}`);
    }
    const manifest = parseManifest(app, parsed);
    /** @type {Array<object>} */
    const downloads = [];
    for (const download of manifest.downloads) {
      if (download.kind === "href") {
        downloads.push({ label: download.label, href: download.href });
        continue;
      }
      const source = path.join(appsRoot, app, download.source);
      if (!existsSync(source)) {
        console.warn(`skipping download "${download.label}": ${source} does not exist`);
        continue;
      }
      const outFile = path.join(outDir, "downloads", download.file);
      if (statSync(source).isDirectory()) {
        if (!download.file.endsWith(".zip"))
          fail(
            `${app}: download "${download.label}" packages a directory, so "file" must end in .zip`
          );
        zipDirectory(source, outFile);
      } else {
        cpSync(source, outFile);
      }
      downloads.push({
        label: download.label,
        href: `downloads/${download.file}`,
        bytes: statSync(outFile).size,
      });
    }
    if (manifest.web) {
      const sourceDir = path.join(appsRoot, app, manifest.web.build);
      if (!existsSync(sourceDir))
        throw new Error(
          `${app}: web build ${sourceDir} does not exist; build apps before assembling`
        );
      const target = path.join(outDir, manifest.web.path);
      rmSync(target, { recursive: true, force: true });
      const fallback = path.join(sourceDir, "404.html");
      if (!existsSync(fallback))
        fail(`${app}: rebuild with OF_PAGES_BUILD=true to generate 404.html`);
      cpSync(sourceDir, target, { recursive: true });
      const index = path.join(target, "index.html");
      if (!existsSync(index)) cpSync(fallback, index);
    }
    published.push({
      id: app,
      title: manifest.title,
      summary: manifest.summary,
      webUrl: manifest.web ? `${manifest.web.path}/` : null,
      downloads,
    });
  }
  if (published.length === 0) throw new Error(`no apps found with pages.json under ${appsRoot}`);
  return { apps: published };
}

if (!existsSync(pagesIndex))
  fail("apps/pages/build does not exist; build @ofsdk/pages before assembling");

rmSync(outDir, { recursive: true, force: true });
mkdirSync(outDir, { recursive: true });
mkdirSync(path.join(outDir, "downloads"), { recursive: true });

const data = collect();
writeFileSync(path.join(outDir, "apps.json"), `${JSON.stringify(data, null, 2)}\n`);
cpSync(pagesIndex, outDir, { recursive: true });
const index = path.join(outDir, "index.html");
if (!existsSync(index)) cpSync(path.join(pagesIndex, "404.html"), index);
writeFileSync(path.join(outDir, ".nojekyll"), "");

const base = process.env.VITE_BASE_PATH ?? "";
const appRoots = data.apps.filter((app) => app.webUrl).map((app) => `${base}/${app.webUrl}`);
// Pages serves this file at the missing URL. Keep that URL for the SvelteKit router.
writeFileSync(
  path.join(outDir, "404.html"),
  `<!doctype html>
<html lang="en">
<meta charset="utf-8">
<title>Page not found</title>
<p>Page not found.</p>
<script type="module">
  const roots = ${JSON.stringify(appRoots).replaceAll("<", "\\u003c")};
  const path = location.pathname;
  const root = roots.find((url) => path.startsWith(url) || path === url.slice(0, -1));
  if (root) {
    const response = await fetch(root + "404.html");
    if (response.ok) {
      const html = await response.text();
      document.open();
      document.write(html);
      document.close();
    }
  }
</script>
</html>
`
);

console.log(`Pages site generated in ${outDir}`);
for (const app of data.apps) {
  const targets = [app.webUrl, ...app.downloads.map((d) => d.href)].filter(Boolean);
  console.log(`- ${app.title}: ${targets.join(", ")}`);
}
