/**
 * Open state of the shared Settings dialog. Every layout hosts one dialog for
 * the whole app, so any button on any page can open it.
 */
class SettingsDialogState {
  open = $state(false);

  show(): void {
    this.open = true;
  }

  hide(): void {
    this.open = false;
  }
}

export const settingsDialog = new SettingsDialogState();
