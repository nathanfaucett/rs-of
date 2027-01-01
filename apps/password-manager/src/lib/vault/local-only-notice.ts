import { app } from "$lib/app";

const settingKey = (vaultId: string) => `local-only-notice-dismissed:${vaultId}`;

export async function localOnlyNoticeDismissed(vaultId: string): Promise<boolean> {
  return (await app.local.get(settingKey(vaultId))) === true;
}

export function dismissLocalOnlyNotice(vaultId: string): Promise<void> {
  return app.local.update((settings) => settings.set(settingKey(vaultId), true));
}
