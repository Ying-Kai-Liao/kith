"""kith_facets — the facets of a memory note: who may see it and where it belongs (docs/memory-context.md).

Facets come from the file's YAML frontmatter, else from the folder the file lives in. Nothing is moved or rewritten.
A file with no facets, or facets this reads wrongly, is owner-only and project-less: the most private reading, so old
data never widens. Python twin of the mapping table in the design doc; the host reads memory_entries.room itself later.
"""
import hashlib, hmac, os, re, sqlite3, sys
from pathlib import Path

ID = re.compile(r'[A-Za-z0-9][A-Za-z0-9._-]{0,63}$')
KERNEL = os.path.dirname(os.path.dirname(os.path.realpath(__file__)))   # where the search command a pointer names lives
KINDS = ('fact', 'preference', 'lesson', 'decision', 'project-detail')
OWNER_ONLY = {'audience': 'owner', 'room': '', 'projects': [], 'kind': 'fact', 'thread': '', 'about': ''}


def split_frontmatter(text):
    """(dict of the frontmatter's `key: value` lines, the text after it). Lists are `[a, b]`; no YAML library needed."""
    lines = text.split('\n')
    if lines[0].strip() != '---':
        return {}, text
    for end in range(1, min(len(lines), 60)):
        if lines[end].strip() == '---':
            fm = {}
            for line in lines[1:end]:
                k, sep, v = line.partition(':')
                if sep and re.fullmatch(r'[A-Za-z_]+', k.strip()):
                    fm[k.strip().lower()] = v.strip().strip('"\'')
            return fm, '\n'.join(lines[end + 1:])
    return {}, text


def valid_audience(a):
    kind, _, rest = a.partition(':')
    return a in ('owner', 'shared') or (kind in ('person', 'room') and bool(ID.match(rest)))


def _projects(v):
    items = [p.strip().strip('"\'') for p in v.strip('[]').split(',')]
    return [p for p in items if p and ID.match(p)]


def folder_defaults(rel, agent):
    """Default facets for `rel`, the path under an agent's memory/ (a/b/c.md)."""
    f = dict(OWNER_ONLY)
    parts = rel.split('/')
    head = parts[0]
    if head == 'shared':
        f['audience'] = 'shared'
    elif head == 'people' and len(parts) > 2 and ID.match(parts[1]):
        pid = parts[1].lower()   # kith-auth ids are lowercase; a folder named Sam is still sam's
        f.update(audience='person:' + pid, room='1:1:%s:%s' % (agent, pid))
        f['from_bot'] = pid.startswith('bot-')   # a bot guest's folder: what is in it is the bot's text
        if parts[2] == 'sessions':
            f.update(kind='project-detail', thread=Path(parts[-1]).stem)
    elif head == 'rooms' and len(parts) > 2 and ID.match(parts[1]):
        f.update(audience='room:' + parts[1], room=parts[1])
    elif head == 'projects' and len(parts) > 2 and ID.match(parts[1]):
        f['projects'] = [parts[1]]
    elif head == 'projects' and len(parts) == 2 and parts[1].endswith('.md') and ID.match(parts[1][:-3]):
        f['projects'] = [parts[1][:-3]]   # the flat layout: projects/<ID>.md
    elif head == 'sessions' and len(parts) == 2:
        f.update(kind='project-detail', thread=Path(parts[1]).stem)
    return f


