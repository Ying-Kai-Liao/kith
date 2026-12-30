// What src/image.ts takes as a profile photo, and what it strips from one.

import { describe, expect, it } from "vitest";
import { safeImage } from "../src/image";
import { chunk, join, jpeg, png, riffChunk, segment, vp8x, webp } from "./photo-files";

const text = (b: Uint8Array) => String.fromCharCode(...b);
const vp8 = riffChunk("VP8 ", "frame");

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
    const file = webp(vp8x(0x2c), riffChunk("ICCP", "colours"), vp8, riffChunk("EXIF", "SECRET"), riffChunk("XMP ", "SECRET"), riffChunk("junk", "SECRET"));
    const got = safeImage(join(file, "SECRET trailer"))!;
    expect(got.type).toBe("image/webp");
    expect(got.bytes).toEqual(webp(vp8x(0x20), riffChunk("ICCP", "colours"), vp8));
    expect(safeImage(webp(riffChunk("VP8L", "lossless")))!.bytes).toEqual(webp(riffChunk("VP8L", "lossless")));
  });

  it("is refused when animated, cut short or malformed", () => {
    const file = webp(vp8x(0), vp8);
    for (let n = 0; n < file.length; n++) expect(safeImage(file.subarray(0, n)), `cut at ${n}`).toBeNull();
    expect(safeImage(webp(vp8x(0x02), vp8))).toBeNull();
    expect(safeImage(webp(vp8x(0), riffChunk("ANIM", "123456"), riffChunk("ANMF", "frame")))).toBeNull();
    expect(safeImage(webp(vp8x(0)))).toBeNull();
    expect(safeImage(webp(vp8, vp8))).toBeNull();
  });
});

it("tells a type by the bytes: a GIF, HTML or nothing is not a photo", () => {
  for (const v of ["GIF89a\x01\0\x01\0\0\0\0;", "<!doctype html><p>hi</p>", ""]) expect(safeImage(join(v))).toBeNull();
});
