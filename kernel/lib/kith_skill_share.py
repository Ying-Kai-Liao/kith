"""One skill to another person's Kith, as an unlisted gist: `kith <agent> skill share <name>` and `skill add <link>`
(kith-skills dispatches here). Also what both halves of kith-skills use: Fail, get, frontmatter, the agent lookup.

A copy, not a link: the friend gets these bytes in skills/<name>/, committed, with .shared-from saying whose they were.
The files cross from one person's Kith into another's, so both ways are the owner's only, take a yes on a terminal after
showing what goes, and never inside an agent's run.

The gist is flat, so kith-skill.json maps each gist file name to its path, sha256 and exec bit:
  {"kith_skill": 1, "name": ..., "files": {<gist file name>: {"path": ..., "sha256": ..., "exec": bool}}}
"""
import datetime
import hashlib
import json
import os
import re
import shlex
import shutil
import subprocess
import sys
import tempfile
import unicodedata
import urllib.error
import urllib.request
from importlib.machinery import SourceFileLoader
from pathlib import Path

import kith_pkg_github
import kith_trajectory
from kith_paths import guest_sandbox

BIN = os.path.join(os.path.dirname(os.path.realpath(__file__)), '..', 'bin')
API = os.environ.get('KITH_GITHUB_API', 'https://api.github.com').rstrip('/')
TIMEOUT = 15
NAME = r'[a-z0-9][\w.-]*'                 # a skill folder name, as parse_id takes it
MANIFEST = 'kith-skill.json'
ORIGIN = '.shared-from'                   # hidden: it is committed with the package and never shared on
# The gist API cuts off a file near 1 MB and lists at most 300 files.
MAX_FILE, MAX_TOTAL, MAX_FILES = 200 * 1024, 800 * 1024, 100
LINK = re.compile(r'https://gist\.github\.com/(?:[\w-]+/)?([0-9a-f]{20,32}|\d{1,12})(?:/([0-9a-f]{40}))?/?(?:#.*)?')


class Fail(Exception):
    def __init__(self, message, preview=None):
        super().__init__(message)
        self.preview = preview


def pkg():
    """kith-pkg as a module (it has no .py name): its agent lookup, linked-skills reader, fetch and commit."""
    return SourceFileLoader('kith_pkg', os.path.join(BIN, 'kith-pkg')).load_module()


def home_of(k, agent):
    home = k.installed().get(agent)
    if not home:
        raise Fail(f"no agent '{agent}' (kith ls)")
    return home


def get(url, what):
    req = urllib.request.Request(url, headers={'User-Agent': 'kith', 'Accept': 'application/vnd.github+json'})
    try:
        with urllib.request.urlopen(req, timeout=TIMEOUT) as r:
            return r.read().decode('utf-8', 'replace')
    except urllib.error.HTTPError as e:
        raise Fail(f'{what}: GitHub answered {e.code}' + (' (rate limit; try again later)' if e.code in (403, 429) else ''))
    except (urllib.error.URLError, OSError, TimeoutError) as e:
        raise Fail(f"can't reach GitHub for {what} (offline?): {getattr(e, 'reason', e)}")


def frontmatter(text):
    """{key: value} of a SKILL.md's frontmatter: one-line values, quoted ones, and folded (> |) blocks."""
    m = re.match(r'^---\n(.*?)\n---', text, re.S)
    out, key = {}, None
    for line in (m.group(1).split('\n') if m else []):
        k = re.match(r'^([A-Za-z_-]+):\s*(.*)$', line)
        if k:
            key, val = k.group(1), k.group(2).strip()
            out[key] = '' if val in ('>', '|', '>-', '|-') else val.strip('"\'')
        elif key and line.startswith((' ', '\t')):
            out[key] = (out[key] + ' ' + line.strip()).strip()
    return out


def clean(text):
    """Text from a file or a gist, safe to print: no terminal escapes, carriage returns or direction overrides."""
    return ''.join(c for c in str(text)
                   if c in '\n\t' or (unicodedata.category(c)[0] != 'C' and unicodedata.category(c) not in ('Zl', 'Zp')))


def line_of(text):
    return clean(text).replace('\n', ' ').replace('\t', ' ')


def fold(path):
    """Equal for two names that are one file on a case-insensitive, Unicode-normalising disk."""
    return unicodedata.normalize('NFC', unicodedata.normalize('NFD', path).casefold())