def apply_frontmatter(defaults, fm, grant=None):
    """Frontmatter over the folder default. The audience may only stay or narrow to owner: a note's audience never
    widens by what its own text says, because agents write these files (the design's Promotion rule). The one other
    way is a promotion Tidy recorded: `grant(change_id, audience)` says whether that change exists, is approved (or
    was a narrowing Tidy applied) and is not undone. Bad values are ignored."""
    f = dict(defaults)
    # A note made from an outside bot's text (its folder, or its own `from: bot` mark) is never narrowed to owner by
    # its own text either: only a recorded change the owner approved moves it there (Rust twin: promote.rs).
    from_bot = bool(defaults.get('from_bot')) or fm.get('from', '').lower() == 'bot'
    a = fm.get('audience', '')
    if a and valid_audience(a) and (a == defaults['audience'] or (a == 'owner' and not from_bot)
                                    or _granted(grant, fm, a)):
        f['audience'] = a
    f['from_bot'] = from_bot
    if fm.get('room') and ID.match(fm['room'].replace(':', '-')):
        f['room'] = fm['room']
    if 'projects' in fm:
        f['projects'] = _projects(fm['projects'])
    if fm.get('kind') in KINDS:
        f['kind'] = fm['kind']
    if fm.get('thread') and ID.match(fm['thread']):
        f['thread'] = fm['thread']
    return f


def _granted(grant, fm, audience):
    change = fm.get('approved_change', '')
    return bool(grant and change.isdigit() and grant(int(change), audience))


# ---- promotion: the audience order (Rust twin: crates/memory/src/tidy/promote.rs, same semantics) ----

def readers(audience, rooms=None):
    """Who reads a note besides the owner: None = everyone, a set of person ids, or False = cannot tell (a room whose
    members are not known: `rooms` maps room id -> members)."""
    kind, _, rest = audience.partition(':')
    if audience == 'owner':
        return set()
    if audience == 'shared':
        return None
    if kind == 'person' and ID.match(rest):
        return {rest}
    if kind == 'room' and ID.match(rest) and rooms and rest in rooms:
        return {m for m in rooms[rest] if m != 'owner'}
    return False


def within(new, old, rooms=None):
    """May a note go from audience `old` to `new`? Only if the readers of `new` are among the readers of `old`
    (the owner always reads). Unknown readers fail closed, except when the move goes to the owner or from shared."""
    if new == old or new == 'owner':
        return True
    if not valid_audience(new) or not valid_audience(old):
        return False
    n, o = readers(new, rooms), readers(old, rooms)
    if o is None:
        return True
    if n is None or n is False or o is False:
        return False
    return n <= o


def signature(key, change, agent, rel, audience):
    """The host's HMAC over a granted row (twin of `signature` in serve/host/src/hqmem/tidy.rs)."""
    msg = 'kith-promotion-v1\n%d' % change
    for field in (agent, rel, audience):
        msg += '\n%d:%s' % (len(field.encode()), field)
    return hmac.new(key, msg.encode(), hashlib.sha256).hexdigest()


def grant_from_db(agent, rel):
    """A `grant(change_id, audience)` for the note `rel` of `agent`: true only for a row Tidy's host wrote in
    <state>/memory.db (hq_promotions) for this very note and audience, applied or approved, whose tidy-up has not been
    undone, and signed with the host's key in <state>/secrets (so a row written into the database by hand grants
    nothing). Any error (no database, old schema, no key) is no grant: fail closed."""
    def grant(change, audience):
        try:
            sys.path.insert(0, os.path.dirname(os.path.realpath(__file__)))
            from kith_paths import paths
            state = paths()['KITH_STATE']
            key = (state / 'secrets' / 'memory-approvals.key').read_bytes()
            if len(key) != 32:
                return False
            db = sqlite3.connect('file:%s?mode=ro' % (state / 'memory.db'), uri=True, timeout=2)
            try:
                row = db.execute(
                    "SELECT p.sig FROM hq_promotions p JOIN memory_dreams d ON d.id = p.dream "
                    "WHERE p.id = ? AND p.agent = ? AND p.file = ? AND p.audience = ? "
                    "AND p.status IN ('applied', 'approved') AND d.undone = 0 "
                    "AND NOT EXISTS (SELECT 1 FROM hq_promotions q JOIN memory_dreams e ON e.id = q.dream "
                    "WHERE q.agent = p.agent AND q.file = p.file AND q.id > p.id "
                    "AND q.status IN ('applied', 'approved') AND e.undone = 0)",
                    (change, agent, rel, audience)).fetchone()
            finally:
                db.close()
            return bool(row and row[0]) and hmac.compare_digest(row[0], signature(key, change, agent, rel, audience))
        except Exception:
            return False
    return grant


