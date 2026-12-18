/**
 * Minimal Manifest V3 declarations for the extension surfaces. The project adds
 * no @types/chrome dependency, so only the APIs in use are declared here.
 */

declare namespace chrome {
  namespace action {
    function getBadgeText(details: { tabId: number }): Promise<string>;
    function setBadgeText(details: { tabId: number; text: string }): Promise<void>;
  }
  namespace tabs {
    function query(queryInfo: {
      url?: string;
    }): Promise<NonNullable<runtime.MessageSender["tab"]>[]>;
    function get(tabId: number): Promise<NonNullable<runtime.MessageSender["tab"]>>;
    const onUpdated: {
      addListener(
        listener: (tabId: number, change: { status?: string; url?: string }) => void
      ): void;
    };
    const onRemoved: { addListener(listener: (tabId: number) => void): void };
  }
  namespace runtime {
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
