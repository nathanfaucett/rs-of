/**
 * Reminder service: consumes domain-calculated occurrences and delivers one
 * best-effort browser notification per occurrence while Logger is running.
 * The next occurrence is recomputed on start, schedule or time-zone changes,
 * focus, and visibility restoration. Closed periods never create a backlog,
 * and origin-local delivery state prevents duplicate delivery in one browser.
 */

import { nextOccurrence, type ReminderSchedule, wallClockOf } from "$lib/domain";
import { loggerState } from "$lib/state/logger.svelte";
import {
  deliver,
  type NotificationPermissionState,
  permissionState,
  requestPermission,
} from "./notifications";

const deliveredKey = "logger:reminder-delivered";
const enabledKey = "logger:reminders-enabled";
const maxTimerDelay = 2_147_483_647; // setTimeout cap (~24.8 days)
const deliveredCap = 500;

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

  private timers = new Map<string, ReturnType<typeof setTimeout>>();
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
    for (const timer of this.timers.values()) clearTimeout(timer);
    this.timers.clear();
  }

  /** Recalculate the next future occurrence per Log and re-arm timers. */
  recompute(): void {
    const now = new Date().toISOString();
    const nextByLogId: Record<string, string | undefined> = {};
    for (const log of loggerState.logs) {
      const schedule = log.schedule;
      const next = schedule ? nextOccurrence(schedule, log.timeZone, now) : undefined;
      nextByLogId[log.id] = next;
      this.armTimer(log.id, log.name, log.timeZone, schedule, next);
    }
    this.nextByLogId = nextByLogId;
  }

  private armTimer(
    logId: string,
    logName: string,
    timeZone: string,
    schedule: ReminderSchedule | null,
    next: string | undefined
  ): void {
    const existing = this.timers.get(logId);
    if (existing !== undefined) {
      clearTimeout(existing);
      this.timers.delete(logId);
    }
    if (!schedule || !next || !this.enabled || this.permission !== "granted") return;
    const delay = Date.parse(next) - Date.now();
    if (delay <= 0) {
      void this.fire(logId, logName, timeZone, next);
      return;
    }
    const timer = setTimeout(
      () => void this.fire(logId, logName, timeZone, next),
      Math.min(delay, maxTimerDelay)
    );
    this.timers.set(logId, timer);
  }

  private async fire(
    logId: string,
    logName: string,
    timeZone: string,
    occurrence: string
  ): Promise<void> {
    const now = Date.now();
    // A capped long timer wakes early: only deliver once the occurrence is due.
    if (Date.parse(occurrence) > now) {
      this.recompute();
      return;
    }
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
    this.recompute();
  }
}

export const reminderService = new ReminderService();
