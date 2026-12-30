#!/usr/bin/env node
// Writes each side's types for each contract (serve/contract/<name>/contract.json): the cloud HTTP API (TypeScript for
// the cloud and for desktop+web, Swift for iOS, Rust for the host and the guest), the host RPC (TypeScript for
// desktop+web, Swift for iOS, Rust for the host) and what the kernel prints for the host (Rust). No dependencies: plain
// Node.
//
//   node serve/contract/gen.mjs           write the generated files
//   node serve/contract/gen.mjs --check   fail when one is missing or differs from what the contract makes

import { createHash } from "node:crypto";
import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, relative, sep } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, "..", "..");

/**
 * Each contract and the files made from it. `swiftNamespace` puts a contract's Swift types in an enum of their own
 * (`HostContract.Bot`), so they don't meet the app's own types of the same name in KithKit.
 */
const CONTRACTS = {
  cloud: {
    outputs: {
      "serve/cloud/src/contract.gen.ts": "ts",
      "apps/desktop/src/shared/cloud-contract.gen.ts": "ts",
      "apps/ios/Kit/Sources/KithKit/Models/CloudContract.gen.swift": "swift",
      "serve/host/crates/wire/src/cloud.rs": "rust",
    },
  },
  host: {
    swiftNamespace: "HostContract",
    outputs: {
      "apps/desktop/src/shared/host-contract.gen.ts": "ts",
      "apps/ios/Kit/Sources/KithKit/Models/HostContract.gen.swift": "swift",
      "serve/host/crates/wire/src/rpc.rs": "rust",
    },
  },
  kernel: {
    outputs: {
      "serve/host/crates/wire/src/kernel.rs": "rust",
    },
  },
  // The parts a project page is drawn from. The gallery files carry the fixtures into debug builds only.
  blocks: {
    swiftNamespace: "Blocks",
    outputs: {
      "apps/desktop/src/shared/blocks-contract.gen.ts": "ts",
      "apps/ios/Kit/Sources/KithKit/Models/Blocks.gen.swift": "swift",
      "core/blocks/src/gen.rs": "rust",
      "serve/host/crates/wire/src/blocks.rs": "rustSchema",
      "apps/ios/Kit/Sources/KithUI/Blocks/Gallery/BlocksFixtures.gen.swift": "gallerySwift",
      "apps/desktop/src/renderer/blocks/gallery/fixtures.gen.ts": "galleryTs",
    },
  },
};

// The contract being written; set by `load`.
let NAME, C, sha, SWIFT_NS;

function load(name) {
  const raw = readFileSync(join(here, name, "contract.json"));
  NAME = name;
  sha = createHash("sha256").update(raw).digest("hex");
  C = JSON.parse(raw.toString("utf8"));
  SWIFT_NS = CONTRACTS[name].swiftNamespace ?? null;
  C.routes ??= {};
  C.methods ??= {};
  C.commands ??= {};
  C.unions ??= {};
  C.limits ??= {};
  C.places ??= {};
  C.words ??= {};
  // A method's params are a type of their own, `<Method>Params`.
  for (const [m, def] of Object.entries(C.methods)) {
    const t = paramsType(m);
    if (C.types[t]) throw new Error(`${name}/contract.json: ${t} is both a type and method ${m}'s params`);
    C.types[t] = { doc: `What \`${m}\` takes.`, fields: def.params ?? {} };
  }
  // `omitNone`: a producer leaves out what it has no value for (the host's serde skips a None), so every optional field may be omitted.
  if (C.omitNone) for (const t of Object.values(C.types)) t.mayOmit = Object.entries(t.fields).filter(([, s]) => parse(s).opt).map(([f]) => f);
  validate();
}

// ---- the contract's shape ----

/** `json` is a value the contract leaves open (not typed yet): any JSON. */
const PRIMS = new Set(["string", "int", "bool", "json"]);
const RESERVED = "unknown";
/** Who may call a method, each with the words its list is documented with. */
const ROLE_WHO = {
  owner: "the owner alone (a method no one else may call; the owner may call every method)",
  member: "an invited person",
  unproven: "an invited person's unproven device",
  bot: "a bot guest (the pending ones too: see botPending)",
  botPending: "a bot guest that is still joining or waiting for its owner's allow",
  peer: "another computer of the owner's, paired here (Mac link)",
};
const ROLES = new Set(Object.keys(ROLE_WHO));

/** `[T]?` → { list: true, of: "T", opt: true }; `{T}` is a map of string keys to T. */
function parse(spec) {
  const opt = spec.endsWith("?");
  const s = opt ? spec.slice(0, -1) : spec;
  const list = s.startsWith("[") && s.endsWith("]");
  const map = s.startsWith("{") && s.endsWith("}");
  return { opt, list, map, of: list || map ? s.slice(1, -1) : s };
}

/**
 * A host field may name a type, union or enum of the blocks contract as `blocks.<Type>` (a project page's sections hold
 * blocks). Only the host contract imports, and only from blocks: there is no other prefix.
 */
const isBlocksRef = (of) => of.includes(".");
let blocksContract;
function blocksRefProblem(of) {
  const [prefix, type, ...more] = of.split(".");
  if (prefix !== "blocks" || !type || more.length) return `${of}: the only prefix is blocks.<Type>`;
  if (NAME !== "host") return `${of}: only the host contract imports from blocks`;
  blocksContract ??= JSON.parse(readFileSync(join(here, "blocks", "contract.json"), "utf8"));
  const b = blocksContract;
  if (!b.types?.[type] && !b.unions?.[type] && !b.enums?.[type]) return `${of}: the blocks contract has no ${type}`;
  return null;
}
/** The blocks types this contract names, in the order they first appear, each as an enum, a union or a type. */
function blocksUsed() {
  const used = new Map();
  for (const t of Object.values(C.types)) {
    for (const spec of Object.values(t.fields)) {
      const { of } = parse(spec);
      if (isBlocksRef(of) && !used.has(of)) {
        const name = of.slice("blocks.".length);
        used.set(of, blocksContract.enums?.[name] ? "enum" : blocksContract.unions?.[name] ? "union" : "type");
      }
    }
  }
  return used;
}

const paramsType = (method) => `${method[0].toUpperCase()}${method.slice(1)}Params`;

function validate() {
  const fail = (m) => {
    throw new Error(`${NAME}/contract.json: ${m}`);
  };
  for (const [name, e] of Object.entries(C.enums)) {
    if (!e.values?.length) fail(`enum ${name} has no values`);
    if (e.values.includes(RESERVED)) fail(`enum ${name}: "${RESERVED}" is a consumer's word for a value it doesn't know, never sent`);
    if (e.unknown !== RESERVED && !e.values.includes(e.unknown))
      fail(`enum ${name}: "unknown" says what a value a consumer doesn't know means: one of its values, or "${RESERVED}" for its own state`);
    if (C.types[name]) fail(`${name} is both an enum and a type`);
  }
  for (const [name, t] of Object.entries(C.types)) {
    for (const [f, spec] of Object.entries(t.fields)) {
      const { of } = parse(spec);
      if (isBlocksRef(of)) {
        const why = blocksRefProblem(of);
        if (why) fail(`${name}.${f}: ${why}`);
      } else if (!PRIMS.has(of) && !C.enums[of] && !C.types[of] && !C.unions[of]) fail(`${name}.${f}: unknown type ${of}`);
    }
    for (const f of t.mayOmit ?? []) if (!parse(t.fields[f] ?? "x").opt) fail(`${name}.${f}: mayOmit needs an optional field`);
    for (const f of t.nullOrAbsent ?? []) if (!parse(t.fields[f] ?? "x").opt) fail(`${name}.${f}: nullOrAbsent needs an optional field`);
  }
  for (const [name, r] of Object.entries(C.routes)) {
    for (const k of ["request", "response"]) if (r[k] && !C.types[r[k]]) fail(`route ${name}: unknown ${k} ${r[k]}`);
    if ((r.kind ?? "json") === "json" && !r.response) fail(`route ${name}: a json route needs a response`);
  }
  for (const [name, m] of Object.entries(C.methods)) {
    if (!C.types[m.result]) fail(`method ${name}: unknown result ${m.result}`);
    if (!m.who?.length || m.who.some((w) => !ROLES.has(w))) fail(`method ${name}: who is some of ${[...ROLES]}`);
  }
  for (const [name, c] of Object.entries(C.commands)) {
    const { of, map, opt } = parse(c.result ?? "");
    if (!C.types[of] || map || opt) fail(`command ${name}: its result is a type or a list of one`);
    if (!c.args?.length) fail(`command ${name}: no args`);
    for (const a of c.args) if (/[{}]/.test(a) && !/^\{\w+\}$/.test(a)) fail(`command ${name}: an argument is a word or a whole {param}`);
  }
  if (C.fieldCase && C.fieldCase !== "snake") fail(`fieldCase is "snake" or left out (camelCase)`);
  validateBlocks(fail);
}

/**
 * A limit key: `Type` (a limit of no field, such as Fallback), `Type.path` (a field, or a field of a field: `ChartBlock.series.points`),
 * or `Type[kind=value].path` for a limit that holds only when the type's enum field `kind` has that value. Each path segment
 * must be a field of the type before it. Returns the words of the key (`ChartBlock`, `bars`, `series`, `points`), or null.
 */
function limitKey(key) {
  const m = /^([A-Za-z]\w*)(?:\[(\w+)=(\w+)\])?((?:\.\w+)*)$/.exec(key);
  if (!m) return null;
  const [, t, field, value, rest] = m;
  const fieldsOf = (n) => C.types[n]?.fields ?? (C.unions[n] ? C.unions[n].shared : null);
  const path = rest ? rest.slice(1).split(".") : [];
  if (!fieldsOf(t)) return path.length || field ? null : [t];
  if (field && !C.enums[parse(fieldsOf(t)[field] ?? "x").of]?.values.includes(value)) return null;
  let cur = t;
  for (const seg of path) {
    const spec = fieldsOf(cur)?.[seg];
    if (!spec) return null;
    cur = parse(spec).of;
  }
  return [t, ...(field ? [value] : []), ...path];
}

