// What src/image.ts takes as a profile photo, and what it strips from one.

import { describe, expect, it } from "vitest";
import { safeImage } from "../src/image";
import { chunk, frame, join, jpeg, png, pngSized, riffChunk, segment, tiff, vp8, vp8l, vp8x, webp, type Entry } from "./photo-files";

const CRC_6 = [214, 103, 75, 105];
const text = (b: Uint8Array) => String.fromCharCode(...b);
const picture = vp8();

describe("a JPEG", () => {
  it("loses EXIF, XMP, comments, IPTC and a JFIF thumbnail, and keeps what decoding needs", () => {
    const file = jpeg(
      join(
        segment(0xe0, join("JFIF\0", [1, 2, 0, 0, 1, 0, 1, 1, 1], "thumbSECRET")),
        segment(0xe0, "JFXX\0SECRET"),
        segment(0xe1, "Exif\0\0SECRET-gps"),
        segment(0xe1, "http://ns.adobe.com/xap/1.0/\0SECRET"),
        segment(0xe2, "MPF\0SECRET"),
        segment(0xe2, "ICC_PROFILE\0colours"),
        segment(0xed, "Photoshop 3.0\0SECRET"),
        segment(0xee, join("Adobe", [0, 100, 0, 0, 0, 0, 1])),
        segment(0xef, "SECRET"),
        segment(0xfe, "SECRET comment"),
      ),
    );
    const got = safeImage(file)!;
    expect(got.type).toBe("image/jpeg");
    expect(text(got.bytes)).not.toContain("SECRET");
    expect(text(got.bytes)).toContain("ICC_PROFILE");
    expect(text(got.bytes)).toContain("Adobe");
    const jfif = segment(0xe0, join("JFIF\0", [1, 2, 0, 0, 1, 0, 1, 0, 0]));
    expect(got.bytes).toEqual(jpeg(join(jfif, segment(0xe2, "ICC_PROFILE\0colours"), segment(0xee, join("Adobe", [0, 100, 0, 0, 0, 0, 1])))));
  });

  it("leaves behind what follows its end, and metadata between scans", () => {
    expect(safeImage(join(jpeg(), "SECRET trailer"))!.bytes).toEqual(jpeg());
    const clean = jpeg();
    const between = join(clean.subarray(0, -2), segment(0xfe, "SECRET"), [0xff, 0xd9]);
    expect(safeImage(between)!.bytes).toEqual(clean);
  });

  it("is refused when cut short or malformed", () => {
    const file = jpeg();
    for (let n = 0; n < file.length; n++) expect(safeImage(file.subarray(0, n)), `cut at ${n}`).toBeNull();
    expect(safeImage(join([0xff, 0xd8, 0xff, 0xd9]))).toBeNull();
    expect(safeImage(join([0xff, 0xd8], "junk", [0xff, 0xd9]))).toBeNull();
    expect(safeImage(join([0xff, 0xd8], segment(0xf7, "x"), [0xff, 0xd9]))).toBeNull();
  });
});

describe("a PNG", () => {
  it("loses text, time, eXIf and unknown ancillary chunks", () => {
    const file = png(
      chunk("gAMA", "gggg"),
      chunk("tEXt", "Author\0SECRET"),
      chunk("zTXt", "SECRET"),
      chunk("iTXt", "XML:com.adobe.xmp\0SECRET"),
      chunk("tIME", "SECRET!"),
      chunk("eXIf", "SECRET"),
      chunk("prVt", "SECRET"),
    );
    const got = safeImage(join(file, "SECRET trailer"))!;
    expect(got.type).toBe("image/png");
    expect(got.bytes).toEqual(png(chunk("gAMA", "gggg")));
  });

  it("is refused when animated, cut short or malformed", () => {
    const file = png();
    for (let n = 0; n < file.length; n++) expect(safeImage(file.subarray(0, n)), `cut at ${n}`).toBeNull();
    expect(safeImage(png(chunk("acTL", "12345678")))).toBeNull();
    expect(safeImage(png(chunk("CrIt", "x")))).toBeNull();
    expect(safeImage(join([0x89], "PNG\r\n\x1a\n", chunk("IDAT", "x"), chunk("IEND")))).toBeNull();
  });
});

