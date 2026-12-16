/**
 * Attachment content storage. Image bytes live in the offline-first
 * `logger-attachments` File System (OPFS + IndexedDB); SQL owns only the
 * Attachment metadata and Entry references. Content is immutable: editing an
 * image creates a new Attachment identity and path.
 */

import { FileSystem } from "@ofsdk/file-system";
import { getBrowserPeerStore } from "@ofsdk/sdk";
import { maxImageBytes, newId } from "$lib/domain";
import {
  type Attachment,
  attachmentPath,
  attachmentsDir,
  attachmentsRoot,
} from "$lib/domain/attachment";

/** Bounded web-friendly import: max edge in pixels. */
export const maxImageEdge = 2048;

export interface ImportedImage {
  bytes: Uint8Array;
  mediaType: string;
  sizeBytes: number;
  width: number;
  height: number;
}

let fileSystem: Promise<FileSystem> | undefined;

/** Open the attachment store only when a caller needs image content. */
export function openAttachmentsFileSystem(): Promise<FileSystem> {
  fileSystem ??= (async () => {
    const { publicKey } = (await getBrowserPeerStore()).identity;
    const fs = await FileSystem.open(attachmentsRoot, { peerId: publicKey });
    await fs.createDir(attachmentsDir).catch(() => {}); // Already exists.
    return fs;
  })().catch((cause: unknown) => {
    fileSystem = undefined;
    throw cause;
  });
  return fileSystem;
}

/** Convert an imported image file to bounded web-friendly content. */
export async function importImageFile(file: File): Promise<ImportedImage> {
  if (!file.type.startsWith("image/")) {
    throw new Error(`"${file.name}" is not an image.`);
  }
  const bitmap = await createImageBitmap(file);
  try {
    const scale = Math.min(1, maxImageEdge / Math.max(bitmap.width, bitmap.height));
    const width = Math.max(1, Math.round(bitmap.width * scale));
    const height = Math.max(1, Math.round(bitmap.height * scale));
    const canvas = new OffscreenCanvas(width, height);
    const context = canvas.getContext("2d");
    if (!context) throw new Error("Could not create an image canvas.");
    context.drawImage(bitmap, 0, 0, width, height);
    const attempts: Array<[string, number]> = [
      ["image/webp", 0.85],
      ["image/webp", 0.7],
      ["image/jpeg", 0.8],
      ["image/jpeg", 0.6],
    ];
    let blob: Blob | undefined;
    for (const [type, quality] of attempts) {
      blob = await canvas.convertToBlob({ type, quality });
      if (blob.size <= maxImageBytes) break;
    }
    if (!blob || blob.size > maxImageBytes) {
      throw new Error(
        `Image is larger than the ${maxImageBytes / (1024 * 1024)} MiB per-image limit even after compression.`
      );
    }
    const bytes = new Uint8Array(await blob.arrayBuffer());
    return { bytes, mediaType: blob.type, sizeBytes: bytes.byteLength, width, height };
  } finally {
    bitmap.close();
  }
}

export interface NewAttachment {
  attachment: Attachment;
  bytes: Uint8Array;
}

/** Prepare (but do not persist) an attachment for one image field of an Entry draft. */
export async function prepareAttachment(
  logId: string,
  fieldId: string,
  entryId: string | null,
  file: File,
  caption: string,
  now: string
): Promise<NewAttachment> {
  const image = await importImageFile(file);
  const id = newId();
  const attachment: Attachment = {
    id,
    logId,
    entryId,
    fieldId,
    path: attachmentPath(id, image.mediaType),
    mediaType: image.mediaType,
    sizeBytes: image.sizeBytes,
    width: image.width,
    height: image.height,
    caption: caption.trim() ? caption.trim() : null,
    createdAt: now,
  };
  return { attachment, bytes: image.bytes };
}

/** Write immutable image bytes to the File System before SQL publishes a reference. */
export async function writeAttachmentContent(
  attachment: Attachment,
  bytes: Uint8Array
): Promise<void> {
  const fs = await openAttachmentsFileSystem();
  await fs.write(attachment.path, bytes);
}

export async function readAttachmentContent(path: string): Promise<Uint8Array | undefined> {
  try {
    return await (await openAttachmentsFileSystem()).read(path);
  } catch {
    return undefined; // content pending or unavailable; never a corrupt Entry
  }
}

/**
 * Permanently retire an immutable path. Unlike `delete`, this keeps durable
 * evidence when the bytes never arrived, so a late Delivery cannot restore the
 * content of a removed Attachment. Failures propagate.
 */
export async function retireAttachmentPath(path: string): Promise<void> {
  await (await openAttachmentsFileSystem()).retireFile(path);
}

export async function hasAttachmentContent(path: string): Promise<boolean> {
  try {
    await (await openAttachmentsFileSystem()).entry(path);
    return true;
  } catch {
    return false;
  }
}
