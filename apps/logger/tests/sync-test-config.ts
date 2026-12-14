import { execFileSync } from "node:child_process";
import { basename, dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

export const repositoryRoot = resolve(dirname(fileURLToPath(import.meta.url)), "../../../");

// Mirror portless' host naming: inside a git worktree on a non-default
// branch, every app host is prefixed with the sanitized branch name.
function portlessWorktreePrefix(root: string): string {
  try {
    const git = (args: string[]) =>
      execFileSync("git", args, {
        cwd: root,
        encoding: "utf8",
        stdio: ["ignore", "pipe", "ignore"],
      }).trim();
    const list = git(["worktree", "list", "--porcelain"]);
    const count = list.split("\n").filter((line) => line.startsWith("worktree ")).length;
    if (count <= 1) return "";
    const gitDir = resolve(root, git(["rev-parse", "--git-dir"]));
    const commonDir = resolve(root, git(["rev-parse", "--git-common-dir"]));
    if (gitDir === commonDir) return "";
    const branch = git(["rev-parse", "--abbrev-ref", "HEAD"]);
    if (!branch || branch === "HEAD" || branch === "main" || branch === "master") return "";
    const segment = branch.split("/").pop() ?? "";
    const sanitized = segment
      .toLowerCase()
      .replace(/[^a-z0-9-]/g, "-")
      .replace(/-{2,}/g, "-")
      .replace(/^-+|-+$/g, "");
    return sanitized ? `${sanitized}.` : "";
  } catch {
    return "";
  }
}

const checkout = basename(repositoryRoot);
const hostPrefix =
  portlessWorktreePrefix(repositoryRoot) || (checkout === "of" ? "" : `${checkout}.`);
const { PORTLESS_PORT, OF_SYNC_PORT_BASE } = process.env;
const proxyPort = PORTLESS_PORT ?? "1355";
// Logger uses its own default port range so it never collides with the
// Password Manager sync suite (18420).
const basePort = Number(OF_SYNC_PORT_BASE ?? "18430");

export const nodePort = basePort;
export const managementPort = basePort + 1;
export const loggerPort = basePort + 2;

export function appOrigin(name: string): string {
  return `https://${hostPrefix}${name}.localhost:${proxyPort}`;
}

export const nodeOrigin = appOrigin("unified");
export const managementOrigin = appOrigin("management");
export const loggerOrigin = appOrigin("logger");
export const dataRoot = resolve(repositoryRoot, ".tmp/logger-real-sync");
