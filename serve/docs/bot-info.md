# Bot details: API contract

The detail page of a kith bot (role, memory, skills, tools, MCP servers, projects, schedules, cost, model and
package version) is drawn from what `kith <agent> --info-json` prints. The host passes it through; the apps draw it.
Same path as place folders (`place-folders.md`): kernel JSON, host API, apps.

All methods are `POST /api/<method>` (loopback bearer token) or the same call over a phone's E2E channel. They are
read-only and none is in `LOCAL_ONLY` (`api/devices.rs`): a paired phone with the Control scope may read and search
a kith bot's memory. These are the agent's own files, not Kith's bot memory (the host's old `memory` methods are gone).

## `kithInfo { botId, refresh?: bool }`

```json
{ "info": { ...info-json... } | null, "error": "why", "fetchedAt": 1760000000000 }
```

- `info` is null, with no `error`, for a bot that is not a kith agent (no `hqAgent`) and for a group.
- `info` is null with `error` when kith is missing, fails, times out (45 s), prints something that isn't a JSON
  object, or no longer lists the agent. The call is never an error status for these.
- An unknown `botId` is HTTP 400.
- Per agent, a run is reused for 30 s (a failed run for 3 s). Older answers are returned at once and refreshed behind the call; the first
  call waits for kith. Two clients asking together cause one run. `refresh: true` runs kith now, or takes the answer of a run already in flight.
- `fetchedAt` is when kith ran, in unix milliseconds.
- For the built-in scratch agent (its bot has `builtin`), `info.errors.schedules` is dropped and `info.schedules` is `[]`:
  it has no routines, and kith-sched's "no agent 'scratch'" is not a read failure. A real agent's error stays.

### info-json (version 1)

Passed through as is: read the keys you know and ignore the rest. Only `memory.dir` is the host's business.

```
{ "version": 1, "agent", "description", "harness", "model"|null, "effort"|null, "permission_mode"|null, "home",
  "role": { "path", "intro", "sections": [ { "title": "Not yours", "text" } ] },
  "package": { "version"|null, "remote"|null, "dirty", "unpushed", "pinned"|null },
  "skills": [ { "name", "description", "source": "package"|"learned"|"global" } ], "tools": [str],
  "mcp_servers": [ { "name", "kind", "command"|null, "url"|null } ], "plugins": [str],
  "projects": [ { "id", "files", "modified"|null } ],
  "schedules": [ { "id", "cron", "task", "paused", "last_run"|null, "last_status"|null, "next_run"|null,
                  "source": "kith"|"launchd" } ],
  "cost": { "currency": "USD", "today", "week", "month", "all", "requests_month",
            "by_model_month": [ { "model", "usd" } ], "since"|null } | null,
  "memory": { "dir": "/abs", "files": [ { "path" /*relative*/, "bytes", "modified" } ], "total_bytes" },
  "errors": { "<key>": "reason" } }
```