/** The keys only the blocks contract has: `unions`, `limits`, `places`, `words` (serve/contract/README.md, Field specs). */
function validateBlocks(fail) {
  const known = (spec) => PRIMS.has(parse(spec).of) || C.enums[parse(spec).of] || C.types[parse(spec).of] || C.unions[parse(spec).of];
  for (const [name, e] of Object.entries(C.enums)) {
    if (e.wholeBlock && !isOpen(e)) fail(`enum ${name}: wholeBlock needs "unknown": "${RESERVED}"`);
  }
  for (const [name, u] of Object.entries(C.unions)) {
    if (C.types[name] || C.enums[name]) fail(`${name} is a union and also a type or an enum`);
    if (u.union !== "type") fail(`union ${name}: the tag is "type"`);
    for (const [f, spec] of Object.entries(u.shared ?? {})) {
      if (!known(spec)) fail(`union ${name}.${f}: unknown type ${spec}`);
      if (!parse(spec).opt && spec !== "string") fail(`union ${name}.${f}: a shared field that may not be left out is a string`);
    }
    for (const [tag, t] of Object.entries(u.variants ?? {})) {
      if (tag === RESERVED) fail(`union ${name}: no variant is named "${RESERVED}", that is a consumer's word`);
      if (!C.types[t]) fail(`union ${name}: variant ${tag} names the type ${t}, which does not exist`);
      for (const f of Object.keys(C.types[t].fields)) {
        if (u.shared?.[f] || f === u.union) fail(`union ${name}: ${t}.${f} reuses a shared field's name`);
      }
    }
    const un = u.shared?.[u.unknown];
    if (un !== "string") fail(`union ${name}: "unknown" names a shared string field, the one a consumer draws for a block it can't read`);
    for (const h of u.hostOnly ?? []) if (!u.shared?.[h] || !parse(u.shared[h]).opt) fail(`union ${name}: hostOnly ${h} is not an optional shared field`);
  }
  for (const [key, lim] of Object.entries(C.limits)) {
    if (!limitKey(key)) fail(`limit ${key}: names no field (the grammar is Type, Type.path or Type[kind=value].path, serve/contract/README.md)`);
    for (const [prop, n] of Object.entries(lim)) if (!Number.isInteger(n) || n < 0) fail(`limit ${key}.${prop}: a whole number`);
  }
  const tags = new Set(Object.values(C.unions).flatMap((u) => Object.keys(u.variants)));
  for (const [place, p] of Object.entries(C.places)) {
    if (!C.enums.Place?.values.includes(place)) fail(`places.${place}: not a value of the Place enum`);
    for (const t of p.types ?? []) if (!tags.has(t)) fail(`places.${place}: ${t} is not a block type`);
    for (const t of Object.keys(p.shown ?? {})) if (!tags.has(t)) fail(`places.${place}.shown: ${t} is not a block type`);
    for (const k of Object.keys(p.narrow ?? {})) if (!C.limits[k]) fail(`places.${place}.narrow: ${k} is not a limit`);
  }
}

const routeKind = (r) => r.kind ?? "json";
/** An enum whose unknown values are a state of their own (`unknown`), not read as one of its values. */
const isOpen = (e) => e.unknown === RESERVED;
const openEnums = () => Object.keys(C.enums).filter((n) => isOpen(C.enums[n]));
/** Each role and its methods, in the contract's order. */
const methodsOf = () => [...ROLES].map((r) => [r, Object.keys(C.methods).filter((m) => C.methods[m].who.includes(r))]).filter(([, ms]) => ms.length);
/**
 * `v1/computers/{computerId}/grants` → [{ lit: "v1/computers/" }, { param: "computerId", match: undefined }, { lit: "/grants" }].
 * `{p:any}` takes any one segment, `{p:rest}` the rest of the path, slashes included.
 */
function segments(path) {
  const out = [];
  let last = 0;
  for (const m of path.matchAll(/\{(\w+)(?::(any|rest))?\}/g)) {
    if (m.index > last) out.push({ lit: path.slice(last, m.index) });
    out.push({ param: m[1], match: m[2] });
    last = m.index + m[0].length;
  }
  if (last < path.length) out.push({ lit: path.slice(last) });
  return out;
}
const params = (path) => segments(path).filter((s) => s.param);

const pascal = (s) => s[0].toUpperCase() + s.slice(1);
const snake = (s) => s.replace(/([a-z0-9])([A-Z])/g, "$1_$2").replace(/-/g, "_").toLowerCase();
const screaming = (s) => snake(s).toUpperCase();
// Rust keywords a field may be: a raw identifier (serde still uses the contract's name).
const RUST_KEYWORDS = new Set(
  ("as async await break const continue crate dyn else enum extern false fn for if impl in let loop match mod move mut " +
    "pub ref return self static struct super trait true type unsafe use where while " +
    // Reserved for later Rust: still not a plain identifier.
    "abstract become box do final gen macro override priv try typeof unsized virtual yield").split(" "),
);
const rsId = (n) => (RUST_KEYWORDS.has(n) ? `r#${n}` : n);
/** A name a language must use for an enum value (Swift's `none` reads as Optional.none). */
const caseName = (e, v) => e.names?.[v] ?? v.replace(/-(\w)/g, (_, c) => c.toUpperCase());

const header = (comment) =>
  [
    `${comment} Generated by serve/contract/gen.mjs from serve/contract/${NAME}/contract.json. Do not edit: change the`,
    `${comment} contract (additive only, serve/contract/README.md), then run \`node serve/contract/gen.mjs\`.`,
  ].join("\n");

const docLines = (doc, indent, mark) => (doc ? `${indent}${mark} ${doc}\n` : "");

// ---- TypeScript (the cloud, desktop and web) ----

function typescript() {
  const L = [];
  L.push(header("//"), "/* eslint-disable */", "");
  if (blocksUsed().size) L.push("import * as Blocks from './blocks-contract.gen.ts'", "");
  L.push(`export const CONTRACT_SHA256 = '${sha}'`, "");
  L.push("// ---- enums: a value a side doesn't know is decoded (decodeX) to what the contract says it means, never cast ----", "");
  for (const [name, e] of Object.entries(C.enums)) {
    L.push(docLines(e.doc, "", "/**").replace(/\n$/, " */\n").trimEnd());
    L.push(`export const ${name}Values = [${e.values.map((v) => `'${v}'`).join(", ")}] as const`);
    L.push(`export type ${name} = (typeof ${name}Values)[number]`);
    const out = isOpen(e) ? `${name} | 'unknown'` : name;
    const doc = isOpen(e) ? "one this version doesn't know is 'unknown'" : `one this version doesn't know is '${e.unknown}'`;
    L.push(`/** How a consumer reads a ${name} word: ${doc}. */`);
    L.push(`export const decode${name} = (raw: unknown): ${out} => known(${name}Values, raw, '${e.unknown}')`, "");
  }
  L.push("function known<T extends string, U extends string>(values: readonly T[], raw: unknown, otherwise: U): T | U {");
  L.push("  return (values as readonly unknown[]).includes(raw) ? (raw as T) : otherwise");
  L.push("}", "");
  L.push("// ---- types ----", "");
  const tsType = (spec) => {
    const { list, map, of } = parse(spec);
    const base = of === "int" ? "number" : of === "bool" ? "boolean" : of === "json" ? "unknown" : isBlocksRef(of) ? `Blocks.${of.slice(7)}` : of;
    return list ? `${base}[]` : map ? `Record<string, ${base}>` : base;
  };
  for (const [name, t] of Object.entries(C.types)) {
    if (t.doc) L.push(`/** ${t.doc} */`);
    const fields = Object.entries(t.fields);
    if (!fields.length) {
      L.push(`export type ${name} = Record<string, never>`, "");
      continue;
    }
    L.push(`export interface ${name} {`);
    for (const [f, spec] of fields) {
      const { opt } = parse(spec);
      L.push(opt ? `  ${f}?: ${tsType(spec)} | null` : `  ${f}: ${tsType(spec)}`);
    }
    L.push("}", "");
  }
  L.push("export interface Types {");
  for (const name of Object.keys(C.types)) L.push(`  ${name}: ${name}`);
  L.push("}", "export type TypeName = keyof Types", "");
  L.push("type Same<A, B> = [A] extends [B] ? ([B] extends [A] ? true : false) : false");
  L.push(`/** true for an enum whose unknown values are 'unknown': ${openEnums().join(", ") || "none"}. */`);
  const importedOpen = [...blocksUsed()].filter(([of, kind]) => kind === "enum" && isOpen(blocksContract.enums[of.slice(7)])).map(([of]) => `Blocks.${of.slice(7)}`);
  L.push(`type IsOpen<T> = ${[...openEnums(), ...importedOpen].map((n) => `Same<T, ${n}>`).join(" | ") || "false"}`);
  L.push("/**");
  L.push(" * A type as a consumer receives it (see `receive`): a field of an enum whose unknown values are their own state may");
  L.push(" * also be 'unknown'; any other enum's unknown value already reads as the value the contract names. A `json` value");
  L.push(" * (`unknown`) is received as it came.");
  L.push(" */");
  L.push("export type Received<T> = unknown extends T ? T : ReceivedValue<NonNullable<T>> | Extract<T, null | undefined>");
  L.push("type ReceivedValue<T> = true extends IsOpen<T>");
  L.push("  ? T | 'unknown'");
  L.push("  : T extends readonly (infer U)[]");
  L.push("    ? Received<U>[]");
  L.push("    : T extends object");
  L.push("      ? { [K in keyof T]: Received<T[K]> }");
  L.push("      : T", "");
  if (Object.keys(C.routes).length) tsRoutes(L);
  if (Object.keys(C.methods).length) tsMethods(L);
  if (hasUnions()) tsUnions(L);
  L.push("// ---- checking and receiving ----", "");
  L.push("interface TypeSchema {");
  L.push("  fields: Record<string, string>");
  L.push("  mayOmit?: readonly string[]");
  L.push("}", "");
  L.push("interface EnumSchema {");
  L.push("  values: readonly string[]");
  L.push("  /** What a value this version doesn't know is read as. */");
  L.push("  unknown: string");
  L.push("}", "");
  L.push("export const SCHEMA: { enums: Record<string, EnumSchema>; types: Record<string, TypeSchema> } = {");
  L.push("  enums: {");
  for (const [name, e] of Object.entries(C.enums)) L.push(`    ${name}: { values: ${name}Values, unknown: '${e.unknown}' },`);
  L.push("  },", "  types: {");
  for (const [name, t] of [...Object.entries(C.types), ...sharedTypes()]) {
    const fields = Object.entries(t.fields).map(([f, s]) => `${f}: '${s}'`).join(", ");
    const body = fields ? `{ ${fields} }` : "{}";
    const omit = t.mayOmit ? `, mayOmit: [${t.mayOmit.map((f) => `'${f}'`).join(", ")}]` : "";
    L.push(`    ${name}: { fields: ${body}${omit} },`);
  }
  L.push("  },", "}", "");
  const runtime = hasUnions() ? tsRuntimeWithUnions() : TS_RUNTIME;
  L.push(blocksUsed().size ? tsRuntimeWithImports(runtime) : runtime);
  return L.join("\n").replace(/\n{3,}/g, "\n\n").trimEnd() + "\n";
}