def owners_only(agent, verb):
    """Refuse a run that is not the owner's, before anything of theirs is read, listed or fetched."""
    env = os.environ
    ok = env.get('KITH_OWNER') != '0' and 'KITH_ROOM_MEMBERS' not in env and not guest_sandbox()
    person = env.get('KITH_PERSON')
    if ok and person:   # KITH_PERSON can name the owner too; kith-auth knows who that is, as for the launcher
        r = subprocess.run([sys.executable, os.path.join(BIN, 'kith-auth'), 'may', person, agent],
                           capture_output=True, text=True)
        ok = r.returncode == 0 and r.stdout.strip() == 'owner'
    if not ok:
        raise Fail(f"{verb} is the owner's only")


def origin(folder):
    """What .shared-from says of a copied skill ({} when unreadable), or None for a skill that was not copied."""
    f = folder / ORIGIN
    if folder.is_symlink() or f.is_symlink() or not f.is_file():
        return None
    try:
        data = json.loads(f.read_text())
    except (OSError, ValueError, RecursionError):
        return {}
    return {k: line_of(v) for k, v in data.items() if isinstance(v, str)} if isinstance(data, dict) else {}


def size(n):
    return f'{n} B' if n < 1024 else f'{n / 1024:.1f} KB'


def is_script(path, is_exec, data):
    return (is_exec or data.startswith(b'#!') or path.startswith('scripts/')
            or path.rsplit('.', 1)[-1].lower() in ('py', 'sh', 'bash', 'zsh', 'js', 'mjs', 'cjs', 'ts', 'rb', 'pl', 'ps1'))


def file_lines(files):
    return [f'  {f["path"]:<44} {size(f["size"]):>9}' + ('  script' if f['script'] else '') for f in files]


def bad_path(path):
    """Why a path may not be in a shared skill, or None."""
    if any(unicodedata.category(c)[0] == 'C' for c in path):
        return 'a control character'
    if '\\' in path:
        return 'a backslash'
    if path.startswith('/'):
        return 'an absolute path'
    parts = path.split('/')
    if any(p in ('', '.', '..') for p in parts):
        return 'an empty, . or .. part'
    if any(p.startswith('.') for p in parts):
        return 'a hidden file or folder'
    return None


def confirm(command, shown, preview, question, yes, as_json):
    """Show what would happen and take the yes. Never inside an agent's run: text on a page an agent reads could
    otherwise make it publish a skill or take one in (the launch must-ask list matches a command's first words, so it
    can't name `kith <agent> skill ...`)."""
    out = sys.stderr if as_json else sys.stdout
    in_run = bool(os.environ.get('KITH_AGENT'))
    asking = not yes and not in_run and sys.stdin.isatty()
    if not as_json or asking:
        print('\n'.join(shown), file=out, flush=True)
    if in_run:
        raise Fail('nothing was changed or published: this needs your yes, which an agent\'s run cannot give. '
                   f'Run it in your own terminal:\n  {command}', preview)
    if yes:
        return
    if not asking:
        raise Fail(f'nothing was changed or published: no terminal to confirm on; add --yes ({command} --yes)', preview)
    print(f'{question} [y/N] ', end='', file=out, flush=True)
    if sys.stdin.readline().strip().lower() not in ('y', 'yes'):
        raise Fail('not confirmed; nothing was changed or published', preview)


# ---- share ----

def walk(folder, rel='', files=None, left=None):
    """([(path, file)], [(path, why it stays behind)]). Nothing is followed out of the folder."""
    files, left = [] if files is None else files, [] if left is None else left
    with os.scandir(folder) as it:
        entries = sorted(it, key=lambda e: e.name)
    for e in entries:
        path = rel + e.name
        if e.is_symlink():
            left.append((path, 'symlink'))
        elif e.name.startswith('.'):
            left.append((path, 'hidden'))
        elif e.name == '__pycache__':
            left.append((path, '__pycache__'))
        elif e.is_dir(follow_symlinks=False):
            walk(e.path, path + '/', files, left)
        elif e.is_file(follow_symlinks=False):
            files.append((path, Path(e.path)))
        else:
            left.append((path, 'not a regular file'))
    return files, left


# What a share refuses beyond redaction's shapes. A published key can't be taken back, so when unsure it is refused and
# the line named; a false alarm costs an edit. Best effort, and the share says so (`mysql -phunter2pass` gets through).
# These are the share's own: redaction (kith_trajectory) stays as it is.
SECRET_WORDS = (r'secret|token|passw(?:or)?d|passphrase|pwd|_pass(?![a-z])|api[_-]?key|private[_-]?key|access[_-]?key'
                r'|credential|authorization|dsn')