def facets_for(rel, agent, text=''):
    """Facets of the note at `rel` (under the agent's memory/) of `agent`, whose file text is `text`."""
    fm = split_frontmatter(text)[0]
    grant = grant_from_db(agent, rel) if 'approved_change' in fm else None
    return apply_frontmatter(folder_defaults(rel, agent), fm, grant)


def state_file_facets(kind, ident, text=''):
    """user.md (kind 'user') and people/<id>.md (kind 'person'): not an agent's."""
    f = dict(OWNER_ONLY)
    if kind == 'user':
        f['about'] = 'owner'
    elif ident and ID.match(ident):
        f.update(audience='person:' + ident, about='person:' + ident)
    return apply_frontmatter(f, split_frontmatter(text)[0])


# ---- the load at thread start (docs/memory-context.md, "Load rule at thread start")

LOAD_CAP = 8000   # characters of the whole tier-1 block; `memory_cap:` in the agent's agent.md changes it
INDEX_NAMES = ('README.md', 'MEMORY.md', 'index.md')
WITHHELD = ('Some of what you know is kept out of this room because not everyone here may see it. When it would help '
            'the person asking, you may say "ask me in our 1:1"; never say what it is.')


def own_room(agent, reader):
    return '1:1:%s:%s' % (agent, 'owner' if reader.get('kind') == 'owner' else reader.get('id', '-'))


def is_one_to_one(room, reader):
    """`1:1:<agent>:<person>` whose person is the reader. The agent part is not compared: a helper agent a run calls
    inherits the room of the agent that called it (1:1:<parent>:<person>), and it is still the same one reader. A 1:1
    naming someone else is not the reader's."""
    who = 'owner' if reader.get('kind') == 'owner' else reader.get('id', '-')
    return room.startswith('1:1:') and room.rsplit(':', 1)[-1] == who


def is_group_room(room, agent, reader):
    """Anything but the reader's own 1:1 is read by more than one person, or is a room we cannot vouch for: fail closed."""
    return bool(room) and not is_one_to_one(room, reader)


def audience_set(reader, room=''):
    """The audience values one reader may see. reader = {'kind': owner|person|guest, 'id', 'rooms': [room ids]}.
    A guest bot is shared craft and the rooms kith-auth says it is in, never the owner's or a person's; its KITH_ROOM
    is not trusted."""
    base = {'owner': {'owner', 'shared'}, 'person': {'shared', 'person:' + reader.get('id', '-')},
            'guest': {'shared'}}.get(reader.get('kind'))
    if base is None:
        return set()
    rooms = set(reader.get('rooms', []))
    if room and reader['kind'] == 'owner' and not room.startswith('1:1:'):
        rooms.add(room)   # the owner runs in any room
    return base | {'room:' + r for r in rooms}


def load_audiences(reader, room, agent, members=None):
    """Audience values loaded for `reader` in `room`. A 1:1 loads the reader's whole set. A group room is read by
    everyone there: the intersection of the members' sets, or `shared` while the members are not known."""
    mine = audience_set(reader, room)
    if reader.get('kind') == 'guest' or not is_group_room(room, agent, reader):
        return mine
    if members is None:
        return {'shared'}
    return set.intersection(mine, *(audience_set(m, room) for m in members))


def loads(f, audiences, room, projects):
    """The filter: audience visible to everyone present, room empty or this room, projects empty or one of the current
    ones, and never project-detail (that is recall's)."""
    return (f['kind'] != 'project-detail' and f['audience'] in audiences and (not f['room'] or f['room'] == room)
            and (not f['projects'] or bool(set(f['projects']) & set(projects))))


def _read(path):
    try:
        return None if path.is_symlink() or not path.is_file() else path.read_text(errors='replace')
    except OSError:
        return None


