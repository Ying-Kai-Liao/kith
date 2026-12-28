"""kith_hostlocal — how a command of this install calls the running host: over its local endpoint, never loopback TCP.

The host's TCP port is open to every account on the machine, and another account can bind it while the host is down, so a
command that sent the owner token there would hand it over. The host also listens on `<serve data folder>/owner/host.sock`, a
socket (0600) in a folder (0700); this checks that both are ours before it writes anything. Rust twin:
core/kernel/src/hostlocal.rs (same checks, same wire: `POST /api/<method>` with the bearer token). Nothing falls back to TCP: a
host that is down, or not ours, is an error that says so, and one with a port but no endpoint is an older host to restart.

Which host, or that a run has none, is host_endpoint (Rust twin core/kernel/src/hostlocal/which.rs, which states the rule):
KITH_SERVE_DIR names it; else a Kith, agents or state folder that is not this account's default means no host (NotMine); else
this account's, and under a HOME that is not the account's only what answers on that HOME's own socket. may_restart says who
may touch the launchd job (a named folder only when it is the account's own, and KITH_SERVE_HOME, when set, only the folder
that job uses: `_moved_ok`), and refusal is what `kith serve` asks. The host
store (serve.db) is that host's too (kith_trajectory.host_db_path): a run with no host reads and writes none, and indexes no
chats. The one exception is store_host, for `kith recall`, `forget`, `summarise`, the index and `kith scratch`'s store reads: a
sandbox named only by KITH_SERVE_HOME, the host binary's data folder, is their host, so a sandbox host's runs read their own
chats. Everything else ignores the variable, as Rust
`find` does. The cloud-sync.json lookup (kith-auth) deliberately does not ask here: "no host" must not read as "a guest is not
held".

    request(path, body, timeout)   (status, bytes), or raises HostUnreachable(why)
    call(method, body, timeout)    (answer, None), or (None, why): the 2xx JSON, or what the host said, or why not reached
"""
import errno
import http.client
import json
import os
import socket
import stat
import subprocess
import sys
from pathlib import Path


OLDER = 'the Kith host is older than this command and has no local endpoint: restart it'
NOT_MINE = ("its Kith folder is not this account's default, so it has no host; to use one, set KITH_SERVE_DIR and "
            "KITH_SERVE_PORT")
FOLDERS = ('KITH_HOME', 'KITH_AGENTS', 'KITH_STATE', 'HQ_HOME', 'HQ_AGENTS', 'HQ_STATE')
NAMED = ("KITH_SERVE_DIR names a folder that is not this account's own ~/.kith/serve, and the background service is "
         "that host's: unset it to act on the service")
# the same words as serve/host/src/service/jobrule.rs's MOVED
MOVED = ("KITH_SERVE_HOME names a folder the background service does not use: unset it to act on the service; to move the "
         "service there, uninstall it first")
_SPACE = ' \t\r\n'
ABSENT, UNKNOWN = object(), object()   # _job_folder's answers that are no folder


class HostUnreachable(Exception):
    """Nothing was sent, or no answer came. `down` is true when nobody listens (the host is not running). `name` is what
    follows "kith serve is not reachable": Python's own name for a host that is off (URLError), so a script's wording and the
    Rust kernel's agree, else the reason."""

    def __init__(self, why, down=False, name='URLError'):
        super().__init__(why)
        self.down = down
        self.name = name


class NotMine(HostUnreachable):
    """This run has no host: no token is read, no socket opened, no port knocked on, nothing restarted. Not `down`."""

    def __init__(self):
        super().__init__(NOT_MINE, name=NOT_MINE)


def _account_home():
    """The home the OS names for this account, not $HOME; None when it can't say (which is not the account's home)."""
    if os.name != 'posix':
        return Path.home()
    import pwd
    try:
        return Path(pwd.getpwuid(os.getuid()).pw_dir)
    except KeyError:
        return None


def _real(path):
    """The real path, as far as it exists; None when it can't be resolved (a loop of links)."""
    real = os.path.realpath(path)
    try:
        os.stat(real)
    except OSError as e:
        if e.errno == errno.ELOOP:
            return None
    return real


def _same(a, b):
    real = _real(a)
    return real is not None and real == _real(b)


