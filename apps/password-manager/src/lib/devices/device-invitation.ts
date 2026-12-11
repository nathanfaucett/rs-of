import { parsePairingFragment } from "@ofsdk/sdk";

export function isLocalHttp(url: URL): boolean {
  return url.protocol === "http:" && ["localhost", "127.0.0.1", "[::1]"].includes(url.hostname);
}

export function readInvitation(value: string, settingsUrl: URL) {
  const url = new URL(value);
  if (
    url.origin !== settingsUrl.origin ||
    url.pathname.replace(/\/$/, "") !== settingsUrl.pathname.replace(/\/$/, "") ||
    (url.protocol !== "https:" && !isLocalHttp(url)) ||
    url.username ||
    url.password ||
    url.search
  ) {
    throw new Error("Invalid pairing link for this app");
  }
  const invitation = parsePairingFragment(url.hash);
  if (!invitation) throw new Error("Invalid pairing invitation");
  return invitation;
}

export function signalingUrl(value: string): string {
  try {
    const url = new URL(value.trim());
    if (
      (url.protocol === "wss:" ||
        (url.protocol === "ws:" && ["localhost", "127.0.0.1", "[::1]"].includes(url.hostname))) &&
      !url.username &&
      !url.password &&
      !url.search &&
      !url.hash &&
      url.pathname === "/v1/ws"
    )
      return url.href;
  } catch {
    // Do not echo the URL.
  }
  throw new Error("Enter a secure signaling URL ending in /v1/ws");
}