def _notes(mem, folder, agent):
    """(rel, text, mtime, facets) for the .md files under mem/folder; links are not followed."""
    out, d = [], mem / folder
    if d.is_symlink() or not d.is_dir():
        return out
    for p in d.rglob('*.md'):
        text = _read(p)
        if text and text.strip():
            rel = p.relative_to(mem).as_posix()
            out.append((rel, text, p.stat().st_mtime, facets_for(rel, agent, text)))
    return out


def _project_notes(mem, p, agent):
    """Notes of project p in either layout (projects/<p>/ folder, projects/<p>.md file), each file once."""
    notes = _notes(mem, 'projects/' + p, agent)
    t = _read(mem / 'projects' / (p + '.md'))
    if t and t.strip():
        rel = 'projects/%s.md' % p
        notes.append((rel, t, (mem / rel).stat().st_mtime, facets_for(rel, agent, t)))
    return sorted(notes, key=lambda n: (n[0].rsplit('/', 1)[-1] not in INDEX_NAMES, -n[2]))


def _find_hint(kernel, path, group):
    """How a run finds what was left out of `path`. In a group room the owner's search reaches their private notes (and a
    member's their own), which the room may not see, so there the pointer names the file alone."""
    if group:
        return '`grep -i <words> "%s"` (or read that file)' % path
    return '`"%s/bin/kith-memory" search <words>`' % kernel


def _cut_index(text, find):
    """The shared index over LOAD_CAP characters, cut at the last line end that fits (inside the first line when that
    alone is longer), with a line saying so. An agent's own index and a person's stay whole."""
    if len(text.rstrip('\n')) <= LOAD_CAP:
        return text
    window = text[:LOAD_CAP + 1]
    i = window.rfind('\n')
    head = window[:i] if i >= 0 and window[:i].strip() else window[:LOAD_CAP]
    return '%s\n[cut: this index is longer than %d characters. Find the rest with %s]' % (head, LOAD_CAP, find)


def _shared_by(heading):
    """The agents a heading ending in `(shared by a, b, c)` names, else None."""
    t = heading.rstrip()
    if not t.endswith(')') or '(shared by ' not in t:
        return None
    return [n.strip() for n in t[:-1].rsplit('(shared by ', 1)[1].split(',')]


def _own_sections(text, agent, find):
    """The owner's user.md for `agent`: a section whose heading says it is shared by other agents is left as its heading
    and a line on how to find it. It runs to the next heading of the same or a higher level. This saves text, it is no
    fence: every agent of the owner may read the file."""
    out, skip, fence, cut = [], 0, False, False
    for line in text.split('\n'):
        m = None if fence else re.match(r'(#{1,6})[ \t]', line)
        level = len(m.group(1)) if m else 0
        if line.lstrip().startswith(('```', '~~~')):
            fence = not fence
        if level and level <= skip:
            skip = 0
        if skip:
            continue
        out.append(line)
        names = _shared_by(line) if level else None
        if names is not None and agent not in names:
            out.append('[not loaded: this section is for those agents. Find it with %s]' % find)
            skip, cut = level, True
    return '\n'.join(out) if cut else text


def _tag(path, text, scope):
    text = text.replace('</long-term-memory>', '<\u200b/long-term-memory>')
    return '<long-term-memory path="%s"%s>\n%s\n</long-term-memory>' % (
        path, ' scope="%s"' % scope if scope else '', text.rstrip('\n'))


# ---- the room-note ledger: who was in the room when a note was written ----
#
# A room note (memory/rooms/<room>/...) loads or is recalled only where everyone present was there when it was written.
# The record lives in the state folder (<state>/room-ledger/<agent>/<room>.json: note path under memory/ -> sorted person
# ids, the owner implied), written by the kith-room-ledger hook of the run itself (`kith kernel room-ledger`, core/kernel/src/room_ledger/; bin/kith-room-ledger forwards) from the host's environment, never from
# the note's own frontmatter, and a guest's sandbox can neither read nor write the state folder's ledger. A note with no
# record (written before this, by a shell, or in an unknown room) is owner-only: it loads only where nobody but the owner
# is present. Only a Kith app group the host read just now can be owner-only (KITH_ROOM_OWNER_ONLY=1, set by the host
# for the owner's own runs); every other missing or empty member list means unknown, which is shared only.

