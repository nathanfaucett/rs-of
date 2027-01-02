import type { FileSystem } from "@ofsdk/file-system";
import { expect, type Page } from "@playwright/test";

declare global {
  interface Window {
    fs: FileSystem;
    fingerprint(path: string, bytes: Uint8Array): Promise<PhotoFingerprint>;
  }
}

type PhotoFingerprint = { path: string; size: number; sha256: string };

export function writeImages(page: Page, set: string, seed: number, minBytes = 1) {
  return page.evaluate(
    async ({ set, seed, minBytes }) => {
      const width = 3400;
      const height = 2400;
      const canvas = new OffscreenCanvas(width, height);
      const context = canvas.getContext("2d");
      if (!context) throw new Error("Could not create the corpus canvas");
      const pixels = context.createImageData(width, height);
      const files = [];
      let total = 0;
      // Use camera-sized, textured test images so the JPEG encoder produces multi-MiB files.
      for (let i = 0; i < 36 && total < minBytes; i++) {
        const horizon = height * (0.4 + (i % 9) / 40);
        for (let y = 0, p = 0; y < height; y++) {
          for (let x = 0; x < width; x++, p += 4) {
            seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
            const light = 32 + (seed >>> 25) + Math.floor((x + y) / 96);
            pixels.data[p] = light + (y < horizon ? 6 : 24);
            pixels.data[p + 1] = light + (y < horizon ? 34 : 42);
            pixels.data[p + 2] = light + (y < horizon ? 62 : 4);
            pixels.data[p + 3] = 255;
          }
        }
        context.putImageData(pixels, 0, 0);
        const jpeg = await canvas.convertToBlob({ type: "image/jpeg", quality: 0.94 });
        if (jpeg.type !== "image/jpeg") throw new Error(`Expected JPEG, got ${jpeg.type}`);
        const bytes = new Uint8Array(await jpeg.arrayBuffer());
        const path = `images/${set}/${i}.jpg`;
        files.push(await window.fingerprint(path, bytes));
        await window.fs.client().write(path, bytes);
        total += bytes.byteLength;
      }
      return files;
    },
    { set, seed, minBytes }
  );
}

export async function expectFiles(page: Page, files: PhotoFingerprint[]) {
  const actual = await page.evaluate(
    async (paths) => {
      const fingerprints = [];
      for (const path of paths) {
        fingerprints.push(await window.fingerprint(path, await window.fs.client().read(path)));
      }
      return fingerprints;
    },
    files.map(({ path }) => path)
  );
  expect(actual).toEqual(files);
}
