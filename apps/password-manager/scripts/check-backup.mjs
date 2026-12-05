import assert from "node:assert/strict";
import { webcrypto } from "node:crypto";

export async function download(page) {
  const pending = page.waitForEvent("download");
  await page.getByRole("button", { name: "Download encrypted backup", exact: true }).click();
  const file = await pending;
  const stream = await file.createReadStream();
  const chunks = [];
  for await (const chunk of stream) chunks.push(chunk);
  return Buffer.concat(chunks).toString("utf8");
}

async function backupKey(envelope, password) {
  const material = await webcrypto.subtle.importKey(
    "raw",
    new TextEncoder().encode(password),
    "PBKDF2",
    false,
    ["deriveKey"]
  );
  return webcrypto.subtle.deriveKey(
    {
      name: "PBKDF2",
      hash: "SHA-512",
      iterations: 600000,
      salt: Buffer.from(envelope.kdf.salt, "base64"),
    },
    material,
    { name: "AES-GCM", length: 256 },
    false,
    ["decrypt"]
  );
}

async function recordKey(envelope, password) {
  const wrappingKey = await backupKey(envelope, password);
  if (envelope.version !== 5) return wrappingKey;
  const rawKey = await webcrypto.subtle.decrypt(
    {
      name: "AES-GCM",
      iv: Buffer.from(envelope.accountKeyEnvelope.wrappedAccountKey.nonce, "base64"),
    },
    wrappingKey,
    Buffer.from(envelope.accountKeyEnvelope.wrappedAccountKey.ciphertext, "base64")
  );
  return webcrypto.subtle.importKey("raw", rawKey, { name: "AES-GCM" }, false, [
    "encrypt",
    "decrypt",
  ]);
}

export async function payload(backup, password) {
  const envelope = JSON.parse(backup);
  const key = await recordKey(envelope, password);
  const additionalData = new TextEncoder().encode(
    JSON.stringify([
      "password-manager/encrypted-backup",
      envelope.version,
      "PBKDF2",
      "SHA-512",
      600000,
      envelope.kdf.salt,
      "AES-256-GCM",
      ...(envelope.version === 5
        ? [
            [
              envelope.accountKeyEnvelope.version,
              envelope.accountKeyEnvelope.kdf.algorithm,
              envelope.accountKeyEnvelope.kdf.iterations,
              envelope.accountKeyEnvelope.kdf.salt,
              envelope.accountKeyEnvelope.wrappedAccountKey.ciphertext,
              envelope.accountKeyEnvelope.wrappedAccountKey.nonce,
              ...(envelope.accountKeyEnvelope.asymmetricKeys
                ? [
                    [
                      envelope.accountKeyEnvelope.asymmetricKeys.publicKey,
                      envelope.accountKeyEnvelope.asymmetricKeys.encryptedPrivateKey.ciphertext,
                      envelope.accountKeyEnvelope.asymmetricKeys.encryptedPrivateKey.nonce,
                    ],
                  ]
                : []),
            ],
          ]
        : []),
    ])
  );
  const plaintext = await webcrypto.subtle.decrypt(
    {
      name: "AES-GCM",
      iv: Buffer.from(envelope.nonce, "base64"),
      additionalData,
    },
    key,
    Buffer.from(envelope.ciphertext, "base64")
  );
  return JSON.parse(new TextDecoder().decode(plaintext));
}

export async function logicalPayload(backup, password) {
  const data = await payload(backup, password);
  const key = await recordKey(JSON.parse(backup), password);
  const decode = async (record, additionalData) =>
    JSON.parse(
      new TextDecoder().decode(
        await webcrypto.subtle.decrypt(
          {
            name: "AES-GCM",
            iv: Buffer.from(record.nonce, "base64"),
            ...(additionalData ? { additionalData: Buffer.from(additionalData) } : {}),
          },
          key,
          Buffer.from(record.ciphertext, "base64")
        )
      )
    );
  return {
    items: await Promise.all(data.secrets.map((record) => decode(record))),
    folders: await Promise.all((data.folders ?? []).map((record) => decode(record))),
    settings: data.lockSettings
      ? await decode(
          JSON.parse(data.lockSettings),
          `password-manager/lock-settings/v1/${data.meta.id}`
        )
      : { timeoutMinutes: 5 },
  };
}

