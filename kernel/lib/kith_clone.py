"""`kith new NAME --from AGENT`: a new agent with AGENT's role and none of its life.

  kith_clone.py NAME SOURCE DESCRIPTION JSON(0|1)     called by kith-new, which has checked the name and who is asking

What an agent is (role/) goes across as git would keep it, into a fresh repo with one commit and no remote. What it has
lived (memory, data, files, jobs, allowed) and everything granted to it stay behind. This Mac's settings for it are
copied only for the keys in MAC_KEYS. Nothing is ever written to the source.

Prints the report on stdout. On failure prints the message alone and exits 1 or 2; kith-new removes the new folder.
"""
import json, os, re, shutil, subprocess, sys
from importlib.machinery import SourceFileLoader
from pathlib import Path

import kith_settings

# Named one by one: a new per-Mac key (a permission, an account, a pin) must not follow an agent into its clone unasked.
MAC_KEYS = ('call_model', 'guest_harness', 'guest_model', 'limit', 'at_limit')
LIFE = ('memory', 'data', 'files', 'jobs.json', 'allowed.json')   # in the same folder as the role in the old layout


class Fail(Exception):
    def __init__(self, msg, code=1):
        super().__init__(msg)
        self.code = code


def pkg():
    """kith-pkg as a module (it has no .py name), as kith-skills loads it."""
    path = os.path.join(os.path.dirname(os.path.realpath(__file__)), '..', 'bin', 'kith-pkg')
    return SourceFileLoader('kith_pkg', path).load_module()


def git(cwd, *args, data=None):
    env = {**os.environ, 'GIT_LITERAL_PATHSPECS': '1'}
    return subprocess.run(['git', '-C', str(cwd), *args], input=data, capture_output=True, env=env, timeout=300)


def must_git(cwd, *args, data=None):
    r = git(cwd, *args, data=data)
    if r.returncode:
        raise Fail(f'git {args[0]} failed: {os.fsdecode(r.stderr or r.stdout).strip()}')


def names(out):
    return {os.fsdecode(p) for p in out.split(b'\0') if p}


def walk(folder):
    """Every file and symlink under folder, relative to it, without any .git."""
    for root, dirs, files in os.walk(folder):
        links = [d for d in dirs if os.path.islink(os.path.join(root, d))]
        dirs[:] = [d for d in dirs if d != '.git' and d not in links]
        for f in [*files, *links]:
            if f != '.git':
                yield os.path.relpath(os.path.join(root, f), folder)


def git_files(folder):
    """The files git would keep in folder (tracked, or untracked and not ignored), as paths relative to it; None when
    git has nothing to say about it. A folder inside a bigger repo gives only its own files."""
    if git(folder, 'rev-parse', '--is-inside-work-tree').stdout.strip() != b'true':
        return None
    listed = git(folder, 'ls-files', '-co', '--exclude-standard', '-z')
    cached = git(folder, 'ls-files', '-z')
    if listed.returncode or cached.returncode:
        raise Fail(f'git ls-files failed in {folder}')
    tracked, out = names(cached.stdout), set()
    for rel in names(listed.stdout):
        path = os.path.join(folder, rel)
        if '.claude' in rel.split('/') and rel not in tracked:
            continue   # an engine's own notes from working in the folder, not part of the role
        if os.path.isdir(path) and not os.path.islink(path):   # a repo nested in the role, or a submodule
            nested = git_files(path) if os.path.exists(os.path.join(path, '.git')) else None
            out.update(os.path.join(rel, f) for f in (walk(path) if nested is None else nested))
        elif os.path.lexists(path):
            out.add(os.path.normpath(rel))
    return out


def under_link(root, rel):
    parts = rel.split(os.sep)[:-1]
    return any(os.path.islink(os.path.join(root, *parts[:i + 1])) for i in range(len(parts)))


def role_files(k, home, linked):
    """The source's role files that go across. A symlinked folder goes as a link, so what git still lists below it is
    skipped: writing it would follow the link, possibly back into the source."""
    listed = git_files(str(home))
    if listed is None or 'agent.md' not in listed:   # no repo, or an outer one that ignores the whole agent
        listed = {str(p.relative_to(home)) for p in k.package_files(home)}
    out = []
    for rel in sorted(listed):
        parts = rel.split(os.sep)
        if '.editing' in parts or under_link(home, rel):
            continue
        if len(parts) > 2 and parts[0] == 'skills' and parts[1] in linked:
            continue   # linked skills are copied whole, after the commit
        if home.name != 'role':   # old layout: the life sits among the role's files
            top = parts[0]
            if top in LIFE or (top.endswith('.lock') and (top.startswith('.') or top[:-5].endswith('.json'))):
                continue
        out.append(rel)
    return out


