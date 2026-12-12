const prefix = "pm:device-label:";

/** User-assigned device labels stay local to this browser. */
export function deviceLabel(key: string): string {
  return localStorage.getItem(`${prefix}${key}`) ?? "";
}

export function setDeviceLabel(key: string, label: string): void {
  const name = `${prefix}${key}`;
  if (label.trim()) localStorage.setItem(name, label.trim());
  else localStorage.removeItem(name);
}
