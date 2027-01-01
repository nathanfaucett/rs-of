/** The address of a saved website, if it is safe to open or fill. Credentials can hide the real host. */
export function webUrl(value: string): URL | null {
  const authority = /^https?:\/\/([^/\\?#]+)/i.exec(value)?.[1];
  if (!authority || authority.includes("@") || /[\s\\\p{Cc}]/u.test(value)) return null;
  return URL.parse(value);
}
