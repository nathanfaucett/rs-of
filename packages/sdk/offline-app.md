# Build an offline-first app

This guide builds a notes app. It keeps text in SQL, photos in a File System, and one setting in KV. Two devices then sync the notes and photos directly. You do not run a server.

## Set up

Create a Vite project in this workspace and add `@ofsdk/sdk`, `@ofsdk/sql`, and `@ofsdk/file-system`. The SDK brings KV. Serve the app over HTTPS, or on `localhost` during development.

The three packages load WASM files by relative URL. Keep Vite from moving them:

```ts
import { defineConfig } from "vite";

export default defineConfig({
  optimizeDeps: { exclude: ["@ofsdk/file-system", "@ofsdk/kv", "@ofsdk/sdk", "@ofsdk/sql"] },
  build: { target: "esnext" },
});
```

## The page

`index.html`:

```html
<!doctype html>
<html lang="en">
  <head>
    <meta charset="utf-8" />
    <title>Notes</title>
  </head>
  <body>
    <form id="add">
      <input id="text" aria-label="Note" required />
      <input id="photo" type="file" aria-label="Photo" />
      <button type="submit">Add</button>
    </form>
    <p id="message"></p>
    <ul id="notes"></ul>
    <button type="button" id="sort">Change order</button>
    <hr />
    <p id="status"></p>
    <button type="button" id="invite">Add a device</button>
    <button type="button" id="confirm" hidden>Approve this device</button>
    <button type="button" id="off">Turn off device sync</button>
    <p id="pairing"></p>
    <script type="module" src="./main.ts"></script>
  </body>
</html>
```

## The app

`main.ts`:

```ts
import { FileSystem } from "@ofsdk/file-system";
import {
  createOfflineApp,
  type PeerPairing,
  pairingQuery,
  pairingQueryKey,
  parsePairingQuery,
} from "@ofsdk/sdk";
import { Database } from "@ofsdk/sql";

const app = createOfflineApp({ id: "notes" });

// SQL: records
const database = await Database.open(app.name("records"));
const client = database.client();
await client.executeRaw(
  "CREATE TABLE IF NOT EXISTS notes (id TEXT PRIMARY KEY, text TEXT NOT NULL, photo TEXT)"
);

// File System: photos
const files = await FileSystem.open(app.name("photos"), { peerId: await app.deviceId() });
const photos = files.client();

// KV: settings for this device
const newestFirst = async () => (await app.local.get<boolean>("newest-first")) ?? false;

const element = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;

async function showNotes() {
  const order = (await newestFirst()) ? "DESC" : "ASC";
  const notes = await client.execute(
    `SELECT text, photo FROM notes ORDER BY text ${order}`,
    ({ text, photo }) => ({
      text: text?.type === "text" ? text.value : "",
      photo: photo?.type === "text" ? photo.value : undefined,
    })
  );
  const items = await Promise.all(
    notes.map(async ({ text, photo }) => {
      const item = document.createElement("li");
      const stored = photo !== undefined && (await photos.hasContent(photo).catch(() => false));
      item.textContent = stored ? `${text} (photo)` : text;
      return item;
    })
  );
  element("notes").replaceChildren(...items);
}

element<HTMLFormElement>("add").onsubmit = async (event) => {
  event.preventDefault();
  const form = event.target as HTMLFormElement;
  const text = element<HTMLInputElement>("text").value;
  const file = element<HTMLInputElement>("photo").files?.[0];
  const photo = file ? `${crypto.randomUUID()}.webp` : undefined;
  try {
    if (file && photo) await photos.write(photo, new Uint8Array(await file.arrayBuffer()));
    await client.executeRaw("INSERT INTO notes VALUES (?, ?, ?)", [
      { type: "text", value: crypto.randomUUID() },
      { type: "text", value: text },
      photo ? { type: "text", value: photo } : { type: "null" },
    ]);
    element("message").textContent = "";
    form.reset();
  } catch {
    // Another tab or a sync can commit first. Keep what the User typed.
    element("message").textContent = "The note was not saved. Try again.";
  }
};
element("sort").onclick = async () => {
  await app.local.update(async (settings) => {
    await settings.set("newest-first", !(await settings.get<boolean>("newest-first")));
  });
  await showNotes();
};
// A read that a commit interrupts fails, and that commit then starts a new one.
database.onCommit(() => void showNotes().catch(() => {}));
await showNotes();

// Device sync
const sync = app.syncDevices({
  sql: [{ database, records: [{ table: "notes", identity: "id", envelope: ["text", "photo"] }] }],
  files: [{ fileSystem: files, onSync: () => void showNotes().catch(() => {}) }],
});
sync.watch(({ state, stores }) => {
  element("status").textContent = [
    state,
    ...stores.map((store) => `${store.name}: ${store.state}`),
  ].join(", ");
});

function showPairing(pairing: PeerPairing) {
  pairing.watch((state) => {
    element("pairing").textContent =
      state.status === "review" ? `Check this code: ${state.publicKey}` : state.status;
    element("confirm").hidden = state.status !== "review";
  });
  element("confirm").onclick = () => pairing.confirm();
}

element("invite").onclick = async () => {
  if (!(await sync.room())) await sync.createRoom();
  const pairing = await sync.invite();
  showPairing(pairing);
  if (pairing.invitation) {
    const link = document.createElement("a");
    link.href = `${location.pathname}?${pairingQuery(pairing.invitation)}`;
    link.textContent = "Open this link on the other device";
    element("pairing").replaceChildren(link);
  }
};
element("off").onclick = async () => {
  const room = await sync.room();
  if (room) await sync.leaveRoom(room.revision);
};

const query = new URLSearchParams(location.search);
if (query.has(pairingQueryKey)) {
  history.replaceState(null, "", location.pathname);
  const invitation = parsePairingQuery(query);
  if (invitation) showPairing(await sync.accept(invitation));
}
```

