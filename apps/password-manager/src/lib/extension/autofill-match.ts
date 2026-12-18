import { RE2JS } from "re2js";
import { getDomain } from "tldts";
import { searchItems } from "$lib/vault/secrets/search";
import type { Login, Secret } from "$lib/vault/secrets/secret";

export type AutofillItemSummary = { id: string; name: string; username: string | null };

export function webUrl(value: string): URL | null {
  const authority = /^https?:\/\/([^/\\?#]+)/i.exec(value)?.[1];
  if (!authority || authority.includes("@") || /[\s\\\p{Cc}]/u.test(value)) return null;
  return URL.parse(value);
}

function matchesRegex(page: URL, pattern: string): boolean {
  if (pattern.length > 512 || page.href.length > 8192) return false;
  // A rule must name one host before it can match any part of the URL.
  const authority = /^\^https?(?:\?)?:\/\/((?:[a-z\d.-]|\\\.)+(?::\d+)?)\//i.exec(pattern)?.[1];
  if (authority?.replaceAll("\\.", ".").toLowerCase() !== page.host) return false;

  try {
    return RE2JS.compile(pattern).test(page.href);
  } catch {
    return false;
  }
}

function matchRank(page: URL, rule: Login["uris"][number]): number {
  if (rule.match === "regex") return matchesRegex(page, rule.uri) ? 3 : Infinity;
  const saved = webUrl(rule.uri);
  if (!saved) return Infinity;

  switch (rule.match ?? "domain") {
    case "exact":
      return saved.href === page.href ? 0 : Infinity;
    case "host":
      return saved.host === page.host ? 1 : Infinity;
    case "domain": {
      const domain = getDomain(saved.hostname, { allowPrivateDomains: true });
      return saved.hostname === page.hostname ||
        (domain !== null && domain === getDomain(page.hostname, { allowPrivateDomains: true }))
        ? 2
        : Infinity;
    }
    case "startsWith":
      return saved.origin === page.origin && page.href.startsWith(saved.href) ? 3 : Infinity;
    default:
      return Infinity;
  }
}

export function matchAutofillItems(
  pageUrl: string,
  items: readonly Secret[]
): AutofillItemSummary[] {
  const page = webUrl(pageUrl);
  if (!page) return [];

  return searchItems(items, { text: "", kind: "login", favoritesOnly: false, sort: "favorites" })
    .flatMap((item) => {
      if (item.kind !== "login") return [];
      const rank = item.uris.reduce(
        (best, rule) => Math.min(best, matchRank(page, rule)),
        Infinity
      );
      return Number.isFinite(rank) ? [{ item, rank }] : [];
    })
    .sort((a, b) => a.rank - b.rank)
    .map(({ item }) => ({ id: item.id, name: item.name, username: item.username ?? null }));
}