LOOSE_WORDS = r'_key|database_url|db_url'   # redaction's other names (cache_key is one): only a random-looking value
# A skill is the sender's to write, but a scan must still end. Lines with a longer run are refused unscanned (kith-pkg's
# email pattern is quadratic in one), and every pattern here starts a match only where a name or a literal does, with
# bounded values, so none of them walks the rest of the file from each character.
MAX_RUN = 2000
VALUE = r'("[^"\n]{0,300}"|\'[^\'\n]{0,300}\'|`[^`\n]{0,300}`|\S{1,300})'
# The value is only looked ahead at: in `env: API_KEY=...` the next name is inside the value of the first.
# NAME=value or NAME: value; the flag of a command line; "my password is value"
BESIDE_NAME = (re.compile(r'(?<![\w.-])([\w.-]+)["\'`]?\s*[:=]\s*(?=' + VALUE + ')'),
               re.compile(r'(?i)(--(?:password|passwd|token|secret|api-?key))[ \t=]+(?=' + VALUE + ')'),
               re.compile(r'(?i)\b(password|passwd|passphrase|secret|token|api key) +is:? +(?=' + VALUE + ')'))
TABLE_ROW = re.compile(r'\|[ \t]*([^|\n]{1,60}?)[ \t]*(?=\|[ \t]*([^|\s]{1,300})[ \t]*\|)')   # | password | value |
URL_PASSWORD = re.compile(r'://[^\s:/@]{0,200}:([^\s@/]{1,300})@')   # the user may be empty (redis://:value@host)
USER_FLAG = re.compile(r'(?<!\S)(?:-u|--user)[ \t=]*["\']?[^\s:"\'/]{1,100}:([^\s"\']{1,300})')
# A variable: ${any}, or $NAME in capitals. `$RealSecret9` is a password that starts with a dollar.
VARIABLE = r'\$\{[A-Za-z_]\w*\}|\$[A-Z_][A-Z0-9_]*'
# A call, an index or process.env, as code writes it: only unquoted, and only when it is the whole value.
REFERENCE = re.compile(r'(?:[A-Za-z_][\w.]*(?:\((?:[^()\n]|\([^()\n]*\))*\)|\[[^\[\]\n]*\])|process\.env\.\w+)'
                       r'(?![^\s,;)\]}.`])')
ANGLED = re.compile(r'<[^<>\n]*>(?![^\s,;)\]}."\'`])')
STAND_IN_WORDS = {'your', 'example', 'placeholder', 'changeme', 'replaceme', 'change', 'replace', 'here'}
# What a share also counts as a home path, beyond kith-pkg's /Users/<name>/: no slash after the name, and Linux's.
HOME_PATH = re.compile(r'(?<![\w.-])/(?:Users|home)/[A-Za-z0-9._-]+')


def stands_in(text, at):
    """Whether what starts at `at` is, as a whole, a placeholder or a reference to somewhere else."""
    quoted = text[at:at + 1] in ('"', "'", '`')
    rest = text[at + quoted:at + 400].split('\n', 1)[0]
    if ANGLED.match(rest) or (not quoted and REFERENCE.match(rest)):
        return True
    value = rest.split(text[at])[0] if quoted else (rest.split() or [''])[0]
    value = value.rstrip(',;)]}"\'`')
    if re.fullmatch(VARIABLE, value) or re.fullmatch('[A-Za-z_-]*(\\.\\.\\.|\u2026)', value):
        return True
    if re.fullmatch(r'(?:[A-Za-z]{1,5}[-_])?[xX]{3,}', value):
        return True
    words = re.split(r'[-_]', value.lower())
    return all(w.isalpha() for w in words) and bool(STAND_IN_WORDS & set(words))


def like_password(name, value):
    """Beside a secret's name: 6+ characters with a digit, or 12+ of letters and hyphens."""
    if re.match(r'(?i)https?://', value):   # a token_url; the other rules read what is in it
        return False
    if value.isdigit() and re.search(r'(?i)tokens|limit|length|count|ttl|expir|timeout', name):   # max_tokens: 128000
        return False
    return bool((len(value) >= 6 and re.search(r'\d', value)) or re.fullmatch(r'[A-Za-z-]{12,}', value))