function tsRoutes(L) {
  L.push("// ---- routes ----", "");
  L.push("export const ROUTES = {");
  for (const [name, r] of Object.entries(C.routes)) {
    const re = segments(r.path)
      .map((s) => (s.lit ? s.lit.replace(/[/.]/g, (c) => `\\${c}`) : s.match === "rest" ? "(.+)" : s.match === "any" ? "([^/]+)" : "([A-Za-z0-9_-]{1,64})"))
      .join("");
    const extra = [r.request && `request: '${r.request}'`, r.response && `response: '${r.response}'`].filter(Boolean);
    L.push(
      `  ${name}: { method: '${r.method}', path: '${r.path}', pattern: /^\\/${re}$/, kind: '${routeKind(r)}'${extra.length ? ", " + extra.join(", ") : ""} },`,
    );
  }
  L.push("} as const", "export type RouteName = keyof typeof ROUTES", "");
  L.push("/** What each JSON route answers with. */");
  L.push("export interface Responses {");
  for (const [name, r] of Object.entries(C.routes)) if (r.response) L.push(`  ${name}: ${r.response}`);
  L.push("}", "", "/** What each route with a body takes. */", "export interface Requests {");
  for (const [name, r] of Object.entries(C.routes)) if (r.request) L.push(`  ${name}: ${r.request}`);
  L.push("}", "");
  L.push("/** Each route's path, without a leading slash; a route with a query has it (relay sockets: `?v=1`). */");
  L.push("export const paths = {");
  for (const [name, r] of Object.entries(C.routes)) {
    const ps = params(r.path);
    const body = segments(r.path).map((s) => (s.lit ?? `\${${s.param}}`)).join("") + (r.query ? `?${r.query}` : "");
    L.push(`  ${name}: (${ps.map((p) => `${p.param}: string`).join(", ")}) => \`${body}\`,`);
  }
  L.push("}", "");
  L.push(`/** ${C.errors.doc} */`);
  L.push("export const ERROR_STATUS = {");
  for (const [code, status] of Object.entries(C.errors.codes)) L.push(`  ${code}: ${status},`);
  L.push("} as const", "export type ErrorCode = keyof typeof ERROR_STATUS");
  L.push("export const isErrorCode = (code: unknown): code is ErrorCode => typeof code === 'string' && Object.hasOwn(ERROR_STATUS, code)", "");
}

function tsMethods(L) {
  L.push("// ---- methods ----", "");
  L.push("/** Each method: who may call it, what it takes and what it answers with. */");
  L.push("export const METHODS = {");
  for (const [name, m] of Object.entries(C.methods)) {
    L.push(`  ${name}: { who: [${m.who.map((w) => `'${w}'`).join(", ")}], params: '${paramsType(name)}', result: '${m.result}' },`);
  }
  L.push("} as const", "export type MethodName = keyof typeof METHODS", "");
  L.push("/** What each method takes. */", "export interface Params {");
  for (const name of Object.keys(C.methods)) L.push(`  ${name}: ${paramsType(name)}`);
  L.push("}", "", "/** What each method answers with. */", "export interface Results {");
  for (const [name, m] of Object.entries(C.methods)) L.push(`  ${name}: ${m.result}`);
  L.push("}", "");
  for (const [role, ms] of methodsOf()) {
    L.push(`/** What ${ROLE_WHO[role]} may call. */`);
    L.push(`export const ${screaming(role)}_METHODS = [${ms.map((m) => `'${m}'`).join(", ")}] as const satisfies readonly MethodName[]`, "");
  }
}


const TS_RUNTIME = `type Obj = Record<string, unknown>
const isObj = (v: unknown): v is Obj => typeof v === 'object' && v !== null && !Array.isArray(v)
const parseSpec = (spec: string) => {
  const opt = spec.endsWith('?')
  const s = opt ? spec.slice(0, -1) : spec
  const list = s.startsWith('[')
  const map = s.startsWith('{')
  return { opt, list, map, of: list || map ? s.slice(1, -1) : s }
}

/**
 * The problems with \`value\` as the contract type \`type\`; none is an empty list.
 * - 'producer' (what the cloud or the host must send): every field is there (null where it may be, absent only where
 *   mayOmit says), every enum value is a known one (never 'unknown'), and nothing the contract doesn't name is sent.
 * - 'consumer' (what an app must read): optional fields may be absent or null, unknown enum values and extra fields are
 *   fine. An older producer's answers (fixtures/compat/) and a newer one's (fixtures/unknown/) must pass.
 */
export function check(type: string, value: unknown, mode: 'producer' | 'consumer' = 'consumer', at: string = type): string[] {
  const t = SCHEMA.types[type]
  if (!t) return [\`\${at}: no type \${type} in the contract\`]
  if (!isObj(value)) return [\`\${at}: not an object\`]
  const out: string[] = []
  for (const [name, spec] of Object.entries(t.fields)) {
    const { opt } = parseSpec(spec)
    const v = value[name]
    if (v === undefined || v === null) {
      if (!opt) out.push(\`\${at}.\${name}: missing\`)
      else if (mode === 'producer' && v === undefined && !t.mayOmit?.includes(name)) out.push(\`\${at}.\${name}: missing (send null)\`)
      continue
    }
    out.push(...checkValue(spec, v, mode, \`\${at}.\${name}\`))
  }
  if (mode === 'producer') for (const k of Object.keys(value)) if (!(k in t.fields)) out.push(\`\${at}.\${k}: not in the contract\`)
  return out
}

function checkValue(spec: string, v: unknown, mode: 'producer' | 'consumer', at: string): string[] {
  const { list, map, of } = parseSpec(spec)
  if (list) return Array.isArray(v) ? v.flatMap((x, i) => checkValue(of, x, mode, \`\${at}[\${i}]\`)) : [\`\${at}: not a list\`]
  if (map) return isObj(v) ? Object.entries(v).flatMap(([k, x]) => checkValue(of, x, mode, \`\${at}.\${k}\`)) : [\`\${at}: not a map\`]
  if (of === 'json') return []
  if (of === 'string') return typeof v === 'string' ? [] : [\`\${at}: not a string\`]
  if (of === 'int') return Number.isSafeInteger(v) ? [] : [\`\${at}: not an integer\`]
  if (of === 'bool') return typeof v === 'boolean' ? [] : [\`\${at}: not a bool\`]
  const e = SCHEMA.enums[of]
  if (e) {
    if (typeof v !== 'string') return [\`\${at}: not a string\`]
    return mode === 'producer' && !e.values.includes(v) ? [\`\${at}: \${JSON.stringify(v)} is not a \${of}\`] : []
  }
  return check(of, v, mode, at)
}

/**
 * Reads an answer as a consumer: every enum value this version doesn't know becomes what the contract says it means
 * (its enum's \`unknown\`), and a list or map the answer left out is empty. Everything else, extra fields too, is passed
 * through as it came.
 */
export function receive<K extends TypeName>(type: K, raw: unknown): Received<Types[K]> {
  return receiveType(type, raw) as Received<Types[K]>
}

function receiveType(type: string, raw: unknown): Obj {
  const t = SCHEMA.types[type]
  if (!t || !isObj(raw)) return {}
  const out: Obj = { ...raw }
  for (const [name, spec] of Object.entries(t.fields)) {
    const { opt, list, map } = parseSpec(spec)
    const v = raw[name]
    if (v === undefined || v === null) {
      if (list && !opt) out[name] = []
      if (map && !opt) out[name] = {}
      continue
    }
    out[name] = receiveValue(spec, v)
  }
  return out
}

function receiveValue(spec: string, v: unknown): unknown {
  const { list, map, of } = parseSpec(spec)
  if (list) return Array.isArray(v) ? v.map((x) => receiveValue(of, x)) : v
  if (map) return isObj(v) ? Object.fromEntries(Object.entries(v).map(([k, x]) => [k, receiveValue(of, x)])) : v
  const e = SCHEMA.enums[of]
  if (e) return e.values.includes(v as string) ? v : e.unknown
  if (SCHEMA.types[of]) return isObj(v) ? receiveType(of, v) : v
  return v
}`;

