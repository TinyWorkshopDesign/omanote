import { fitSize, photoKind, photoName, PHOTO_MAX } from "../src/lib/photo.ts";
import assert from "node:assert/strict";

assert.deepEqual(fitSize(4080, 3072), { width: PHOTO_MAX, height: 1928 });
assert.deepEqual(fitSize(3072, 4080), { width: 1928, height: PHOTO_MAX });
assert.deepEqual(fitSize(800, 600), { width: 800, height: 600 });
assert.deepEqual(fitSize(100_000, 2), { width: PHOTO_MAX, height: 1 });

assert.equal(photoKind("image/jpeg", "a.jpg"), "jpeg");
assert.equal(photoKind("image/heic", "a.HEIC"), "heic");
assert.equal(photoKind("", "IMG_1.HEIF"), "heic");
assert.equal(photoKind("", "IMG_1.JPG"), "jpeg");
assert.equal(photoKind("image/png", "shot.png"), "other");
// The type wins over a misleading extension.
assert.equal(photoKind("image/png", "shot.jpg"), "other");

const stamp = "2026-11-30-08-00-00";
assert.equal(photoName("image.jpg", stamp, "jpeg"), `photo-${stamp}.jpg`);
assert.equal(photoName("JPEG_20261130_080000_123.jpg", stamp, "jpeg"), `photo-${stamp}.jpg`);
assert.equal(photoName("", stamp, "jpeg"), `photo-${stamp}.jpg`);
assert.equal(photoName("IMG_0042.HEIC", stamp, "heic"), "IMG_0042.jpg");
assert.equal(photoName("shot.png", stamp, "other"), "shot.png");
assert.equal(photoName("a[1].jpg", stamp, "jpeg"), "a1.jpg");

console.log("photo ok");