def _around_kernel():
    """The folders `bin/kith` fills in by itself on a Mac with no Kith folder (an app-only install), or {}. It exports what
    `kith kernel paths` says, and Rust falls back to the folder around the kernel where kith_paths, for a release kernel,
    says ~/kith: those count as the default too. Only when the default really is that fallback; with a ~/kith, naming the
    release folder is another home."""
    import kith_paths
    links = (kith_paths.HOME / 'kith', kith_paths.HOME / 'hq')
    if (not kith_paths.is_release() or any(p.is_dir() or p.is_symlink() for p in links)
            or (kith_paths.DOT.is_symlink() and kith_paths.DOT.is_dir())):
        return {}
    around = kith_paths.KERNEL.parent
    return {'KITH_HOME': around, 'KITH_AGENTS': around / 'agents', 'KITH_STATE': around / 'state'}


def _whose():
    """'told', 'mine', 'temp-home' or 'other' for this process."""
    import kith_paths
    if os.environ.get('KITH_SERVE_DIR'):
        return 'told'
    own = kith_paths.paths()
    default = kith_paths.paths({k: v for k, v in os.environ.items() if k not in FOLDERS})
    around = _around_kernel()
    if not all(_same(own[k], default[k]) or (k in around and _same(own[k], around[k]))
               for k in ('KITH_HOME', 'KITH_AGENTS', 'KITH_STATE')):
        return 'other'
    account = _account_home()
    return 'mine' if account is not None and _same(Path.home(), account) else 'temp-home'


def _after(s, tag):
    """`s` after `tag`, which only whitespace may precede; None without it."""
    s = s.lstrip(_SPACE)
    return s[len(tag):] if s.startswith(tag) else None


def _plist_folder(text):
    """The KITH_SERVE_HOME of a launchd job file as `install` writes it, or None. A narrow scan, not plistlib: the Rust twin
    (core/kernel/src/hostlocal/job.rs) cannot read what plistlib can."""
    if '<!--' in text or not text.rstrip(_SPACE).endswith('</plist>'):
        return None
    pieces = text.split('<key>EnvironmentVariables</key>')
    values = _after(pieces[1], '<dict>') if len(pieces) == 2 else None
    if values is None or '</dict>' not in values:
        return None
    pieces = values.split('</dict>')[0].split('<key>KITH_SERVE_HOME</key>')
    value = _after(pieces[1], '<string>') if len(pieces) == 2 else None
    if value is None or '</string>' not in value:
        return None
    value = value.split('</string>')[0]
    if not value or '<' in value:
        return None
    return value.replace('&lt;', '<').replace('&gt;', '>').replace('&amp;', '&')   # &amp; last


def _unit_folder(text):
    """The KITH_SERVE_HOME of a systemd user unit as `install` writes it (one quoted line), or None."""
    lines = [line.strip(_SPACE) for line in text.split('\n')]
    lines = [line for line in lines if line.startswith('Environment=') and 'KITH_SERVE_HOME=' in line]
    head = 'Environment="KITH_SERVE_HOME='
    if len(lines) != 1 or not lines[0].startswith(head) or not lines[0][len(head):].endswith('"'):
        return None
    out, chars = [], iter(lines[0][len(head):-1])
    for c in chars:
        if c == '"':
            return None
        if c in '\\%':
            escaped = next(chars, None)
            if escaped not in (('\\', '"') if c == '\\' else ('%',)):
                return None
            c = escaped
        out.append(c)
    return ''.join(out) or None


def _job_file(account):
    if sys.platform == 'darwin':
        return account / 'Library' / 'LaunchAgents' / 'dev.kith.serve.plist'
    config = os.environ.get('XDG_CONFIG_HOME', '')
    return (Path(config) if os.path.isabs(config) else account / '.config') / 'systemd' / 'user' / 'kith-serve.service'


def _job_folder(account):
    """The folder the account's installed job runs the host from: ABSENT (no job file, and only that), UNKNOWN (one that
    does not say) or the path. Reads the file; never launchctl."""
    try:
        text = _job_file(account).read_bytes().decode()
    except FileNotFoundError:
        return ABSENT
    except (OSError, UnicodeDecodeError):
        return UNKNOWN
    folder = (_plist_folder if sys.platform == 'darwin' else _unit_folder)(text)
    return folder if folder and os.path.isabs(folder) else UNKNOWN


def _own_job():
    """Never from another home or a throwaway HOME, and for a named folder only when it is the account's own ~/.kith/serve
    (the job is that host's: a sandbox that is down must not restart it)."""
    whose = _whose()
    if whose != 'told':
        return whose == 'mine'
    account = _account_home()
    return account is not None and _same(os.environ['KITH_SERVE_DIR'], account / '.kith' / 'serve')