// ---- Swift (iOS) ----

// Swift keywords a contract word may be: declared in backticks (a member reference after `.` needs none).
const SWIFT_KEYWORDS = new Set(
  ("associatedtype class deinit enum extension fileprivate func import init inout internal let open operator private " +
    "protocol public rethrows static struct subscript typealias var break case catch continue default defer do else " +
    "fallthrough for guard if in repeat return throw switch where while Any as false is nil self Self super throws true try")
    .split(" "),
);
const swId = (n) => (SWIFT_KEYWORDS.has(n) ? `\`${n}\`` : n);

function swift() {
  const top = SWIFT_NS ?? `${pascal(NAME)}Contract`;
  const L = [];
  L.push(header("//"), "", "import Foundation", "");
  L.push(`/// The ${NAME} contract these types were made from.`);
  L.push(`public enum ${top} {`, `    public static let sha256 = "${sha}"`, "}", "");
  // B: what goes in the namespace (or at the top level when the contract has none).
  const B = [];
  for (const [name, e] of Object.entries(C.enums)) {
    B.push(docLines(e.doc, "", "///").trimEnd());
    B.push(`public enum ${name}: String, Codable, Hashable, Sendable {`);
    for (const v of e.values) {
      const n = caseName(e, v);
      B.push(n === v ? `    case ${swId(n)}` : `    case ${swId(n)} = "${v}"`);
    }
    if (isOpen(e)) B.push("    /// A value this version doesn't know.", "    case unknown");
    B.push("");
    B.push(`    /// A value this version doesn't know is \`.${isOpen(e) ? "unknown" : caseName(e, e.unknown)}\`.`);
    B.push("    public init(from decoder: Decoder) throws {");
    B.push(`        self = Self(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .${isOpen(e) ? "unknown" : caseName(e, e.unknown)}`);
    B.push("    }", "}", "");
  }
  const usesJson = hasUnions() || Object.values(C.types).some((t) => Object.values(t.fields).some((spec) => parse(spec).of === "json"));
  if (usesJson) B.push(SWIFT_JSON_VALUE, "");
  const swType = (spec) => {
    const { list, map, of, opt } = parse(spec);
    const base = of === "string" ? "String" : of === "int" ? "Int64" : of === "bool" ? "Bool" : of === "json" ? "JSONValue" : isBlocksRef(of) ? `Blocks.${of.slice(7)}` : of;
    return (list ? `[${base}]` : map ? `[String: ${base}]` : base) + (opt ? "?" : "");
  };
  for (const [name, t] of Object.entries(C.types)) {
    if (t.doc) B.push(`/// ${t.doc}`);
    const fields = Object.entries(t.fields);
    B.push(`public struct ${name}: Codable, Hashable, Sendable {`);
    for (const [f, spec] of fields) B.push(`    public var ${swId(f)}: ${swType(spec)}`);
    if (fields.length) B.push("");
    const args = fields.map(([f, spec]) => `${swId(f)}: ${swType(spec)}${parse(spec).opt ? " = nil" : ""}`).join(", ");
    B.push(`    public init(${args}) {`);
    for (const [f] of fields) B.push(`        self.${swId(f)} = ${swId(f)}`);
    B.push("    }", "}", "");
  }
  for (const [name, u] of Object.entries(C.unions)) swUnion(B, name, u);
  if (hasUnions()) swLimitsAndPlaces(B);
  if (Object.keys(C.methods).length) {
    B.push("/// Each method's name, as called.");
    B.push("public enum Method: String, CaseIterable, Sendable {");
    for (const name of Object.keys(C.methods)) B.push(`    case ${swId(name)}`);
    B.push("}", "");
    for (const [role, ms] of methodsOf()) {
      B.push(`/// What ${ROLE_WHO[role]} may call.`);
      B.push(`public static let ${role}Methods: [Method] = [${ms.map((m) => `.${m}`).join(", ")}]`, "");
    }
  }
  if (Object.keys(C.routes).length) {
    B.push("/// Each route's path, without a leading slash; a route with a query has it (relay sockets: `?v=1`).");
    B.push("public enum CloudPath {");
    for (const [name, r] of Object.entries(C.routes)) {
      const ps = params(r.path);
      const body = segments(r.path).map((s) => (s.lit ?? `\\(${s.param})`)).join("") + (r.query ? `?${r.query}` : "");
      if (!ps.length) B.push(`    public static let ${name} = "${body}"`);
      else B.push(`    public static func ${name}(${ps.map((p) => `_ ${p.param}: String`).join(", ")}) -> String { "${body}" }`);
    }
    B.push("}", "");
  }
  if (C.errors) {
    B.push(`/// ${C.errors.doc}`);
    B.push("public enum CloudErrorCode: String, Sendable {");
    for (const code of Object.keys(C.errors.codes)) B.push(`    case ${swId(code)}`);
    B.push("    /// A code this version doesn't know.", "    case unknown", "");
    B.push("    public init(code: String) {", "        self = Self(rawValue: code) ?? .unknown", "    }", "");
    B.push("    public var status: Int? {", "        switch self {");
    for (const [code, status] of Object.entries(C.errors.codes)) B.push(`        case .${code}: ${status}`);
    B.push("        case .unknown: nil", "        }", "    }", "}", "");
  }
  const D = [];
  D.push("/// Decodes `data` as the contract type `name`; false when the contract has no such type. For the fixtures' tests.");
  D.push("public static func decode(_ name: String, _ data: Data) throws -> Bool {");
  D.push("    let d = JSONDecoder()", "    switch name {");
  for (const name of [...Object.keys(C.types), ...Object.keys(C.unions)]) D.push(`    case "${name}": _ = try d.decode(${name}.self, from: data)`);
  D.push("    default: return false", "    }", "    return true", "}");
  const indent = (lines) => lines.join("\n").split("\n").map((l) => (l ? `    ${l}` : l));
  if (SWIFT_NS) L.push(`extension ${top} {`, ...indent([...B, ...D]), "}");
  else L.push(...B, `extension ${top} {`, ...indent(D), "}");
  return L.join("\n").replace(/\n{3,}/g, "\n\n").trimEnd() + "\n";
}

/** Any JSON: a value the contract leaves open. Decoded as it came, so a newer producer's value is kept. */
const SWIFT_JSON_VALUE = `/// Any JSON: a value the contract leaves open (not typed yet). Kept as it came.
public enum JSONValue: Codable, Hashable, Sendable {
    case null
    case bool(Bool)
    case int(Int64)
    case double(Double)
    case string(String)
    case array([JSONValue])
    case object([String: JSONValue])

    public init(from decoder: Decoder) throws {
        let c = try decoder.singleValueContainer()
        if c.decodeNil() {
            self = .null
        } else if let v = try? c.decode(Bool.self) {
            self = .bool(v)
        } else if let v = try? c.decode(Int64.self) {
            self = .int(v)
        } else if let v = try? c.decode(Double.self) {
            self = .double(v)
        } else if let v = try? c.decode(String.self) {
            self = .string(v)
        } else if let v = try? c.decode([JSONValue].self) {
            self = .array(v)
        } else {
            self = .object(try c.decode([String: JSONValue].self))
        }
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.singleValueContainer()
        switch self {
        case .null: try c.encodeNil()
        case let .bool(v): try c.encode(v)
        case let .int(v): try c.encode(v)
        case let .double(v): try c.encode(v)
        case let .string(v): try c.encode(v)
        case let .array(v): try c.encode(v)
        case let .object(v): try c.encode(v)
        }
    }
}`;

// ---- Rust (the host and the guest) ----