def looks_random(value):
    """For a looser name (cache_key): a UUID, a long hex string, or 16+ key characters with a run that mixes letters and
    digits (`report-2026-12-27-v2` has none)."""
    if re.fullmatch(r'[0-9a-fA-F]{8}(-[0-9a-fA-F]{4}){3}-[0-9a-fA-F]{12}|[0-9a-fA-F]{32,}', value):
        return True
    if not re.fullmatch(r'[A-Za-z0-9+/_=-]{16,}', value):
        return False
    mixed = len(re.findall(r'\d', value)) >= 2 and re.search(r'[a-z]', value) and re.search(r'[A-Z]', value)
    return bool(mixed) or any(len(run) >= 10 and len(re.findall(r'\d', run)) >= 2 and len(re.findall(r'[A-Za-z]', run)) >= 2
                              for run in re.split(r'[-_/=+]', value))


def bare_keys(text):
    """Offsets of random-looking runs that need no name beside them. A plain hex string or UUID (a commit, an id) counts
    only on a line that speaks of a key."""
    for m in re.finditer(r'[A-Za-z0-9_-]{20,}', text):
        run = m.group()
        if re.fullmatch(r'(?:sha\d+-)?[0-9a-fA-F-]+', run):
            continue
        parts = re.split(r'[-_]', run)
        long_part = any(len(p) >= 20 and re.search(r'\d', p) and re.search(r'[A-Za-z]', p)
                        and not re.fullmatch(r'[0-9a-fA-F]+', p) for p in parts)
        url_safe = (len(re.findall(r'\d', run)) >= 3 and re.search(r'[a-z]', run) and re.search(r'[A-Z]', run)
                    and any(len(p) >= 8 and re.search(r'\d', p) and re.search(r'[A-Za-z]', p) for p in parts))
        if long_part or url_safe:
            yield m.start(), m
    for m in re.finditer(r'(?<![\w-])(?:[0-9a-fA-F]{8}(?:-[0-9a-fA-F]{4}){3}-[0-9a-fA-F]{12}|[0-9a-fA-F]{32,})(?![\w-])',
                         text):
        line = text[text.rfind('\n', 0, m.start()) + 1:m.end()]
        if re.search(r'(?i)key|secret|token|passw|credential', line):
            yield m.start(), m


def bare_base64(text):
    """Offsets of 40-character runs holding / or + that read as random (an AWS secret key). A file path of that length
    changes between lower case, capitals and digits far less often."""
    for m in re.finditer(r'(?<![A-Za-z0-9+/=])[A-Za-z0-9+/]{40}(?![A-Za-z0-9+/=])', text):
        run = re.sub(r'[+/]', '', m.group())
        kinds = ['d' if c.isdigit() else 'u' if c.isupper() else 'l' for c in run]
        if len(run) < 40 and set(kinds) == {'d', 'u', 'l'} \
                and sum(a != b for a, b in zip(kinds, kinds[1:])) >= 0.4 * len(kinds):
            yield m.start(), m


def secrets(text):
    """[(offset, kind, match)] of secret shapes."""
    out = [(m.start(), 'private key', m) for p in kith_trajectory.PRIVATE_KEYS for m in p.finditer(text)]
    out += [(m.start(), 'password in a URL', m) for m in URL_PASSWORD.finditer(text)
            if not re.fullmatch(VARIABLE + '|<[^<>]*>', m.group(1))]
    out += [(m.start(), 'token', m) for m in kith_trajectory.TOKEN.finditer(text)]
    for m in kith_trajectory.BEARER.finditer(text):
        value = m.group(2)
        # "basic" is an English word: its value must also look encoded
        if (len(value) >= 16 and (m.group(1).lower() == 'bearer' or re.search(r'\d|=|[a-z][A-Z]', value))
                and not stands_in(text, m.start(2))):
            out.append((m.start(), 'bearer or basic credential', m))
    for pattern in (*BESIDE_NAME, TABLE_ROW):
        for m in pattern.finditer(text):
            name, at = m.group(1), m.start(2)
            value = m.group(2).strip('"\'`').rstrip(',;)]}.')
            if re.search('(?i)' + SECRET_WORDS, name):
                hit = like_password(name, value) or (pattern is BESIDE_NAME[0] and looks_random(value))
            else:
                hit = pattern is BESIDE_NAME[0] and re.search('(?i)' + LOOSE_WORDS, name) and looks_random(value)
            if hit and not stands_in(text, at):
                out.append((m.start(), 'secret value', m))
    out += [(m.start(), 'password on a command line', m) for m in USER_FLAG.finditer(text)
            if not m.group(1).isdigit() and not stands_in(text, m.start(1))]
    out += [(at, 'key-like string', m) for find in (bare_keys, bare_base64) for at, m in find(text)]
    return out


