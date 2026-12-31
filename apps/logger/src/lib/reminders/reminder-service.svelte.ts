/**
 * Reminder service: consumes domain-calculated occurrences and delivers one
 * best-effort browser notification per occurrence while Logger is running.
 * The next occurrence is recomputed on start, schedule or time-zone changes,
 * focus, and visibility restoration. Closed periods never create a backlog,
 * and origin-local delivery state prevents duplicate delivery in one browser.
 */

import { app } from "$lib/app";
import { nextOccurrence, wallClockOf } from "$lib/domain";
import { loggerState } from "$lib/state/logger.svelte";
import {
  deliver,
  type NotificationPermissionState,
  permissionState,
  requestPermission,
} from "./notifications";

const deliveredKey = app.name("reminder-delivered");
const enabledKey = app.name("reminders-enabled");
const maxTimerDelay = 2_147_483_647; // setTimeout cap (~24.8 days)
const deliveredCap = 500;

type PendingReminder = {
  timer: ReturnType<typeof setTimeout>;
  occurrence: string;
  scheduleKey: string;
};

function readDelivered(): Record<string, string[]> {
  try {
    const raw = localStorage.getItem(deliveredKey);
    if (!raw) return {};
    const parsed: unknown = JSON.parse(raw);
    if (parsed && typeof parsed === "object" && !Array.isArray(parsed))
      return parsed as Record<string, string[]>;
  } catch {
    // Origin-local delivery state is best effort.
  }
  return {};
}

function writeDelivered(delivered: Record<string, string[]>): void {
  try {
    localStorage.setItem(deliveredKey, JSON.stringify(delivered));
  } catch {
    // Ignore: duplicate prevention degrades but logging is unaffected.
  }
}

class ReminderService {
  /** In-app next-reminder information per Log id (ISO instant or undefined). */
  nextByLogId = $state<Record<string, string | undefined>>({});
  permission = $state<NotificationPermissionState>(permissionState());
  enabled = $state(false);

  private timers = new Map<string, PendingReminder>();
  private started: boolean = false;

  async start(): Promise<void> {
    if (this.started) return;
    this.started = true;
    this.enabled = this.permission === "granted" && this.readEnabledFlag();
    window.addEventListener("focus", () => this.recompute());
    document.addEventListener("visibilitychange", () => {
      if (!document.hidden) this.recompute();
    });
    loggerState.onChange(() => this.recompute());
    try {
      await loggerState.start();
    } catch {
      // Local storage failure is surfaced by loggerState itself.
    }
    this.recompute();
  }

  private readEnabledFlag(): boolean {
    try {
      return localStorage.getItem(enabledKey) === "true";
    } catch {
      return false;
    }
  }

  /** Explicit user action: request permission and enable per-browser reminders. */
  async enable(): Promise<void> {
    this.permission = await requestPermission();
    this.enabled = this.permission === "granted";
    try {
      localStorage.setItem(enabledKey, this.enabled ? "true" : "false");
    } catch {
      // Ignore.
    }
    this.recompute();
  }

  disable(): void {
    this.enabled = false;
    try {
      localStorage.setItem(enabledKey, "false");
    } catch {
      // Ignore.
    }
    this.recompute();
  }

  /** Recalculate the next future occurrence per Log and re-arm timers. */
  private recompute(): void {
    const now = new Date().toISOString();
    const pending = this.timers;
    for (const { timer } of pending.values()) clearTimeout(timer);
    this.timers = new Map();

    const nextByLogId: Record<string, string | undefined> = {};
    for (const { id, name, schedule, timeZone } of loggerState.logs) {
      const next = schedule ? nextOccurrence(schedule, timeZone, now) : undefined;
      nextByLogId[id] = next;
      if (!schedule || !this.enabled || this.permission !== "granted") continue;

      // A wakeup can arrive before a late timer callback. Only deliver occurrences
      // already armed by this page for the same schedule and time zone.
      const scheduleKey = JSON.stringify([schedule, timeZone]);
      const previous = pending.get(id);
      if (previous?.scheduleKey === scheduleKey && previous.occurrence <= now) {
        this.deliverOnce(id, name, timeZone, previous.occurrence);
      }
      if (next) {
        const delay = Math.min(Date.parse(next) - Date.now(), maxTimerDelay);
        const timer = setTimeout(() => this.recompute(), delay);
        this.timers.set(id, { timer, occurrence: next, scheduleKey });
      }
    }
    this.nextByLogId = nextByLogId;
  }

  private deliverOnce(logId: string, logName: string, timeZone: string, occurrence: string): void {
    const delivered = readDelivered();
    const seen = delivered[logId] ?? [];
    if (!seen.includes(occurrence)) {
      delivered[logId] = [...seen, occurrence].slice(-deliveredCap);
      writeDelivered(delivered);
      deliver(
        `Reminder: ${logName}`,
        `Scheduled for ${wallClockOf(occurrence, timeZone)} (${timeZone}).`
      );
    }
  }
}

export const reminderService = new ReminderService();