describe("a WebP", () => {
  it("loses EXIF and XMP, with the header's flags and sizes put right", () => {
    const file = webp(vp8x(0x2c), riffChunk("ICCP", "colours"), picture, riffChunk("EXIF", "SECRET"), riffChunk("XMP ", "SECRET"), riffChunk("junk", "SECRET"));
    const got = safeImage(join(file, "SECRET trailer"))!;
    expect(got.type).toBe("image/webp");
    expect(got.bytes).toEqual(webp(vp8x(0x20), riffChunk("ICCP", "colours"), picture));
    expect(safeImage(webp(vp8l()))!.bytes).toEqual(webp(vp8l()));
  });

  it("is refused when animated, cut short or malformed", () => {
    const file = webp(vp8x(0), picture);
    for (let n = 0; n < file.length; n++) expect(safeImage(file.subarray(0, n)), `cut at ${n}`).toBeNull();
    expect(safeImage(webp(vp8x(0x02), picture))).toBeNull();
    expect(safeImage(webp(vp8x(0), riffChunk("ANIM", "123456"), riffChunk("ANMF", "frame")))).toBeNull();
    expect(safeImage(webp(vp8x(0)))).toBeNull();
    expect(safeImage(webp(picture, picture))).toBeNull();
  });
});

it("tells a type by the bytes: a GIF, HTML or nothing is not a photo", () => {
  for (const v of ["GIF89a\x01\0\x01\0\0\0\0;", "<!doctype html><p>hi</p>", ""]) expect(safeImage(join(v))).toBeNull();
});

describe("orientation", () => {
  const turn = (value: number): Entry => ({ tag: 0x0112, type: 3, count: 1, value });
  /** An EXIF block as a camera writes one: orientation among a description, a GPS directory and a thumbnail. */
  const camera = (little: boolean, value: number) =>
    tiff(
      little,
      [{ tag: 0x010e, type: 2, count: 7, value: 62 }, turn(value), { tag: 0x8825, type: 4, count: 1, value: 70 }, { tag: 0x0201, type: 4, count: 1, value: 80 }],
      "SECRET text SECRET-gps SECRET-thumbnail",
    );
  const minimal = (value: number) => tiff(false, [turn(value)]);
  const exifMark = (block: Uint8Array) => join("Exif\0\0", block);
  const jfif = segment(0xe0, join("JFIF\0", [1, 2, 0, 0, 1, 0, 1, 0, 0]));

  /** Each format with `block` as its EXIF, and as it should come out with `kept` (null: none). */
  const formats = (block: Uint8Array) => ({
    jpeg: {
      file: jpeg(segment(0xe1, exifMark(block))),
      out: (kept: Uint8Array | null) => jpeg(kept ? segment(0xe1, exifMark(kept)) : undefined),
    },
    "jpeg with JFIF": {
      file: jpeg(join(jfif, segment(0xe1, exifMark(block)))),
      out: (kept: Uint8Array | null) => jpeg(join(jfif, kept ? segment(0xe1, exifMark(kept)) : [])),
    },
    png: { file: png(chunk("eXIf", block)), out: (kept: Uint8Array | null) => (kept ? png(chunk("eXIf", kept)) : png()) },
    webp: {
      file: webp(vp8x(0x08), picture, riffChunk("EXIF", block)),
      out: (kept: Uint8Array | null) => (kept ? webp(vp8x(0x08), picture, riffChunk("EXIF", kept)) : webp(vp8x(0), picture)),
    },
  });
  /** PNG's test chunks carry no CRC, a new eXIf does: compare without it. */
  const noCrc = (b: Uint8Array) => {
    const out = b.slice();
    const at = text(out).indexOf("eXIf");
    if (out[0] === 0x89 && at > 0) out.fill(0, at + 4 + 26, at + 8 + 26);
    return out;
  };

  it("is all that is left of an EXIF block, in every format and either byte order", () => {
    for (const little of [true, false]) {
      for (const value of [2, 6, 8]) {
        for (const [what, { file, out }] of Object.entries(formats(camera(little, value)))) {
          expect(noCrc(safeImage(file)!.bytes), `${what} ${little} ${value}`).toEqual(out(minimal(value)));
        }
      }
    }
  });

  it("gives a new PNG chunk a CRC a decoder accepts", () => {
    const out = safeImage(png(chunk("eXIf", camera(true, 6))))!.bytes;
    const at = text(out).indexOf("eXIf");
    // From zlib's crc32 of "eXIf" and the minimal block for 6.
    expect(Array.from(out.subarray(at + 30, at + 34))).toEqual(CRC_6);
  });

  it("is written as nothing when upright, missing, out of range or unreadable, and the photo is still taken", () => {
    const bad: Record<string, Uint8Array> = {
      upright: camera(true, 1),
      zero: camera(true, 0),
      nine: camera(false, 9),
      missing: tiff(true, [{ tag: 0x010e, type: 2, count: 1, value: 0 }]),
      "wrong type": tiff(true, [{ ...turn(6), type: 4 }]),
      "huge count": tiff(true, [{ ...turn(6), count: 0xffffffff }]),
      "directory past the end": tiff(true, [turn(6)], "", 0xfffffff0),
      "directory inside the header": tiff(false, [turn(6)], "", 0),
      "more entries claimed than there are": join("II", [42, 0, 8, 0, 0, 0, 0xff, 0xff]),
      "cut short": camera(true, 6).subarray(0, 20),
      "no byte order": join("XX", camera(true, 6).subarray(2)),
      empty: new Uint8Array(),
    };
    for (const [why, block] of Object.entries(bad)) {
      for (const [what, { file, out }] of Object.entries(formats(block))) {
        expect(safeImage(file)?.bytes, `${what}: ${why}`).toEqual(out(null));
      }
    }
  });

  it("is dropped from a WebP with no VP8X header, and read past a JPEG mark in one with it", () => {
    expect(safeImage(webp(picture, riffChunk("EXIF", camera(true, 6))))!.bytes).toEqual(webp(picture));
    expect(safeImage(webp(vp8x(0x08), picture, riffChunk("EXIF", exifMark(camera(true, 6)))))!.bytes).toEqual(
      webp(vp8x(0x08), picture, riffChunk("EXIF", minimal(6))),
    );
  });
});