def findings(pats, text):
    """[(line number, kind)] in a text. Only the kind: the value is never printed."""
    long = [(n, f'more than {MAX_RUN} characters without a space, too long to check')
            for n, line in enumerate(text.split('\n'), 1) if max(map(len, line.split()), default=0) > MAX_RUN]
    if long:
        return long
    out = {(text.count('\n', 0, at) + 1, kind) for at, kind, _ in secrets(text)}
    for n, line in enumerate(text.split('\n'), 1):
        hit = kith_pkg_github.personal(line, pats)
        if hit:
            out.add((n, next(kind for _, kind in pats if hit.startswith(kind + ' '))))
    return sorted(out)


def masked(pats, path):
    """A path that itself holds a secret or a personal detail, with that part starred out."""
    for p in [p for p, _ in pats] + [m.re for _, _, m in secrets(path)]:
        path = p.sub('***', path)
    return line_of(path)


def find_skill(k, home, agent, name):
    for folder, label in ((home / 'skills' / name, f'skills/{name}'),
                          (home / 'skills' / 'learned' / name, f'skills/learned/{name}'),
                          (k.life(agent) / 'skills' / 'learned' / name, f'private skills/learned/{name}')):
        if folder.is_dir() and (folder / 'SKILL.md').is_file():
            if folder.is_symlink():
                raise Fail(f'{label} is a symlink; only a real folder is shared')
            return folder, label
    raise Fail(f'{agent} has no skill {name} (kith {agent} skills)')


def read_skill(k, folder, name):
    """([{path, data, exec, size, script}], left out, description), or Fail naming every reason it can't be shared."""
    kith_pkg_github.use(vars(k))   # kith-pkg's check for personal details, which runs on that program's globals
    pats = kith_pkg_github.private_patterns() + [(HOME_PATH, 'home path')]
    found, left = walk(folder)
    if len(found) > MAX_FILES:
        raise Fail(f'{name} has {len(found)} files; a shared skill holds at most {MAX_FILES}')
    wrong, files, total, seen, description = [], [], 0, {}, ''
    for path, f in found:
        shown = masked(pats, path)
        for _, kind in findings(pats, path):
            wrong.append(f'{shown}: the file path holds a {kind}')
        why = bad_path(path)
        if why:
            wrong.append(f'{shown}: the file name has {why}')
        if seen.setdefault(fold(path), path) != path:
            wrong.append(f'{shown}: differs only by case from another file')
        st = f.stat()
        total += st.st_size
        if st.st_size > MAX_FILE:
            wrong.append(f'{shown}: {size(st.st_size)}; one file holds at most {size(MAX_FILE)}')
            continue
        data = f.read_bytes()
        try:
            text = data.decode('utf-8')
        except UnicodeDecodeError:
            text = None
        if text is None or '\0' in text:
            wrong.append(f'{shown}: a binary file; only UTF-8 text is shared')
            continue
        if not text.strip():
            wrong.append(f'{shown}: empty, and GitHub keeps no empty gist file')
            continue
        hits = findings(pats, text)
        wrong += [f'{shown}:{n}: {kind}' for n, kind in hits]
        if path == 'SKILL.md':
            fm = frontmatter(text.replace('\r\n', '\n'))
            if fm.get('name') != name or not re.fullmatch(NAME, name) or name.casefold() == 'learned':
                wrong.append(f"SKILL.md: its frontmatter `name:` must be the folder name {name!r} (lower case letters, "
                             f"digits, . _ -; not 'learned')")
            description = fm.get('description', '')
            # a folded description reads as one line, which can join what no line of the file holds
            wrong += [f'SKILL.md: the description holds a {kind}'
                      for kind in sorted({x for _, x in findings(pats, description)} - {x for _, x in hits})]
        is_exec = bool(st.st_mode & 0o100)
        files.append({'path': path, 'data': data, 'exec': is_exec, 'size': len(data),
                      'script': is_script(path, is_exec, data)})
    if total > MAX_TOTAL:
        wrong.append(f'{size(total)} in all; a shared skill holds at most {size(MAX_TOTAL)}')
    if not any(p == 'SKILL.md' for p, _ in found):
        wrong.append('no SKILL.md (that exact spelling)')
    if wrong:
        advice = '\nReplace each key or private detail with a placeholder such as <your key>, then share again.'
        raise Fail(f'{name} is not shared:\n  ' + '\n  '.join(wrong) + advice)
    return files, left, description


