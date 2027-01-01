/**
 * The Node origin the app signs in to, if there is one. A build can supply it in
 * `PUBLIC_UNIFIED_ORIGIN`, and a person can point this browser profile at a
 * different Node from Settings. `discover()` in @ofsdk/sdk requires an origin,
 * so the override rejects paths, credentials, and non-HTTPS (except loopback).
 */

export function normalizeNodeOrigin(value: string): string {
  const input = value.trim();
  let url: URL;
  try {
    url = new URL(input);
  } catch {
    throw new Error("Enter a valid server URL, such as https://server.example.com");
  }
  const loopback = ["localhost", "127.0.0.1", "[::1]"].includes(url.hostname);
  if (!(url.protocol === "https:" || (url.protocol === "http:" && loopback))) {
    throw new Error("Use https for the server URL. http works only for a server on this device.");
  }
  if (url.username || url.password) {
    throw new Error("The server URL cannot contain credentials. Remove the username and password.");
  }
  if (url.pathname !== "/" || url.search || url.hash) {
    throw new Error("Enter only the server address, without a path");
  }
  return url.origin;
}

export function createNodeOriginPreference(storageKey: string) {
  /** The saved Node or the Node of the build. Undefined when neither is set and valid. */
  function nodeOrigin(envValue?: string): string | undefined {
    return loadNodeOrigin() ?? defaultNodeOrigin(envValue);
  }

  function defaultNodeOrigin(envValue?: string): string | undefined {
    if (!envValue) return undefined;
    try {
      return normalizeNodeOrigin(envValue);
    } catch {
      return undefined;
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
