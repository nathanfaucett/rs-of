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
