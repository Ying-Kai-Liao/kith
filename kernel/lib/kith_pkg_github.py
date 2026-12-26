"""kith-pkg's GitHub side: the check for personal details a package must not carry, sharing and publishing an agent,
and finding shared ones (market, search). Part of the kith-pkg program, split off for size: it runs on that program's own
helpers, which `use` puts here before a command dispatches."""
import json
import os
import re
import subprocess
import sys

BORROWED = ('AGENTS', 'QUIET', 'STATE_ROOT', 'agent_home', 'builtin', 'cmd_install', 'cmd_push', 'commit', 'die', 'emit',
            'external_skills', 'fingerprint', 'frontmatter', 'git', 'installed', 'needs', 'owned', 'package_files',
            'repo_root')


def use(program):
    """Borrow kith-pkg's globals as they are now (QUIET is set by then)."""
    globals().update({name: program[name] for name in BORROWED})


def private_patterns():
    words_file = STATE_ROOT / 'private-words'
    words = [w.strip() for w in (words_file.read_text().splitlines() if words_file.is_file() else [])
             if w.strip() and not w.startswith('#')]
    pats = [(re.compile(r'/Users/[A-Za-z0-9._-]+/'), 'home path'),
            (re.compile(r'[\w.+-]+@(?!example\.)[\w-]+(\.[\w-]+)*\.[A-Za-z]{2,}\b'), 'email address')]
    return pats + [(re.compile(r'(?<![\w-])' + re.escape(w) + r'(?![\w-])', re.I), 'private word') for w in words]


def personal(line, pats):
    for pat, kind in pats:
        m = pat.search(line)
        if m and not (kind == 'email address' and m.group().endswith(('.png', '.svg', '.js', '.css'))):
            return f'{kind} {m.group()!r}'


def share_problems(home):
    """Personal details in a package's text files. Not a run check: they only matter when the package is shared."""
    pats = private_patterns()
    out = []
    linked = set(external_skills(home)) if (home / 'skills.json').exists() else set()
    for f in package_files(home):
        rel = f.relative_to(home).parts
        if len(rel) > 2 and rel[0] == 'skills' and rel[1] in linked:
            continue      # third-party, fetched from its source; not part of what is shared
        if f.stat().st_size > 2_000_000:
            continue
        try:
            text = f.read_text()
        except (UnicodeDecodeError, OSError):
            continue
        for n, line in enumerate(text.splitlines(), 1):
            hit = personal(line, pats)
            if hit:
                out.append(f'{home.name}/{f.relative_to(home)}:{n}: {hit}')
    return out


def history_problems(home):
    """Personal details in lines the package's history ever added: a public repo shows every old commit."""
    pats, out = private_patterns(), []
    log = git(home, 'log', '-p', '--format=commit %h', '--', '.', timeout=300).stdout
    sha = ''
    for line in log.splitlines():
        if line.startswith('commit '):
            sha = line[7:]
        elif line.startswith('+') and not line.startswith('+++'):
            hit = personal(line[1:], pats)
            if hit:
                out.append(f'{sha}: {hit}')
    return sorted(set(out))


README = """# {name}

{description}

An agent for [kith](https://github.com/Ying-Kai-Liao/kith): a specialist that runs in Claude Code with its own memory,
skills and tools, on your own Mac.

```
kith install {link}
```
{needs}
`kith install` shows what it may do on your Mac (permissions, tools, services) before keeping it. Its memory and data
stay yours; updating it (`kith update {name}`) never touches them.
"""


def ensure_readme(home, agent, link):
    """A README for the agent's GitHub page, from agent.md, unless the author wrote one."""
    f = home / 'README.md'
    if f.exists():
        return
    fields, _ = frontmatter((home / 'agent.md').read_text())
    svc = needs(home)
    f.write_text(README.format(
        name=agent, link=link, description=fields.get('description', '').strip(),
        needs=(f'\nIt asks for these services, used only once you grant them (`kith auth grant {agent} <service> '
               f'<profile>`): {", ".join(svc)}.\n' if svc else '')))


def refuse_builtin(agent, home):
    if builtin(home):
        die(f'{agent} is built in and never shared; kith {agent} keep <thread> <name> makes it a real agent')