def path_pattern(source):
    """`agents/<source>` as a whole path component, however the agents folder is spelled before it."""
    lead = r'(?:(?<![\w.-])agents|\{\{AGENTS\}\}|\$KITH_AGENTS|\$\{KITH_AGENTS\})/'
    return re.compile(rf'({lead}){re.escape(source)}(?![\w-]|\.\w)')


def as_text(data):
    if b'\0' in data:
        return None
    try:
        return data.decode()
    except UnicodeDecodeError:
        return None


def field(text, key):
    """One frontmatter value as a single line, folded (`>`, `|`) and continued values included."""
    m = re.match(r'---\r?\n(.*?)\r?\n---', text, re.S)
    m = m and re.search(rf'^{key}:[ \t]*([^\r\n]*)((?:\r?\n[ \t]+[^\r\n]*)*)', m.group(1), re.M)
    if not m:
        return ''
    first, rest = m.group(1).strip(), m.group(2).split()
    if re.fullmatch(r'[>|][+-]?', first):
        first = ''
    return ' '.join(([first] if first else []) + rest)


def set_fields(text, name, desc):
    """agent.md with its new name, and its new description when one was given."""
    m = re.match(r'(---\r?\n)(.*?)(\r?\n---)', text, re.S)
    if not m:
        return text
    head = m.group(2)
    for key, value, pattern in (('name', name, r'^name:[^\r\n]*'),
                                ('description', desc, r'^description:[^\r\n]*(?:\r?\n[ \t]+[^\r\n]*)*')):
        if not value:
            continue
        head, n = re.subn(pattern, lambda _: f'{key}: {value}', head, count=1, flags=re.M)
        if not n:
            head += f'\n{key}: {value}'
    return m.group(1) + head + text[m.end(2):]


def default_mode(settings_text):
    try:
        return json.loads(settings_text).get('permissions', {}).get('defaultMode')
    except (ValueError, AttributeError):
        return None


def without_bypass(text):
    """A clone is never born in bypass on the role's say-so: the owner sets it, with the command in the report."""
    if default_mode(text) != 'bypassPermissions':
        return text
    s = json.loads(text)
    del s['permissions']['defaultMode']
    return json.dumps(s, indent=2) + '\n'


def mode_of(agent, home):
    """The permission mode an owner's run of the agent starts in."""
    chosen = kith_settings.get('permission_mode', agent)
    if chosen:
        return kith_settings.current(chosen)
    f = home / 'settings.json'
    mode = (default_mode(f.read_text()) if f.is_file() else None) or kith_settings.get('permission_mode')
    return kith_settings.cap_mode(kith_settings.current(mode), home / 'capabilities.yaml')


def writable(role, path):
    """Whether writing path stays inside the new role (a copied symlink could lead anywhere, the source included)."""
    return os.path.realpath(path.parent).startswith(os.path.realpath(role))


def memory_index(name, role):
    """The empty index. Learned skills are listed: a run hears about them from here and nowhere else."""
    skills = []
    for f in sorted(role.glob('skills/learned/*/SKILL.md')):
        text = f.read_text(errors='replace')
        about = field(text, 'description').strip('"\'')
        label = field(text, 'name').strip('"\'') or f.parent.name
        skills.append(f'- {label} (`{f.relative_to(role)}`)' + (f': {about}' if about else ''))
    listed = '\n'.join(skills) or '(none yet; add `skills/learned/<name>/SKILL.md` entries here)'
    return (f'# {name}: long-term memory index\n\n## Lessons\n(none yet)\n\n'
            f'## Learned skills\n{listed}\n')