def _moved_ok(install):
    """The moved-folder test on KITH_SERVE_HOME, the host binary's data folder, which `install` writes into the job:
    KITH_SERVE_DIR never excuses it. It passes unset or empty, as the account's own ~/.kith/serve, or as the folder the job
    file names; with no job file, only for a command that writes one (`install`). Not asked on Windows."""
    named = os.environ.get('KITH_SERVE_HOME')
    if os.name != 'posix' or not named:
        return True
    try:
        named.encode()   # bytes that are not UTF-8 arrive as surrogates
    except UnicodeEncodeError:
        return False
    account = _account_home()
    if account is None or not os.path.isabs(named):
        return False
    if _same(named, account / '.kith' / 'serve'):
        return True
    folder = _job_folder(account)
    if folder is ABSENT:
        return install
    return folder is not UNKNOWN and _same(named, folder)


def may_restart():
    """Whether this run may act on the account's installed job: it is this run's (_own_job) and KITH_SERVE_HOME does not
    point away from it (_moved_ok)."""
    return _own_job() and _moved_ok(False)


def refusal(mode):
    """Why `kith serve` (kernel/bin/kith-serve) must refuse this run, or None. `mode`: 'install' for start, which writes the
    launchd job; 'job' for stop and restart, which act on it, and relay URL, which writes its config.json; 'host' for the
    rest. A throwaway HOME is left to the script's home_guard, and a test's own job label is never the account's."""
    job, install = mode != 'host', mode == 'install'
    if job and (os.environ.get('KITH_SERVE_TEST_LABEL') or (_own_job() and _moved_ok(install))):
        return None
    whose = _whose()
    if whose == 'other':
        return NOT_MINE
    if job and whose != 'temp-home':
        if not _own_job():
            return NAMED if whose == 'told' else None
        return MOVED
    return None


def not_mine():
    """This run has no host. Runs no program: only a throwaway HOME's own socket is tried."""
    whose = _whose()
    if whose != 'temp-home':
        return whose == 'other'
    try:
        host_endpoint()
    except NotMine:
        return True
    return False


def host_endpoint():
    """(data dir, port) of the host this run may reach; raises NotMine. kith-serve owns the account's (~/.kith/serve on
    19224); the env wins."""
    whose = _whose()
    if whose == 'other':
        raise NotMine
    if whose == 'temp-home':
        data = Path.home() / '.kith' / 'serve'
        try:
            _connect(data, 2).close()
        except HostUnreachable as e:
            if e.down:
                raise NotMine from None
        return data, '0'   # port 0 takes no connection: nothing knocks on the live host's port from here
    data, port = os.environ.get('KITH_SERVE_DIR'), os.environ.get('KITH_SERVE_PORT')
    if not (data and port):
        try:
            d, p = subprocess.run([str(Path(__file__).resolve().parent.parent / 'bin' / 'kith-serve'), 'endpoint'],
                                  capture_output=True, text=True, timeout=4, check=True).stdout.split()
        except Exception:  # noqa: BLE001 — fall back to the defaults
            d, p = str(Path.home() / '.kith' / 'serve'), '19224'
        data, port = data or d, port or p
    return Path(data), port


def sandbox():
    """The folder KITH_SERVE_HOME names when KITH_SERVE_DIR names none and it is a real sandbox, else None: the test of
    `sandbox` in which.rs find_own_for. The live host's launchd job sets the variable to the live folder, so that names nothing."""
    named, account = os.environ.get('KITH_SERVE_HOME'), _account_home()
    if os.environ.get('KITH_SERVE_DIR') or not named or account is None:
        return None
    if any(_same(named, home / '.kith' / 'serve') for home in (account, Path.home())):
        return None
    return Path(named)


def store_host():
    """(data dir, port) of the host whose store this run reads and writes, and that `kith forget` and `summarise` call, so
    the two are one host: the sandbox when there is one, else host_endpoint."""
    data = sandbox()
    return (data, '0') if data else host_endpoint()