def flat_names(paths):
    """{path: gist file name}: a gist is flat, and kith-skill.json is taken."""
    used, out = {fold(MANIFEST)}, {}
    for path in sorted(paths, key=lambda p: (p != 'SKILL.md', p)):
        base = re.sub(r'[*?\[\]{}]', '_', path.replace('/', '__'))[-180:]
        if base.lower().startswith('gistfile'):   # GitHub renames these
            base = '_' + base
        name, n = base, 2
        while fold(name) in used:
            name, n = f'{n}__{base}', n + 1
        used.add(fold(name))
        out[path] = name
    return out


def gh(*args):
    exe = shutil.which('gh')
    if not exe:
        raise Fail('the GitHub CLI (gh) is not installed; nothing was published (brew install gh, then gh auth login)')
    try:
        return subprocess.run([exe, *args], capture_output=True, text=True, timeout=120,
                              env={**os.environ, 'GH_HOST': 'github.com', 'GH_PROMPT_DISABLED': '1'})
    except subprocess.TimeoutExpired:
        raise Fail('gh did not answer in time; check gh gist list before trying again')


def publish(name, files):
    """Create the gist from the bytes already read; (link, id)."""
    names = flat_names(f['path'] for f in files)
    manifest = {'kith_skill': 1, 'name': name,
                'files': {names[f['path']]: {'path': f['path'], 'sha256': hashlib.sha256(f['data']).hexdigest(),
                                             'exec': f['exec']} for f in files}}
    with tempfile.TemporaryDirectory(prefix='kith-share-') as tmp:
        out = []
        for gist_name, data in [(names[f['path']], f['data']) for f in files] \
                + [(MANIFEST, (json.dumps(manifest, indent=1) + '\n').encode())]:
            p = Path(tmp) / gist_name
            p.write_bytes(data)
            out.append(str(p))
        # secret is gh's default; --public is never passed
        r = gh('gist', 'create', '--desc', f'Kith skill: {name}', *out)
    link = re.search(r'https://gist\.github\.com/(?:[\w-]+/)?([0-9a-f]+)', r.stdout)
    if r.returncode or not link:
        raise Fail('gh could not create the gist: ' + clean(r.stderr.strip() or r.stdout.strip())
                   + ' (check gh gist list)')
    return link.group(0), link.group(1)


def share(agent, name, links, yes=False, as_json=False):
    """`links` is the agent's skills.json entries (kith-skills reads them)."""
    k = pkg()
    home = home_of(k, agent)
    if not re.fullmatch(NAME, name) or name == 'learned':
        raise Fail(f'not a skill name: {line_of(name)!r} (kith {agent} skills)')
    if name in links:
        src = links[name]
        spec = src.get('repo', '') + ('' if src.get('path') in (None, '.') else f'/{src["path"]}') + f'@{src.get("ref")}'
        command = line_of(f'kith <their agent> skill add {spec}')
        return {'ok': True, 'agent': agent, 'skill': name, 'published': False, 'command': command,
                'text': f'{name} is a linked skill, so there is nothing to publish. Send them this line:\n  {command}'}
    folder, where = find_skill(k, home, agent, name)
    files, left, _ = read_skill(k, folder, name)
    r = gh('api', 'user', '-q', '.login')
    account = line_of(r.stdout.strip())
    if r.returncode or not account:
        raise Fail('gh is not logged in to GitHub (gh auth login); nothing was published')
    listed = [{'path': f['path'], 'size': f['size'], 'script': f['script']} for f in files]
    stay = [{'path': line_of(p), 'why': why} for p, why in left]
    preview = {'action': 'share', 'agent': agent, 'skill': name, 'from': where, 'account': account, 'files': listed,
               'leftOut': stay}
    shown = [f'Share the skill {name} of {agent} ({where})', 'Goes into the link:', *file_lines(listed)]
    if stay:
        shown += ['Left out:'] + [f'  {s["path"]} ({s["why"]})' for s in stay]
    shown.append(f'It is published on GitHub under your account ({account}) as an unlisted gist: anyone with the link '
                 'can read it, and deleting the gist is the only way back.')
    shown.append('The check for keys and personal details is best effort: look through the files before saying yes.')
    confirm(shlex.join(['kith', agent, 'skill', 'share', name]), shown, preview, 'Publish it?', yes, as_json)
    link, gist = publish(name, files)
    friend, delete = f'kith <their agent> skill add {link}', f'gh gist delete {gist}'
    return {'ok': True, 'agent': agent, 'skill': name, 'published': True, 'url': link, 'id': gist, 'command': friend,
            'delete': delete, 'files': listed,
            'text': f'{link}\nYour friend runs:  {friend}\nTo take it back:   {delete}'}