function rust() {
  const L = [];
  L.push(header("//!"));
  if (Object.keys(C.routes).length) L.push("//!", "//! Paths here start with a slash, as the host and the guest sign them.");
  L.push("");
  L.push(
    "#![allow(clippy::doc_markdown, clippy::struct_field_names, clippy::struct_excessive_bools, reason = \"generated from the contract\")]",
    "",
  );
  const usesMap = Object.values(C.types).some((t) => Object.values(t.fields).some((spec) => parse(spec).map));
  if (usesMap) L.push("use std::collections::BTreeMap;", "");
  L.push("use serde::{Deserialize, Serialize};", "");
  L.push("/// The sha256 of the contract these types were made from.", `pub const CONTRACT_SHA256: &str = "${sha}";`, "");
  for (const [name, e] of Object.entries(C.enums)) {
    L.push(docLines(e.doc, "", "///").trimEnd());
    L.push("#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]");
    L.push(`pub enum ${name} {`);
    // serde reads a word it doesn't know as the variant marked `other`, which must be the last.
    for (const v of [...e.values.filter((x) => x !== e.unknown), ...e.values.filter((x) => x === e.unknown)]) {
      if (v === e.unknown) L.push("    /// Also what a value this version doesn't know is read as.", "    #[default]");
      L.push(v === e.unknown ? `    #[serde(rename = "${v}", other)]` : `    #[serde(rename = "${v}")]`, `    ${pascal(caseName(e, v))},`);
    }
    if (isOpen(e)) L.push("    /// A value this version doesn't know.", "    #[default]", '    #[serde(rename = "unknown", other)]', "    Unknown,");
    L.push("}", "");
    L.push(`impl ${name} {`, "    pub const fn as_str(self) -> &'static str {", "        match self {");
    for (const v of e.values) L.push(`            Self::${pascal(caseName(e, v))} => "${v}",`);
    if (isOpen(e)) L.push('            Self::Unknown => "unknown",');
    L.push("        }", "    }", "}", "");
  }
  const rsType = (spec) => {
    const { list, map, of, opt } = parse(spec);
    // A blocks type stays JSON here: the host reads and writes blocks with kith-blocks, and the wire crate checks them
    // against the blocks schema (`imports`), so the host has no second Block type.
    const base = of === "string" ? "String" : of === "int" ? "i64" : of === "bool" ? "bool" : of === "json" || isBlocksRef(of) ? "serde_json::Value" : of;
    const t = list ? `Vec<${base}>` : map ? `BTreeMap<String, ${base}>` : base;
    return opt ? `Option<${t}>` : t;
  };
  if (Object.values(C.types).some((t) => t.nullOrAbsent?.length))
    L.push(
      "/// A field that was sent, null included.",
      "fn sent<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {",
      "    T::deserialize(d).map(Some)",
      "}",
      "",
    );
  for (const [name, t] of Object.entries(C.types)) {
    if (t.doc) L.push(`/// ${t.doc}`);
    const fields = Object.entries(t.fields);
    L.push("#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]");
    // The contract's names are what goes on the wire: camelCase ones are snake_case fields renamed, snake_case ones
    // are the fields' own names.
    if (fields.length && C.fieldCase !== "snake") L.push('#[serde(rename_all = "camelCase")]');
    if (!fields.length) {
      L.push(`pub struct ${name} {}`, "");
      continue;
    }
    L.push(`pub struct ${name} {`);
    for (const [f, spec] of fields) {
      // `nullOrAbsent`: null says something an absent field doesn't, so both are kept (`Some(None)` and `None`).
      const both = t.nullOrAbsent?.includes(f);
      if (both) {
        L.push('    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "sent")]');
        L.push('    #[allow(clippy::option_option, reason = "null and absent differ")]');
      } else if (parse(spec).opt) L.push('    #[serde(default, skip_serializing_if = "Option::is_none")]');
      L.push(`    pub ${rsId(snake(f))}: ${both ? `Option<${rsType(spec)}>` : rsType(spec)},`);
    }
    L.push("}", "");
  }
  for (const [name, u] of Object.entries(C.unions)) rsUnion(L, name, u);
  if (hasUnions()) rsLimitsAndPlaces(L);
  if (Object.keys(C.routes).length) {
    L.push("/// Each route's path and query, as signed.", "pub mod path {");
    for (const [name, r] of Object.entries(C.routes)) {
      const ps = params(r.path);
      const body = "/" + segments(r.path).map((s) => (s.lit ?? `{${snake(s.param)}}`)).join("") + (r.query ? `?${r.query}` : "");
      if (!ps.length) L.push(`    pub const ${screaming(name)}: &str = "${body}";`);
      else {
        L.push(`    pub fn ${snake(name)}(${ps.map((p) => `${snake(p.param)}: &str`).join(", ")}) -> String {`);
        L.push(`        format!("${body}")`, "    }");
      }
    }
    L.push("}", "");
  }
  if (C.errors) {
    L.push(`/// ${C.errors.doc}`, "#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]", "pub enum ErrorCode {");
    for (const code of Object.keys(C.errors.codes)) L.push(`    ${pascal(code)},`);
    L.push("    /// A code this version doesn't know.", "    Unknown,", "}", "");
    L.push("impl ErrorCode {", "    pub fn from_code(code: &str) -> Self {", "        match code {");
    for (const code of Object.keys(C.errors.codes)) L.push(`            "${code}" => Self::${pascal(code)},`);
    L.push("            _ => Self::Unknown,", "        }", "    }", "");
    L.push("    pub const fn as_str(self) -> &'static str {", "        match self {");
    for (const code of Object.keys(C.errors.codes)) L.push(`            Self::${pascal(code)} => "${code}",`);
    L.push('            Self::Unknown => "unknown",', "        }", "    }", "");
    L.push("    pub const fn status(self) -> Option<u16> {", "        match self {");
    const byStatus = new Map();
    for (const [code, status] of Object.entries(C.errors.codes)) byStatus.set(status, [...(byStatus.get(status) ?? []), code]);
    for (const [status, codes] of byStatus) L.push(`            ${codes.map((c) => `Self::${pascal(c)}`).join(" | ")} => Some(${status}),`);
    L.push("            Self::Unknown => None,", "        }", "    }", "}", "");
  }
  if (Object.keys(C.methods).length) rsMethods(L);
  if (Object.keys(C.commands).length) rsCommands(L);
  if (Object.keys(C.methods).length || Object.keys(C.commands).length) rsSchema(L);
  L.push("/// Decodes `value` as the contract type `name`; None when the contract has no such type. For the fixtures' tests.");
  L.push("pub fn decode(name: &str, value: serde_json::Value) -> Option<Result<(), serde_json::Error>> {");
  L.push("    Some(match name {");
  for (const name of Object.keys(C.types)) L.push(`        "${name}" => serde_json::from_value::<${name}>(value).map(drop),`);
  for (const name of Object.keys(C.unions)) L.push(`        "${name}" => {`, `            drop(${name}::from_value(value));`, "            Ok(())", "        }");
  L.push("        _ => return None,", "    })", "}");
  return L.join("\n").replace(/\n{3,}/g, "\n\n").trimEnd() + "\n";
}

function rsMethods(L) {
  L.push("/// Each method's name, as called.", "pub mod method {");
  for (const [name, m] of Object.entries(C.methods)) {
    if (m.doc) L.push(`    /// ${m.doc}`);
    L.push(`    pub const ${screaming(name)}: &str = "${name}";`);
  }
  L.push("}", "");
  for (const [role, ms] of methodsOf()) {
    L.push(`/// What ${ROLE_WHO[role]} may call.`);
    L.push(`pub const ${screaming(role)}_METHODS: &[&str] = &[${ms.map((m) => `method::${screaming(m)}`).join(", ")}];`, "");
  }
}

/** Each command as a function of its params and options, giving the arguments to run the kernel with. */
function rsCommands(L) {
  L.push("/// Each command's arguments, as the kernel takes them.", "pub mod command {");
  for (const [name, c] of Object.entries(C.commands)) {
    const ps = c.args.filter((a) => a.startsWith("{")).map((a) => snake(a.slice(1, -1)));
    const opts = Object.entries(c.options ?? {});
    const doc = [c.doc, ...opts.map(([o, flag]) => `\`${snake(o)}\` adds \`${flag} <${snake(o)}>\`.`)].filter(Boolean).join(" ");
    if (doc) L.push(`    /// ${doc}`);
    const life = ps.length || opts.length ? "'a" : "'static";
    const sig = [...ps.map((p) => `${rsId(p)}: &'a str`), ...opts.map(([o]) => `${rsId(snake(o))}: Option<&'a str>`)].join(", ");
    const lt = life === "'a" ? "<'a>" : "";
    const args = c.args.map((a) => (a.startsWith("{") ? rsId(snake(a.slice(1, -1))) : `"${a}"`)).join(", ");
    L.push(`    pub fn ${rsId(snake(name))}${lt}(${sig}) -> Vec<&${life} str> {`);
    if (!opts.length) L.push(`        vec![${args}]`);
    else {
      L.push(`        let mut args = vec![${args}];`);
      for (const [o, flag] of opts) L.push(`        if let Some(v) = ${rsId(snake(o))} {`, `            args.extend(["${flag}", v]);`, "        }");
      L.push("        args");
    }
    L.push("    }");
  }
  L.push("}", "");
  L.push("/// Each command's name and the spec of what it prints (a type, or `[T]` for a list of one). For the fixtures' tests.");
  L.push(`pub const COMMANDS: &[(&str, &str)] = &[${Object.entries(C.commands).map(([n, c]) => `("${n}", "${c.result}")`).join(", ")}];`, "");
}

function rsSchema(L) {
  L.push("/// The contract as data, for `crate::check` (the producer's strict check and the consumer's).");
  L.push("pub static SCHEMA: crate::check::Schema = crate::check::Schema {");
  L.push("    enums: &[");
  for (const [name, e] of Object.entries(C.enums)) {
    L.push(`        crate::check::EnumSchema { name: "${name}", values: &[${e.values.map((v) => `"${v}"`).join(", ")}], unknown: "${e.unknown}" },`);
  }
  L.push("    ],", "    types: &[");
  for (const [name, t] of Object.entries(C.types)) {
    const fields = Object.entries(t.fields).map(([f, spec]) => `("${f}", "${spec}")`).join(", ");
    const omit = (t.mayOmit ?? []).map((f) => `"${f}"`).join(", ");
    L.push(`        crate::check::TypeSchema { name: "${name}", fields: &[${fields}], may_omit: &[${omit}] },`);
  }
  L.push("    ],", "    unions: &[");
  for (const [name, u] of Object.entries(C.unions)) {
    const shared = Object.entries(u.shared).map(([f, spec]) => `("${f}", "${spec}")`).join(", ");
    const hostOnly = (u.hostOnly ?? []).map((f) => `"${f}"`).join(", ");
    const variants = Object.entries(u.variants).map(([tag, t]) => `("${tag}", "${t}")`).join(", ");
    L.push(
      `        crate::check::UnionSchema { name: "${name}", tag: "${u.union}", shared: &[${shared}], host_only: &[${hostOnly}], variants: &[${variants}], unknown: "${u.unknown}" },`,
    );
  }
  L.push("    ],", "    methods: &[");
  for (const [name, m] of Object.entries(C.methods)) {
    L.push(
      `        crate::check::MethodSchema { name: "${name}", who: &[${m.who.map((w) => `"${w}"`).join(", ")}], params: "${paramsType(name)}", result: "${m.result}" },`,
    );
  }
  L.push("    ],");
  // The contracts a `blocks.X` field names, by prefix.
  const imports = blocksUsed().size ? '("blocks", &crate::blocks::SCHEMA)' : "";
  L.push(`    imports: &[${imports}],`, "};", "");
}