Open the app in two browsers or on two devices. Select **Add a device** in the first one and open the link in the second one. Check the code on the first device and select **Approve this device**. Add a note on either device.

## What each part does

**Names.** `createOfflineApp({ id })` gives the app one ID. Every app on an origin shares its browser storage, so use `app.name(purpose, key?)` for each database, File System, lock, channel, and storage key. The result is `notes.records`. An ID contains only lowercase letters, digits, and hyphens.

**Where to keep data.** Records that the User edits go in SQL. Files go in the File System. Settings for this device go in `app.local`, a small KV database that never syncs. `app.local.update` runs one atomic change. It can run again when another tab commits first, so do not cause other effects inside it.

**Saves can fail.** Another tab or a running sync can commit while a statement runs. The statement then fails with a conflict and changes nothing. Keep what the User typed, as `onsubmit` does, and let them try again.

**What to sync.** `app.syncDevices` takes the open stores. `records` describes each SQL table: its ID column, and the `envelope` columns that must come from one device together when both devices edit a row. Pass `validate` to check incoming rows before they are applied. A sync brings a photo later than its note, so show notes that wait for one.

**Pairing.** Devices meet in a Room. The app keeps membership in a separate SQL database. `createRoom` makes one, and `invite` offers it to one device through a link or QR code. After confirmation, the new device receives the group from its inviter. Members exchange membership changes before app data. Any member can add or remove another device. A removed device keeps its copy. Offline members can still sync with it until they learn of the removal. `leaveRoom` turns sync off and keeps local data.

**Status.** `sync.watch` reports one state for the app and one for each store. Local work continues in every state:

| State        | Meaning                                                                   |
| ------------ | ------------------------------------------------------------------------- |
| `loading`    | The saved Room is not read yet.                                           |
| `off`        | There is no Room.                                                         |
| `idle`       | No other approved device is here.                                         |
| `connecting` | The app joins the Room or connects to a device.                           |
| `syncing`    | An exchange runs.                                                         |
| `synced`     | The last exchange of every store succeeded.                               |
| `blocked`    | A device was found, but the networks between the devices did not connect. |
| `signaling`  | The signaling server does not answer. Connected devices stay connected.   |
| `error`      | A store failed. The entry in `stores` holds the error.                    |

The SDK owns the Room, membership, connections, retries, and coordination between tabs. When the stores depend on the app's state, pass `open(room)` instead of `sql` and `files`. Use `bind` to choose what a new Room syncs, and `unpaired` to run another kind of sync only while there is no Room. The type declarations describe these options.

## Servers

Two devices need a place to find each other. The SDK uses the project's signaling server, `wss://of.nathanfaucett.com/signaling`, and public STUN servers. Your data does not pass through them. See [what they can see](direct-peer-transport.md#servers) and how to use your own.

Both devices must be open at the same time to sync. Some networks block direct connections; there is no relay. To sync devices that are not online together, or to add accounts and sharing, use [signed-in Storage](README.md#named-sql-sync).
