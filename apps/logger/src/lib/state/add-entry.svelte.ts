/**
 * One-shot request to open the Add Entry dialog of a Log. The mobile bottom bar
 * lives in AppShell and the dialog lives in the Log page, so the bar posts the
 * request and the page consumes it.
 */
class AddEntryState {
  /** Log the pending Entry belongs to. */
  logId = $state<string | undefined>(undefined);
  /** Increments on each request; the Log page consumes the value. */
  request = $state(0);

  show(logId: string): void {
    this.logId = logId;
    this.request += 1;
  }

  /** Clears the consumed request so a remount of the page does not reopen it. */
  consume(): void {
    this.request = 0;
    this.logId = undefined;
  }
}

export const addEntry = new AddEntryState();
