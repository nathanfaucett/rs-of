import { chmod, mkdtemp, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, type Page, test } from "@playwright/test";
import {
  content,
  disposableAccounts,
  exportPassword,
  openEmptyProfile,
  seed,
  seedProfile,
} from "./bitwarden-cli";

const mode = process.env["OF_BW_MODE"];
const password = "synthetic-of-transfer-master";

async function expectPasswordProtected(path: string) {
  expect(JSON.parse(await readFile(path, "utf8"))).toMatchObject({
    encrypted: true,
    passwordProtected: true,
  });
}

async function transfer(
  page: Page,
  input: string,
  output: string,
  format: "csv" | "json" | "encrypted"
) {
  const encrypted = format === "encrypted";
  await page.getByRole("button", { name: "Create new vault" }).click();
  await page.getByLabel("Vault name").fill("Synthetic transfer vault");
  await page.getByLabel("Master password", { exact: true }).fill(password);
  await page.getByLabel("Confirm password").fill(password);
  await page.getByRole("button", { name: "Create vault", exact: true }).click();
  await page
    .getByRole("navigation", { name: "Main navigation" })
    .getByText("Tools", { exact: true })
    .click();
  await page.getByRole("link", { name: "Import items", exact: true }).click();
  await page.getByLabel("File format").selectOption(format);
  await page.getByLabel("Bitwarden file").setInputFiles(input);
  if (encrypted) await page.getByLabel("Export password", { exact: true }).fill(exportPassword);
  await page.getByRole("button", { name: "Import items", exact: true }).click();
  await expect(page.getByText("Import complete: 2 items, 1 folder.")).toBeVisible();

  const exportLink = page.getByRole("link", { name: "Export vault", exact: true });
  if (!(await exportLink.isVisible())) {
    await page
      .getByRole("navigation", { name: "Main navigation" })
      .getByText("Tools", { exact: true })
      .click();
  }
  await exportLink.click();
  await page.getByLabel("File format").selectOption(format);
  await page.getByLabel("Vault master password", { exact: true }).fill(password);
  if (encrypted) {
    await page.getByLabel("Export password", { exact: true }).fill(exportPassword);
    await page.getByLabel("Confirm export password", { exact: true }).fill(exportPassword);
  }
  const downloadable = page.waitForEvent("download");
  await page
    .getByRole("button", {
      name: encrypted ? "Download encrypted export" : "Download unencrypted export",
      exact: true,
    })
    .click();
  await (await downloadable).saveAs(output);
}

test("offline synthetic seed (not a released Bitwarden export)", async ({ page, context }) => {
  test.skip(mode !== "seed", "Set OF_BW_MODE=seed");
  const dir = await mkdtemp(join(tmpdir(), "of-bw-seed-"));
  try {
    const output = join(dir, "of.json");
    await page.goto("/");
    await expect(page.getByText("Offline ready", { exact: true })).toBeVisible();
    await context.setOffline(true);
    await transfer(page, fileURLToPath(seed), output, "json");
    expect(content(await readFile(output, "utf8"))).toEqual(content(await readFile(seed, "utf8")));
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
});

for (const format of ["json", "csv", "encrypted"] as const) {
  test(`released Bitwarden -> of -> released Bitwarden (${format})`, async ({ page, context }) => {
    test.skip(mode !== format, `Set OF_BW_MODE=${format}`);
    const { server, source, destination } = disposableAccounts(true);
    if (!destination) throw new Error("Destination account required");
    const dir = await mkdtemp(join(tmpdir(), "of-bw-live-"));
    try {
      const from = await openEmptyProfile(join(dir, "source"), server, source);
      const to = await openEmptyProfile(join(dir, "destination"), server, destination);
      await seedProfile(from, fileURLToPath(seed));
      const encrypted = format === "encrypted";
      const extension = format === "csv" ? "csv" : "json";
      const input = join(dir, `bw.${extension}`);
      const output = join(dir, `of.${extension}`);
      const exportArgs = [
        "export",
        "--format",
        encrypted ? "encrypted_json" : format,
        "--output",
        input,
      ];
      if (encrypted) exportArgs.push("--password", exportPassword);
      await from(exportArgs);
      if (encrypted) await expectPasswordProtected(input);
      await page.goto("/");
      await expect(page.getByText("Offline ready", { exact: true })).toBeVisible();
      await context.setOffline(true);
      await transfer(page, input, output, format);
      const importArgs = ["import", `bitwarden${extension}`, output];
      if (encrypted) {
        await expectPasswordProtected(output);
        importArgs.push("--passwordenv", "OF_BW_TEST_PASSWORD");
      }
      await to(importArgs, encrypted ? exportPassword : undefined);
      await to(["sync"]);
      expect(content(await to(["export", "--raw", "--format", "json"]))).toEqual(
        content(await readFile(seed, "utf8"))
      );
    } finally {
      await rm(dir, { recursive: true, force: true });
    }
  });
}

test("generate released Bitwarden fixtures without the of transfer", async () => {
  test.skip(mode !== "generate", "Set OF_BW_MODE=generate");
  const { server, source } = disposableAccounts(false);
  const dir = await mkdtemp(join(tmpdir(), "of-bw-generate-"));
  const exports = await mkdtemp(join(tmpdir(), "of-bw-fixtures-"));
  try {
    const from = await openEmptyProfile(join(dir, "source"), server, source);
    await seedProfile(from, fileURLToPath(seed));
    for (const [format, filename] of [
      ["json", "bitwarden.json"],
      ["csv", "bitwarden.csv"],
      ["encrypted_json", "bitwarden-password-protected.json"],
    ] as const) {
      const output = join(exports, filename);
      const args = ["export", "--format", format, "--output", output];
      if (format === "encrypted_json") args.push("--password", exportPassword);
      await from(args);
      await chmod(output, 0o600);
    }
    await expectPasswordProtected(join(exports, "bitwarden-password-protected.json"));
    console.log(`Synthetic Bitwarden fixtures: ${exports}`);
  } catch (error) {
    await rm(exports, { recursive: true, force: true });
    throw error;
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
});
