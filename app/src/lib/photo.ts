// Photos picked or taken with the phone. They are scaled down before they become
// attachments: a camera picture is 12 MP or more, and Android hands it to the app
// as a JSON list of numbers (see `body_bytes` in lib.rs). HEIC is turned into JPEG,
// which every Joplin client can show. JPEG photos keep their EXIF data, GPS included
// (the owner's choice: notes may use the position one day).

import { withExif } from "./exif.ts";

/** Longest side of a stored photo, in pixels. */
export const PHOTO_MAX = 2560;
const JPEG_QUALITY = 0.88;

export function fitSize(width: number, height: number, max = PHOTO_MAX): { width: number; height: number } {
  const scale = Math.min(1, max / Math.max(width, height));
  return { width: Math.max(1, Math.round(width * scale)), height: Math.max(1, Math.round(height * scale)) };
}

export type PhotoKind = "jpeg" | "heic" | "other";

/** Pickers do not always set the MIME type: the extension is the fallback. */
export function photoKind(type: string, name: string): PhotoKind {
  const ext = /\.([a-z0-9]+)$/i.exec(name)?.[1].toLowerCase() ?? "";
  if (/^image\/hei[cf]/i.test(type) || (!type && /^hei[cf]$/.test(ext))) return "heic";
  if (/^image\/jpe?g$/i.test(type) || (!type && /^jpe?g$/.test(ext))) return "jpeg";
  return "other";
}

/** A readable name: cameras call every picture "image.jpg" (iOS) or "JPEG_…" (Android). */
export function photoName(name: string, stamp: string, kind: PhotoKind): string {
  const generic = !name || /^image\.\w+$/i.test(name) || /^JPEG_\d+_/.test(name);
  const base = generic ? `photo-${stamp}` : name.replace(/\.[^.]+$/, "");
  const ext = kind === "other" ? (/\.([a-z0-9]+)$/i.exec(name)?.[1].toLowerCase() ?? "png") : "jpg";
  // Brackets would end the Markdown image's alt text.
  return `${base.replace(/[[\]]/g, "")}.${ext}`;
}

async function decode(file: Blob): Promise<{ img: HTMLImageElement; release: () => void }> {
  const url = URL.createObjectURL(file);
  const img = new Image();
  img.src = url;
  try {
    await img.decode();
  } catch (e) {
    URL.revokeObjectURL(url);
    throw e;
  }
  return { img, release: () => URL.revokeObjectURL(url) };
}

/** The file to attach: JPEG and HEIC photos fitted to PHOTO_MAX, anything else as it is. */
export async function preparePhoto(file: File, stamp: string): Promise<File> {
  const kind = photoKind(file.type, file.name);
  const name = photoName(file.name, stamp, kind);
  if (kind === "other") return new File([file], name, { type: file.type });
  const original = () => new File([file], name, { type: "image/jpeg" });
  let decoded;
  try {
    decoded = await decode(file);
  } catch {
    if (kind === "heic") throw "IMAGE_FORMAT";
    return original();
  }
  const { img, release } = decoded;
  try {
    const size = fitSize(img.naturalWidth, img.naturalHeight);
    if (kind === "jpeg" && size.width === img.naturalWidth && size.height === img.naturalHeight) return original();
    // Drawing an <img> applies the EXIF rotation, so the copy needs none.
    const canvas = document.createElement("canvas");
    canvas.width = size.width;
    canvas.height = size.height;
    const ctx = canvas.getContext("2d");
    if (!ctx) throw "IMAGE_FORMAT";
    ctx.drawImage(img, 0, 0, size.width, size.height);
    const blob = await new Promise<Blob | null>((done) => canvas.toBlob(done, "image/jpeg", JPEG_QUALITY));
    if (!blob) throw "IMAGE_FORMAT";
    const scaled = new Uint8Array(await blob.arrayBuffer());
    const bytes = kind === "jpeg" ? withExif(scaled, new Uint8Array(await file.arrayBuffer())) : scaled;
    return new File([bytes as Uint8Array<ArrayBuffer>], name, { type: "image/jpeg" });
  } finally {
    release();
  }
}
