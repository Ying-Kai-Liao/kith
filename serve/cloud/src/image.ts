// What a profile photo may be: a JPEG, PNG or still WebP, told by its bytes alone, rebuilt without the parts that only
// describe it (where and when it was taken, comments, XMP). Nothing is re-encoded. A file whose structure doesn't read
// cleanly to its end is refused; bytes after that end are left behind. So is one whose own headers give a picture of no
// size or over MAX_SIDE on a side: few bytes can decode to a huge one.
// The one fact kept from EXIF is which way up the picture is, written anew in a block that holds nothing else.

export interface SafeImage {
  type: "image/jpeg" | "image/png" | "image/webp";
  bytes: Uint8Array;
}

const ascii = (b: Uint8Array, at: number, len: number) => String.fromCharCode(...b.subarray(at, at + len));
const starts = (b: Uint8Array, s: string) => ascii(b, 0, s.length) === s;

function join(parts: Uint8Array[]): Uint8Array {
  const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  let at = 0;
  for (const p of parts) {
    out.set(p, at);
    at += p.length;
  }
  return out;
}

export const MAX_SIDE = 1024;
const sized = (width: number, height: number) => width > 0 && height > 0 && width <= MAX_SIDE && height <= MAX_SIDE;

/** EXIF orientation (tag 0x0112 of IFD0) when it turns or mirrors the picture (2 to 8), else null, a bad block included. */
function orientation(tiff: Uint8Array): number | null {
  const order = ascii(tiff, 0, 2);
  if (tiff.length < 8 || (order !== "II" && order !== "MM")) return null;
  const little = order === "II";
  const view = new DataView(tiff.buffer, tiff.byteOffset, tiff.byteLength);
  const ifd = view.getUint32(4, little);
  if (view.getUint16(2, little) !== 42 || ifd < 8 || ifd + 2 > tiff.length) return null;
  const count = view.getUint16(ifd, little);
  for (let n = 0, at = ifd + 2; n < count && at + 12 <= tiff.length; n++, at += 12) {
    if (view.getUint16(at, little) !== 0x0112) continue;
    // One SHORT, held in the entry itself.
    if (view.getUint16(at + 2, little) !== 3 || view.getUint32(at + 4, little) !== 1) return null;
    const value = view.getUint16(at + 8, little);
    return value >= 2 && value <= 8 ? value : null;
  }
  return null;
}

/** A TIFF block with the orientation and nothing else: big-endian, one entry, no next directory. */
const orientationOnly = (value: number) =>
  Uint8Array.of(0x4d, 0x4d, 0, 42, 0, 0, 0, 8, 0, 1, 0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, value, 0, 0, 0, 0, 0, 0);

const EXIF_ID = "Exif\0\0";

/** An APPn or comment segment as it is kept, or null to drop it. */
function jpegApp(marker: number, segment: Uint8Array): Uint8Array | null {
  const data = segment.subarray(4);
  // JFIF without its thumbnail, which can be of the picture before a crop.
  if (marker === 0xe0 && starts(data, "JFIF\0") && data.length >= 14) {
    return join([Uint8Array.of(0xff, 0xe0, 0, 16), data.subarray(0, 12), Uint8Array.of(0, 0)]);
  }
  if (marker === 0xe2 && starts(data, "ICC_PROFILE\0")) return segment;
  // Says how the colours are stored: a decoder needs it.
  if (marker === 0xee && starts(data, "Adobe") && data.length === 12) return segment;
  return null;
}

/**
 * Frame headers and Huffman tables (C0 to CF but the reserved C8), DQT and DRI. Not DNL, DHP or EXP: each can make the
 * decoded size another than the frame header's.
 */
const jpegCoding = (m: number) => (m >= 0xc0 && m <= 0xcf && m !== 0xc8) || m === 0xdb || m === 0xdd;
const jpegFrame = (m: number) => m >= 0xc0 && m <= 0xcf && m !== 0xc4 && m !== 0xc8 && m !== 0xcc;

