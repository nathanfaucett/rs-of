import { createRawSnippet, flushSync, mount, unmount } from "svelte";
import { expect, it } from "vitest";
import SecretDetail from "./SecretDetail.svelte";

it("labels missing and invalid timestamps without an invalid semantic time", async () => {
  const target = document.createElement("div");
  const component = mount(SecretDetail, {
    target,
    props: {
      record: {
        id: "00000000-0000-4000-8000-000000000001",
        kind: "login",
        name: "Synthetic login",
        favorite: false,
        uris: [],
        fields: [],
        history: [{ secret: "synthetic-password", changedAt: "2025-02-30T00:00:00Z" }],
        createdAt: "",
        updatedAt: "invalid",
      },
      canEdit: true,
      onedit: () => {},
      onclose: () => {},
      ondelete: () => {},
      folderAssignment: createRawSnippet(() => ({ render: () => "<div></div>" })),
    },
  });
  try {
    flushSync();
    expect([...target.querySelectorAll("p")].map((element) => element.textContent)).toEqual(
      expect.arrayContaining([
        "Created: Unknown",
        "Updated: Unknown",
        "Password changed at Unknown",
      ])
    );
    expect(target.querySelector("time")).toBeNull();
  } finally {
    await unmount(component);
  }
});

function launchLinks(uris: string[]) {
  const target = document.createElement("div");
  const component = mount(SecretDetail, {
    target,
    props: {
      record: {
        id: "00000000-0000-4000-8000-000000000001",
        kind: "login",
        name: "Synthetic login",
        favorite: false,
        uris: uris.map((uri) => ({ uri, match: null })),
        fields: [],
        history: [],
        createdAt: "2025-01-01T00:00:00Z",
        updatedAt: "2025-01-01T00:00:00Z",
      },
      canEdit: true,
      onedit: () => {},
      onclose: () => {},
      ondelete: () => {},
      folderAssignment: createRawSnippet(() => ({ render: () => "<div></div>" })),
    },
  });
  flushSync();
  const hrefs = [...target.querySelectorAll("a")].map((link) => link.href);
  void unmount(component);
  return hrefs;
}

it.each([
  ["example.test", "https://example.test/"],
  ["example.test/login?next=a:b", "https://example.test/login?next=a:b"],
  ["example.test:8443/login", "https://example.test:8443/login"],
  ["localhost:3000", "https://localhost:3000/"],
  ["192.0.2.1", "https://192.0.2.1/"],
  ["router", "https://router/"],
  ["bücher.test", "https://xn--bcher-kva.test/"],
  ["http://example.test/", "http://example.test/"],
  ["https://example.test/a", "https://example.test/a"],
])("launches %s as %s", (uri, href) => {
  expect(launchLinks([uri])).toEqual([href]);
});

it.each([
  "javascript:alert(1)",
  "JavaScript:alert(1)",
  "javascript:1",
  "data:text/html,synthetic",
  "file:///etc/passwd",
  "ftp://example.test",
  "androidapp://test.example",
  "mailto:user@example.test",
  "user@example.test",
  "https://bank.test@evil.test",
  "https://user:secret@example.test/",
  "example.test/a\\b",
  "tel:911",
  "//example.test",
  "/login",
  "example.test:port",
  "example.test\\@other.test",
  "example test",
  "^https://example.test/.*$",
])("does not launch %s", (uri) => {
  expect(launchLinks([uri])).toEqual([]);
});
