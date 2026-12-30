// What a profile photo may be: a JPEG, PNG or still WebP, told by its bytes alone, rebuilt without the parts that only
// describe it (where and when it was taken, comments, XMP). Nothing is re-encoded. A file whose structure doesn't read
// cleanly to its end is refused; bytes after that end are left behind.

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

/** Frame headers and Huffman tables (C0 to CF but the reserved C8), and DQT, DNL, DRI, DHP, EXP. */
const jpegCoding = (m: number) => (m >= 0xc0 && m <= 0xcf && m !== 0xc8) || (m >= 0xdb && m <= 0xdf);
const jpegFrame = (m: number) => m >= 0xc0 && m <= 0xcf && m !== 0xc4 && m !== 0xc8 && m !== 0xcc;

function jpeg(b: Uint8Array): Uint8Array | null {
  const out = [b.subarray(0, 2)];
  let i = 2;
  let frame = false;
  let scan = false;
  while (i < b.length) {
    if (b[i] !== 0xff) return null;
    // Any number of FF may pad a marker.
    while (b[i + 1] === 0xff) i++;
    const marker = b[i + 1];
    if (marker === undefined) return null;
    if (marker === 0xd9) return frame && scan ? join([...out, Uint8Array.of(0xff, 0xd9)]) : null;
    const length = ((b[i + 2] ?? 0) << 8) | (b[i + 3] ?? 0);
    let end = i + 2 + length;
    if (length < 2 || end > b.length) return null;
    const segment = b.subarray(i, end);
    if ((marker >= 0xe0 && marker <= 0xef) || marker === 0xfe) {
      const kept = jpegApp(marker, segment);
      if (kept) out.push(kept);
    } else if (marker === 0xda) {
      scan = true;
      // The coded picture runs to the next marker: FF00 is a data byte and FFD0 to FFD7 restart it.
      while (end < b.length && !(b[end] === 0xff && b[end + 1] !== 0 && !((b[end + 1]! & 0xf8) === 0xd0))) end++;
      out.push(b.subarray(i, end));
    } else if (jpegCoding(marker)) {
      frame ||= jpegFrame(marker);
      out.push(segment);
    } else return null;
    i = end;
  }
  return null;
}

/** The chunks that decide how the pixels look. Every other ancillary one (text, time, eXIf, private ones) is dropped. */
const PNG_KEEP = new Set(["IHDR", "PLTE", "IDAT", "IEND", "tRNS", "cHRM", "gAMA", "iCCP", "sBIT", "sRGB", "bKGD", "pHYs", "sPLT", "hIST", "cICP"]);

function png(b: Uint8Array): Uint8Array | null {
  const view = new DataView(b.buffer, b.byteOffset, b.byteLength);
  const out = [b.subarray(0, 8)];
  let i = 8;
  let pixels = false;
  while (i + 12 <= b.length) {
    const length = view.getUint32(i);
    const end = i + 12 + length;
    if (end > b.length) return null;
    const type = ascii(b, i + 4, 4);
    if (!/^[A-Za-z]{4}$/.test(type) || (i === 8) !== (type === "IHDR") || (type === "IHDR" && length !== 13)) return null;
    // An animated PNG: a still one only.
    if (type === "acTL") return null;
    if (PNG_KEEP.has(type)) out.push(b.subarray(i, end));
    // A critical chunk we don't know: the picture can't be read without it.
    else if (type[0] === type[0]!.toUpperCase()) return null;
    pixels ||= type === "IDAT";
    if (type === "IEND") return pixels && length === 0 ? join(out) : null;
    i = end;
  }
  return null;
}

const WEBP_KEEP = new Set(["VP8X", "ICCP", "ALPH", "VP8 ", "VP8L"]);
const VP8X_ANIMATION = 0x02;
const VP8X_XMP = 0x04;
const VP8X_EXIF = 0x08;

function webp(b: Uint8Array): Uint8Array | null {
  const view = new DataView(b.buffer, b.byteOffset, b.byteLength);
  const total = 8 + view.getUint32(4, true);
  if (total > b.length) return null;
  const out: Uint8Array[] = [];
  let i = 12;
  let pictures = 0;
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
      out.push(header);
    } else if (WEBP_KEEP.has(type)) out.push(b.subarray(i, end));
    if (type === "VP8 " || type === "VP8L") pictures++;
    i = end;
  }
  if (pictures !== 1) return null;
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