def cmd_publish(agent, repo_name=None):
    """A public copy without the history: one commit per publish, holding the agent as it is now. The agent's own
    repo (origin) keeps every version and stays as private as it is."""
    home = agent_home(agent)
    refuse_builtin(agent, home)
    if not owned(home) or repo_root(home).resolve() != home.resolve():
        die(f'{agent}: only an agent that is its own repo in the agents folder can be published')
    url = git(home, 'remote', 'get-url', 'public').stdout.strip()
    if url:   # published before: the same place
        m = re.search(r'github\.com[/:]([\w.-]+/[\w.-]+?)(?:\.git)?$', url)
        repo = m.group(1) if m else url
    else:
        me = subprocess.run(['gh', 'api', 'user', '-q', '.login'], capture_output=True, text=True).stdout.strip()
        if not me:
            die('gh is not logged in (gh auth login)')
        repo = f'{me}/{repo_name or "kith-" + agent}'
    ensure_readme(home, agent, repo)
    commit(home, f'{agent}: edits')
    bad = share_problems(home)
    if bad:
        die(f'{agent} carries personal details, so it is not published:\n  ' + '\n  '.join(bad[:30]))
    if not url:
        desc = frontmatter((home / 'agent.md').read_text())[0].get('description', '')[:300]
        r = subprocess.run(['gh', 'repo', 'create', repo, '--public', '--description', desc],
                           capture_output=True, text=True)
        if r.returncode and 'already exists' not in r.stderr:
            die(f'gh repo create {repo}: {r.stderr.strip()}')
        git(home, 'remote', 'add', 'public', f'https://github.com/{repo}.git', check=True)
    git(home, 'fetch', '-q', 'public')
    parent = git(home, 'rev-parse', '-q', '--verify', 'public/main').stdout.strip()
    tree = git(home, 'rev-parse', 'HEAD^{tree}', check=True).stdout.strip()
    if parent and git(home, 'rev-parse', f'{parent}^{{tree}}').stdout.strip() == tree:
        print(f'{agent}: https://github.com/{repo} is already this version')
        return
    msg = f'{agent} {fingerprint(home)}'
    new = git(home, 'commit-tree', tree, *(['-p', parent] if parent else []), '-m', msg, check=True).stdout.strip()
    r = git(home, 'push', '-q', 'public', f'{new}:refs/heads/main')
    if r.returncode:
        die(f'{agent}: push to {repo} failed: {r.stderr.strip()}')
    if '/' in repo and not repo.startswith('/'):
        subprocess.run(['gh', 'repo', 'edit', repo, '--add-topic', TOPIC], capture_output=True)
    print(f'{agent}: published https://github.com/{repo} (one commit, no history); others install it with: '
          f'kith install {repo}')