# ---- add ----

def parse_link(spec):
    """(gist id, revision or None, the link without its fragment)."""
    m = LINK.fullmatch(spec)
    if not m:
        raise Fail(f'not a gist link: {line_of(spec)!r} (https://gist.github.com/<user>/<id>)')
    return m.group(1), m.group(2), spec.split('#', 1)[0].rstrip('/')


def fetch(gist, revision):
    """The gist once, validated: everything that is shown and written comes from this one answer."""
    body = get(f'{API}/gists/{gist}' + (f'/{revision}' if revision else ''), 'that gist')

    def need(ok, why):
        if not ok:
            raise Fail(f'not a usable skill link: {line_of(why)}')
    try:
        r = json.loads(body)
        need(isinstance(r, dict) and isinstance(r.get('files'), dict), 'GitHub sent no files')
        need(not r.get('truncated'), 'GitHub cut the gist short (truncated)')
        got = {}
        for gist_name, f in r['files'].items():
            need(isinstance(f, dict) and isinstance(f.get('content'), str), f'{gist_name}: no content')
            need(not f.get('truncated'), f'{gist_name}: GitHub cut it short (truncated)')
            got[gist_name] = f['content'].encode('utf-8')
        owner = r['owner'].get('login') if isinstance(r.get('owner'), dict) else None
        need(isinstance(owner, str) and line_of(owner), 'it has no owner')
        history = r.get('history')
        need(isinstance(history, list) and history and isinstance(history[0], dict), 'it has no history')
        version = history[0].get('version')
        need(isinstance(version, str) and re.fullmatch(r'[0-9a-f]{40}', version), 'it has no revision')
        need(MANIFEST in got, f'no {MANIFEST} (not made by kith skill share)')
        m = json.loads(got.pop(MANIFEST).decode('utf-8'))
        need(isinstance(m, dict) and type(m.get('kith_skill')) is int and m['kith_skill'] == 1,
             f'{MANIFEST}: not version 1')
        name, entries = m.get('name'), m.get('files')
        need(isinstance(name, str) and re.fullmatch(NAME, name) and name.casefold() != 'learned',
             f'{MANIFEST}: not a usable skill name: {name!r}')
        need(isinstance(entries, dict), f'{MANIFEST}: no files')
        need(set(entries) == set(got), f'{MANIFEST} and the gist do not list the same files: '
             + ', '.join(sorted(set(entries) ^ set(got))))
        need(len(got) <= MAX_FILES, f'more than {MAX_FILES} files')
        files, paths, folders = [], set(), {}
        for gist_name, e in entries.items():
            need(isinstance(e, dict) and isinstance(e.get('path'), str) and isinstance(e.get('sha256'), str)
                 and type(e.get('exec')) is bool, f'{MANIFEST}: bad entry {gist_name}')
            path, data = e['path'], got[gist_name]
            need(not bad_path(path), f'{path!r} has {bad_path(path)}')
            need(hashlib.sha256(data).hexdigest() == e['sha256'], f'{path}: its sha256 does not match')
            need(len(data) <= MAX_FILE, f'{path}: larger than {size(MAX_FILE)}')
            need(b'\0' not in data, f'{path}: a binary file')
            need(fold(path) not in paths, f'{path}: listed twice (or twice but for case)')
            paths.add(fold(path))
            parts = path.split('/')
            for i in range(1, len(parts)):
                prefix = '/'.join(parts[:i])
                need(folders.setdefault(fold(prefix), prefix) == prefix, f'{prefix}: two folders that differ only by case')
            files.append({'path': path, 'data': data, 'exec': e['exec'], 'size': len(data),
                          'script': is_script(path, e['exec'], data)})
        need(not paths & set(folders), 'a path is both a file and a folder')
        need(sum(f['size'] for f in files) <= MAX_TOTAL, f'more than {size(MAX_TOTAL)} in all')
        md = next((f['data'] for f in files if f['path'] == 'SKILL.md'), None)
        need(md is not None, 'no SKILL.md')
        md = md.decode('utf-8').replace('\r\n', '\n')
    except (ValueError, RecursionError) as e:   # bad JSON, or text that is not UTF-8 (lone surrogates)
        raise Fail(f'not a usable skill link: {line_of(e)}')
    head = re.match(r'^---\n(.*?)\n---', md, re.S)
    need(head and frontmatter(md).get('name') == name, f'SKILL.md: its frontmatter `name:` is not {name!r}')
    return {'name': name, 'owner': line_of(owner), 'revision': version, 'files': sorted(files, key=lambda f: f['path']),
            'description': line_of(frontmatter(md).get('description', '')), 'frontmatter': clean(head.group(1)),
            'lines': len(md.splitlines())}


