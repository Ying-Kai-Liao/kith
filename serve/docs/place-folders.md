# Place folders: API contract

Every place a bot talks in (its own chat, a thread or task, a member's lane in a group) can work in an kith project
or a folder the user picked. The agent then loads that project's context (CLAUDE.md, codebase.md, verify.md,
decisions, project memory) the way `kith <agent> -p <project>` does in a terminal.

All methods are `POST /api/<method>` (loopback bearer token) or the same call over a phone's E2E channel. A paired
phone needs only the Control scope: none of these methods is in `LOCAL_ONLY` (`api/devices.rs`).

## Which folder a place works in

First match wins:

1. the place's own pick (`setPlaceFolder`, or `project`/`folder` on `send`),
2. for a member's lane in a group, the room's project (`setRoomProject`),
3. the bot's default project (`BotConfig.project`, set with `createBot` / `updateBot`),
4. the bot's `cwd`, which is the managed workspace unless the user gave the bot a folder,

so a bot and a place with nothing set work exactly as before.

A group has no folder of its own, but it can have a project (the group's `BotConfig.project`, in its bot payload). A
member's lane in a group is a place of that member: it takes the member's own pick for the group's lane
(`setPlaceFolder` with `botId` = the member and `chat` = the group), else the room's project, else the member's
default. Setting the room's project drops every member's own pick for the room, and an agent that joins a room with
a project drops its old pick there, so every agent in the room works in the room's project.

## The `folder` object

Wherever a client reads a place, it gets `folder`:

```json
{ "kind": "project" | "folder" | "workspace",
  "project": "kith",                 // only kind "project"
  "path": "/abs/path" | null,      // where the agent works; null while a project's folder isn't known yet
  "name": "kith",                    // project id, folder name, or "Workspace"
  "inherited": false,              // true: the place has no pick of its own
  "missing": true }                // only when the project has no folder on this Mac, or the folder is gone
```

`kind` is `workspace` when nothing is picked and the bot works in its managed workspace, `folder` for a picked
folder or a bot given its own folder. When `missing` is true the agent works in the bot's `cwd` instead, and says
so in the chat.

Where it is: `history` (`folder` of the bot's own chat), `thread` (`folder` of that thread), `botConversation`
(the bot's own chat), and every bot payload (roster, `bot` events): `bot.folder` is the bot's own chat. A thread's
folder is read with `thread`; after `setPlaceFolder` the bot event fires, so refetch `thread` or use the
response. `folder` is null for a group's payloads.

## Methods

### `projects`

`{ "refresh"?: true }` -> `{ "projects": [ { "id", "path": string|null, "paths": [string], "parent": string|null, "exists": bool } ], "error"?: string }`

kith's registry (`kith project ls --json`, a few seconds cached). `path` is the project's home if that is a folder
here, else the first path that is; `exists` is false when none is. Without kith, or when it fails: `projects: []`
and `error` with the reason, never an error status.

### `recentFolders`

`{}` -> `{ "folders": [ { "path", "name", "project": string|null } ] }`

The folders and projects places were set to, newest first, at most 12. A folder that is gone is left out.

### `listDirs`

`{ "path"?: string, "showHidden"?: bool }` -> `{ "path", "parent": string|null, "isGit", "project": string|null, "dirs": [ { "name", "path", "isGit", "project": string|null } ], "roots": [ { "name", "path" } ] }`

Browsable places are the user's home (the default) and each drive mounted under `/Volumes`. `path` is resolved
(symlinks, `..`) before it is checked; anything outside the roots is refused (HTTP 400, "outside your home folder
and the drives mounted on this computer"). `/Volumes` itself lists the drives. `parent` is null at a root, so
"up" stops there: jump to another root with `roots`. Dot folders and system folders at the top of a root
(`Library`, `Applications`, `System`, ...) are left out unless `showHidden`. `project` is the id of the project
registered at that folder.

Impact on the existing callers (the bot editor's folder picker on desktop and iOS): the response keeps its shape
and adds fields; "up" at the home folder no longer leads to `/Users`; a path outside home and the drives now fails.

### `setPlaceFolder`

`{ "botId", "threadId"?, "chat"?, "project"? | "folder"? | "clear"? }` -> `{ "folder": <folder object> }`

`botId` names the bot (for a group lane, the member). The place is its own chat, or the thread on message
`threadId`, or the group lane `chat` (the group's id). Give exactly one of:

- `project`: a registered kith project id (checked against `kith project ls`),
- `folder`: an absolute path inside the browsable roots,
- `clear`: forget the place's pick, so it inherits again.

The response is the place's new effective folder. When the folder the place works in changes, the place starts a
fresh session: its stored session is dropped (never `session/load`ed), a turn still running there stops, its agent
process restarts in the new folder on the next message, and a turn cut off by a host restart does not resume. The
bot's other places are untouched. Setting what the place already works in is a no-op (no reset). Two clients setting
at once: the last write wins. The `bot` event fires, and the pick goes to `recentFolders`.

Errors (HTTP 400): unknown bot or thread, unknown project, folder outside the roots or not a folder, kith missing.

### `setRoomProject`

`{ "room", "project"? | "clear"? }` -> `{ "room", "project": <id or null> }`

The owner's only (as `setRoomLead`). `room` is a group's id; `project` a registered kith project id, `clear` forgets
it (each member works in its own pick or default again). A folder is refused: a room works in a project. Every member
whose lane in the room changes folder starts a fresh session there, as with `setPlaceFolder`; the room's and each
member's `bot` event fire. `updateBot` never changes a room's project. CLI: `kith group project <room> <id> | --clear`.

Errors (HTTP 400): not a group, unknown project, a folder.

#### Who has a group's project

A group's project is the project of every person seated in the group now. Their access is derived at each launch and
never stored: `projects_of(person) = their own shares (people.projects) ∪ the project of each group room they have an
open stay in, are seated in (the live seat rule: not paused or revoked, and the core lets them run an agent of the room),
and that has a project` (`agent::project_access`). So:

- A member works in it in the group's runs with no share of their own, a member who joins gets it on joining, and in their
  own 1:1 with any agent they hold: a person's 1:1 launch keeps a saved project pick only while they have it, otherwise
  it starts in the bot's default folder (the kernel moves it to their files folder). The pick itself is kept, so it works
  again when the access comes back. (This also applies to an individual un-share, which was never rechecked.)
- It goes at once when the seat goes (leave, removal, pause, revoke, the room's last agent gone, an agent taken away),
  when the room's project is cleared or changed, or when an individual share it came from is taken: the next launch is not
  in it, and a turn running in it is stopped and its process dropped (`Hub::recheck_project_access`, to every bot of the
  person, handled by the actor after any launch in flight, so a cut cannot be passed by a launch that read the access just
  before it). An undo of a pause gives it back; the same project from two groups survives leaving one; a share the owner
  gave is never touched by any of it. Nothing is said in the chat.
- Never granted: the owner, `room-` ids and bot guests. An agent the person can only ask ("Can ask") stays read-only in
  the project: the agent's level is not changed.
- `people` lists it per person as `groupProjects: [{project, room, roomName}]`, read-only and apart from `projects`
  (which `setPersonAccess` writes and is only their own shares).

### `registerProject`

`{ "id", "path" }` -> `{ "project": <as in projects> }`

Runs `kith project add <id> <path>`. `id` is lowercase words joined by single dashes; `path` a folder inside the
browsable roots. kith's own error passes through (HTTP 400), for example when the id exists.

### Starting folder on creation

- `send` takes `project` or `folder` (as `setPlaceFolder`, no `clear`) and applies it to the place the message runs
  in before the turn starts: with tasks on, a message that opens a task puts that new task in the folder, with no
  reset round trip; in a thread it is that thread; otherwise the bot's own chat. A bad value fails the send before
  anything is saved.
- `createBot` / `updateBot` take `project` (the bot's default project; `null` or `""` clears it). Changing the
  default (or the bot's `cwd`) restarts only the places that follow it; places with their own pick keep working.

## What the host runs

| place | kith bots | other backends |
| --- | --- | --- |
| project | `kith <agent> --launch-json -p <id> ...` run in the project's folder; ACP `cwd` = that folder | the project's folder as `cwd` |
| folder | `kith <agent> --launch-json ...` run in the folder, no `-p` (kith finds a project from the cwd) | the folder as `cwd` |
| nothing | as before (kith's `cwd`, else the bot's folder) | the bot's `cwd` |

The project's folder is its home if that is a folder here, else its first path that is. If the project has none
on this computer, the agent works in the bot's folder, `-p` is still passed, and the chat gets a notice. A picked
folder that no longer exists falls back the same way, without `-p`. A thread in a different folder than the bot's
own chat starts fresh instead of forking the main session.