def cmd_share(agent, public):
    home = agent_home(agent)
    refuse_builtin(agent, home)
    if not owned(home):
        die(f'{agent} is not in the agents folder ({AGENTS})')
    root = repo_root(home)
    if root.resolve() != home.resolve():
        die(f'{agent} lives in a folder of {root}; share that repo with git/gh directly')
    me_ = subprocess.run(['gh', 'api', 'user', '-q', '.login'], capture_output=True, text=True).stdout.strip()
    ensure_readme(home, agent, f'{me_}/kith-agent-{agent}' if me_ else agent)
    commit(home, f'{agent}: edits')
    if public:
        bad = share_problems(home) + [f'history {x}' for x in history_problems(home)]
        if bad:
            die(f'{agent} still carries personal details, so it stays private:\n  ' + '\n  '.join(bad[:30])
                + ('\n  ...' if len(bad) > 30 else '')
                + f'\nFix the files; for old commits, publish a copy without the history: kith share {agent} --public --fresh')
    me = subprocess.run(['gh', 'api', 'user', '-q', '.login'], capture_output=True, text=True).stdout.strip()
    if not me:
        die('gh is not logged in (gh auth login)')
    url = git(home, 'remote', 'get-url', 'origin').stdout.strip()
    mine = re.search(rf'github\.com[/:]{re.escape(me)}/([\w.-]+?)(?:\.git)?$', url)
    if url and not mine:   # installed from someone else: theirs becomes upstream, yours becomes origin
        git(home, 'remote', 'rename', 'origin', 'upstream', check=True)
    if mine:
        repo = f'{me}/{mine.group(1)}'
    else:
        repo = f'{me}/kith-agent-{agent}'
        r = subprocess.run(['gh', 'repo', 'create', repo, '--private', '--source', str(home), '--remote', 'origin',
                            '--description', frontmatter((home / 'agent.md').read_text())[0].get('description', '')[:300]],
                           capture_output=True, text=True)
        if r.returncode:
            die(f'gh repo create {repo}: {r.stderr.strip()}')
    git(home, 'config', 'kith.sync', 'origin', check=True)   # now Kai's own: it syncs across his Macs
    if not cmd_push(agent):
        die(f'{agent}: created {repo} but the push failed')
    # the topic is how agents are found: kith-pkg search, github.com/topics/kith-agent
    subprocess.run(['gh', 'repo', 'edit', repo, '--add-topic', TOPIC], capture_output=True)
    if public:
        subprocess.run(['gh', 'repo', 'edit', repo, '--visibility', 'public',
                        '--accept-visibility-change-consequences'], check=True, capture_output=True)
    print(f'{agent}: https://github.com/{repo} ({"public" if public else "private"}); '
          f'others install it with: kith install {repo}')
    if QUIET:
        emit({'ok': True, 'agent': agent, 'repo': repo, 'url': f'https://github.com/{repo}',
              'visibility': 'public' if public else 'private', 'install': f'kith install {repo}'})


TOPIC = 'kith-agent'
OLD_TOPIC = 'hq-agent'   # agents shared before the rename: still found and installed


def installed_remotes():
    """{github 'owner/repo' (lowercase): agent name} for every installed agent with a history of its own."""
    have = {}
    for name, home in installed().items():
        for remote in (git(home, 'remote').stdout.split() if owned(home) else []):
            m = re.search(r'github\.com[/:]([\w.-]+/[\w.-]+?)(?:\.git)?$', git(home, 'remote', 'get-url', remote).stdout)
            if m:
                have[m.group(1).lower()] = name
    return have


def short_name(repo):
    """The agent name a repo installs as: kith-agent-foo, hq-foo, ... -> foo."""
    return re.sub(r'^(kith|hq)-(agent-)?', '', repo.split('/')[1])


def agent_row(repo, description, stars, updated, url, topics, have, visibility='public'):
    """One shared agent, as data (market and search --json print these; the pickers show them)."""
    name = short_name(repo)
    mine = have.get(repo.lower()) or (name if name in installed() else '')
    return {'repo': repo, 'name': name, 'description': (description or '').strip(), 'stars': stars, 'updated': updated,
            'url': url, 'topics': topics, 'visibility': visibility, 'installed': bool(mine), 'installed_as': mine or None}


def cmd_search(words, mine, as_json=False):
    """Repos tagged kith-agent (or the older hq-agent): the agent catalogue. GitHub search includes the private repos you can see."""
    found, seen = [], {}
    for topic in (TOPIC, OLD_TOPIC):
        args = ['gh', 'search', 'repos', *words, '--topic', topic, '--limit', '100', '--sort', 'updated',
                '--json', 'fullName,description,visibility,updatedAt,stargazersCount,url']
        if mine:
            me = subprocess.run(['gh', 'api', 'user', '-q', '.login'], capture_output=True, text=True).stdout.strip()
            args += ['--owner', me]
        r = subprocess.run(args, capture_output=True, text=True)
        if r.returncode:
            die(f'gh search failed: {r.stderr.strip() or "is gh logged in? (gh auth login)"}')
        for x in json.loads(r.stdout):
            key = x['fullName'].lower()
            if key in seen:
                seen[key]['topics'].append(topic)
                continue
            seen[key] = x
            x['topics'] = [topic]
            found.append(x)
    have = installed_remotes()
    rows = [agent_row(x['fullName'], x.get('description'), x.get('stargazersCount', 0), x.get('updatedAt'),
                      x.get('url') or f'https://github.com/{x["fullName"]}', x['topics'], have, x['visibility'])
            for x in found]
    if as_json:
        print(json.dumps(rows))
        return
    if not found:
        print(f'no repos tagged {TOPIC}' + (f' matching {" ".join(words)}' if words else ''))
    for x in rows:
        mark = f'installed as {x["installed_as"]}' if x['installed'] else 'kith install ' + x['repo']
        vis = '' if x['visibility'] == 'public' else f' ({x["visibility"]})'
        print(f'{x["repo"]}{vis}  {mark}\n    {x["description"][:110]}')


