// Small image files built by hand: enough structure for src/image.ts to read, no real pictures.

export const join = (...parts: (Uint8Array | number[] | string)[]) =>
  Uint8Array.from(parts.flatMap((p) => (typeof p === "string" ? Array.from(p, (c) => c.charCodeAt(0)) : Array.from(p))));

const u16 = (n: number) => [n >> 8, n & 255];
const u32 = (n: number) => [n >>> 24, (n >> 16) & 255, (n >> 8) & 255, n & 255];
const le32 = (n: number) => u32(n).reverse();

export const segment = (marker: number, data: Uint8Array | string) => {
  const d = join(data);
  return join([0xff, marker], u16(d.length + 2), d);
};

/** `extra` goes before the frame; `picture` makes one file differ from another. */
export const frame = (width = 1, height = 1) => segment(0xc0, join([8], u16(height), u16(width), [1, 1, 0x11, 0]));

export const jpeg = (extra: Uint8Array = new Uint8Array(), picture: number[] = [1, 2, 3], size: [number, number] = [1, 1]) =>
  join(
    [0xff, 0xd8],
    extra,
    segment(0xdb, join([0], new Array(64).fill(1))),
    frame(...size),
    segment(0xc4, join([0], new Array(16).fill(0))),
    segment(0xda, join([1, 1, 0, 0, 63, 0])),
    // A stuffed FF and a restart marker inside the coded picture.
    picture,
    [0xff, 0x00, 0xff, 0xd0, 4],
    [0xff, 0xd9],
  );

/** CRCs are zero: they are kept as they came, not checked. */
export const chunk = (type: string, data: Uint8Array | string = "") => {
  const d = join(data);
  return join(u32(d.length), type, d, [0, 0, 0, 0]);
};

export const pngSized = (width: number, height: number, ...extra: Uint8Array[]) =>
  join(
    [0x89],
    "PNG\r\n\x1a\n",
    chunk("IHDR", join(u32(width), u32(height), [8, 2, 0, 0, 0])),
    ...extra,
    chunk("IDAT", "pixels"),
    chunk("IEND"),
  );
export const png = (...extra: Uint8Array[]) => pngSized(1, 1, ...extra);

/** One IFD entry: tag, type, count and the four bytes of value or offset. */
export interface Entry {
  tag: number;
  type: number;
  count: number;
  value: number;
}

/** A TIFF block with these entries in IFD0 and `rest` after it, in either byte order. */
export function tiff(little: boolean, entries: Entry[], rest: Uint8Array | string = "", ifd = 8) {
  const n16 = (n: number) => (little ? u16(n).reverse() : u16(n));
  const n32 = (n: number) => (little ? le32(n) : u32(n));
  return join(
    little ? "II" : "MM",
    n16(42),
    n32(ifd),
    n16(entries.length),
    ...entries.map((e) => join(n16(e.tag), n16(e.type), n32(e.count), e.type === 3 ? [...n16(e.value), 0, 0] : n32(e.value))),
    n32(0),
    rest,
  );
}

export const riffChunk = (type: string, data: Uint8Array | string) => {
  const d = join(data);
  return join(type, le32(d.length), d, d.length % 2 ? [0] : []);
};

export const webp = (...chunks: Uint8Array[]) => {
  const body = join("WEBP", ...chunks);
  return join("RIFF", le32(body.length), body);
};

const le24 = (n: number) => le32(n).slice(0, 3);
export const vp8x = (flags: number, width = 1, height = 1) => riffChunk("VP8X", join([flags, 0, 0, 0], le24(width - 1), le24(height - 1)));

/** The headers of a lossy key frame and of a lossless stream, with no picture after them. */
export const vp8 = (width = 1, height = 1) =>
  riffChunk("VP8 ", join([0, 0, 0, 0x9d, 0x01, 0x2a], le32(width).slice(0, 2), le32(height).slice(0, 2), "frame"));
export const vp8l = (width = 1, height = 1) => riffChunk("VP8L", join([0x2f], le32(((width - 1) | ((height - 1) << 14)) >>> 0), "lossless"));