LEDGER_DIR = 'room-ledger'
CHANNEL_VIAS = ('telegram', 'slack', 'discord')


def env_members(kind, env=None):
    """The members of this run's group room from the environment: None = unknown (shared only), [] = nobody but the
    owner, else the person ids. The owner-only marker counts for an owner run only (a person's run that sets it is not
    widened), never beside a member list, and never in a channel run."""
    env = os.environ if env is None else env
    raw = env.get('KITH_ROOM_MEMBERS', '')
    ids = [m for m in (x.strip().lower() for x in raw.split(',')) if ID.match(m)]
    if ids:
        return ids
    if (kind == 'owner' and not raw.strip() and env.get('KITH_ROOM_OWNER_ONLY') == '1'
            and env.get('KITH_VIA', '') not in CHANNEL_VIAS):
        return []
    return None


def ledger_file(agent, room, state=None):
    if not (ID.match(agent or '') and ID.match(room or '')):
        return None
    if state is None:
        sys.path.insert(0, os.path.dirname(os.path.realpath(__file__)))
        from kith_paths import paths
        state = paths()['KITH_STATE']
    return Path(state) / LEDGER_DIR / agent / (room + '.json')


def read_ledger(agent, room, state=None):
    """{note path under memory/: [person ids]}; an unreadable ledger is an empty one, so every note is owner-only."""
    try:
        import json
        d = json.loads(ledger_file(agent, room, state).read_text())
        return {k: sorted(v) for k, v in d.items() if isinstance(k, str) and isinstance(v, list)}
    except Exception:
        return {}


def room_note_ok(ledger, rel, present):
    """May a note at `rel` reach these people (person ids, the owner implied)? Only if each was in the room when it was
    last written; a note with no record was the owner's alone."""
    return set(present) <= set(ledger.get(rel, ()))


def record_room_write(agent, room, rel, present, existed, state=None):
    """Narrow the record of a room note to `present`. A note that already existed with no record is first set to the
    owner alone, so a later edit can't widen what was written before this ledger. Under a lock; any failure raises."""
    import fcntl, json
    f = ledger_file(agent, room, state)
    f.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
    with open(str(f) + '.lock', 'a') as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        try:
            d = json.loads(f.read_text())
        except (OSError, ValueError):
            d = {}
        if rel in d:
            d[rel] = sorted(set(d[rel]) & set(present))
        elif existed:
            d[rel] = []
        else:
            d[rel] = sorted(set(present))
        tmp = f.with_name(f.name + '.tmp%d' % os.getpid())
        tmp.write_text(json.dumps(d, indent=1))
        os.replace(tmp, f)