function jpeg(b: Uint8Array): Uint8Array | null {
  const out = [b.subarray(0, 2)];
  let i = 2;
  let frame = false;
  let scan = false;
  let turned: number | null = null;
  while (i < b.length) {
    if (b[i] !== 0xff) return null;
    // Any number of FF may pad a marker.
    while (b[i + 1] === 0xff) i++;
    const marker = b[i + 1];
    if (marker === undefined) return null;
    if (marker === 0xd9) {
      if (!frame || !scan) return null;
      if (turned !== null) {
        const data = join([Uint8Array.from(EXIF_ID, (c) => c.charCodeAt(0)), orientationOnly(turned)]);
        // After SOI, and after JFIF's APP0, which has to come first.
        out.splice(out[1]?.[1] === 0xe0 ? 2 : 1, 0, join([Uint8Array.of(0xff, 0xe1, 0, data.length + 2), data]));
      }
      return join([...out, Uint8Array.of(0xff, 0xd9)]);
    }
    const length = ((b[i + 2] ?? 0) << 8) | (b[i + 3] ?? 0);
    let end = i + 2 + length;
    if (length < 2 || end > b.length) return null;
    const segment = b.subarray(i, end);
    if (marker === 0xe1 && !scan && starts(segment.subarray(4), EXIF_ID)) turned ??= orientation(segment.subarray(4 + EXIF_ID.length));
    if ((marker >= 0xe0 && marker <= 0xef) || marker === 0xfe) {
      const kept = jpegApp(marker, segment);
      if (kept) out.push(kept);
    } else if (marker === 0xda) {
      scan = true;
      // The coded picture runs to the next marker: FF00 is a data byte and FFD0 to FFD7 restart it.
      while (end < b.length && !(b[end] === 0xff && b[end + 1] !== 0 && !((b[end + 1]! & 0xf8) === 0xd0))) end++;
      out.push(b.subarray(i, end));
    } else if (jpegCoding(marker)) {
      if (jpegFrame(marker)) {
        // Precision, then height and width. One frame only, so the size checked is the size decoded.
        if (frame || segment.length < 10 || !sized((segment[7]! << 8) | segment[8]!, (segment[5]! << 8) | segment[6]!)) return null;
        frame = true;
      }
      out.push(segment);
    } else return null;
    i = end;
  }
  return null;
}

/** The chunks that decide how the pixels look. Every other ancillary one (text, time, eXIf, private ones) is dropped. */
const PNG_KEEP = new Set(["IHDR", "PLTE", "IDAT", "IEND", "tRNS", "cHRM", "gAMA", "iCCP", "sBIT", "sRGB", "bKGD", "pHYs", "sPLT", "hIST", "cICP"]);

function crc32(b: Uint8Array): number {
  let c = 0xffffffff;
  for (const byte of b) {
    c ^= byte;
    for (let k = 0; k < 8; k++) c = (c >>> 1) ^ (0xedb88320 & -(c & 1));
  }
  return (c ^ 0xffffffff) >>> 0;
}

/** A new chunk: a decoder checks its CRC. */
function pngChunk(type: string, data: Uint8Array): Uint8Array {
  const out = new Uint8Array(12 + data.length);
  const view = new DataView(out.buffer);
  view.setUint32(0, data.length);
  out.set(Uint8Array.from(type, (c) => c.charCodeAt(0)), 4);
  out.set(data, 8);
  view.setUint32(8 + data.length, crc32(out.subarray(4, 8 + data.length)));
  return out;
}

function png(b: Uint8Array): Uint8Array | null {
  const view = new DataView(b.buffer, b.byteOffset, b.byteLength);
  const out = [b.subarray(0, 8)];
  let i = 8;
  let pixels = false;
  let turned: number | null = null;
  while (i + 12 <= b.length) {
    const length = view.getUint32(i);
    const end = i + 12 + length;
    if (end > b.length) return null;
    const type = ascii(b, i + 4, 4);
    if (!/^[A-Za-z]{4}$/.test(type) || (i === 8) !== (type === "IHDR") || (type === "IHDR" && length !== 13)) return null;
    if (type === "IHDR" && !sized(view.getUint32(i + 8), view.getUint32(i + 12))) return null;
    if (type === "eXIf") turned ??= orientation(b.subarray(i + 8, end - 4));
    // An animated PNG: a still one only.
    if (type === "acTL") return null;
    if (PNG_KEEP.has(type)) out.push(b.subarray(i, end));
    // A critical chunk we don't know: the picture can't be read without it.
    else if (type[0] === type[0]!.toUpperCase()) return null;
    pixels ||= type === "IDAT";
    if (type === "IEND") {
      if (!pixels || length !== 0) return null;
      // Right after IHDR: it has to come before the pixels.
      if (turned !== null) out.splice(2, 0, pngChunk("eXIf", orientationOnly(turned)));
      return join(out);
    }
    i = end;
  }
  return null;
}

