/**
 * The Node origin the app signs in to. Defaults to the build-time
 * `PUBLIC_UNIFIED_ORIGIN`, but a person can point this browser profile at a
 * different Node from Settings. `discover()` in @ofsdk/sdk requires an origin,
 * so the override rejects paths, credentials, and non-HTTPS (except loopback).
 */

const defaultOrigin = "https://unified.localhost:1355";

export function normalizeNodeOrigin(value: string): string {
  const input = value.trim();
  let url: URL;
  try {
    url = new URL(input);
  } catch {
    throw new Error("Enter a valid Node URL, such as https://node.example.com");
  }
  const loopback = ["localhost", "127.0.0.1", "[::1]"].includes(url.hostname);
  if (!(url.protocol === "https:" || (url.protocol === "http:" && loopback))) {
    throw new Error("Use https for the Node URL. http works only for a local Node.");
  }
  if (url.username || url.password) {
    throw new Error("The Node URL cannot contain credentials");
  }
  if (url.pathname !== "/" || url.search || url.hash) {
    throw new Error("Enter the Node origin only, without a path");
  }
  return url.origin;
}

export function createNodeOriginPreference(storageKey: string) {
  /** The Node this browser profile is configured to use, override or default. */
  function nodeOrigin(envValue?: string): string {
    return loadNodeOrigin() ?? defaultNodeOrigin(envValue);
  }

  function defaultNodeOrigin(envValue?: string): string {
    if (!envValue) return defaultOrigin;
    try {
      return normalizeNodeOrigin(envValue);
    } catch {
      return defaultOrigin;
    }
  }

  /** The stored override, when one is set and valid. */
  function loadNodeOrigin(): string | undefined {
    if (typeof localStorage === "undefined") return undefined;
    const stored = localStorage.getItem(storageKey);
    if (stored === null) return undefined;
    try {
      return normalizeNodeOrigin(stored);
    } catch {
      localStorage.removeItem(storageKey);
      return undefined;
    }
  }

  /** Validate and store a Node origin override. Returns the normalized origin. */
  function saveNodeOrigin(value: string): string {
    const normalized = normalizeNodeOrigin(value);
    localStorage.setItem(storageKey, normalized);
    return normalized;
  }

  function clearNodeOrigin(): void {
    localStorage.removeItem(storageKey);
  }
  return { nodeOrigin, loadNodeOrigin, saveNodeOrigin, clearNodeOrigin };
}
