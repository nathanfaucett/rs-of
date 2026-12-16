/**
 * Attachment: SQL owns the metadata and Entry references; the offline-first
 * File System owns the immutable image bytes at a derived content path.
 */

export interface Attachment {
  id: string;
  logId: string;
  entryId: string | null;
  /**
   * The image field this Attachment belongs to. Immutable: removal of the
   * Attachment row is the reference, so a Concurrent edit cannot relive it.
   */
  fieldId: string;
  /** File System path of the immutable content, e.g. attachments/<id>.webp */
  path: string;
  mediaType: string;
  sizeBytes: number;
  width: number | null;
  height: number | null;
  caption: string | null;
  createdAt: string;
}

export const attachmentsRoot = "logger-attachments";
export const attachmentsDir = "attachments";

export function attachmentPath(id: string, mediaType: string): string {
  const ext = mediaType === "image/png" ? "png" : mediaType === "image/jpeg" ? "jpg" : "webp";
  return `${attachmentsDir}/${id}.${ext}`;
}

export function validateAttachment(attachment: Attachment): string[] {
  const issues: string[] = [];
  if (!attachment.id) issues.push("Attachment needs a stable id.");
  if (!attachment.fieldId) issues.push("Attachment needs its image field.");
  if (!attachment.logId) issues.push("Attachment needs a Log id.");
  if (!attachment.path.startsWith(`${attachmentsDir}/`))
    issues.push("Attachment path must live under attachments/.");
  if (!attachment.mediaType.startsWith("image/"))
    issues.push("Attachment media type must be an image.");
  if (!Number.isInteger(attachment.sizeBytes) || attachment.sizeBytes <= 0)
    issues.push("Attachment size must be a positive integer.");
  return issues;
}
