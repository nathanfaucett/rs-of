import { createHash } from "node:crypto";
import { cpSync, existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";

import staticAdapter from "@sveltejs/adapter-static";

/**
 * adapter-static plus Manifest V3 fixes, used only when
 * BUILD_TARGET=chrome-extension (output: build-extension/):
 * - inline scripts are forbidden in extension pages, so each inline
 *   <script> is extracted into a sibling file. Scripts stay classic
 *   (not type="module") so document.currentScript and implicit globals
 *   in the SvelteKit bootstrap keep working unchanged.
 * - files from extension/ (manifest.json, icons) are copied to the output.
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
