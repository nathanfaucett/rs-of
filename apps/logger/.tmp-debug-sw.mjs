import { chromium } from "playwright";

const browser = await chromium.launch();
const context = await browser.newContext();
const page = await context.newPage();
page.on("console", (msg) => console.log("[console]", msg.type(), msg.text().slice(0, 200)));
page.on("pageerror", (err) => console.log("[pageerror]", String(err).slice(0, 300)));
await page.goto("http://127.0.0.1:4173/");
await page.getByText("Offline ready", { exact: true }).waitFor();
await page.waitForFunction(() => navigator.serviceWorker.controller !== null);

// Create a blank log.
await page.getByLabel("Log name").fill("Debug log");
await page.getByRole("button", { name: "Create blank log" }).click();
await page.getByRole("heading", { name: "Debug log" }).waitFor();
console.log("log created, url:", page.url());

await context.setOffline(true);
const r = await page.reload();
console.log("reload:", r.fromServiceWorker() ? "fromSW" : "network");
await page.waitForTimeout(4000);
console.log("after reload url:", page.url());
console.log("body text:", (await page.locator("body").innerText()).slice(0, 300).replace(/\n/g, " | "));
const locks = await page.evaluate(() => navigator.locks.query());
console.log("locks:", JSON.stringify(locks));
await browser.close();
