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
export const jpeg = (extra: Uint8Array = new Uint8Array(), picture: number[] = [1, 2, 3]) =>
  join(
    [0xff, 0xd8],
    extra,
    segment(0xdb, join([0], new Array(64).fill(1))),
    segment(0xc0, join([8, 0, 1, 0, 1, 1, 1, 0x11, 0])),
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

export const png = (...extra: Uint8Array[]) =>
  join(
    [0x89],
    "PNG\r\n\x1a\n",
    chunk("IHDR", join(u32(1), u32(1), [8, 2, 0, 0, 0])),
    ...extra,
    chunk("IDAT", "pixels"),
    chunk("IEND"),
  );

export const riffChunk = (type: string, data: Uint8Array | string) => {
  const d = join(data);
  return join(type, le32(d.length), d, d.length % 2 ? [0] : []);
};

export const webp = (...chunks: Uint8Array[]) => {
  const body = join("WEBP", ...chunks);
  return join("RIFF", le32(body.length), body);
};

export const vp8x = (flags: number) => riffChunk("VP8X", join([flags, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