Values to know: `schedules[].source` says where a job comes from (`kith` = kith-sched, `launchd` = the agent's own LaunchAgent, whose `id` is its Label and `last_status` is always null); apps may ignore it.
A job on the core with no cron (interval, once, a hook) has `cron: null` and a `trigger` object; `tz`, `name`, `timeout` and `hook` (an opaque id, never a key) appear when set; plain cron jobs have none of these.

Also: `schedules[].last_status` is `"running"`, `"done"` or null on the files; once the schedules are the core's it is the core's word for the newest run (`running`, `queued`, `done`, `failed`, `cancelled`) or null, and `package.version`
is a fingerprint hash such as `393def5f55`, not a semver number. `errors` names the parts kith could not read (for example `cost`), so a page can say so instead of showing nothing.

## `kithMemoryFile { botId, path }`

```json
{ "path": "notes.md", "text": "...", "bytes": 19, "modified": 1760000000000, "truncated": false }
```

`path` is relative to `info.memory.dir` (the `path` of a `memory.files` entry or of a search hit). Reads stop at
512 KB: `text` is the first 512 KB, `bytes` the file's size, `truncated` true.

HTTP 400, with a message, for: an unknown bot, a bot that is not a kith agent (or whose agent is gone), an empty
path, an absolute path, any `..`, a path that resolves (through symlinks) outside the memory folder, a missing
path, and anything that is not a regular file.

## `kithMemorySearch { botId, query, limit?: int }`

```json
{ "hits": [ { "path": "notes.md", "line": 3, "snippet": "..." } ], "error": "why" }
```

Runs `kith memory search <query> --agent <name> --json -n <limit>`; `hits` are kith's, `path` relative to the memory
folder (`line` may be null). Notes kept for and about other people (`people/`) are left out. `limit` defaults to 20, at
most 50. An empty query gives `{ "hits": [] }`. When kith fails, `hits` is empty and `error` says why. Same 400 for an
unknown or non-kith bot as above.

Each hit gets `"openable": bool`, added by the host: true only when `kithMemoryFile` would accept the hit's `path`.
Hits in the memory folder have relative paths. Learned-skill and shared-file hits keep the absolute path kith gives
and are `openable: false`; show them without a link to open.

## `kithSetPermission { botId, mode }`

```json
{ "info": { ...info-json... } | null, "error": "why", "fetchedAt": 1760000000000 }
```

The one write of this page, and the only hq setting an app can change for a kith bot: runs
`kith <agent> set permission <mode>` (this Mac's permission mode for the agent, kept in `~/.kith/settings.json`; an empty
`mode` forgets it) and answers with the agent's info read back from kith, so the app shows hq's value, not its own pick.
Every entry point of that agent (this app, Discord, Telegram) uses it from its next turn; a turn running now keeps its
mode. kith's refusal (a mode it doesn't know) is HTTP 400 with its text, and hq keeps what it had. A paired phone with
the Control scope may call it, as it may `updateBot`. Same 400 for an unknown or non-kith bot as above.

## `kithSetCallModel { botId, model }`

Same answer and errors as `kithSetPermission`. Runs `kith <agent> set call-model <model>`: the model that answers a
turn spoken in a voice call (`sonnet`, `haiku`, `opus`, `own` for the agent's own model, `default` to forget this
Mac's choice; kith's default is `sonnet`). `info.call_model` is the choice (`default` when none),
`info.call_model_effective` what applies (`""` is the agent's own).

## `kithSchedule { botId, id, op }`

Same answer and errors as `kithSetPermission`. The Schedule card's buttons for one of the agent's kith-sched jobs:
`op` is `pause`, `resume`, `run` or `remove`, run as `kith schedule <pause|resume|run|rm> <agent> <id>` with
`KITH_PERSON` set to the job's person (its `person` in `info.schedules`, read fresh; none is the owner), so kith-sched
stays the only writer of jobs.json and its own rule for `run` holds. A job `info.schedules` doesn't list is a 400.
The owner's only: no member contract lists it. `remove` of a follow-up (see below) also ends its host row, "cancelled by Kai".

## `kithSchedules {}` or `{ refresh: true }`

Every kith agent's schedules in one call (the You > Routines page). Owner only. Fans `kithInfo`'s read (same 30 s
cache, one run per agent at a time; `refresh` forces a fresh read of each) over every live kith agent, once each, through the owner's own bot (an invited person's chat with an agent
is another copy of it and is skipped; with two owner bots the oldest is read, and an agent left with only person chats is
not listed); a group, a bot
that is not a kith agent, one whose agent kith no longer lists and the built-in scratch agent (it keeps nothing and
kith-sched doesn't know it, so its read only ever errors) add nothing. A kept quick chat is an ordinary agent and is listed.

```json
{ "schedules": [ { /* an entry of that agent's info.schedules, as is */, "agent": "personal", "botId": "..." } ],
  "errors": { "<botId>": "reason" }, "fetchedAt": 1764500000000 }
```

Sorted by agent, then job id. `errors` names a bot whose info failed or whose info has `errors.schedules` (`{}` when
none); `fetchedAt` is the oldest read. Pause, resume, run and remove stay `kithSchedule`.

### Follow-ups (`followUp`, `followUpsEnded`)

A follow-up is a one-time job an owner's agent set for itself while it worked (the run socket's `followUp`, owner run tokens
only; `serve/host/src/followups`). The host keeps a row for it (serve.db `follow_ups`) that alone says who set it and what it
may do. Plain jobs are listed exactly as before: no `followUp` key.

A job row of `kithInfo`'s `info.schedules` and of `kithSchedules` carries `followUp` while its host row is live and the job
still has the trigger and task the row set (an agent that edits its jobs.json turns the job into a plain job, and the key goes):