def load_memory(agent, home, person_file, reader, room, projects, cap=LOAD_CAP, members=None, ledger=None,
                kernel=KERNEL):
    """The tier-1 block for a run: {'block', 'loaded', 'more', 'withheld'}. Fixed order: about you, the agent's memory
    with the person, room notes (newest first), project notes (index first, then newest). In a group room with `ledger` given (main
    always gives one), a room note loads only if every member was in the room when it was written. Over `cap` characters the
    oldest room and project notes go first; about you and the person's memory never do. A long shared index (_cut_index)
    and the sections of the owner's user.md for other agents (_own_sections) are left out first. `withheld` is set in a
    group room when the asker's own 1:1 would have loaded notes that were left out here."""
    mem = Path(home) / 'memory'
    kind = reader.get('kind')
    who = 'owner' if kind == 'owner' else reader.get('id', '-')
    if is_one_to_one(room, reader):
        room = own_room(agent, reader)   # this agent's own 1:1, whichever agent the room was named for
    group = kind != 'guest' and is_group_room(room, agent, reader)
    aud = load_audiences(reader, room, agent, members)
    solo = audience_set(reader)
    solo_room = own_room(agent, reader)
    in_group = is_group_room(room, agent, reader)

    def counted(whole, loaded):
        # what the cap counts for a text that was shortened: the owner's run counts what loads; for anyone else it counts
        # the whole text, so shortening it never lets more notes into their run
        return len(loaded) if kind == 'owner' else len(whole)

    cands = []   # (section, path, text, mtime, facets, scope, protected, characters against the cap)
    t = _read(Path(person_file))
    if t and t.strip():
        f = state_file_facets('user' if kind == 'owner' else 'person', '' if kind == 'owner' else who, t)
        short = _own_sections(t, agent, _find_hint(kernel, person_file, in_group)) if kind == 'owner' else t
        cands.append(('about', person_file, short, 0, f, 'about', True, counted(t, short)))
    own = [('MEMORY.md', '')] if kind == 'owner' else [('people/%s/MEMORY.md' % who, who)]
    shared = ('shared/MEMORY.md', 'shared')
    for rel, scope in ([*own, shared] if kind == 'owner' else [shared, *own]):
        t = _read(mem / rel) or ''
        if kind == 'owner' and scope == 'shared' and not t.strip():
            continue   # as before: the owner sees the shared part only when there is one
        short = _cut_index(t, _find_hint(kernel, mem / rel, in_group)) if rel == 'shared/MEMORY.md' else t
        cands.append(('memory', str(mem / rel), short, 0, facets_for(rel, agent, t), scope, True, counted(t, short)))
    if room and ID.match(room):
        ids = None if members is None else [m.get('id', '') for m in members]
        for rel, t, mt, f in sorted(_notes(mem, 'rooms/' + room, agent), key=lambda n: -n[2]):
            if group and ledger is not None and f['audience'] == 'room:' + room and not (
                    ids is not None and room_note_ok(ledger, rel, ids)):
                continue   # not everyone here was there when it was written (a Tidy grant changes the audience, so it skips this)
            cands.append(('room', str(mem / rel), t, mt, f, 'room:' + room, False, len(t)))
    for p in projects:
        if ID.match(p):
            notes = _project_notes(mem, p, agent)
            cands += [('project', str(mem / rel), t, mt, f, 'project:' + p, False, len(t)) for rel, t, mt, f in notes]
    shown, withheld = [], False
    for c in cands:
        if loads(c[4], aud, room, projects):
            shown.append(c)
        elif group and c[2].strip() and loads(c[4], solo, solo_room if c[4]['room'] else room, projects):
            withheld = True
    more = 0
    for c in sorted((c for c in shown if not c[6]), key=lambda c: c[3]):   # oldest room/project notes go first
        if sum(x[7] for x in shown) <= cap:
            break
        shown.remove(c)
        more += 1
    block = '\n'.join(_tag(c[1], c[2], c[5]) for c in shown)
    if withheld:
        block += '\n' + WITHHELD
    return {'block': block, 'loaded': len(shown), 'more': more, 'withheld': withheld, 'group': group}


DECISIONS_TAIL = 10   # the last lines of a project's decisions.md every run starts with
OWN_OPEN_MAX = 3      # and at most this many of the agent's own `open:` lines from before them, newest
LINE_CAP = 240        # characters of one decision line, the mark that it was cut among them
CLIPPED = ' [clipped]'
START_CAP = 16000     # characters of one start file


def _cut(text, cap=START_CAP):
    return text if len(text) <= cap else text[:cap] + '\n[cut at %d characters: read the file for the rest]' % cap


def _clip(line):
    return line if len(line) <= LINE_CAP else line[:LINE_CAP - len(CLIPPED)] + CLIPPED


def env_room_projects(env=None):
    """KITH_ROOM_PROJECTS, set by the host beside KITH_ROOM_MEMBERS: the projects every person of the room has shared
    with them. None when unset."""
    env = os.environ if env is None else env
    if 'KITH_ROOM_PROJECTS' not in env:
        return None
    return [p for p in (x.strip().lower() for x in env['KITH_ROOM_PROJECTS'].split(',')) if ID.match(p)]


