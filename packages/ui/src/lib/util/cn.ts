import type { ClassValue } from "svelte/elements";

type ClassInput = ClassValue | null | undefined;

/**
 * Minimal class-merge utility. No third-party dependency.
 * Accepts strings, arrays, and conditional objects, and joins them.
 */
export function cn(...inputs: ClassInput[]): string {
  const classes: string[] = [];

  const push = (input: ClassInput): void => {
    if (!input) return;
    if (typeof input === "string") {
      classes.push(input);
    } else if (Array.isArray(input)) {
      for (const item of input) push(item);
    } else {
      for (const [key, value] of Object.entries(input)) {
        if (value) classes.push(key);
      }
    }
  };

  for (const input of inputs) push(input);
  return classes.join(" ");
}