describe("pixel size", () => {
  const sized: Record<string, (w: number, h: number) => Uint8Array> = {
    jpeg: (w, h) => jpeg(undefined, undefined, [w, h]),
    png: (w, h) => pngSized(w, h),
    "lossy webp": (w, h) => webp(vp8(w, h)),
    "lossless webp": (w, h) => webp(vp8l(w, h)),
    "extended webp": (w, h) => webp(vp8x(0, w, h), vp8(w, h)),
  };

  it("is taken up to 1024 on a side", () => {
    for (const [what, file] of Object.entries(sized)) expect(safeImage(file(1024, 1024)), what).not.toBeNull();
  });

  it("is refused over that or at zero, on either side", () => {
    for (const [what, file] of Object.entries(sized)) {
      expect(safeImage(file(1025, 1)), what).toBeNull();
      expect(safeImage(file(1, 1025)), what).toBeNull();
      // VP8X and VP8L store one less than the size, so they can't say zero.
      if (what === "lossless webp" || what === "extended webp") continue;
      expect(safeImage(file(0, 1)), what).toBeNull();
      expect(safeImage(file(1, 0)), what).toBeNull();
    }
  });

  it("is that of the frame decoded, not only of a small header", () => {
    expect(safeImage(webp(vp8x(0), vp8(4000, 4000)))).toBeNull();
    expect(safeImage(webp(vp8x(0), vp8l(4000, 4000)))).toBeNull();
    expect(safeImage(webp(vp8x(0, 160, 160), vp8(161, 160)))).toBeNull();
    // A second frame header, and the markers that can change the size later.
    expect(safeImage(jpeg(frame(4000, 4000)))).toBeNull();
    for (const marker of [0xdc, 0xde, 0xdf]) expect(safeImage(jpeg(segment(marker, join([0x0f, 0xa0]))))).toBeNull();
  });
});
