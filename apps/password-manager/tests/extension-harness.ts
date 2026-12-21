import { createHash } from "node:crypto";
import { cp, readFile, rm, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import type { BrowserContext, Page, Response, TestInfo, Worker } from "@playwright/test";
import { chromium } from "@playwright/test";

/** Output of the extension build (see the app README). */
export const builtExtensionPath = resolve(import.meta.dirname, "../build-extension");

/**
 * Chrome derives the ID of an unpacked extension from its absolute path:
 * the first 32 hex characters of SHA256(path), each nibble mapped to "a"..."p".
 */
export function extensionIdFor(extensionPath: string): string {
  return createHash("sha256")
    .update(extensionPath)
    .digest("hex")
    .slice(0, 32)
    .replace(/[0-9a-f]/g, (character) => String.fromCharCode(97 + Number.parseInt(character, 16)));
}

export function extensionUrl(extensionId: string): string {
  return `chrome-extension://${extensionId}/index.html`;
}

/** Manifest edits for a copy of the built extension. */
export type ManifestPatch = {
  backgroundWorkerFile?: string;
  backgroundWorkerModule?: boolean;
  removeBackgroundWorker?: boolean;
  removeContentScripts?: boolean;
  /** Extra content scripts, so a case can register a file from `files`. */
  contentScripts?: Array<{ matches: string[]; js: string[]; runAt?: string }>;
};

export type OpenedPage = { page: Page; response: Response | null; errors: string[] };

export type ExtensionLaunch = {
  context: BrowserContext;
  /** The extension page: the action popup loads the same index.html. */
  popup: Page;
  extensionId: string;
  errors: string[];
};

/**
 * Copies the built extension to a temporary directory, edits its manifest, and
 * returns the path that Chrome loads. Each call copies a new directory, so the
 * copy also gets its own extension ID.
 */
export async function prepareModifiedExtension(
  testInfo: TestInfo,
  patch: ManifestPatch,
  files: Record<string, string> = {}
) {
  const extensionPath = join(testInfo.outputPath("extension"), "modified");
  // Clear an earlier copy first, so no stale file stays in the directory.
  await rm(extensionPath, { recursive: true, force: true });
  await cp(builtExtensionPath, extensionPath, { recursive: true });
  for (const [name, content] of Object.entries(files)) {
    await writeFile(join(extensionPath, name), content, "utf8");
  }
  const manifestPath = join(extensionPath, "manifest.json");
  const manifest = JSON.parse(await readFile(manifestPath, "utf8")) as Record<string, unknown>;
  if (patch.backgroundWorkerFile) {
    manifest["background"] = {
      service_worker: patch.backgroundWorkerFile,
      type: patch.backgroundWorkerModule ? "module" : undefined,
    };
  }
  // An unset value drops the key when the manifest is written again.
  if (patch.removeBackgroundWorker) manifest["background"] = undefined;
  if (patch.removeContentScripts) manifest["content_scripts"] = undefined;
  if (patch.contentScripts) manifest["content_scripts"] = patch.contentScripts;
  await writeFile(manifestPath, `${JSON.stringify(manifest, null, 2)}\n`, "utf8");
  return { extensionPath, extensionId: extensionIdFor(extensionPath) };
}

/** Starts the real unpacked extension and opens its popup page. */
export async function launchExtension(
  profile: string,
  options: { extensionPath?: string; ignoreHTTPSErrors?: boolean; headless?: boolean } = {}
): Promise<ExtensionLaunch> {
  const extensionPath = options.extensionPath ?? builtExtensionPath;
  const extensionId = extensionIdFor(extensionPath);
  const context = await chromium.launchPersistentContext(profile, {
    channel: "chromium",
    ignoreHTTPSErrors: options.ignoreHTTPSErrors,
    headless: options.headless ?? true,
    args: [
      `--disable-extensions-except=${extensionPath}`,
      `--load-extension=${extensionPath}`,
      // The extension worker can fetch before Playwright attaches to the context.
      ...(options.ignoreHTTPSErrors ? ["--ignore-certificate-errors"] : []),
    ],
  });
  const popup = context.pages()[0] ?? (await context.newPage());
  const errors = trackPageErrors(popup);
  await popup.goto(extensionUrl(extensionId));
  return { context, popup, extensionId, errors };
}

/** Opens another page of the extension in the same context. */
export async function openExtensionPage(
  context: BrowserContext,
  extensionId: string
): Promise<OpenedPage> {
  return openPage(context, extensionUrl(extensionId));
}

/** Opens a page of the local fixture site in the same context. */
export async function openFixturePage(
  context: BrowserContext,
  origin: string,
  path: string
): Promise<OpenedPage> {
  return openPage(context, new URL(path, `${origin}/`).toString());
}

/**
 * Returns the background service worker target of the extension. A Manifest V3
 * worker starts on demand and stops when it is idle, so the target can appear
 * late. This waits up to ten seconds and then states that no worker runs.
 */
export async function backgroundWorker(
  context: BrowserContext,
  extensionId: string
): Promise<Worker> {
  const findWorker = () =>
    context
      .serviceWorkers()
      .find((target) => target.url().startsWith(`chrome-extension://${extensionId}/`));
  const deadline = Date.now() + 10_000;
  let worker = findWorker();
  while (!worker && Date.now() < deadline) {
    await new Promise((resolveWait) => setTimeout(resolveWait, 100));
    worker = findWorker();
  }
  if (!worker) throw new Error("The extension did not start a background service worker");
  return worker;
}

async function openPage(context: BrowserContext, url: string): Promise<OpenedPage> {
  const page = await context.newPage();
  // The returned array fills with every uncaught error, in the order it happens.
  const errors = trackPageErrors(page);
  const response = await page.goto(url);
  return { page, response, errors };
}

function trackPageErrors(page: Page): string[] {
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(error.message));
  return errors;
}