const WEBP_KEEP = new Set(["VP8X", "ICCP", "ALPH", "VP8 ", "VP8L"]);
const VP8X_ANIMATION = 0x02;
const VP8X_XMP = 0x04;
const VP8X_EXIF = 0x08;

/** The size a VP8 (lossy, key frame) or VP8L (lossless) stream says it decodes to. */
function webpFrame(type: string, data: Uint8Array): [number, number] | null {
  if (type === "VP8L") {
    if (data.length < 5 || data[0] !== 0x2f) return null;
    const bits = new DataView(data.buffer, data.byteOffset, data.byteLength).getUint32(1, true);
    return [(bits & 0x3fff) + 1, ((bits >>> 14) & 0x3fff) + 1];
  }
  if (data.length < 10 || data[0]! & 1 || data[3] !== 0x9d || data[4] !== 0x01 || data[5] !== 0x2a) return null;
  // The top two bits of each are a scaling hint.
  return [((data[7]! << 8) | data[6]!) & 0x3fff, ((data[9]! << 8) | data[8]!) & 0x3fff];
}

/** A RIFF chunk, padded to an even length. */
function riffChunk(type: string, data: Uint8Array): Uint8Array {
  const out = new Uint8Array(8 + data.length + (data.length % 2));
  out.set(Uint8Array.from(type, (c) => c.charCodeAt(0)), 0);
  new DataView(out.buffer).setUint32(4, data.length, true);
  out.set(data, 8);
  return out;
}

const u24 = (b: Uint8Array, at: number) => b[at]! | (b[at + 1]! << 8) | (b[at + 2]! << 16);

function webp(b: Uint8Array): Uint8Array | null {
  const view = new DataView(b.buffer, b.byteOffset, b.byteLength);
  const total = 8 + view.getUint32(4, true);
  if (total > b.length) return null;
  const out: Uint8Array[] = [];
  let i = 12;
  let pictures = 0;
  let canvas: [number, number] | null = null;
  let extended: Uint8Array | null = null;
  let turned: number | null = null;
  while (i < total) {
    if (i + 8 > total) return null;
    const type = ascii(b, i, 4);
    const length = view.getUint32(i + 4, true);
    // A chunk of odd length is padded to an even one.
    const end = i + 8 + length + (length % 2);
    if (end > total) return null;
    if (type === "ANIM" || type === "ANMF") return null;
    if (type === "VP8X") {
      if (i !== 12 || length !== 10 || b[i + 8]! & VP8X_ANIMATION) return null;
      const header = b.slice(i, end);
      header[8] = header[8]! & ~(VP8X_EXIF | VP8X_XMP);
      canvas = [u24(header, 12) + 1, u24(header, 15) + 1];
      if (!sized(...canvas)) return null;
      extended = header;
      out.push(header);
    } else if (WEBP_KEEP.has(type)) out.push(b.subarray(i, end));
    if (type === "EXIF") {
      // Some writers put JPEG's "Exif" mark before the block.
      const data = b.subarray(i + 8, i + 8 + length);
      turned ??= orientation(starts(data, EXIF_ID) ? data.subarray(EXIF_ID.length) : data);
    }
    if (type === "VP8 " || type === "VP8L") {
      const size = webpFrame(type, b.subarray(i + 8, i + 8 + length));
      if (!size || !sized(...size) || (canvas && (size[0] !== canvas[0] || size[1] !== canvas[1]))) return null;
      pictures++;
    }
    i = end;
  }
  if (pictures !== 1) return null;
  // Only an extended file (VP8X) can carry EXIF.
  if (turned !== null && extended) {
    extended[8] = extended[8]! | VP8X_EXIF;
    out.push(riffChunk("EXIF", orientationOnly(turned)));
  }
  const body = join(out);
  const header = b.slice(0, 12);
  new DataView(header.buffer).setUint32(4, 4 + body.length, true);
  return join([header, body]);
}

export function safeImage(b: Uint8Array): SafeImage | null {
  const found = (type: SafeImage["type"], bytes: Uint8Array | null) => (bytes ? { type, bytes } : null);
  if (b[0] === 0xff && b[1] === 0xd8) return found("image/jpeg", jpeg(b));
  if (starts(b, "\x89PNG\r\n\x1a\n")) return found("image/png", png(b));
  if (b.length >= 12 && starts(b, "RIFF") && ascii(b, 8, 4) === "WEBP") return found("image/webp", webp(b));
  return null;
}
