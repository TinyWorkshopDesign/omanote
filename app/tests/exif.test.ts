import { exifSegment, uprightExif, withExif } from "../src/lib/exif.ts";
import assert from "node:assert/strict";

/** A JPEG header with orientation 6, a GPS pointer and a thumbnail directory. */
function photo(little: boolean): Uint8Array {
  const tiff = new Uint8Array(60);
  const v = new DataView(tiff.buffer);
  v.setUint16(0, little ? 0x4949 : 0x4d4d);
  v.setUint16(2, 42, little);
  v.setUint32(4, 8, little);
  v.setUint16(8, 2, little);
  v.setUint16(10, 0x0112, little); // orientation
  v.setUint16(12, 3, little);
  v.setUint32(14, 1, little);
  v.setUint16(18, 6, little);
  v.setUint16(22, 0x8825, little); // GPS directory
  v.setUint16(24, 4, little);
  v.setUint32(26, 1, little);
  v.setUint32(30, 40, little);
  v.setUint32(34, 50, little); // second directory: the thumbnail
  v.setUint16(40, 0xabcd, little); // GPS data
  const head = [0x45, 0x78, 0x69, 0x66, 0, 0];
  const length = 2 + head.length + tiff.length;
  const app0 = [0xff, 0xe0, 0, 4, 1, 2];
  return Uint8Array.from([0xff, 0xd8, ...app0, 0xff, 0xe1, length >> 8, length & 255, ...head, ...tiff, 0xff, 0xda, 0, 2, 9, 9]);
}

const bare = Uint8Array.from([0xff, 0xd8, 0xff, 0xda, 0, 2, 7, 0xff, 0xd9]);

for (const little of [true, false]) {
  const original = photo(little);
  const before = original.slice();
  const out = withExif(bare, original);
  assert.deepEqual(original, before, "the original is not touched");
  const seg = exifSegment(out)!;
  const v = new DataView(seg.buffer, seg.byteOffset);
  const t = 10;
  assert.equal(v.getUint16(t + 18, little), 1, "upright");
  assert.equal(v.getUint32(t + 30, little), 40, "GPS pointer kept");
  assert.equal(v.getUint16(t + 40, little), 0xabcd, "GPS data kept");
  assert.equal(v.getUint32(t + 34, little), 0, "thumbnail dropped");
  assert.deepEqual([...out.subarray(0, 2)], [0xff, 0xd8]);
  assert.deepEqual([...out.subarray(out.length - (bare.length - 2))], [...bare.subarray(2)], "picture intact");
}

// Nothing to keep, or nothing readable: the picture comes back as it is.
assert.equal(withExif(bare, bare), bare);
assert.equal(exifSegment(Uint8Array.from([1, 2, 3])), null);
assert.equal(exifSegment(new Uint8Array()), null);
const broken = photo(true).slice();
new DataView(broken.buffer).setUint32(8 + 10 + 4, 0xffffff, true); // directory far outside
assert.equal(uprightExif(exifSegment(broken)!), null);
assert.equal(withExif(bare, broken), bare);
for (let n = 0; n < 90; n++) withExif(bare, photo(false).slice(0, n)); // cut short anywhere: never throws

console.log("exif ok");