def _connect(data, timeout):
    if os.name != 'posix':
        raise HostUnreachable('this command does not reach the host on Windows yet', name='not on Windows yet')
    me = os.geteuid()
    folder, sock = Path(data) / 'owner', Path(data) / 'owner' / 'host.sock'
    for path, is_folder in ((folder, True), (sock, False)):
        try:
            st = os.lstat(path)  # lstat: a link is never followed to a place someone else chose
        except FileNotFoundError:
            raise HostUnreachable('the Kith host is not running', down=True) from None
        kind = stat.S_ISDIR(st.st_mode) if is_folder else stat.S_ISSOCK(st.st_mode)
        if not kind or st.st_uid != me or st.st_mode & 0o077:
            raise HostUnreachable(f"the host's local endpoint ({path}) is not this account's; nothing was sent",
                                  name="the host's local endpoint is not this account's")
    s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    s.settimeout(timeout)
    try:
        s.connect(str(sock))
    except (FileNotFoundError, ConnectionRefusedError):
        s.close()
        raise HostUnreachable('the Kith host is not running', down=True) from None
    except OSError as e:
        s.close()
        raise HostUnreachable(f'the Kith host could not be reached ({e.__class__.__name__})') from None
    return s


class _Conn(http.client.HTTPConnection):
    def __init__(self, data, timeout):
        super().__init__('localhost', timeout=timeout)
        self._data = data

    def connect(self):
        self.sock = _connect(self._data, self.timeout)


def older_host(port):
    """The port takes a connection but there is no local endpoint: a host older than this command. Nothing is sent."""
    try:
        with socket.create_connection(('127.0.0.1', int(port)), timeout=2):
            return True
    except (OSError, ValueError):
        return False


def request(path, body, timeout=30, host=None):
    """One POST to the host with the serve token. (status, response bytes); raises HostUnreachable. `host` is (data dir,
    port) when the caller asks another than host_endpoint (store_host)."""
    data, port = host or host_endpoint()
    try:
        token = (data / 'token').read_text().strip()
    except OSError as e:
        raise HostUnreachable(f'the Kith host is not installed here ({e.__class__.__name__})', down=True,
                              name=e.__class__.__name__) from None
    if '\r' in token or '\n' in token:
        raise HostUnreachable('the serve token is not a token')
    conn = _Conn(data, timeout)
    try:
        conn.request('POST', path, json.dumps(body).encode(),
                     {'Authorization': f'Bearer {token}', 'Content-Type': 'application/json'})
        r = conn.getresponse()
        return r.status, r.read()
    except HostUnreachable as e:
        if e.down and older_host(port):
            raise HostUnreachable(OLDER, name=OLDER) from None
        raise
    except (OSError, http.client.HTTPException) as e:
        raise HostUnreachable(f'the Kith host did not answer ({e.__class__.__name__})') from None
    finally:
        conn.close()


def stream(path, timeout=30):
    """GET `path` (an event stream, /events?since=0): the open response, whose readline() ends when the host closes it or
    nothing comes within `timeout`. The caller closes it. Raises HostUnreachable."""
    data, port = host_endpoint()
    try:
        token = (data / 'token').read_text().strip()
    except OSError as e:
        raise HostUnreachable(f'the Kith host is not installed here ({e.__class__.__name__})', down=True,
                              name=e.__class__.__name__) from None
    if '\r' in token or '\n' in token:
        raise HostUnreachable('the serve token is not a token')
    conn = _Conn(data, timeout)
    try:
        conn.request('GET', path, headers={'Authorization': f'Bearer {token}'})
        r = conn.getresponse()
    except HostUnreachable as e:
        conn.close()
        if e.down and older_host(port):
            raise HostUnreachable(OLDER, name=OLDER) from None
        raise
    except (OSError, http.client.HTTPException) as e:
        conn.close()
        raise HostUnreachable(f'the Kith host did not answer ({e.__class__.__name__})') from None
    if r.status != 200:
        conn.close()
        raise HostUnreachable(f'the Kith host answered {r.status}', name=f'the host answered {r.status}')
    return r


def call(method, body, timeout=30):
    """(answer, None), or (None, why it couldn't be had): the host's own `error` when it refused."""
    try:
        status, payload = request(f'/api/{method}', body, timeout)
    except HostUnreachable as e:
        return None, f'kith serve is not reachable ({e.name})'
    if 200 <= status < 300:
        try:
            return json.loads(payload), None
        except ValueError:
            return None, 'kith serve is not reachable (JSONDecodeError)'
    try:
        why = json.loads(payload).get('error')
    except (ValueError, AttributeError):
        why = None
    return None, why if isinstance(why, str) and why else f'kith serve answered {status}'


def up():
    """The local endpoint takes a connection (a host that answers no to a request is up); False too when there is no host."""
    try:
        _connect(host_endpoint()[0], 2).close()
        return True
    except HostUnreachable:
        return False
