/**
 * Open state of the shared Create Log dialog. AppShell hosts one dialog for the
 * whole app, so any button on any page can open it.
 */
class CreateLogDialogState {
  open = $state(false);

  show(): void {
    this.open = true;
  }

  hide(): void {
    this.open = false;
  }
}

export const createLogDialog = new CreateLogDialogState();
