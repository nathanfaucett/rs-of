import { createHash } from "node:crypto";
import { cpSync, existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { copyFile } from "node:fs/promises";
import { dirname, join, resolve } from "node:path";
import staticAdapter from "@sveltejs/adapter-static";
import { build } from "vite";

/** The Manifest V3 background service worker of module type, built into the extension output. */
const WORKER_ENTRY = "src/extension/background.ts";
const WORKER_OUTPUT = "background.js";
/** The WASM bundles the worker loads at runtime, next to the worker file. */
const WORKER_WASM = {
  "@ofsdk/sql": "ofdb_sql_wasm_bg.wasm",
  "@ofsdk/kv": "ofdb_kv_wasm_bg.wasm",
};

/**
 * adapter-static plus Manifest V3 fixes, used only when
 * BUILD_TARGET=chrome-extension (output: build-extension/):
 * - inline scripts are forbidden in extension pages, so each inline
 *   <script> is extracted into a sibling file. Scripts stay classic
 *   (not type="module") so document.currentScript and implicit globals
 *   in the SvelteKit bootstrap keep working unchanged.
 * - files from extension/ (manifest.json, icons) are copied to the output.
 * - the background service worker of module type is bundled into the output.
 *   The worker owns every vault database of the extension origin, so it is one
 *   module with every package inside it, plus the WASM bundles it loads
 *   from the same directory.
 */
export default function (options = {}) {
  const adapter = staticAdapter(options);
  return {
    name: "adapter-static-extension",
    async adapt(builder) {
      await adapter.adapt(builder);
      const out = options.pages ?? "build-extension";
      for (const file of htmlFiles(out)) {
        extractInlineScripts(file);
      }
      const extensionDir = options.extensionDir ?? "extension";
      if (existsSync(extensionDir)) cpSync(extensionDir, out, { recursive: true });
      const root = resolve(import.meta.dirname, "..");
      await bundleBackgroundWorker(out, root);
      await build({
        root,
        configFile: false,
        logLevel: "warn",
        resolve: { alias: { $lib: join(root, "src/lib") } },
        build: {
          outDir: out,
          emptyOutDir: false,
          lib: {
            entry: "src/extension/content.ts",
            name: "PasswordManagerFill",
            formats: ["iife"],
            fileName: () => "content.js",
          },
        },
      });
    },
  };
}

function* htmlFiles(dir) {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) yield* htmlFiles(path);
    else if (entry.name.endsWith(".html")) yield path;
  }
}

function extractInlineScripts(file) {
  const html = readFileSync(file, "utf8");
  const updated = html.replace(/<script>([\s\S]*?)<\/script>/g, (_tag, code) => {
    const hash = createHash("sha256").update(code).digest("hex").slice(0, 16);
    writeFileSync(join(dirname(file), `script-${hash}.js`), code);
    return `<script src="./script-${hash}.js"></script>`;
  });
  if (updated !== html) writeFileSync(file, updated);
}

/**
 * Builds the worker entry into one module in the extension output. An SSR build
 * is used, not a library build, because each WASM bundle keeps its own file
 * instead of inlining 14 MB of base64 data into the worker.
 */
async function bundleBackgroundWorker(out, root) {
  await build({
    root,
    configFile: false,
    logLevel: "warn",
    resolve: {
      alias: {
        $lib: join(root, "src/lib"),
      },
    },
    ssr: { noExternal: true },
    build: {
      outDir: out,
      emptyOutDir: false,
      target: "esnext",
      minify: true,
      sourcemap: false,
      ssr: join(root, WORKER_ENTRY),
      rolldownOptions: {
        output: {
          entryFileNames: WORKER_OUTPUT,
          codeSplitting: false,
        },
      },
    },
  });
  for (const [name, file] of Object.entries(WORKER_WASM)) {
    const manifest = import.meta.resolve(`${name}/package.json`);
    await copyFile(new URL(`pkg/${file}`, manifest), join(root, out, file));
  }
}