def copy_role(k, home, role, source, name, desc):
    """Copy, rename and commit. Returns (linked skills copied, {file: lines still naming the source})."""
    linked = k.external_skills(home)
    files = role_files(k, home, linked)
    if 'agent.md' not in files:
        raise Fail(f"'{source}' has no agent.md git would keep")
    paths, word = path_pattern(source), re.compile(rf'(?<![\w-]){re.escape(source)}(?![\w-])')
    renamed = lambda s: paths.sub(lambda m: m.group(1) + name, s)
    left = {}
    role.mkdir(parents=True)
    must_git(role, 'init', '-q')
    for rel in files:
        src, dst = home / rel, role / rel
        dst.parent.mkdir(parents=True, exist_ok=True)
        # agent.md and settings.json are rewritten, so a link there becomes a file of the clone's own
        if src.is_symlink() and rel not in ('agent.md', 'settings.json'):
            os.symlink(renamed(os.readlink(src)), dst)
            continue
        data = src.read_bytes()
        text = as_text(data)
        if text is not None:
            text = renamed(text)
            if rel == 'agent.md':
                text = set_fields(text, name, desc)
            elif rel == 'settings.json':
                text = without_bypass(text)
            n = sum(1 for line in text.splitlines()
                    if word.search(line) and not (rel == 'agent.md' and line.startswith('name:')))
            if n:
                left[rel] = n
            data = text.encode()
        dst.write_bytes(data)
        shutil.copymode(src, dst)

    added = list(files)

    def add(rel, content):
        path = role / rel
        if not os.path.lexists(path) and writable(role, path):
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(content)
            added.append(rel)

    if writable(role, role / 'skills' / 'learned' / '.keep'):
        add('skills/learned/.keep', '')
    add('.gitignore', k.GITIGNORE)
    present = [n for n in sorted(linked) if (home / 'skills' / n).is_dir() and writable(role, role / 'skills' / n)]
    if present:   # the same file `kith-pkg fetch` writes, so the copies below stay out of the repo
        add('skills/.gitignore', '# third-party skills fetched from skills.json (kith-pkg fetch); not committed\n'
                                 + ''.join(f'/{n}/\n' for n in sorted(linked)))
    must_git(role, 'add', '-A')
    must_git(role, 'add', '-f', '--pathspec-from-file=-', '--pathspec-file-nul',   # tracked though ignored
             data=b''.join(os.fsencode(f) + b'\0' for f in added))
    must_git(role, 'commit', '-q', '-m', f'{name}: cloned from {source} (kith-new)')
    for n in present:
        shutil.copytree(home / 'skills' / n, role / 'skills' / n, symlinks=True,
                        ignore=shutil.ignore_patterns('.git'))
    return present, left


def clone(name, source, desc, as_json):
    k = pkg()
    home = k.installed().get(source)
    if not home:
        raise Fail(f"no agent '{source}' (kith ls)")
    if k.builtin(home):
        raise Fail(f"'{source}' is built in and can't be cloned; keep one of its chats instead: "
                   f'kith scratch keep <thread> {name}')
    state = k.AGENTS / name
    role = state / 'role'
    linked, left = copy_role(k, home, role, source, name, desc)
    for d in ('projects', 'sessions'):
        (state / 'memory' / d).mkdir(parents=True)
    (state / 'memory' / 'MEMORY.md').write_text(memory_index(name, role))

    settings, why = kith_settings.read()
    if why:
        raise Fail(why)
    theirs = settings.get('agents', {}).get(source, {})
    mac = {key: theirs[key] for key in MAC_KEYS if key in theirs}

    if as_json:
        report = json.dumps({'agent': name, 'home': str(state), 'dir': str(role),
                             'description': desc or field((role / 'agent.md').read_text(), 'description')})
    else:
        learned = len(list(role.glob('skills/learned/*/SKILL.md')))
        came = ['role', 'tools', 'settings']
        came += [f'{n} {kind} skill(s)' for n, kind in ((learned, 'learned'), (len(linked), 'linked')) if n]
        if mac:
            came.append("this Mac's " + ', '.join(mac))
        lines = [f'created {role} (its own git repo) from {source}',
                 'came across: ' + ', '.join(came),
                 'stayed behind: memory, data, files, jobs, git history, grants and logins']
        needs = k.needs(role)
        if needs:
            lines.append(f'it asks for: {", ".join(needs)} (grant with: kith auth grant {name} <service>)')
        mine, its = mode_of(source, home), mode_of(name, role)
        if mine != its:
            lines.append(f'{source} runs with permission {mine}, {name} with {its}; to match: '
                         f'kith {name} set permission {mine}')
        if left:
            lines.append(f"still says '{source}' on {sum(left.values())} line(s), unchanged: {', '.join(left)}")
        lines.append(f'run it: kith {name}')
        report = '\n'.join(lines)

    # Last: nothing after this can fail, so a failed clone leaves no settings entry behind.
    if mac:
        kith_settings.edit(lambda s: kith_settings._agent_entry(s, name).update(mac))
    return report


if __name__ == '__main__':
    name, source, desc, as_json = sys.argv[1:]
    try:
        print(clone(name, source, desc, as_json == '1'))
    except Fail as e:
        print(e)
        sys.exit(e.code)
    except Exception as e:   # one line for kith-new to report, never a traceback
        print(f'cloning {source} failed: {e}')
        sys.exit(1)