/** The wire crate's copy of the blocks contract: the schema data alone, with no Rust types (those are kith-blocks'). */
function rustSchema() {
  const L = [header("//!"), "", "/// The sha256 of the contract this schema was made from.", `pub const CONTRACT_SHA256: &str = "${sha}";`, ""];
  rsSchema(L);
  return L.join("\n").replace(/\n{3,}/g, "\n\n").trimEnd() + "\n";
}

// ---- unions, limits, places and words (the blocks contract) ----

const hasUnions = () => Object.keys(C.unions).length > 0;
/** A union's shared fields as a type of their own (`BlockShared`), for the checks. Every optional one may be left out. */
const sharedTypes = () =>
  Object.entries(C.unions).map(([name, u]) => [
    `${name}Shared`,
    { fields: u.shared, mayOmit: Object.entries(u.shared).filter(([, spec]) => parse(spec).opt).map(([f]) => f) },
  ]);
/** Each limit as { key, prop, n }, in the contract's order. */
const limitList = () => Object.entries(C.limits).flatMap(([key, lim]) => Object.entries(lim).map(([prop, n]) => ({ key, prop, n })));
const limitSwiftName = ({ key, prop }) => {
  const base = limitKey(key).map(pascal).join("");
  return base[0].toLowerCase() + base.slice(1) + pascal(prop);
};
const limitRustName = ({ key, prop }) => screaming(`${limitKey(key).join("_")}_${prop}`);
const placeCase = (p) => caseName(C.enums.Place, p);
const quoted = (xs) => xs.map((x) => JSON.stringify(x)).join(", ");

/** The enums whose unknown value makes a whole block draw its fallback (`wholeBlock` in the contract). */
const wholeEnums = () => Object.keys(C.enums).filter((n) => C.enums[n].wholeBlock);

/** Boolean expressions (Swift) that are true when `v`, a value of `type`, holds a wholeBlock enum's unknown value. */
function swWhole(type, v, d = 0) {
  const out = [];
  for (const [f, spec] of Object.entries(C.types[type].fields)) {
    const { list, of, opt } = parse(spec);
    const acc = `${v}.${swId(f)}`;
    if (C.enums[of]?.wholeBlock && !list) out.push(`${acc} == .unknown`);
    else if (C.types[of]) {
      const w = `w${d + 1}`;
      const inner = swWhole(of, list || opt ? w : acc, d + 1);
      if (!inner.length) continue;
      const body = inner.join(" || ");
      if (list) out.push(`${opt ? `(${acc} ?? [])` : acc}.contains(where: { ${w} in ${body} })`);
      else if (opt) out.push(`${acc}.map({ ${w} in ${body} }) ?? false`);
      else out.push(...inner);
    }
  }
  return out;
}

/** The same in Rust. */
function rsWhole(type, v, d = 0) {
  const out = [];
  for (const [f, spec] of Object.entries(C.types[type].fields)) {
    const { list, of, opt } = parse(spec);
    const acc = `${v}.${rsId(snake(f))}`;
    if (C.enums[of]?.wholeBlock && !list) out.push(opt ? `${acc} == Some(${of}::Unknown)` : `${acc} == ${of}::Unknown`);
    else if (C.types[of]) {
      const w = `w${d + 1}`;
      const inner = rsWhole(of, list || opt ? w : acc, d + 1);
      if (!inner.length) continue;
      const body = inner.join(" || ");
      if (list) out.push(`${acc}.iter()${opt ? ".flatten()" : ""}.any(|${w}| ${body})`);
      else if (opt) out.push(`${acc}.as_ref().is_some_and(|${w}| ${body})`);
      else out.push(...inner);
    }
  }
  return out;
}

// -- TypeScript --

function tsUnions(L) {
  const tsType = (spec) => {
    const { list, map, of } = parse(spec);
    const base = of === "int" ? "number" : of === "bool" ? "boolean" : of === "json" ? "unknown" : of;
    return list ? `${base}[]` : map ? `Record<string, ${base}>` : base;
  };
  L.push("// ---- unions: a block is its shared fields and the one body its `type` names ----", "");
  for (const [name, u] of Object.entries(C.unions)) {
    L.push(`/** What every ${name} has, whatever its type. */`, `export interface ${name}Shared {`);
    for (const [f, spec] of Object.entries(u.shared)) L.push(parse(spec).opt ? `  ${f}?: ${tsType(spec)} | null` : `  ${f}: ${tsType(spec)}`);
    L.push("}", "");
    const vs = Object.entries(u.variants).map(([tag, t]) => `({ ${u.union}: '${tag}' } & ${t})`);
    vs.push(`{ ${u.union}: 'unknown'; sentType: string; raw: unknown }`);
    L.push(`/** A ${name} as a consumer reads it (decode${name}): one it can't read is 'unknown', with \`${u.unknown}\` to draw. */`);
    L.push(`export type ${name} = ${name}Shared & (${vs.join(" | ")})`, "");
  }
  L.push("interface UnionSchema {", "  tag: string", "  shared: Record<string, string>", "  hostOnly: readonly string[]", "  variants: Record<string, string>", "  unknown: string", "}", "");
  L.push("export const UNIONS: Record<string, UnionSchema> = {");
  for (const [name, u] of Object.entries(C.unions)) {
    const shared = Object.entries(u.shared).map(([f, s]) => `${f}: '${s}'`).join(", ");
    const variants = Object.entries(u.variants).map(([tag, t]) => `${tag}: '${t}'`).join(", ");
    L.push(`  ${name}: { tag: '${u.union}', shared: { ${shared} }, hostOnly: [${(u.hostOnly ?? []).map((h) => `'${h}'`).join(", ")}], variants: { ${variants} }, unknown: '${u.unknown}' },`);
  }
  L.push("}", "");
  L.push("/** A block holding one of these enums' unknown value draws its fallback instead. */");
  L.push(`const WHOLE_BLOCK: readonly string[] = [${wholeEnums().map((n) => `'${n}'`).join(", ")}]`, "");
  L.push("/** The limits the validator holds blocks to. A renderer reads only foldAt; the places' shown and perPage. */");
  L.push(`export const LIMITS = ${JSON.stringify(C.limits, null, 2)} as const`, "");
  L.push("/** Where a block may go and how much of it a place draws. */");
  L.push(`export const PLACES = ${JSON.stringify(C.places, null, 2)} as const`, "");
}

function tsRuntimeWithUnions() {
  const edits = [
    [
      "  const t = SCHEMA.types[type]\n  if (!t) return [",
      "  if (UNIONS[type]) return checkUnion(type, value, mode, at)\n  const t = SCHEMA.types[type]\n  if (!t) return [",
    ],
    ["  if (SCHEMA.types[of]) return isObj(v) ? receiveType(of, v) : v", "  if (UNIONS[of]) return decodeUnion(of, v)\n  if (SCHEMA.types[of]) return isObj(v) ? receiveType(of, v) : v"],
  ];
  let out = TS_RUNTIME;
  for (const [from, to] of edits) {
    if (!out.includes(from)) throw new Error("gen.mjs: TS_RUNTIME changed under the union edits");
    out = out.replace(from, () => to);
  }
  const decoders = Object.keys(C.unions)
    .map(
      (n) =>
        `export const decode${n} = (raw: unknown): Received<${n}> => decodeUnion('${n}', raw) as Received<${n}>\n` +
        `/** A list of ${n}s: one it can't read doesn't spoil the rest, and what isn't a list is empty. */\n` +
        `export const decode${n}s = (raw: unknown): Received<${n}>[] => (Array.isArray(raw) ? raw.map(decode${n}) : [])`,
    )
    .join("\n");
  return `${out}\n\n${TS_UNION_RUNTIME}\n\n${decoders}`;
}

/** The runtime of a contract that names blocks types: a `blocks.X` is checked and received by the blocks contract's own code. */
function tsRuntimeWithImports(base) {
  const edits = [
    ["  const e = SCHEMA.enums[of]\n  if (e) {\n    if (typeof v", "  if (isBlocksRef(of)) return checkBlocks(of.slice(7), v, mode, at)\n  const e = SCHEMA.enums[of]\n  if (e) {\n    if (typeof v"],
    ["  const e = SCHEMA.enums[of]\n  if (e) return e.values", "  if (isBlocksRef(of)) return receiveBlocks(of.slice(7), v)\n  const e = SCHEMA.enums[of]\n  if (e) return e.values"],
  ];
  let out = base;
  for (const [from, to] of edits) {
    if (!out.includes(from)) throw new Error("gen.mjs: TS_RUNTIME changed under the import edits");
    out = out.replace(from, () => to);
  }
  const receive = [...blocksUsed()].map(([of, kind]) => {
    const n = of.slice(7);
    return `  ${n}: ${kind === "type" ? `(raw) => Blocks.receive('${n}', raw)` : `Blocks.decode${n}`},`;
  });
  return `${out}

const isBlocksRef = (of: string) => of.startsWith('blocks.')

/** A \`blocks.X\` field: the blocks contract checks it (a union's unknown type is fine to a consumer, see Blocks.check). */
function checkBlocks(name: string, v: unknown, mode: 'producer' | 'consumer', at: string): string[] {
  const e = Blocks.SCHEMA.enums[name]
  if (e) {
    if (typeof v !== 'string') return [\`\${at}: not a string\`]
    return mode === 'producer' && !e.values.includes(v) ? [\`\${at}: \${JSON.stringify(v)} is not a \${name}\`] : []
  }
  return Blocks.check(name, v, mode, at)
}

/** How a consumer reads each blocks type this contract names: by the blocks contract's own decoders. */
const BLOCKS_RECEIVE: Record<string, (raw: unknown) => unknown> = {
${receive.join("\n")}
}

function receiveBlocks(name: string, v: unknown): unknown {
  return BLOCKS_RECEIVE[name]?.(v) ?? v
}`;
}

