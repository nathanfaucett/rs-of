import { expect, it } from "vitest";
import { createNotifications } from "../index";

it("keeps the requested tone for notices with or without a message", () => {
  const notices = createNotifications();
  notices.add("Ready for offline use", "success", 0);
  notices.add("Update", "Close all tabs", "info", 0);
  expect(notices.items.map(({ type }) => type)).toEqual(["success", "info"]);
});