def market_data(words, new_only=False):
    """The public catalogue as rows (agent_row), most starred first: read from GitHub's search without a login.
    KITH_GITHUB_API replaces the API's address (tests)."""
    import urllib.error
    import urllib.parse
    import urllib.request
    api = os.environ.get('KITH_GITHUB_API', 'https://api.github.com').rstrip('/')
    found, seen = [], set()
    for topic in (TOPIC, OLD_TOPIC):
        q = urllib.parse.quote(' '.join([*words, f'topic:{topic}']))
        req = urllib.request.Request(f'{api}/search/repositories?q={q}&sort=stars&per_page=50',
                                     headers={'Accept': 'application/vnd.github+json', 'User-Agent': 'kith'})
        try:
            with urllib.request.urlopen(req, timeout=10) as r:
                items = json.load(r).get('items', [])
        except urllib.error.HTTPError as e:
            if e.code in (403, 429):
                die('GitHub rate limit reached for searches without a login; try again in a minute')
            die(f'GitHub is not reachable ({e}); try again later')
        except (OSError, ValueError) as e:
            die(f'GitHub is not reachable ({e}); try again later')
        for x in items:
            if x['full_name'].lower() not in seen:
                seen.add(x['full_name'].lower())
                found.append(x)
    found.sort(key=lambda x: -x.get('stargazers_count', 0))
    have = installed_remotes()
    rows = [agent_row(x['full_name'], x.get('description'), x.get('stargazers_count', 0),
                      x.get('pushed_at') or x.get('updated_at'), x.get('html_url') or f'https://github.com/{x["full_name"]}',
                      x.get('topics') or [], have) for x in found]
    return [r for r in rows if not r['installed']] if new_only else rows


def cmd_market(words, new_only, as_json=False):
    """The public catalogue: repos tagged kith-agent (or hq-agent), read from GitHub's search without a login, to install by number."""
    rows = market_data(words, new_only)
    if as_json:
        print(json.dumps(rows))
        return
    color = sys.stdout.isatty() and not os.environ.get('NO_COLOR')

    def paint(code, text):
        return f'\033[{code}m{text}\033[0m' if color else text
    if not rows:
        print(('     · no new agents' if new_only else f'     · no shared agents') + (f' matching {" ".join(words)}' if words else '')
              + ' yet')
        return
    abouts = [r['description'].split('. ')[0].rstrip('.') for r in rows]
    width = max(len(r['name']) for r in rows)
    aw = min(60, max(len(a) for a in abouts))
    pickable = []
    for r, about in zip(rows, abouts):
        repo, stars = r['repo'], r['stars']
        if r['installed']:
            print(f'     {paint("32", "✓")}  {r["name"].ljust(width)}  {about[:aw].ljust(aw)}  {paint("2", "installed")}')
            continue
        pickable.append(repo)
        n = paint('38;5;79', str(len(pickable)).rjust(2))
        print(f'    {n}  {r["name"].ljust(width)}  {about[:aw].ljust(aw)}  '
              + paint('2', repo.split('/')[0] + (f'  ★{stars}' if stars else '')))
    if not pickable or not sys.stdin.isatty():
        if pickable:
            print('  install one: kith install <owner>/<repo>')
        return
    pick = input(f'     {paint("38;5;79", "?")} Install any? {paint("2", "(numbers like 1 3, or empty to skip)")} ')
    for n in dict.fromkeys(re.findall(r'\d+', pick)):
        if 0 < int(n) <= len(pickable):
            print()
            cmd_install(pickable[int(n) - 1], ask=True)