const TS_UNION_RUNTIME = `/** A union's problems: its shared fields and, when its tag names a variant this version has, that variant's. */
function checkUnion(name: string, value: unknown, mode: 'producer' | 'consumer', at: string): string[] {
  const u = UNIONS[name]
  if (!u) return [\`\${at}: no union \${name} in the contract\`]
  if (!isObj(value)) return [\`\${at}: not an object\`]
  const tag = value[u.tag]
  const variant = typeof tag === 'string' && Object.hasOwn(u.variants, tag) ? u.variants[tag] : undefined
  const shared = check(\`\${name}Shared\`, value, 'consumer', at)
  if (!variant) return mode === 'producer' ? [...shared, \`\${at}.\${u.tag}: \${JSON.stringify(tag)} is not a \${name}\`] : shared
  const own = check(variant, value, mode, at)
  if (mode === 'consumer') return [...shared, ...own]
  const mine = new Set([u.tag, ...Object.keys(u.shared)].map((k) => \`\${at}.\${k}: not in the contract\`))
  return [...shared, ...own.filter((p) => !mine.has(p))]
}

function wholeIn(spec: string, v: unknown): boolean {
  if (v === undefined || v === null) return false
  const { list, map, of } = parseSpec(spec)
  if (list) return Array.isArray(v) && v.some((x) => wholeIn(of, x))
  if (map) return isObj(v) && Object.values(v).some((x) => wholeIn(of, x))
  if (SCHEMA.enums[of]) return WHOLE_BLOCK.includes(of) && v === 'unknown'
  return !!SCHEMA.types[of] && isObj(v) && hasWhole(of, v)
}

function hasWhole(type: string, v: Obj): boolean {
  return Object.entries(SCHEMA.types[type]?.fields ?? {}).some(([f, spec]) => wholeIn(spec, v[f]))
}

/**
 * Reads a union as a consumer, and never fails: a type this version doesn't know, a variant that doesn't read, or one
 * holding a word its consumer can't draw (WHOLE_BLOCK) becomes { tag: 'unknown', sentType, raw } with its shared fields,
 * so the caller draws the fallback. Any other value reads as \`receive\` does (W3, W4).
 */
function decodeUnion(name: string, raw: unknown): unknown {
  const u = UNIONS[name]
  if (!u) return raw
  const o: Obj = isObj(raw) ? raw : {}
  const tag = o[u.tag]
  const sentType = typeof tag === 'string' ? tag : ''
  const shared: Obj = {}
  for (const [f, spec] of Object.entries(u.shared)) {
    const v = o[f]
    if (!parseSpec(spec).opt) shared[f] = typeof v === 'string' ? v : ''
    else if (v !== undefined && v !== null && checkValue(spec, v, 'consumer', f).length === 0) shared[f] = receiveValue(spec, v)
  }
  const variant = Object.hasOwn(u.variants, sentType) ? u.variants[sentType] : undefined
  if (variant && check(variant, o, 'consumer').length === 0) {
    const body = receiveType(variant, o)
    if (!hasWhole(variant, body)) {
      for (const f of Object.keys(u.shared)) delete body[f]
      return { ...body, ...shared, [u.tag]: sentType }
    }
  }
  return { ...shared, [u.tag]: 'unknown', sentType, raw }
}`;

// -- Swift --

function swUnion(B, name, u) {
  const swSpec = (spec) => {
    const { list, map, of, opt } = parse(spec);
    const base = of === "string" ? "String" : of === "int" ? "Int64" : of === "bool" ? "Bool" : of === "json" ? "JSONValue" : of;
    return (list ? `[${base}]` : map ? `[String: ${base}]` : base) + (opt ? "?" : "");
  };
  const shared = Object.entries(u.shared);
  const variants = Object.entries(u.variants);
  B.push(`/// What a ${name} is: its \`${u.union}\` names one of these. A type this version doesn't know, or a body it can't read, is`);
  B.push(`/// \`.unknown\`: draw the block's \`${u.unknown}\`.`);
  B.push("public enum Body: Hashable, Sendable {");
  for (const [tag, t] of variants) B.push(`    case ${swId(tag)}(${t})`);
  B.push("    /// `raw` is the block as it came, so a cached unknown block is written back unchanged.", "    case unknown(type: String, raw: JSONValue)", "");
  B.push(`    /// The \`${u.union}\` word as sent (for \`.unknown\`, the one this version doesn't know).`);
  B.push("    public var typeName: String {", "        switch self {");
  for (const [tag] of variants) B.push(`        case .${tag}: "${tag}"`);
  B.push("        case let .unknown(type, _): type", "        }", "    }", "}", "");
  B.push(`/// A ${name}: the fields every one has, and its body. Decoding never throws (A6), so one block in a list that can't`);
  B.push("/// be read doesn't take the rest down with it.");
  B.push(`public struct ${name}: Codable, Hashable, Sendable, Identifiable {`);
  for (const [f, spec] of shared) B.push(`    public var ${swId(f)}: ${swSpec(spec)}`);
  B.push("    public var body: Body", "");
  const args = [...shared.map(([f, spec]) => `${swId(f)}: ${swSpec(spec)}${parse(spec).opt ? " = nil" : ""}`), "body: Body"].join(", ");
  B.push(`    public init(${args}) {`);
  for (const [f] of shared) B.push(`        self.${swId(f)} = ${swId(f)}`);
  B.push("        self.body = body", "    }", "");
  B.push("    private struct Key: CodingKey {", "        var stringValue: String", "        var intValue: Int? { nil }", "        init(_ name: String) { stringValue = name }");
  B.push("        init?(stringValue: String) { self.stringValue = stringValue }", "        init?(intValue: Int) { return nil }", "    }", "");
  B.push("    public init(from decoder: Decoder) throws {", "        let c = try? decoder.container(keyedBy: Key.self)");
  B.push("        func read<T: Decodable>(_ type: T.Type, _ name: String) -> T? {", "            guard let c else { return nil }");
  B.push("            return try? c.decodeIfPresent(T.self, forKey: Key(name))", "        }");
  for (const [f, spec] of shared) {
    const { opt } = parse(spec);
    B.push(`        ${swId(f) === f ? "" : "self."}${swId(f)} = read(${swSpec(spec).replace(/\?$/, "")}.self, "${f}")${opt ? "" : ' ?? ""'}`);
  }
  B.push(`        let sent = read(String.self, "${u.union}") ?? ""`, "        var made: Body?", "        switch sent {");
  for (const [tag, t] of variants) {
    const whole = swWhole(t, "v");
    B.push(`        case "${tag}":`, `            if let v = try? ${t}(from: decoder)${whole.length ? `, !(${whole.join(" || ")})` : ""} { made = .${swId(tag)}(v) }`);
  }
  B.push("        default: break", "        }", "        body = made ?? .unknown(type: sent, raw: (try? JSONValue(from: decoder)) ?? .null)", "    }", "");
  B.push("    public func encode(to encoder: Encoder) throws {", "        if case let .unknown(_, raw) = body { return try raw.encode(to: encoder) }", "        var c = encoder.container(keyedBy: Key.self)");
  for (const [f, spec] of shared) B.push(`        try c.encode${parse(spec).opt ? "IfPresent" : ""}(${swId(f)}, forKey: Key("${f}"))`);
  B.push("        switch body {");
  for (const [tag] of variants) B.push(`        case let .${tag}(v):`, `            try c.encode("${tag}", forKey: Key("${u.union}"))`, "            try v.encode(to: encoder)");
  B.push("        case .unknown: break", "        }", "    }", "}", "");
}

function swLimitsAndPlaces(B) {
  B.push("/// The limits the contract sets. A host checks them; a renderer draws what it gets and reads only `foldAt`.", "public enum Limits {");
  for (const l of limitList()) B.push(`    public static let ${limitSwiftName(l)} = ${l.n}`);
  B.push("}", "");
  B.push("/// Where a block may go and how much of it a place draws.", "public struct PlaceRule: Hashable, Sendable {");
  B.push("    public var maxBlocks: Int", "    public var perPage: Int?", "    public var types: [String]", "    public var shown: [String: Int]", "    public var narrow: [String: [String: Int]]", "}", "");
  const dict = (o) => (Object.keys(o).length ? `[${Object.entries(o).map(([k, v]) => `${JSON.stringify(k)}: ${typeof v === "object" ? dict(v) : v}`).join(", ")}]` : "[:]");
  B.push("public static let places: [Place: PlaceRule] = [");
  for (const [k, p] of Object.entries(C.places)) {
    B.push(`    .${swId(placeCase(k))}: PlaceRule(maxBlocks: ${p.maxBlocks}, perPage: ${p.perPage ?? "nil"}, types: [${quoted(p.types)}], shown: ${dict(p.shown ?? {})}, narrow: ${dict(p.narrow ?? {})}),`);
  }
  B.push("]", "");
}

// -- Rust --

