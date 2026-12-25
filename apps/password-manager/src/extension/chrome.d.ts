/**
 * Minimal Manifest V3 declarations for the extension surfaces. The project adds
 * no @types/chrome dependency, so only the APIs in use are declared here.
 */

declare namespace chrome {
  namespace windows {
    function create(options: {
      url: string;
      type: "popup";
      width?: number;
      height?: number;
    }): Promise<unknown>;
  }
  namespace action {
    function getBadgeText(details: { tabId: number }): Promise<string>;
    function setBadgeText(details: { tabId: number; text: string }): Promise<void>;
  }
  namespace tabs {
    function create(options: { url: string }): Promise<unknown>;
    function query(queryInfo: {
      url?: string;
      active?: boolean;
      lastFocusedWindow?: boolean;
    }): Promise<NonNullable<runtime.MessageSender["tab"]>[]>;
    function get(tabId: number): Promise<NonNullable<runtime.MessageSender["tab"]>>;
    function sendMessage(
      tabId: number,
      message: unknown,
      options: { documentId: string } | { frameId: number }
    ): Promise<unknown>;
    const onActivated: {
      addListener(listener: () => void): void;
      removeListener(listener: () => void): void;
    };
    const onUpdated: {
      addListener(listener: TabUpdateListener): void;
      removeListener(listener: TabUpdateListener): void;
    };
    type TabUpdateListener = (tabId: number, change: { status?: string; url?: string }) => void;
    const onRemoved: { addListener(listener: (tabId: number) => void): void };
  }
  namespace webNavigation {
    interface NavigationDetails {
      tabId: number;
      frameId: number;
      url: string;
    }
    interface NavigationEvent<T = NavigationDetails> {
      addListener(listener: (details: T) => void): void;
    }
    const onBeforeNavigate: NavigationEvent;
    const onErrorOccurred: NavigationEvent;
    const onHistoryStateUpdated: NavigationEvent;
    const onReferenceFragmentUpdated: NavigationEvent;
    const onCommitted: NavigationEvent<
      NavigationDetails & {
        documentId: string;
        documentLifecycle: string;
        transitionType: string;
        transitionQualifiers: string[];
      }
    >;
    function getFrame(details: { tabId: number; frameId: number }): Promise<{
      url: string;
      documentId: string;
      documentLifecycle: string;
    } | null>;
  }
  namespace alarms {
    function create(
      name: string,
      info: { when: number; persistAcrossSessions: boolean }
    ): Promise<void>;
    function clear(name: string): Promise<boolean>;
    function getAll(): Promise<{ name: string; scheduledTime: number; periodInMinutes?: number }[]>;
    const onAlarm: { addListener(listener: (alarm: { name: string }) => void): void };
  }
  namespace commands {
    function getAll(): Promise<{ name?: string; description?: string; shortcut?: string }[]>;
    const onCommand: {
      addListener(listener: (command: string, tab?: runtime.MessageSender["tab"]) => void): void;
    };
  }
  namespace contextMenus {
    function create(options: {
      id: string;
      title: string;
      contexts: ["editable"];
      documentUrlPatterns: string[];
    }): void;
    const onClicked: {
      addListener(
        listener: (
          info: {
            menuItemId: string | number;
            frameId?: number;
            pageUrl?: string;
            editable: boolean;
          },
          tab?: runtime.MessageSender["tab"]
        ) => void
      ): void;
    };
  }
  namespace storage {
    namespace session {
      function get(key: string): Promise<Record<string, unknown>>;
      function set(values: Record<string, unknown>): Promise<void>;
      function remove(key: string): Promise<void>;
    }
    namespace local {
      function get(key: string): Promise<Record<string, unknown>>;
      function set(values: Record<string, unknown>): Promise<void>;
    }
  }
  namespace runtime {
    const onInstalled: { addListener(listener: () => void): void };
    function getURL(path: string): string;
    function getManifest(): { version: string };
    const onStartup: { addListener(listener: () => void): void };
    const onSuspend: { addListener(listener: () => void): void };
    /** The extension identifier, which every sender check compares against. */
    const id: string;

    /** Set when the last call failed, for example when no context answers. */
    const lastError: { message?: string } | undefined;

    /** Chrome reports who sent a message. Only these fields are read. */
    interface MessageSender {
      /** The extension that receives the message. Undefined outside an extension. */
      id?: string;
      /** The page, frame, or extension page that sent the message. */
      url?: string;
      /** The tab of a content script sender. */
      tab?: { id?: number; url?: string; pendingUrl?: string };
      frameId?: number;
      documentId?: string;
      documentLifecycle?: string;
      origin?: string;
    }

    type MessageCallback = (response: unknown) => void;

    type MessageListener = (
      message: unknown,
      sender: MessageSender,
      sendResponse: (response: unknown) => void
    ) => boolean | undefined;

    interface MessageEvent {
      addListener(listener: MessageListener): void;
      removeListener(listener: MessageListener): void;
    }

    /** The message event of one extension surface. */
    const onMessage: MessageEvent;

    /** Sends one message to every other context of this extension. */
    function sendMessage(message: unknown): Promise<unknown>;
    function sendMessage(message: unknown, callback: MessageCallback): void;
  }
}
