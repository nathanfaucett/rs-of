import { unsafeId } from "$lib/util/unsafeId";

export type DefaultNotificationType = "success" | "error" | "info" | "warning";

export interface Notification<T = DefaultNotificationType> {
  id: string;
  title: string;
  message?: string;
  type: T;
}

export interface CreateNotificationsOptions<T = DefaultNotificationType> {
  generateId?: () => string;
  defaultType?: T;
}

export function createNotifications<T = DefaultNotificationType>({
  generateId = unsafeId,
  defaultType = "error" as T,
}: CreateNotificationsOptions<T> = {}) {
  const notifications = $state<Notification<T>[]>([]);

  function add(title: string, type?: T, deleteAfterMS?: number): string;
  function add(title: string, message: string, type: T, deleteAfterMS?: number): string;
  function add(
    title: string,
    typeOrMessage: T | string = defaultType,
    deleteAfterMSOrType: number | T = 5000,
    deleteAfterMS = 5000,
  ): string {
    const id = generateId();
    let type: T;
    let message: string | undefined;
    let timeout: number;

    if (typeof typeOrMessage === "string" && typeof deleteAfterMSOrType !== "number") {
      // add(title, message, type, deleteAfterMS?)
      message = typeOrMessage;
      type = deleteAfterMSOrType as T;
      timeout = deleteAfterMS;
    } else {
      // add(title, type?, deleteAfterMS?)
      type = (typeof typeOrMessage === "string" ? defaultType : typeOrMessage) as T;
      timeout = typeof deleteAfterMSOrType === "number" ? deleteAfterMSOrType : 5000;
    }

    notifications.push({ id, title, message, type });
    if (timeout > 0) {
      setTimeout(() => remove(id), timeout);
    }
    return id;
  }

  function remove(id: string): void {
    const index = notifications.findIndex((notification) => notification.id === id);

    if (index !== -1) {
      notifications.splice(index, 1);
    }
  }

  return {
    get items() {
      return notifications;
    },
    add,
    remove,
  };
}