def taken(k, home, agent, name, links):
    """Whether the agent has the name in any form, whatever the case."""
    names = list(links)
    for folder in (home / 'skills', home / 'skills' / 'learned', k.life(agent) / 'skills' / 'learned'):
        if folder.is_dir():
            names += [d.name for d in folder.iterdir()]
    return name.casefold() in (n.casefold() for n in names)


def install(home, skill, record):
    """skills/<name>/, whole or not at all: written beside it and renamed, which fails on a folder already there."""
    skills = home / 'skills'
    skills.mkdir(exist_ok=True)
    tmp = Path(tempfile.mkdtemp(prefix='.shared-', dir=skills))
    try:
        for f in skill['files']:
            p = tmp / f['path']
            p.parent.mkdir(parents=True, exist_ok=True)
            with open(p, 'xb') as out:
                out.write(f['data'])
            p.chmod(0o755 if f['exec'] else 0o644)
        (tmp / ORIGIN).write_text(json.dumps(record, indent=1) + '\n')
        for d in [tmp, *(p for p in tmp.rglob('*') if p.is_dir())]:
            d.chmod(0o755)
        if os.path.lexists(skills / skill['name']):
            raise FileExistsError(f'skills/{skill["name"]} appeared meanwhile')
        os.rename(tmp, skills / skill['name'])
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


def add(agent, spec, links, yes=False, as_json=False):
    """`links` is the agent's skills.json entries (kith-skills reads them)."""
    k = pkg()
    home = home_of(k, agent)
    if k.builtin(home):
        raise Fail(f'{agent} is built in; its skills are not yours to add to')
    gist, revision, link = parse_link(spec)
    skill = fetch(gist, revision)
    name = skill['name']
    done = {'ok': True, 'agent': agent, 'skill': name, 'from': link, 'owner': skill['owner'],
            'revision': skill['revision']}
    have = origin(home / 'skills' / name)
    if have and (have.get('id'), have.get('revision')) == (gist, skill['revision']):
        return {**done, 'changed': False, 'committed': False, 'text': f'{agent}: {name} was already added'}
    if taken(k, home, agent, name, links):
        raise Fail(f'{agent} already has a skill {name}; it is never replaced (a copied one: kith {agent} skill remove '
                   f'{name} first)')
    listed = [{'path': f['path'], 'size': f['size'], 'script': f['script']} for f in skill['files']]
    preview = {'action': 'add', 'agent': agent, 'skill': name, 'description': skill['description'],
               'frontmatter': skill['frontmatter'], 'skillMdLines': skill['lines'], 'files': listed,
               'owner': skill['owner'], 'from': link, 'revision': skill['revision']}
    # the frontmatter as written, not only what was parsed from it: the harness reads all of it, its own way
    shown = [f'Add the skill {name} to {agent}', f'Published by {skill["owner"]} on GitHub: {link}', '',
             f'Description: {skill["description"]}', '',
             'Its frontmatter, loaded into each of the agent\'s runs from the next one on:',
             *('  | ' + x for x in skill['frontmatter'].split('\n')), '',
             f'SKILL.md: {skill["lines"]} lines. Files:', *file_lines(listed)]
    confirm(shlex.join(['kith', agent, 'skill', 'add', link]), shown, preview, f'Add it to {agent}?', yes, as_json)
    install(home, skill, {'gist': link, 'id': gist, 'revision': skill['revision'], 'owner': skill['owner'],
                          'date': datetime.date.today().isoformat()})
    committed = k.commit(home, f'{agent}: add shared skill {name}')
    return {**done, 'changed': True, 'committed': bool(committed),
            'text': f'{agent}: added {name} (from {skill["owner"]}); the next run has it'}