```json
"followUp": { "id": "...", "jobId": "fu-...", "state": "coming", "setBy": "owner_app|terminal|routine|agent",
  "reason": "check the backup", "at": 1764500000000, "source": { "chat": "<botId>", "thread": "<root entry>|null", "entry": "<entry>|null" } | null,
  "ownerRequested": false, "urgent": false, "topic": null, "expiresAt": 1764507200000, "quote": "the owner's message, cut to 160 characters" | null }
```

`notify` is present once a Feed post of the follow-up's run went through the host's notification gate (`serve/host/src/buzz`):
`{"kind": "sent"}` (it may push with sound), `{"kind": "held", "until": <ms>}` (quiet hours, 22:00 to 07:00 local; the push waits
until `until`) or `{"kind": "silent", "countToday": N}` (over a cap: the post landed without sound, "Posted without sound · N
today already"). Follow-ups the owner asked for, and ones a routine the owner made set, are always `sent`. The post lands
either way; only its notification is gated. A call for a follow-up the agent set itself answers `callPerson` with status
`quiet` and a plain `reason` (`kith-call` exit code 8); calls the owner asked for ring as before. A chat with an invited person rings at most once per 10 minutes and 6 times a
day (`rate-limited`, with `retryAfterSeconds`; `kith-call` exit code 6), counted per chat; the owner's chats have no such
limit. The rules are the host kv `notify.rules` (`quietStart`, `quietEnd`, `earlyBefore`, `topicCap`,
`agentCap`, `dueSoonMin`), defaults 22, 7, 9, 2, 4, 180.

`setBy` is decided by the host (an owner's app message, an interactive terminal, a routine the owner made, or the agent's own
doing); `ownerRequested` is true for the first three. No pronouns are used for people in any text the host writes.

A follow-up that ended today stays listed until local midnight, in a list of its own because its job is gone: `kithInfo`'s
`info.followUpsEnded` (that agent's) and `kithSchedules`'s `followUpsEnded` (every agent's, each with `agent` and `botId`).
Each entry is the same object with `state` `fired` | `expired` | `cancelled`, `endedAt`, `endedWhy` (a plain sentence:
"cancelled by Kai", "its job was edited", "missed: its time passed"...) and `reply` (`{chat, entry}` of the message a fired
follow-up made, or null). Replaced and never-written ones are not listed. Cancel is `kithSchedule` with `op: "remove"` on `jobId`.

**When it fires.** The core fires the job as any other, on its own conversation (the source session is never resumed). The host's
launch first asks whether the follow-up is still needed (its time and grace, the source chat, the card it waited for, an edit
of its job); if not, the claimed turn is cancelled with the reason and the row ends with it, no engine starts. Otherwise the
prompt gets the row's context before the task. A run now of a follow-up job runs with the same context. The run's `kith-send`
reply lands in the source thread of the owner's chat with the agent (`source.thread`; the main chat when there is none, or when
the thread is not in that chat). That entry carries, at the top level of its data:

```
"followUp": { "id": "<follow-up id>", "job": "fu-...", "quote": "<the owner's message excerpt or null>" }
```

which apps draw as the follow-up line. The row's `reply` is set to that entry and the row ends `fired` (also when the run made no
reply: `reply` stays null). The run's Feed post points at the reply entry (`source.entry`). The run outbox's `<run>.json` carries
`thread` and `followUp` as the starter wrote them; the run cannot write that file.

## `kithScheduleSave { botId, id?, task, cron?, tz?, draft?, name?, timeout?, model?, effort?, harness? }`

Creates or edits one Kith schedule: `kith schedule add <agent> ... --json`, nothing else writes the job. Owner only.
Exactly one of `cron` (five fields, `tz` optional) or `draft` (the editor's `ScheduleDraft`, converted to the core's
trigger: cron, interval or once). A draft with a webhook or event trigger, or more than one trigger, is refused
("webhook routines come in a later update"). `task` is 1 to 4000 characters and does not start with `-`; `id` is
`[a-z0-9-]{1,64}`; `name` at most 80; `timeout` 60 to 86400 seconds; `model`, `effort` and `harness` one word each.
A one-time trigger in the past is refused.

`person` is never read from the request: a new job runs as the owner, an edit keeps the job's own person.
Send an `id` to edit (an id that does not exist yet is created with it, so the app should send one of its own on a
create: two creates without an id are two jobs). The core may refuse an edit of an imported job; its text comes back
as the error, as is. While schedules run on the host's own runner only a plain `cron` works (a `tz`, `draft`, `name`
or `timeout` is refused with a message); while they are switching every save is refused ("try again shortly").

