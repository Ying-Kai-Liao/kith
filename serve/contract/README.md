# Contracts

Each word that crosses a boundary is defined once here, and every side takes its types from that definition. No side
spells the word by hand.

| Boundary | Contract | Producer | Consumers |
| --- | --- | --- | --- |
| Cloud HTTP API | `cloud/contract.json` | `serve/cloud` | desktop + web, iOS (KithKit), host (`remote/`), guest crate |
| Host RPC (an invited person's and a bot guest's methods so far) | `host/contract.json` | `serve/host` (`api/`) | desktop + web, iOS (KithKit), guest crate (the bot's side) |
| Kernel -> host JSON (`kith ls --json`, `kith project ls --json`, `kith <agent> --launch-json`) | `kernel/contract.json` | `kernel/bin/kith` | host (`agent/hq.rs` and its callers) |
| Blocks: the parts a project page is drawn from (data only; the host validates, apps draw) | `blocks/contract.json` | the host (validator, next package) | desktop + web, iOS (KithKit), `core/blocks` (`kith-blocks`) |

`node serve/contract/gen.mjs` writes each side's types from the contract. It is plain Node with no dependencies. CI
runs it with `--check`, which fails when a generated file differs from what the contract makes:

| File | Used by |
| --- | --- |
| `serve/cloud/src/contract.gen.ts` | the cloud: route table, handler answer types, error codes, a strict check of every answer in tests |
| `apps/desktop/src/shared/cloud-contract.gen.ts` | desktop main + renderer and web: types, `paths`, `receive`, `decodeX` |
| `apps/ios/Kit/Sources/KithKit/Models/CloudContract.gen.swift` | iOS: `Codable` types, `CloudPath`, `CloudErrorCode` |
| `serve/host/crates/wire/src/cloud.rs` | host and guest: serde types, `path::`, `ErrorCode` |
| `apps/desktop/src/shared/host-contract.gen.ts` | desktop and web: types, `METHODS`, `Params`/`Results`, `MEMBER_METHODS`, `receive`, `decodeX`; `HostClient.callHost` |
| `apps/ios/Kit/Sources/KithKit/Models/HostContract.gen.swift` | iOS: `HostContract` types and `Method` (`HostClient.call(.name, …)`) |
| `serve/host/crates/wire/src/kernel.rs` | the host: serde types for what the kernel prints, `command::` (each command's arguments), `COMMANDS`, `SCHEMA` |
| `apps/desktop/src/shared/blocks-contract.gen.ts` | desktop and web: block types, `decodeBlock`/`decodeBlocks`, `check`, `LIMITS`, `PLACES` |
| `apps/ios/Kit/Sources/KithKit/Models/Blocks.gen.swift` | iOS: `Blocks` types, `Block` and its `Body`, `Blocks.Limits`, `Blocks.places` |
| `core/blocks/src/gen.rs` | the `kith-blocks` crate: serde types, `Block`/`Body`, limit consts, `place_rules`, `WORDS_*` (Rust only: apps never judge words) |
| `apps/ios/Kit/Sources/KithUI/Blocks/Gallery/BlocksFixtures.gen.swift`, `apps/desktop/src/renderer/blocks/gallery/fixtures.gen.ts` | every fixture of `blocks/fixtures/`, embedded for the debug gallery: the whole Swift file is `#if DEBUG`, and desktop reaches the TS file only through a dynamic import under `import.meta.env.DEV` |
| `serve/host/crates/wire/src/blocks.rs` | the host's wire crate: the blocks contract as `SCHEMA` data only (enums, types, unions; no Rust types), which the host contract's `blocks.<Type>` fields are checked against |
| `serve/host/crates/wire/src/rpc.rs` | the host: serde types, `method::`, `MEMBER_METHODS`/`UNPROVEN_METHODS`/`BOT_METHODS`/`BOT_PENDING_METHODS` (`api/roles.rs`), `SCHEMA` for `check.rs`; the guest crate reads the bot answers with these types |

## What holds

- **W1: each word is defined once.** Enum values, field names, paths and error codes live in `contract.json` and nowhere
  else.
- **W2: a change is seen on every side.** Each generated file carries the contract's sha256 as `CONTRACT_SHA256`. Each
  side's tests hash `contract.json` and fail when the generated file is stale. A renamed or removed value is then a
  compile error wherever it was used. In tests, the cloud checks every JSON answer against its route's type
  (`KITH_CONTRACT_STRICT`), so a handler can't send a field or value the contract doesn't name. The host does the same
  for every answer to an invited person and to a bot guest (`member_call` and `bot_call`, under `cfg(test)`, with
  `kith_wire::check`), and its own enums are held to the contract's words by `api::contract_tests`.
- **W3: an unknown value is handled explicitly.** Each enum says in `contract.json` what a value it doesn't know means
  for a consumer (`"unknown"`), and every side's decoder reads it that way. It never decodes to an error.
  - When `"unknown"` names one of the enum's values, that is the least one, and a word this version doesn't know reads
    as it: a role reads as `member`, a computer's access as `none`. The generated enum has no unknown case.
  - When `"unknown"` is `"unknown"`, the word is a state of its own (TS `'unknown'`, Swift `.unknown`, Rust `Unknown`),
    which each consumer's switch must handle. An access request in a state an app doesn't know is over, never approved.
  - `unknown` is a consumer's word only. The cloud never sends it: no enum may list it, and the producer check refuses
    it.
- **W4: older apps keep working.** `fixtures/compat/` holds the answers of an older cloud, and `fixtures/unknown/` holds
  those of a newer one. Every consumer's tests decode both. Consumers ignore fields they don't know (no
  `deny_unknown_fields`; Swift `Codable` and TS `receive` pass them by); only the producer check refuses them.

## Field specs

`"string"`, `"int"` (ms timestamps are ints), `"bool"`, an enum or type name, `"[T]"` for a list, `"{T}"` for a map
from strings to `T`, and `"json"` for a value the contract leaves open (an entry's `data`, for now). A trailing `?` means a
consumer must accept the field being absent or null. The producer still sends the key, with `null` when there is no
value, unless the type lists the field in `mayOmit`.

A type's `nullOrAbsent` names optional fields where null and absent say different things (`Membership.photo`: none, or
a cloud that doesn't know of it). Rust keeps both, as `Some(None)` and `None`; TypeScript already does, and Swift
reads both as `nil`.

An enum is `{ "values": [...], "unknown": "<one of values>" | "unknown" }`, plus an optional `names` for a value a
language can't use as a name (Swift's `none`) or wouldn't spell that way (`macmini` is `macMini`).

A method (`host/contract.json`) is
`{ "doc", "who": ["member" | "unproven" | "bot" | "botPending"], "params": { fields }, "result": "<type>" }`. `who` makes
the lists of what an invited person may call, their device before it has proven its invite, a bot guest the owner
allowed, and a bot guest still joining or waiting for that allow; the owner may call every method. `params` becomes the
type `<Method>Params`.

The host contract may name a type, union or enum of the blocks contract as `"blocks.<Type>"` (`"[blocks.Block]?"`, `"blocks.Place"`):
any other prefix, or a name the blocks contract doesn't define, is refused by `gen.mjs`. Swift spells it `Blocks.<Type>`
(KithKit has it), TypeScript imports `./blocks-contract.gen.ts` and reads it with that file's own `check` and decoders
(`decodeBlock`, `decodePlace`), and Rust keeps it `serde_json::Value`: `kith_wire::check` finds the type through the
schema's `imports` (`wire/src/blocks.rs`), so the wire crate has no second `Block` type and doesn't depend on
`kith-blocks`. A union is checked like this: a producer's has a known tag, its shared and its variant's fields and no
other keys; a consumer's is fine whatever its tag or body, as long as its `unknown` field is a string.

The blocks contract adds four top-level keys, which `gen.mjs` accepts for it alone:

- `unions`: `{ "Block": { "union": "type", "shared": { fields }, "hostOnly": [...], "variants": { "text": "TextBlock", ... }, "unknown": "fallback" } }`.
  A union is used like a type in a field spec (`"[Block]"`). On the wire it is one flat object: the `shared` fields and
  the fields of the variant its `type` names. `hostOnly` are shared fields only the host writes. `unknown` names the
  shared string a consumer draws for a block it can't read (A6): a type it doesn't know, a variant that doesn't decode, or
  one holding an unknown value of an enum marked `"wholeBlock": true` (the enum must have `"unknown": "unknown"`).
  Decoding a union never fails: Swift `Body.unknown(type:)`, TS `{ type: 'unknown', sentType, raw }`, Rust
  `Body::Unknown { raw }`, which is written back unchanged. `gen.mjs` refuses a tag other than `type`, a variant naming no
  type, a variant named `unknown`, a variant field with a shared field's name, an `unknown` that is not a shared string
  field, a `hostOnly` entry that is not an optional shared field, and a limit that names no field.
- `limits`: `{ "Row.title": { "minChars": 1, "maxChars": 80 }, ... }`. One grammar for a key: `Type` (a limit that is no
  field's, such as `Fallback`), `Type.path` (a field, or a field of a field: `ChartBlock.series.points`), and
  `Type[kind=value].path` for a limit that holds only when the type's enum field `kind` has that value
  (`ChartBlock[kind=bars].series.points`, `Lead[kind=time].text`). Every path segment must be a field of the type before
  it, or `gen.mjs` refuses the key (`Row.bars.points` is refused). Props are whole numbers: `min`/`max` count a list or bound
  a number, `minChars`/`maxChars` count Unicode scalars of a string, `foldAt` is where a text folds, `absMax` bounds a whole number's size either way (a renderer may do arithmetic on it). The validator enforces
  them; a renderer draws what it gets and reads only `foldAt` (and a place's `shown` and `perPage`). The words of the key
  name the constant: Swift `Blocks.Limits.rowsBlockItemsMax`, Rust `ROWS_BLOCK_ITEMS_MAX`, TS `LIMITS['RowsBlock.items'].max`.
- `omitNone`: a top-level `true` says a producer leaves out a field it has no value for (the host's serde skips a `None`), so
  every optional field of the contract's types may be absent, which the producer check then accepts.
- `places`: where blocks go (a value of the `Place` enum): `{ "maxBlocks", "perPage"?, "types": [...], "shown"?: { "rows": 6 },
  "narrow"?: { "MetricBlock.items": { "max": 2 } } }`. A place may only narrow a limit, never widen it.
- `words`: lists the validator matches against text (`hostCard`, `secret`) and characters it refuses (`refusedChars`, ranges
  as `U+1F510-U+1F513`). Rust only.

A command (`kernel/contract.json`) is `{ "doc", "args": [...], "options": { name: flag }, "result": "<type>" | "[<type>]" }`.
An arg `"{name}"` is a parameter of the generated `command::<name>()`; each option adds `flag value` when given. The
kernel contract also sets `"fieldCase": "snake"`: its field names are printed as written (`system_prompt`), not
camelCase.

## Changing the contract

Changes are additive only.

1. To add a field, add it with `?`: older clouds don't send it.
2. To add an enum value, add it to `values`. Older apps read it as the enum's `unknown`, so first check that this is
   safe for the new value. Never change an enum's `unknown`: apps already shipped read new values with the old one.
3. To add a route or error code, add it.
4. Run `node serve/contract/gen.mjs`, add a fixture for the new shape, and fix whatever each side's build or tests now
   report.

Never rename or remove a field, value, route or code. Apps already shipped still send and expect the old word. A
removal needs a new route version (`v2/...`) that runs alongside the old one until no supported app uses it.

Fixtures are `{ "type": "<contract type>", "body": <answer> }` (a host fixture also names its `method`). The blocks
contract's are `{ "place": "page", "body": [<blocks>], "twin": "<the blocks' fallbacks joined>" }`: `fixtures/` are blocks as the
host sends them (every consumer decodes them to the known variant), `unknown/` are a newer host's (every consumer
degrades as the contract says), `compat/` have every optional field absent, and `refused/` (the validator's, Rust only)
are inputs it must refuse. Those in
`fixtures/` are what the producer sends today and pass the producer check. Those in `compat/` and `unknown/` only need to
pass the consumer check.

The host's `fixtures/` are written by the host from real calls of an invited person and of a bot guest
(`KITH_WRITE_FIXTURES=1 cargo test api::contract_tests`, in `serve/host`); without the variable that test fails when an
answer's shape no longer matches its fixture. A fixture is named after its method, except where two callers get the
same method: `hello-as-bot.json` is the `hello` a bot gets. The guest crate reads the bot fixtures with its own
functions (`crates/guest/tests/contract_fixtures.rs`).

The kernel's `fixtures/` are written by the kernel's own check from real runs in a throwaway home
(`KITH_WRITE_FIXTURES=1 kernel/tests/kith-contract-check`): `kith ls --json`, `kith project ls --json`, and
`kith <agent> --launch-json` for the owner and for an invited person, with the temp folder as `/tmp/kith`. Without the
variable it runs the producer check on what the kernel prints now and fails when the shape no longer matches a fixture.
Each kernel fixture names its `command`; the host reads all three folders in `crates/wire/tests/kernel_contract.rs`.
