// Keeps a photo's EXIF data (date, camera, GPS position) when it is scaled down:
// a canvas writes JPEG files without it.

const ORIENTATION = 0x0112;
const EXIF_HEADER = [0x45, 0x78, 0x69, 0x66, 0, 0]; // "Exif\0\0"

/** The JPEG's EXIF segment (marker and length included), or null. */
export function exifSegment(jpeg: Uint8Array): Uint8Array | null {
  if (jpeg[0] !== 0xff || jpeg[1] !== 0xd8) return null;
  for (let i = 2; i + 4 <= jpeg.length && jpeg[i] === 0xff; ) {
    const marker = jpeg[i + 1];
    if (marker === 0xda || marker === 0xd9) return null; // image data: no more headers
    const length = (jpeg[i + 2] << 8) | jpeg[i + 3];
    const end = i + 2 + length;
    if (length < 2 || end > jpeg.length) return null;
    if (marker === 0xe1 && EXIF_HEADER.every((b, k) => jpeg[i + 4 + k] === b)) return jpeg.slice(i, end);
    i = end;
  }
  return null;
}

/**
 * The same segment for a picture already turned upright: orientation 1, and no
 * embedded thumbnail (it would still be the old one, and sideways).
 * Null when the data does not read as EXIF.
 */
export function uprightExif(segment: Uint8Array): Uint8Array | null {
  const out = segment.slice();
  const tiff = 4 + EXIF_HEADER.length;
  const view = new DataView(out.buffer, out.byteOffset, out.byteLength);
  try {
    const order = view.getUint16(tiff);
    const little = order === 0x4949;
    if (!little && order !== 0x4d4d) return null;
    if (view.getUint16(tiff + 2, little) !== 42) return null;
    const ifd = tiff + view.getUint32(tiff + 4, little);
    const count = view.getUint16(ifd, little);
    for (let k = 0; k < count; k++) {
      const entry = ifd + 2 + k * 12;
      // A SHORT is stored in the first two bytes of the value field.
      if (view.getUint16(entry, little) === ORIENTATION) view.setUint16(entry + 8, 1, little);
    }
    view.setUint32(ifd + 2 + count * 12, 0, little); // no second image directory
    return out;
  } catch {
    return null; // offsets outside the segment
  }
}

/** `jpeg` with the EXIF of `original`, or `jpeg` itself when there is none to keep. */
export function withExif(jpeg: Uint8Array, original: Uint8Array): Uint8Array {
  const segment = exifSegment(original);
  const exif = segment && uprightExif(segment);
  if (!exif || jpeg[0] !== 0xff || jpeg[1] !== 0xd8) return jpeg;
  const out = new Uint8Array(jpeg.length + exif.length);
  out.set(jpeg.subarray(0, 2));
  out.set(exif, 2);
  out.set(jpeg.subarray(2), 2 + exif.length);
  return out;
}