Answers like `kithSchedule`: `{ "info": ..., "fetchedAt": ..., "id": "<saved id>" }` (or `"error"` in place of `info`).

## `kithScheduleRuns { botId, id?, limit? }`

`kith schedule log <agent>[/<id>] --json`: `{ "runs": [ ... ] }` as kith-sched prints them, the last `limit` (default
20, at most 100). Owner only. Without `id` it is every job of the agent.

Calls: an app sends `send { ..., via: "call" }` for a message spoken in a call (an older host ignores it, an older
app never sends it). The host adds a short voice note to that turn's prompt (spoken sentences, no markdown, send files
to the chat; the chat keeps only the spoken words) and, for a kith bot on its own Claude account, switches the live
session to the call model with `session/set_model` before the prompt, back to the agent's own model on the next typed
turn. Same session and process, so nothing relaunches; a failed switch leaves the turn on the model it had. Schedules,
channels, invited people and backup accounts never switch. A change reaches the next call turn at once.

For a kith bot the host never stores or passes its own model, effort, Fast mode or permission (`updateBot` leaves them
as they were, `kith <agent> --launch-json` is called without `-m`, `-e` or `--permission-mode`): hq is the source.
Old bots may still carry a stale copy in the host's config; it is ignored, not cleared.

## `accessLedger { person?, agent? }` and `removeGrant { kind, key }`: the grants ledger

```json
{ "grants": [ { "key": "read:house:sam:/Users/kai/docs", "kind": "read" | "write" | "domain" | "service",
                "agent": "house", "person": "sam", "name": "Sam", "target": "/Users/kai/docs" | "pypi.org" | "notion/sam",
                "since": 1760000000000 | null, "approved_by": null } ] }
```

Every lasting grant for anyone but the owner, as kith-auth keeps it (`kith-auth ledger [--person p] [--agent a] --json`,
read from `auth.json`; `serve/host/src/api/people.rs`). Kinds `read`, `write` and `domain` are the "always" answers to
escape cards (`serve/host/src/cards/access.rs`): what that person may reach beyond the box in every run of that agent.
Kind `service` is a person's own service grant (`<agent>@<person>`, target the service profile); the owner's are not
listed. `person` `*` is a grant for everyone: a `domain` row with `*` is a website every guest of the agent may connect
to, with `approved_by` `package` (the agent's package declares it in `guest_domains`; it can't be removed) or `owner` (the
owner kept it); other `*` rows are written by hand. `since` is null for a grant written before kith-auth kept times, for a
package's host and for every service grant. On other rows `approved_by` is `owner`, a person id, or null (not recorded).
Both filters are optional
and combine; the per-bot Details page passes `agent` and shows the answer as an Access list, each with Remove. Bot
auto-allow is not in the ledger: it stays the host's per-person toggle (`setAutoAllowBots`).

`key` is the one name for a row, made by kith-auth: `<kind>:<agent>:<person>:<target>`. Kind, agent and person never
hold a `:`, so the target is everything after the third one. `removeGrant` takes that row away
(`kith-auth ledger --rm <key>`) and answers `{ "removed": <the entry> }`. No sweep follows, because nothing outlives a
run for a grant: a run launched after it no longer gets it (`consumeAccess` and `kith-auth granted` are asked at every
launch); a run already going keeps the sandbox it started with. A key the ledger doesn't hold, a `kind` that isn't one
of the four or doesn't match the key's, a filter that isn't a plain id (empty, starting with `-`, not a string), or a
grant still listed after the removal is HTTP 400. Both are owner-only (not in `MEMBER_METHODS`): a member gets 403. A
paired phone needs the Control scope, as for every call.

An "always" that kith-auth refuses (the person uses the agent through the everyone row and has no membership of their
own, or a bot asks for more than its owner holds) stays a once grant. The card says so: its entry gets
`"outcome": "Allowed once only: it can't be kept for always (<kith-auth's reason>)"` and `selected` the once option, and
the apps show `outcome` in place of the option's own words.

