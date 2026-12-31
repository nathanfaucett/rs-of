import { appName, checkAppId } from "./app-names.js";
import { DeviceSync, type DeviceSyncOptions } from "./device-sync.js";
import { LocalSettings } from "./local-settings.js";
import { getBrowserPeerStore } from "./peer-store.js";

/** One app on an origin. Its ID separates its data from every other app there. */
export class OfflineApp {
  readonly id: string;
  /** Small settings for this device, which never sync. */
  readonly local: LocalSettings;

  constructor(id: string) {
    this.id = checkAppId(id);
    this.local = new LocalSettings(this.name("local"));
  }

  /** The name for a database, File System, lock, channel, or storage key. */
  name(purpose: string, key?: string): string {
    return appName(this.id, purpose, key);
  }

  /** This browser profile's stable device ID in this app. */
  async deviceId(): Promise<string> {
    return (await getBrowserPeerStore(this.id)).identity.publicKey;
  }

  /** Starts device sync from the saved Room. Without one, it waits until the User pairs. */
  syncDevices(options: DeviceSyncOptions): DeviceSync {
    return new DeviceSync(this.id, options);
  }
}

/** The ID holds lowercase letters, digits, and hyphens. It must be unique on the origin. */
export function createOfflineApp({ id }: { id: string }): OfflineApp {
  return new OfflineApp(id);
}
