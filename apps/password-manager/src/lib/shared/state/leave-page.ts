import { goto } from "$app/navigation";

interface HistoryEntries {
  readonly currentEntry: { readonly index: number } | null;
  entries(): { readonly url: string | null; readonly sameDocument: boolean }[];
}

/**
 * The address before the current page in browser history, if the browser reports it. Excludes a page
 * from an earlier load of the app, because Back to it loads the app again and locks the vault.
 */
function previousAddress(): string | undefined {
  // TypeScript 5.9 has no types for the Navigation API.
  const { navigation } = window as { navigation?: HistoryEntries };
  const index = navigation?.currentEntry?.index;
  const entry = index === undefined ? undefined : navigation?.entries()[index - 1];
  if (!entry?.url || !entry.sameDocument) return undefined;
  const { pathname, search } = new URL(entry.url);
  return pathname + search;
}

/**
 * Close the current page and do not keep it behind the next one. Goes back if the previous page is
 * `address` or one of `others`. Otherwise opens `address` in the place of the current page.
 */
export function leavePage(address: string, ...others: string[]): void {
  const previous = previousAddress();
  if (previous && [address, ...others].includes(previous)) history.back();
  else void goto(address, { replaceState: true });
}