def project_files_load(agent, reader, room, project, env=None):
    """Whether a project's own files (codebase map, decisions), which carry no audience, load here: anywhere but a group
    room; in one only when it is the owner's alone or every person in it has the project shared. Members unknown, or
    the list unset, is no (the core's `start_files` has the same rule)."""
    if not is_group_room(room, agent, reader):
        return True
    ids = env_members(reader.get('kind'), env)
    if ids is None:
        return False
    return not ids or project in (env_room_projects(env) or [])


def start_files(agent, home, reader, room, project, members=None, state=None, kernel=KERNEL):
    """The start files of `project` after the notes: where the reader's last call on it left off (sessions/<ID>.md, by
    the same audience and room rule as a note), its codebase map, and its decisions: the last
    DECISIONS_TAIL lines plus this agent's newest OWN_OPEN_MAX open lines from before them, each clipped to LINE_CAP
    characters, with a count of the lines left out and how to find them. The project's files load for a run in the
    project unless `project_files_load` says the room may not read them."""
    if not (project and ID.match(project)):
        return ''
    if is_one_to_one(room, reader):
        room = own_room(agent, reader)
    aud = load_audiences(reader, room, agent, members)
    mem = Path(home) / 'memory'
    if state is None:
        sys.path.insert(0, os.path.dirname(os.path.realpath(__file__)))
        from kith_paths import paths
        state = paths()['KITH_STATE']
    out = []
    rel = ('sessions/%s.md' if reader.get('kind') == 'owner' else 'people/' + reader.get('id', '-') + '/sessions/%s.md') % project
    t = _read(mem / rel)
    f = facets_for(rel, agent, t or '')
    if t and t.strip() and f['audience'] in aud and (not f['room'] or f['room'] == room):
        out.append(_tag(str(mem / rel), _cut(t), 'session:' + project))
    if not project_files_load(agent, reader, room, project):
        return '\n'.join(out)
    d = Path(state) / 'projects' / project
    t = _read(d / 'codebase.md')
    if t and t.strip():
        out.append(_tag(str(d / 'codebase.md'), _cut(t), 'project:' + project))
    t = _read(d / 'decisions.md')
    if t and t.strip():
        lines = [x for x in t.split('\n') if x.strip()]
        tail, before = lines[-DECISIONS_TAIL:], lines[:-DECISIONS_TAIL]
        mine = re.compile(r'\d{4}-\d\d-\d\d · %s · open:' % re.escape(agent))
        opens = [x for x in before if mine.match(x)]
        text = ''
        if opens:
            text = 'Your own open lines older than the last %d (%d%s; all: grep \'· %s · open:\'):\n%s\n\n' % (
                DECISIONS_TAIL,
                len(opens), ', the newest %d here' % OWN_OPEN_MAX if len(opens) > OWN_OPEN_MAX else '', agent,
                '\n'.join(map(_clip, opens[-OWN_OPEN_MAX:])))
        left = len(before) - len(opens[-OWN_OPEN_MAX:])
        find = _find_hint(kernel, d / 'decisions.md', is_group_room(room, agent, reader))
        text += 'The last %d of %d lines%s:\n%s' % (
            len(tail), len(lines), ' (%d left out; find them with %s)' % (left, find) if left else '',
            '\n'.join(map(_clip, tail)))
        out.append(_tag(str(d / 'decisions.md'), text, 'project:' + project))
    return '\n'.join(out)