## `addGuestSite { agent, host }`: a website every guest of an agent may connect to

`host` is a host name (`example.org`) or a pasted http(s) address, of which only the host is kept, lower case. Exact
names only: a wildcard, an IP address, a port on a bare name and a name only a local network answers (`.local`, `.lan`,
`.home.arpa`, `.ts.net` and the like) are HTTP 400 with a sentence to show, as is an unknown agent. The answer is
`{ "added": <the ledger row> }`, the same shape as `accessLedger`'s (`key` `domain:<agent>:*:<host>`). Adding one twice
succeeds and changes nothing; one the package already declares is answered as it is (`approved_by` `package`) and nothing
is written. Take one away with `removeGrant`. A change applies from the guests' next message. The list is about commands
in guests' runs; opening other web pages may still ask. Owner only and, like `removeGrant`, outside the contract: a host
without it answers as for any unknown method.

## Memory files and tidy-ups (a kith agent's bot)

The files are the truth: `agents/<name>/memory/**` and the shared user layer (`user.md`, `people/`, `projects/` in the
state folder). Every call below takes `botId` (same 400 for an unknown or non-kith bot, or one whose agent is gone) and,
for a file, `shared` (bool: the user layer; default false: the agent's own `memory/`) and `name` (the path inside that
layer, `MEMORY.md`, `people/mum.md`; anything that isn't a Markdown memory file is a 400).

| Method | Arguments | Answer |
| --- | --- | --- |
| `kithMemoryList` | `person?` | `{ agent: [file], shared: [file] }`, `file` = `{ name, shared, path, size, modified }`. With `person` (a plain id such as `alan` or `bot-7a0c9f07`): only the agent's files under `memory/people/<person>/`, `shared` empty; an id with a separator, `.`/`..` or a leading dot is a 400 |
| `kithMemoryRead` | `shared`, `name` | `{ name, shared, text, bytes, modified, truncated?, exists }`; a file not made yet is `text: ""`, `exists: false`; at most 512 KB |
| `kithMemorySave` | `shared`, `name`, `text` | `{ version, warnings }`: Kai's save, never refused (a size cap or a big drop only warns); `version` is `null` when nothing changed |
| `kithMemoryHistory` | `shared`, `name`, `limit?` (50, max 500) | `{ name, shared, versions: [version] }`, newest first |
| `kithMemoryDiff` | `shared`, `name`, `from?`, `to?` (version ids) | `{ from, to, diff }`; by default the version before the newest to the newest; `diff` has `- `/`+ ` lines, `  ` context, `…` gaps |
| `kithMemoryRestore` | `shared`, `name`, `version` | `{ version, warnings }`: the file becomes that version's content, as a new version (cause `restore`) |
| `kithMemoryDelete` | `shared`, `name` | `{ version }`: the file is removed and the deletion is a version (cause `delete`), so `kithMemoryRestore` brings it back. MEMORY.md is refused. Owner only (as `kith memory rm`) |
| `kithMemoryForget` | `text` | `{ forgotten: true, text }`: no agent or tidy writes the fact again (as `kith memory forget`). Owner only |
| `kithMemoryForgetPerson` | `person`, `name?` | `{ person, removed: [{ name, version }] }`: removes the agent's files under `memory/people/<person>/` (or only `name`, relative to that folder), each as a version (cause `delete`) so `kithMemoryRestore` brings it back. A missing folder or file, or a second forget, is a success with `removed: []`. Same id rules as `kithMemoryList`. Owner only |
| `kithMemoryTidyUps` | `limit?` (20, max 100) | `{ tidyUps: [tidyUp] }`, newest first |
| `kithMemoryUndoTidy` | `id` | `{ restored: [label], refused: [{ file, reason }], undone }` |
| `kithMemoryPromotions` | `status?` (`pending` default, `declined`, `approved`, `stale`), `limit?` | `{ promotions: [{ id, file, from, audience, room, projects, reason, asks, status, at, decidedAt }] }` |
| `kithMemoryAnswerPromotion` | `id`, `answer` (`approve` or `keep`) | `{ status: approved/declined/stale, run? }` |

Promotion: tidying may retag a note (frontmatter `audience`, `room`, `projects`; no file moves). A retag that keeps the
readers the same or fewer is applied as a tidy-up (change kind `retagged`, undoable). One that adds readers is stored
as a pending promotion and never applied by tidying; `asks` is the person who must answer (empty: the owner, shown as
"Ask <person>" otherwise). This call answers for the owner only: `approve` of a question asked of another person is
refused, `keep` (keep private) always works. An approval writes `approved_by` / `approved_change` into the note and
a row the kernel checks (`kith_facets.py`); `run` is the tidy-up that wrote it.

`version` = `{ id, at, author: "kai"|"agent"|"tidy"|"unknown", authorBot, cause: "edit"|"delete"|"restore"|"undo"|"tidy"|"baseline", deleted, bytes, lines }`;
`unknown` is a change made outside the hook (an editor, a shell). `tidyUp` = `{ id, at, undone, files: [{ name, shared, version }], changes: [{ kind, file, shared, text, was }] }`;
`kind` is `added`, `archived`, `reviewed` (`text` the new line, `was` the old), `noted` (a new line appended to a note), `moved` (a line of `MEMORY.md` now in a note), `indexed` (the MEMORY.md line naming a note) or `retagged`.
`kithMemoryUndoTidy` puts every file the run wrote back to what it was before, or none of them: when a file changed after
the run (the agent, Kai or a later tidy-up) or its history is gone, nothing is changed and the call answers HTTP 400 with
an error naming each such file and the reason. A file already back does not block. Lines the run added are not learned
again; lines it only moved stay writable. `refused` in the answer is always empty. Calls that change a file also emit the
bot, so a page refetches.

Deprecated names, kept for app builds that predate the "Tidy" rename: `kithMemoryDreams` (same as `kithMemoryTidyUps`, and its
response also carries the list as `dreams`), `kithMemoryUndoDream` (= `kithMemoryUndoTidy`), `undoDream` (= `undoTidy`) and
the `dreams` field of the `memory` response (= `tidyUps`). Old version rows say author/cause `dream`; they are read as `tidy`.

## Thread summaries on rows, the "summary as the row" setting and citations

The thread's prose summary (`docs/memory-context.md`, "Summary") reaches the apps on the thread's row, with no extra call.

- **Row.** The root entry's `data.thread` gains `summary: { text, writtenAt }` once a summary exists (absent before, and for a
  forgotten thread). It rides in the entries the apps already get (`history`, `thread`, live `entry` events), so a list is
  one batch. `data.thread.summaryAudience` (`owner`, `person:<id>`, `room:<chat>` or `shared`) is sent to the owner only.
  An invited person gets `summary` only when the audience is `person:<self>` or `shared`; terminal threads (`owner`) and
  group threads (`room:`) are the owner's for now, since a room's members can't be resolved yet.
