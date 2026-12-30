// Checks tracked Markdown: README coverage, local links, documented commands and TypeScript examples.
// Usage: node scripts/check-docs.mjs [--no-examples]
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join, relative, resolve } from "node:path";

const root = process.cwd();
const tracked = execFileSync("git", ["ls-files", "--cached", "--others", "--exclude-standard"], {
  encoding: "utf8",
})
  .split("\n")
  .filter((file) => file && !/^\.(scratch|agents|claude)\//.test(file) && existsSync(file));
const read = (file) => readFileSync(file, "utf8");
const errors = [];
const fail = (check, file, line, message) =>
  errors.push(`[${check}] ${file}${line ? `:${line}` : ""}: ${message}`);

// README coverage
const manifests = tracked.filter((file) => /(^|\/)(Cargo\.toml|package\.json)$/.test(file));
for (const dir of new Set(manifests.map((file) => dirname(file)))) {
  if (!tracked.includes(join(dir, "README.md"))) fail("coverage", dir, 0, "missing README.md");
}

// Markdown parsing
function parse(file) {
  const prose = [];
  const fences = [];
  let fence;
  read(file)
    .split("\n")
    .forEach((text, index) => {
      const marker = text.match(/^\s*(`{3,}|~{3,})\s*([\w-]*)/);
      if (!fence && marker) {
        fence = { marker: marker[1], lang: marker[2], line: index + 2, body: [] };
      } else if (fence && text.trim().startsWith(fence.marker)) {
        fences.push(fence);
        fence = undefined;
      } else if (fence) {
        fence.body.push(text);
      } else {
        prose.push({ text, line: index + 1 });
      }
    });
  if (fence) fail("markdown", file, fence.line - 1, "unclosed code fence");
  return { prose, fences };
}
const documents = new Map(
  tracked.filter((file) => file.endsWith(".md")).map((file) => [file, parse(file)])
);

// Local links and heading anchors (GitHub slugs)
const anchorCache = new Map();
function anchors(file) {
  if (!anchorCache.has(file)) {
    const found = new Set();
    const count = new Map();
    for (const { text } of documents.get(file).prose) {
      for (const [, id] of text.matchAll(/<a\s+(?:id|name)="([^"]+)"/g)) found.add(id);
      const heading = text.match(/^#{1,6}\s+(.*?)\s*#*$/);
      if (!heading) continue;
      const slug = heading[1]
        .replace(/\[([^\]]*)\]\([^)]*\)/g, "$1")
        .toLowerCase()
        .replace(/[^\p{L}\p{N}_\- ]/gu, "")
        .replaceAll(" ", "-");
      const seen = count.get(slug) ?? 0;
      count.set(slug, seen + 1);
      found.add(seen ? `${slug}-${seen}` : slug);
    }
    anchorCache.set(file, found);
  }
  return anchorCache.get(file);
}
for (const [file, { prose }] of documents) {
  for (const { text, line } of prose) {
    const visible = text.replace(/`[^`]*`/g, "``");
    const links = [
      ...visible.matchAll(/\]\(\s*<?([^)\s>]+)/g),
      ...visible.matchAll(/^\[[^\]]+\]:\s*<?([^\s>]+)/g),
    ];
    for (const [, link] of links) {
      if (/^[a-z][a-z+.-]*:/i.test(link)) continue;
      const [path, anchor] = link.split("#");
      const target = path ? relative(root, resolve(dirname(file), decodeURI(path))) : file;
      if (!existsSync(target || ".")) {
        fail("link", file, line, `missing target ${link}`);
      } else if (anchor && documents.has(target) && !anchors(target).has(anchor)) {
        fail("link", file, line, `missing anchor ${link}`);
      }
    }
  }
}

// Documented commands must name real recipes, scripts, packages and targets
const recipes = new Set(
  [...read("justfile").matchAll(/^([a-z][\w-]*)(?:\s[^:\n]*)?:(?!=)/gm)].map((match) => match[1])
);
const packages = new Map(
  manifests
    .filter((file) => file.endsWith("package.json"))
    .map((file) => ({ ...JSON.parse(read(file)), dir: dirname(file) }))
    .map((json) => [json.name, json])
);
const crates = new Map();
// Outside the Cargo workspace; see the documentation findings.
const unloadable = new Set(["apps/management/src-tauri/Cargo.toml"]);
for (const manifest of manifests.filter(
  (file) => file.endsWith("Cargo.toml") && !unloadable.has(file)
)) {
  if ([...crates.values()].some((crate) => crate.manifest_path === resolve(manifest))) continue;
  // A failure here stops the check with Cargo's own error.
  const metadata = JSON.parse(
    execFileSync(
      "cargo",
      ["metadata", "--no-deps", "--format-version=1", "--manifest-path", manifest],
      { encoding: "utf8", maxBuffer: 1 << 26 }
    )
  );
  for (const crate of metadata.packages) crates.set(crate.name, crate);
}
const pnpmBuiltins = new Set(["add", "dlx", "exec", "install", "i", "rebuild", "why", "list"]);

function checkPnpm(args, dir, report) {
  const filters = [];
  let scope;
  let index = 0;
  for (; index < args.length && args[index].startsWith("-"); index++) {
    if (args[index] === "--filter" || args[index] === "-F") filters.push(args[++index]);
    else if (args[index] === "--dir" || args[index] === "-C") scope = args[++index];
  }
  const command = args[index] === "run" ? args[index + 1] : args[index];
  if (!command || (args[index] !== "run" && pnpmBuiltins.has(command))) return;
  const names = filters.map((name) => name.replace(/["']/g, "").replace(/(\.\.\.|\^)/g, ""));
  if (names.some((name) => /[*{]/.test(name) || name.startsWith("."))) return;
  if (names.length) {
    for (const name of names) {
      const target = packages.get(name);
      if (!target) report(`unknown pnpm package ${name}`);
      else if (!target.scripts?.[command] && !pnpmBuiltins.has(command))
        report(`${name} has no script ${command}`);
    }
    return;
  }
  const local = [...packages.values()].find((json) => json.dir === (scope ?? dir));
  if (!local?.scripts?.[command] && !packages.get("@ofsdk/monorepo").scripts[command])
    report(`no pnpm script ${command}`);
}

function checkCargo(args, report) {
  args = args.flatMap((arg) =>
    arg.startsWith("--") && arg.includes("=") ? arg.split(/=(.*)/s, 2) : [arg]
  );
  if (args[0]?.startsWith("+")) args = args.slice(1);
  if (args[0] === "nextest") args = ["test", ...args.slice(2)];
  const values = (...flags) =>
    args.flatMap((arg, index) => (flags.includes(arg) ? [args[index + 1]] : []));
  const end = args.indexOf("--");
  if (end >= 0) args = args.slice(0, end);
  if (!["build", "check", "test", "run", "clippy", "doc"].includes(args[0])) return;
  const selected = values("-p", "--package");
  for (const name of selected) if (!crates.has(name)) report(`unknown crate ${name}`);
  const scope = selected.length
    ? selected.map((name) => crates.get(name)).filter(Boolean)
    : [...crates.values()];
  if (!scope.length) return;
  for (const [flag, kind] of [
    ["--example", "example"],
    ["--test", "test"],
    ["--bin", "bin"],
  ]) {
    for (const name of values(flag)) {
      if (
        !scope.some((crate) => crate.targets.some((t) => t.name === name && t.kind.includes(kind)))
      )
        report(`unknown ${kind} target ${name}`);
    }
  }
  if (selected.length !== 1) return;
  for (const feature of values("--features", "-F").flatMap((list) => list.split(/[, ]+/))) {
    const name = feature.replace(/["']/g, "");
    if (name && !name.includes("/") && !(name in scope[0].features))
      report(`${selected[0]} has no feature ${name}`);
  }
}

for (const [file, { fences }] of documents) {
  for (const fence of fences.filter((f) => ["sh", "bash", "shell"].includes(f.lang))) {
    const script = fence.body.join("\n").replace(/\\\n/g, " ");
    let dir = dirname(file);
    for (const command of script.split(/\n|&&|;|\|\|?/)) {
      const words = command
        .replace(/(^|\s)#.*$/, "")
        .replace(/[()]/g, " ")
        .trim()
        .split(/\s+/);
      while (/^[A-Z_][A-Z0-9_]*=/.test(words[0])) words.shift();
      const [tool, ...args] = words;
      const report = (message) =>
        fail("command", file, fence.line, `${message} (${command.trim()})`);
      if (tool === "cd") dir = args[0];
      else if (tool === "just" && args[0] && !args[0].startsWith("-") && !recipes.has(args[0]))
        report(`unknown just recipe ${args[0]}`);
      else if (tool === "pnpm") checkPnpm(args, dir, report);
      else if (tool === "cargo") checkCargo(args, report);
    }
  }
}

// TypeScript examples must type-check against the built workspace declarations.
// Fragments can use names the reader supplies, so "cannot find name" is not an error.
if (!process.argv.includes("--no-examples")) {
  const ts = createRequire(resolve("apps/password-manager/package.json"))("typescript");
  const ignored = new Set([2304, 2552, 18004]);
  const scratch = [];
  const sources = new Map();
  for (const [file, { fences }] of documents) {
    // Only reader guides hold runnable examples; other files hold illustrations.
    if (!/(^|\/)README\.md$|(^|\/)docs\//.test(file)) continue;
    fences.forEach((fence, index) => {
      let code = fence.body.join("\n");
      if (fence.lang === "svelte")
        code = [...code.matchAll(/<script[^>]*>([\s\S]*?)<\/script>/g)].map((m) => m[1]).join("\n");
      else if (!["ts", "typescript"].includes(fence.lang)) return;
      if (!code.trim()) return;
      // Resolve imports from the owning package; other guides resolve them as the SDK does.
      let host = dirname(file);
      while (host !== "." && !existsSync(join(host, "package.json"))) host = dirname(host);
      if (host === ".") host = "packages/sdk";
      const out = join(host, ".docs-check");
      mkdirSync(out, { recursive: true });
      scratch.push(out);
      const path = resolve(out, `${file.replaceAll("/", "_")}.${index}.ts`);
      writeFileSync(path, `${code}\nexport {};\n`);
      sources.set(path, { file, line: fence.line });
    });
  }
  try {
    const program = ts.createProgram([...sources.keys()], {
      target: ts.ScriptTarget.ESNext,
      module: ts.ModuleKind.ESNext,
      moduleResolution: ts.ModuleResolutionKind.Bundler,
      lib: ["lib.esnext.d.ts", "lib.dom.d.ts", "lib.dom.iterable.d.ts"],
      noEmit: true,
      skipLibCheck: true,
      types: [],
      strict: false,
    });
    for (const diagnostic of ts.getPreEmitDiagnostics(program)) {
      const source = diagnostic.file && sources.get(resolve(diagnostic.file.fileName));
      if (!source || ignored.has(diagnostic.code)) continue;
      const message = ts.flattenDiagnosticMessageText(diagnostic.messageText, " ");
      // SvelteKit supplies these modules to the reader's app.
      if (message.includes("'$app/")) continue;
      const { line } = diagnostic.file.getLineAndCharacterOfPosition(diagnostic.start);
      fail("example", source.file, source.line + line, `TS${diagnostic.code} ${message}`);
    }
  } finally {
    for (const dir of scratch)
      if (existsSync(dir) && statSync(dir).isDirectory())
        rmSync(dir, { recursive: true, force: true });
  }
}

if (errors.length) {
  console.error(errors.join("\n"));
  console.error(`\n${errors.length} documentation error(s)`);
  process.exit(1);
}
console.log(`Checked ${documents.size} Markdown files.`);
