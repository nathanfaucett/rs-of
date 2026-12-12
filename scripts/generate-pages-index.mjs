// Assembles the GitHub Pages site from apps/*/pages.json.
//
// Each app owns a `pages.json` manifest describing its published name,
// summary, web build, and downloads. This script copies each web build into
// the output directory, packages declared download sources into zip files,
// and renders the index page. Nothing about the published app list is
// hard-coded here.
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

const appsRoot = path.join(root, "apps");
const apps = readdirSync(appsRoot, { withFileTypes: true })
  .filter((entry) => entry.isDirectory())
  .map((entry) => entry.name)
  .sort();

/** @param {string} text */
function escapeHtml(text) {
  return text
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");
}

/** @param {number} bytes */
function formatSize(bytes) {
  if (bytes < 1024) return `${bytes} B`;
  const mb = bytes / 1024 / 1024;
  if (mb >= 1) return `${mb.toFixed(1)} MB`;
  return `${(bytes / 1024).toFixed(0)} KB`;
}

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
      fail(`${appDir}: download #${index + 1} needs a "label"`);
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
      fail(`${appDir}: download "${label}" needs "source" (a directory to package) or "href"`);
    if (typeof file !== "string" || !/^[A-Za-z0-9_.-]+\.zip$/.test(file))
      fail(`${appDir}: download "${label}" needs a "file" name ending in .zip`);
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
      const sourceDir = path.join(appsRoot, app, download.source);
      if (!existsSync(sourceDir)) {
        console.warn(`skipping download "${download.label}": ${sourceDir} does not exist`);
        continue;
      }
      const zipPath = path.join(outDir, "downloads", download.file);
      zipDirectory(sourceDir, zipPath);
      downloads.push({
        label: download.label,
        href: `downloads/${download.file}`,
        bytes: statSync(zipPath).size,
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
      cpSync(sourceDir, target, { recursive: true });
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

/**
 * @param {{ apps: Array<{ id: string, title: string, summary: string, webUrl: string | null, downloads: Array<{ label: string, href: string, bytes?: number }> }> }} data
 * @param {string | undefined} repo
 */
function renderIndex(data, repo) {
  const cards = data.apps
    .map((app) => {
      const links = [];
      if (app.webUrl)
        links.push(`<a class="button" href="${escapeHtml(app.webUrl)}">Open web app</a>`);
      for (const download of app.downloads) {
        const size =
          typeof download.bytes === "number"
            ? ` <span class="size">(${formatSize(download.bytes)})</span>`
            : "";
        links.push(
          `<a class="button secondary" href="${escapeHtml(download.href)}">Download ${escapeHtml(download.label)}${size}</a>`
        );
      }
      return `    <section class="app">
      <h2>${escapeHtml(app.title)}</h2>
      <p>${escapeHtml(app.summary)}</p>
      <div class="actions">
        ${links.join("\n        ")}
      </div>
    </section>`;
    })
    .join("\n");

  return `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>of — Applications</title>
<meta name="description" content="Local-first applications built by the of project.">
<link rel="icon" href="data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 32 32'%3E%3Crect width='32' height='32' rx='7' fill='%235b5bd6'/%3E%3Ctext x='16' y='21' font-size='15' text-anchor='middle' fill='white' font-family='system-ui,sans-serif' font-weight='600'%3Eof%3C/text%3E%3C/svg%3E">
<style>
  :root { color-scheme: light dark; --bg: #f5f6f8; --fg: #1a1a1e; --card: #ffffff; --muted: #5b5b66; --accent: #5b5bd6; --border: #e0e0e6; }
  @media (prefers-color-scheme: dark) {
    :root { --bg: #16161a; --fg: #ececf0; --card: #1f1f26; --muted: #a5a5b2; --accent: #8b8bf0; --border: #2e2e38; }
  }
  * { box-sizing: border-box; }
  body { margin: 0; background: var(--bg); color: var(--fg); font-family: system-ui, -apple-system, "Segoe UI", Roboto, sans-serif; line-height: 1.5; }
  main { max-width: 46rem; margin: 0 auto; padding: 3rem 1.25rem; }
  h1 { font-size: 1.75rem; margin: 0 0 0.25rem; }
  .lede { color: var(--muted); margin: 0 0 2rem; }
  .app { background: var(--card); border: 1px solid var(--border); border-radius: 0.75rem; padding: 1.25rem 1.5rem; margin-bottom: 1rem; }
  .app h2 { margin: 0 0 0.25rem; font-size: 1.15rem; }
  .app p { margin: 0 0 0.9rem; color: var(--muted); }
  .actions { display: flex; flex-wrap: wrap; gap: 0.5rem; }
  .button { display: inline-block; padding: 0.4rem 0.9rem; border-radius: 0.5rem; background: var(--accent); color: #fff; text-decoration: none; font-size: 0.9rem; font-weight: 600; border: 1px solid transparent; }
  .button.secondary { background: transparent; color: var(--accent); border-color: var(--border); }
  .button:hover { filter: brightness(1.08); }
  .size { font-weight: 400; opacity: 0.85; font-size: 0.8em; }
  footer { margin-top: 2.5rem; color: var(--muted); font-size: 0.85rem; }
  footer a { color: inherit; }
</style>
</head>
<body>
<main>
  <h1>of applications</h1>
  <p class="lede">Local-first applications from the${repo ? ` <a href="https://github.com/${escapeHtml(repo)}">${escapeHtml(repo)}</a> project` : " of project"}.</p>
${cards}
  <footer>Built from <code>apps/*/pages.json</code> by <code>scripts/generate-pages-index.mjs</code>.</footer>
</main>
</body>
</html>
`;
}

rmSync(outDir, { recursive: true, force: true });
mkdirSync(outDir, { recursive: true });
mkdirSync(path.join(outDir, "downloads"), { recursive: true });

const data = collect();
writeFileSync(path.join(outDir, "index.html"), renderIndex(data, repo));
writeFileSync(path.join(outDir, "apps.json"), `${JSON.stringify(data, null, 2)}\n`);
writeFileSync(path.join(outDir, ".nojekyll"), "");

console.log(`Pages site generated in ${outDir}`);
for (const app of data.apps) {
  const targets = [app.webUrl, ...app.downloads.map((d) => d.href)].filter(Boolean);
  console.log(`- ${app.title}: ${targets.join(", ")}`);
}
