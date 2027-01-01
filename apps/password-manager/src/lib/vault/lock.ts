import * as v from "valibot";
import { app } from "$lib/app";

// Consumers:
// - LockSettings.svelte (UI)
// - vault.svelte.ts (state machine, session)
// - routes/(app)/layout/NavSidebar.svelte (lock button)
// - routes/(app)/settings/security/+page.svelte (lock button)

export const LockSettingsSchema = v.strictObject({
  timeoutMinutes: v.union([v.picklist([1, 5, 15, 30]), v.literal(0)]),
});
export type LockSettings = v.InferOutput<typeof LockSettingsSchema>;
export const DEFAULT_LOCK_SETTINGS: LockSettings = { timeoutMinutes: 5 };

export function isBrowserSession(settings: LockSettings): boolean {
  return settings.timeoutMinutes === 0;
}

export const LOCK_TIMEOUT_OPTIONS = [
  { value: 0, label: "Browser session (lock on close)" },
  { value: 1, label: "1 minute" },
  { value: 5, label: "5 minutes" },
  { value: 15, label: "15 minutes" },
  { value: 30, label: "30 minutes" },
] as const;

const settingKey = (subject: string) => `lock-policy:${subject}`;

export async function loadLockPolicy(subject: string): Promise<LockSettings> {
  const value = await app.local.get(settingKey(subject));
  return value === undefined ? DEFAULT_LOCK_SETTINGS : v.parse(LockSettingsSchema, value);
}

export function saveLockPolicy(subject: string, value: LockSettings, guard: () => void) {
  const settings = v.parse(LockSettingsSchema, value);
  return app.local.update((transaction) => {
    guard();
    return transaction.set(settingKey(subject), settings);
  });
}

export function createInactivityLock(
  onlock: () => void,
  timeProvider: () => number = () => Date.now()
) {
  let deadline: number | null = null;
  let duration = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;

  function stop() {
    clearTimeout(timer);
    deadline = null;
  }

  function check() {
    if (deadline === null || timeProvider() < deadline) return false;
    stop();
    onlock();
    return true;
  }

  function schedule() {
    if (deadline === null) return;
    timer = setTimeout(() => {
      if (!check()) schedule();
    }, deadline - timeProvider());
  }

  return {
    start(settings: LockSettings, resumeDeadline?: number) {
      duration = v.parse(LockSettingsSchema, settings).timeoutMinutes * 60_000;
      stop();
      if (duration === 0) return;
      deadline = resumeDeadline ?? timeProvider() + duration;
      if (!check()) schedule();
    },
    check,
    deadline: () => deadline,
    activity() {
      if (deadline === null || check()) return;
      deadline = timeProvider() + duration;
    },
    stop,
  };
}