function rsUnion(L, name, u) {
  const rsSpec = (spec) => {
    const { list, map, of, opt } = parse(spec);
    const base = of === "string" ? "String" : of === "int" ? "i64" : of === "bool" ? "bool" : of === "json" ? "serde_json::Value" : of;
    const t = list ? `Vec<${base}>` : map ? `BTreeMap<String, ${base}>` : base;
    return opt ? `Option<${t}>` : t;
  };
  const shared = Object.entries(u.shared);
  const variants = Object.entries(u.variants);
  const tag = u.union;
  L.push(`/// What a ${name} is: its \`${tag}\` names one of these.`, "#[derive(Clone, Debug, PartialEq, Eq)]", "pub enum Body {");
  for (const [t, ty] of variants) L.push(`    ${pascal(t)}(${ty}),`);
  L.push("    /// A type this version doesn't know, or a body it can't read: kept as it came and written back unchanged.", "    Unknown { raw: serde_json::Value },", "}", "");
  L.push("impl Body {", `    /// The \`${tag}\` word (\`unknown\` for a body this version can't read).`, "    pub fn type_name(&self) -> &str {", "        match self {");
  for (const [t] of variants) L.push(`            Self::${pascal(t)}(_) => "${t}",`);
  L.push('            Self::Unknown { .. } => "unknown",', "        }", "    }", "}", "");
  L.push(`/// A ${name}: the fields every one has, and its body.`, "#[derive(Clone, Debug, PartialEq, Eq)]", `pub struct ${name} {`);
  for (const [f, spec] of shared) L.push(`    pub ${rsId(snake(f))}: ${rsSpec(spec)},`);
  L.push("    pub body: Body,", "}", "");
  L.push(`impl ${name} {`, "    /// Reads a block as a consumer. It never fails: what it can't read is `Body::Unknown`, with the shared fields it could.");
  L.push("    pub fn from_value(raw: serde_json::Value) -> Self {");
  L.push("        fn field<T: serde::de::DeserializeOwned>(raw: &serde_json::Value, name: &str) -> Option<T> {");
  L.push("            raw.get(name).and_then(|v| serde_json::from_value(v.clone()).ok())", "        }");
  L.push(`        let sent = field::<String>(&raw, "${tag}").unwrap_or_default();`);
  L.push("        let body = Self::variant(&sent, &raw);");
  for (const [f, spec] of shared) L.push(`        let ${rsId(snake(f))} = field(&raw, "${f}")${parse(spec).opt ? "" : ".unwrap_or_default()"};`);
  L.push("        Self {");
  for (const [f] of shared) L.push(`            ${rsId(snake(f))},`);
  L.push("            body: body.unwrap_or(Body::Unknown { raw }),", "        }", "    }", "");
  L.push('    #[allow(clippy::manual_filter, reason = "one shape for every variant")]', "    fn variant(sent: &str, raw: &serde_json::Value) -> Option<Body> {", "        match sent {");
  for (const [t, ty] of variants) {
    const whole = rsWhole(ty, "b");
    L.push(`            "${t}" => serde_json::from_value::<${ty}>(raw.clone())`, "                .ok()");
    if (whole.length) L.push(`                .and_then(|b| if ${whole.join(" || ")} { None } else { Some(b) })`);
    L.push(`                .map(Body::${pascal(t)}),`);
  }
  L.push("            _ => None,", "        }", "    }", "");
  L.push("    /// The block as JSON, flat. A `Body::Unknown` is written back exactly as it came.");
  L.push("    pub fn to_value(&self) -> serde_json::Value {", "        let (sent, body) = match &self.body {", "            Body::Unknown { raw } => return raw.clone(),");
  for (const [t] of variants) L.push(`            Body::${pascal(t)}(b) => ("${t}", serde_json::to_value(b)),`);
  L.push("        };", "        let mut map = match body {", "            Ok(serde_json::Value::Object(m)) => m,", "            _ => serde_json::Map::new(),", "        };");
  L.push(`        map.insert("${tag}".into(), sent.into());`);
  for (const [f, spec] of shared) {
    const a = rsId(snake(f));
    if (parse(spec).opt) L.push(`        if let Some(v) = &self.${a} {`, `            map.insert("${f}".into(), serde_json::to_value(v).unwrap_or_default());`, "        }");
    else L.push(`        map.insert("${f}".into(), self.${a}.clone().into());`);
  }
  L.push("        serde_json::Value::Object(map)", "    }", "}", "");
  L.push(`impl Serialize for ${name} {`, "    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {", "        self.to_value().serialize(s)", "    }", "}", "");
  L.push(`impl<'de> Deserialize<'de> for ${name} {`, "    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {", "        Ok(Self::from_value(serde_json::Value::deserialize(d)?))", "    }", "}", "");
}

function rsLimitsAndPlaces(L) {
  L.push("// ---- limits: the validator holds blocks to them; a renderer reads only the fold, `shown` and `per_page` ----", "");
  for (const l of limitList()) L.push(`/// \`${l.key}\` ${l.prop}.`, `pub const ${limitRustName(l)}: usize = ${String(l.n).replace(/(?<=\d)(?=(\d{3})+$)/g, l.n >= 100000 ? "_" : "")};`);
  L.push("");
  L.push("/// Where a block may go and how much of it a place draws.", "#[derive(Clone, Copy, Debug, PartialEq, Eq)]", "pub struct PlaceRules {");
  L.push("    pub max_blocks: usize,", "    /// A page's total, over its sections.", "    pub per_page: Option<usize>,", "    pub types: &'static [&'static str],");
  L.push("    /// How many items of a type the place draws before \"See all\".", "    pub shown: &'static [(&'static str, usize)],");
  L.push("    /// A narrower limit than the type's own: (limit key, property, value).", "    pub narrow: &'static [(&'static str, &'static str, usize)],", "}", "");
  L.push("/// The rules of a place; none for a place this version doesn't know.", "pub const fn place_rules(place: Place) -> Option<PlaceRules> {", "    match place {");
  for (const [k, p] of Object.entries(C.places)) {
    const shown = Object.entries(p.shown ?? {}).map(([t, n]) => `(${JSON.stringify(t)}, ${n})`).join(", ");
    const narrow = Object.entries(p.narrow ?? {}).flatMap(([key, lim]) => Object.entries(lim).map(([prop, n]) => `(${JSON.stringify(key)}, ${JSON.stringify(prop)}, ${n})`)).join(", ");
    L.push(`        Place::${pascal(placeCase(k))} => Some(PlaceRules {`, `            max_blocks: ${p.maxBlocks},`, `            per_page: ${p.perPage === undefined ? "None" : `Some(${p.perPage})`},`);
    L.push(`            types: &[${quoted(p.types)}],`, `            shown: &[${shown}],`, `            narrow: &[${narrow}],`, "        }),");
  }
  L.push(isOpen(C.enums.Place) ? "        Place::Unknown => None," : "        _ => None,", "    }", "}", "");
  const words = Object.entries(C.words);
  if (words.length) L.push("// ---- words: only the validator judges them, so only Rust has them ----", "");
  for (const [k, list] of words) {
    if (k === "refusedChars") {
      const ranges = list.map((r) => r.split("-").map((h) => `'\\u{${h.replace("U+", "")}}'`)).map(([a, b]) => `(${a}, ${b ?? a})`);
      L.push("/// Characters (first, last) a label or text may not hold.", `pub const WORDS_REFUSED_CHARS: &[(char, char)] = &[${ranges.join(", ")}];`);
    } else L.push(`pub const WORDS_${screaming(k)}: &[&str] = &[${quoted(list)}];`);
  }
  if (words.length) L.push("");
}

// -- the debug gallery: every fixture, embedded --

function fixtureFiles() {
  const dir = join(here, "blocks", "fixtures");
  return readdirSync(dir, { recursive: true })
    .map((f) => String(f).split(sep).join("/"))
    .filter((f) => f.endsWith(".json") && !f.startsWith("refused/"))
    .sort()
    .map((f) => ({ path: f, ...JSON.parse(readFileSync(join(dir, f), "utf8")) }));
}

function gallerySwift() {
  const L = ["#if DEBUG", header("//"), "", "import Foundation", ""];
  L.push("/// Every fixture of serve/contract/blocks/fixtures, for the debug gallery. Debug builds only: no fixture reaches a release.");
  L.push("public enum BlocksFixtures {", `    public static let contractSha256 = "${sha}"`, "");
  L.push("    public struct Entry: Sendable {", "        public let path: String", "        public let place: String", "        public let json: String", "    }", "");
  L.push("    public static let all: [Entry] = [");
  for (const f of fixtureFiles()) {
    const json = JSON.stringify(f);
    if (json.includes('"##')) throw new Error(`${f.path}: holds "## which ends a Swift raw string`);
    L.push(`        Entry(path: ${JSON.stringify(f.path)}, place: ${JSON.stringify(f.place ?? "")}, json: ##"${json}"##),`);
  }
  L.push("    ]", "}", "#endif");
  return L.join("\n") + "\n";
}

function galleryTs() {
  const L = [header("//"), "/* eslint-disable */", "", `export const CONTRACT_SHA256 = '${sha}'`, ""];
  L.push("/** One fixture file of serve/contract/blocks/fixtures. Dev only: reached through a dynamic import under import.meta.env.DEV. */");
  L.push("export interface BlocksFixture {", "  path: string", "  place?: string", "  body: unknown", "  twin?: string", "}", "");
  L.push("export const FIXTURES: BlocksFixture[] = [");
  for (const f of fixtureFiles()) L.push(`  ${JSON.stringify(f)},`);
  L.push("]");
  return L.join("\n") + "\n";
}

// ---- write or check ----

const checking = process.argv.includes("--check");
let stale = 0;
for (const name of Object.keys(CONTRACTS)) {
  load(name);
  const make = { ts: typescript, swift, rust, rustSchema, gallerySwift, galleryTs };
  const made = {};
  for (const [path, kind] of Object.entries(CONTRACTS[name].outputs)) {
    const text = (made[kind] ??= make[kind]());
    const file = join(root, path);
    let now = null;
    try {
      now = readFileSync(file, "utf8");
    } catch {}
    if (now === text) continue;
    if (checking) {
      console.error(`${relative(process.cwd(), file)} is not what serve/contract/${name}/contract.json makes: run node serve/contract/gen.mjs`);
      stale++;
    } else {
      writeFileSync(file, text);
      console.log(`wrote ${path}`);
    }
  }
}
if (stale) process.exit(1);
