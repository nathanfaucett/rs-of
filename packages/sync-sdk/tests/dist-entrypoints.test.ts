import { expect, it } from "vitest";

it.each(["browser", "node"] as const)("loads the dist %s entry point", async (name) => {
  const module = await import(`../dist/${name}.js`);
  expect(module).toBeDefined();
});

it("exports the Resource lifecycle from the browser and root entry points", async () => {
  const browser = await import("../dist/browser.js");
  const root = await import("../dist/index.js");
  expect(browser.createSqlResourceSync).toBeTypeOf("function");
  expect(root.createSqlResourceSync).toBe(browser.createSqlResourceSync);
  expect(browser.activateSqlSync).toBeTypeOf("function");
  expect(browser.startSqlResourceSync).toBeTypeOf("function");
  expect(root.startSqlResourceSync).toBe(browser.startSqlResourceSync);
});

it("exports the consent-based first upload from the dist browser entry point", async () => {
  const browser = await import("../dist/browser.js");
  expect(browser.createSqlFirstUpload).toBeTypeOf("function");
  expect(browser.activateSqlSync).toBeTypeOf("function");
});

it("exports consent-based SQL restore from the dist browser entry point", async () => {
  const browser = await import("../dist/browser.js");
  expect(browser.createSqlRestore).toBeTypeOf("function");
});

it("exports the named SQL watcher from the dist browser entry point", async () => {
  const browser = await import("../dist/browser.js");
  expect(browser.watchSqlNamedSync).toBeTypeOf("function");
});