def project_notes(agent, home, reader, room, projects, cap=LOAD_CAP, members=None):
    """Only the project section of load_memory, for a chat whose project moved after its first message: the same
    filter (audience, room, projects empty or current), index note first, newest after, cut to `cap` characters."""
    mem = Path(home) / 'memory'
    kind = reader.get('kind')
    if is_one_to_one(room, reader):
        room = own_room(agent, reader)
    aud = load_audiences(reader, room, agent, members)
    shown = []
    for p in projects:
        if ID.match(p):
            notes = _project_notes(mem, p, agent)
            shown += [(str(mem / rel), t, mt, 'project:' + p) for rel, t, mt, f in notes if loads(f, aud, room, projects)]
    more = 0
    for c in sorted(shown, key=lambda c: c[2]):
        if sum(len(x[1]) for x in shown) <= cap:
            break
        shown.remove(c)
        more += 1
    return {'block': '\n'.join(_tag(c[0], c[1], c[3]) for c in shown), 'loaded': len(shown), 'more': more}


def main(argv):
    """`kith_facets.py load ...`: prints shell assignments (mems, load_attrs) for bin/kith."""
    import argparse, os, shlex
    ap = argparse.ArgumentParser()
    ap.add_argument('cmd', choices=['load'])
    ap.add_argument('--agent', required=True)
    ap.add_argument('--home', required=True)
    ap.add_argument('--person-file', required=True)
    ap.add_argument('--kind', choices=['owner', 'person', 'guest'], required=True)
    ap.add_argument('--person', default='')
    ap.add_argument('--rooms', default='')
    ap.add_argument('--room', default='')
    ap.add_argument('--project', default='')
    ap.add_argument('--agent-md', default='')
    ap.add_argument('--json', action='store_true', help='print {block, attrs} instead of shell assignments')
    a = ap.parse_args(argv)
    cap = LOAD_CAP
    try:
        n = int(split_frontmatter(Path(a.agent_md).read_text())[0].get('memory_cap', '')) if a.agent_md else 0
        cap = n if n > 0 else cap
    except (OSError, ValueError):
        pass
    room = a.room if re.fullmatch(r'[A-Za-z0-9][A-Za-z0-9._:-]{0,127}', a.room) else ('?' if a.room else '')
    reader = {'kind': a.kind, 'id': a.person, 'rooms': [r for r in a.rooms.split() if ID.match(r)]}
    if not room and a.kind != 'guest':
        # A channel group chat sets no room: like `kith recall`, a group VIA without one is a group (shared only)
        room = '?' if os.environ.get('KITH_VIA') in ('telegram', 'slack', 'discord', 'group') else own_room(a.agent, reader)
    # KITH_ROOM_MEMBERS: person ids in this group room; each is in the room, so it counts in the intersection. Missing is
    # unknown (shared only); KITH_ROOM_OWNER_ONLY (the host's, owner runs only) is a known empty set.
    ids = env_members(a.kind)
    members = None if ids is None else [{'kind': 'person', 'id': m, 'rooms': [room]} for m in ids]
    # Room membership lives with the host, not kith-auth: a person its member list names is in this group room, like
    # every other member above (the ledger still decides which notes reach them). A bot guest's KITH_ROOM is not trusted.
    # A room person (room-<id>, the host's own id for the turns of a room with people) is the room itself: never named in
    # the list, which is its basis.
    if a.kind == 'person' and ids and (a.person in ids or a.person.startswith('room-')) and ID.match(room) \
            and room not in reader['rooms']:
        reader['rooms'].append(room)
    ledger = read_ledger(a.agent, room) if room not in ('', '?') and ID.match(room) else {}
    out = load_memory(a.agent, a.home, a.person_file, reader, room, [a.project] if a.project else [], cap, members, ledger)
    attrs = ' loaded="%d"%s%s' % (out['loaded'], ' more="%d"' % out['more'] if out['more'] else '',
                                  ' room="group"' if out['group'] else '')
    block = '\n'.join(b for b in (out['block'], start_files(a.agent, a.home, reader, room, a.project, members)) if b)
    if a.json:
        import json
        print(json.dumps({'block': block, 'attrs': attrs}))
        return 0
    print('mems=%s\nload_attrs=%s' % (shlex.quote(block), shlex.quote(attrs)))
    return 0


if __name__ == '__main__':
    import sys
    sys.exit(main(sys.argv[1:]))