export async function checkBackupRestore(browser, origin) {
  const password = "synthetic-backup-password-07";
  const itemPassword = "synthetic-backup-item-password-07";
  const privateNote = "PRIVATE-RECOVERY-NOTE 日本語 📝";
  const backups = [];
  const errors = [];
  const source = await browser.newContext({ acceptDownloads: true });
  source.on("weberror", () => errors.push("Source browser error"));
  try {
    const page = await source.newPage();
    page.setDefaultTimeout(15000);
    await page.goto(origin);
    await page.getByText("Offline ready", { exact: true }).waitFor();
    await source.setOffline(true);
    for (const populated of [false, true]) {
      const name = populated ? "Recovery populated v2" : "Recovery empty v2";
      await page.getByRole("button", { name: "Create new vault", exact: true }).click();
      await page.getByLabel("Vault name", { exact: true }).fill(name);
      await page.getByLabel("Master password", { exact: true }).fill(password);
      await page.getByLabel("Confirm password", { exact: true }).fill(password);
      await page.getByRole("button", { name: "Create vault", exact: true }).click();

      await page.getByRole("button", { name: "Settings", exact: true }).click();
      await page.getByLabel("Lock after inactivity", { exact: true }).selectOption("15");
      await page.getByRole("button", { name: "Save lock settings", exact: true }).click();
      await page.getByText("Lock settings saved.", { exact: true }).waitFor();
      await page.getByRole("button", { name: "Vault", exact: true }).click();

      if (populated) {
        await page.getByRole("button", { name: "New item", exact: true }).click();
        await page.getByRole("menuitem", { name: "New login", exact: true }).click();
        await page.getByLabel("Name", { exact: true }).fill("Synthetic recovery Login");
        await page.getByLabel("Username", { exact: true }).fill("synthetic-recovery-user-07");
        await page.getByLabel("Password", { exact: true }).fill(itemPassword);
        await page.getByLabel("Confirm password", { exact: true }).fill(itemPassword);
        await page.getByRole("button", { name: "Create item", exact: true }).click();

        await page.getByRole("button", { name: "New item", exact: true }).click();
        await page.getByRole("menuitem", { name: "New secure note", exact: true }).click();
        await page.getByLabel("Name", { exact: true }).fill("Synthetic recovery Note");
        await page.getByLabel("Notes", { exact: true }).fill(privateNote);
        await page.getByRole("button", { name: "Create item", exact: true }).click();

        await page.getByRole("button", { name: "New folder", exact: true }).click();
        await page.getByLabel("Folder name", { exact: true }).fill("Private/日本語");
        await page.getByRole("button", { name: "Save folder", exact: true }).click();
        await page.getByText("Folder created.", { exact: true }).waitFor();
        const folderId = await page
          .getByLabel("Folder filter", { exact: true })
          .locator("option")
          .filter({ hasText: "Private/日本語" })
          .getAttribute("value");
        assert.ok(folderId, "Created folder must appear in the filter");
        await page.getByRole("button", { name: "Synthetic recovery Login", exact: true }).click();
        await page.getByLabel("Move to folder", { exact: true }).selectOption(folderId);
        await page.getByRole("button", { name: "Move item", exact: true }).click();
        await page.getByText("Item moved.", { exact: true }).waitFor();
      }

      await page.getByRole("button", { name: "Settings", exact: true }).click();
      const backup = await download(page);
      for (const plaintext of [name, password, itemPassword, privateNote])
        assert.ok(!backup.includes(plaintext), "Encrypted download must not expose plaintext");
      backups.push({ backup, expected: await payload(backup, password), populated });
      await page.getByRole("button", { name: "Lock vault", exact: true }).click();
    }
  } finally {
    await source.close();
  }

  const destination = await browser.newContext({ acceptDownloads: true });
  destination.on("weberror", () => errors.push("Destination browser error"));
  try {
    const page = await destination.newPage();
    page.setDefaultTimeout(15000);
    await page.goto(origin);
    await page.getByText("Offline ready", { exact: true }).waitFor();
    await destination.setOffline(true);
    await page.reload();
    assert.equal(await page.getByText("Existing vaults", { exact: true }).count(), 0);

    for (const { backup, expected, populated } of backups) {
      await page.getByRole("button", { name: "Restore encrypted backup", exact: true }).click();
      await page.getByLabel("Encrypted backup file", { exact: true }).setInputFiles({
        name: "encrypted-backup.json",
        mimeType: "application/json",
        buffer: Buffer.from(backup),
      });
      await page.getByLabel("Backup master password", { exact: true }).fill("wrong-password");
      await page.getByRole("button", { name: "Validate backup", exact: true }).click();
      await page.getByText(/Wrong password or invalid encrypted backup/).waitFor();
      await page.getByLabel("Backup master password", { exact: true }).fill(password);
      await page.getByRole("button", { name: "Validate backup", exact: true }).click();
      const status = await page.getByRole("status").innerText();
      assert.match(status, new RegExp(`Validated encrypted backup[.] ID: ${expected.meta.id}`));
      assert.ok(!status.includes(expected.name), "Vault name must stay private before unlock");
      await page.getByRole("button", { name: "Restore vault", exact: true }).click();
      await page.getByText(new RegExp(`Restore verified[.] ID: ${expected.meta.id}`)).waitFor();
      assert.equal(await page.getByText(expected.name, { exact: true }).count(), 0);
      await page.reload();
      await page.getByRole("button", { name: new RegExp(expected.meta.id) }).click();
      await page.getByLabel("Master password", { exact: true }).fill(password);
      await page.getByRole("button", { name: "Unlock", exact: true }).click();
      assert.equal(
        await page.getByRole("heading", { name: expected.name, exact: true }).count(),
        1
      );

      await page.getByRole("button", { name: "Settings", exact: true }).click();
      assert.equal(
        await page.getByLabel("Lock after inactivity", { exact: true }).inputValue(),
        "15"
      );
      const restoredBackup = await download(page);
      assert.deepEqual(await payload(restoredBackup, password), expected);
      if (populated) {
        const note = page.getByRole("button", { name: "Vault", exact: true });
        await note.click();
        await page.getByRole("button", { name: "Synthetic recovery Login", exact: true }).click();
        await page.getByRole("button", { name: "Show Password", exact: true }).press("Enter");
        await page.getByText(itemPassword, { exact: true }).waitFor();
        await page.getByRole("button", { name: "Close details", exact: true }).click();
        await page.getByRole("button", { name: "Synthetic recovery Note", exact: true }).click();
        await page.getByRole("button", { name: "Show Notes", exact: true }).press("Enter");
        await page.getByText(privateNote, { exact: true }).waitFor();
        const folderFilter = page.getByLabel("Folder filter", { exact: true });
        const folder = await folderFilter
          .locator("option")
          .filter({ hasText: "Private/日本語" })
          .getAttribute("value");
        assert.ok(folder, "Restored folder must be listed");
        await folderFilter.selectOption(folder);
      }
      await page.getByRole("button", { name: "Lock vault", exact: true }).click();
    }
    assert.deepEqual(errors, []);
    console.log(
      "PASS: v2 vault, v5 encrypted backup, offline clean-profile restore, and post-unlock recovery"
    );
  } finally {
    await destination.close();
  }
}