- **Setting.** `rowShowsSummary` (bool, default `false`; `false` for bots stored without it) is on every bot the host sends.
  Set it with `updateBot` `{ id, rowShowsSummary: true|false }` (owner only, like every bot setting). The host only stores it:
  an app shows `summary.text` as the row when the setting is on and a summary exists, else the first message.
  A bot's own row in the roster has no thread to read it from, so the bot carries `lastSummary` (the newest thread summary,
  `null` when none): the owner gets every audience, an invited person only `person:<self>` or `shared` (never on a bot
  guest's chat). An app shows it in place of `lastMessage` when `rowShowsSummary` is on.
- **Citation.** `resolveCitation` `{ citation: "kith://thread/<id>#entry=<seq>" }` (`<id>` is a thread's root entry id, or
  `main:<bot id>` for a bot's own chat) returns `{ thread: { id, botId, rootId }, seq, at, entries }` (`at` is the id of the
  entry with that `seq` when it is among `entries`; a thread's newest 500, or 40 around `seq` in a main chat). For anyone
  outside the thread's audience, and for a thread that doesn't exist, was forgotten, or a malformed link, the answer is the
  same `{ error: "not_shared" }`. An invited person may call it (it is on the member allow-list) and gets their own
  threads only, while their agent is still granted. The owner can resolve a member's thread too, as with `history`.
  `forgetThread` `{ thread }` (owner only, what `kith forget --thread` calls) forgets a thread and removes `summary` and
  `summaryAudience` from its row (an `entry` event follows); a forgotten thread's row is served without them either way.
