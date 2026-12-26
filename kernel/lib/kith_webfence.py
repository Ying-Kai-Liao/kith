"""kith_webfence.py — the address check of kith_toolfence.py for WebFetch, in a run that is not the owner's.

WebFetch runs in the Claude process, outside the shell sandbox, so the sandbox's domain list does not cover it. Only an
http(s) URL of a public address passes, and anything this parser is not sure of is refused. The same rule as
core/kernel/src/webfence.rs, which says why each part is there and what is not stopped; core/kernel/tests/webfence_cases.json
is the table both are held to. Not urllib: the two have to read a URL alike.
"""
import ipaddress
import socket
import threading
import unicodedata

REFUSAL = "This address is not reachable from this run: only public web pages can be fetched."
LOOKUP_LIMIT = 3.0
# Names that only a local network answers.
LOCAL = (".local", ".localhost", ".internal", ".lan", ".home", ".home.arpa", ".intranet", ".ts.net")
DIGITS = frozenset("0123456789")
HEX = frozenset("0123456789abcdefABCDEF")
NAME = frozenset("abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-_.")
PRIVATE_V4 = [ipaddress.ip_network(n) for n in """0.0.0.0/8 10.0.0.0/8 100.64.0.0/10 127.0.0.0/8 169.254.0.0/16
172.16.0.0/12 192.0.0.0/24 192.0.2.0/24 192.168.0.0/16 198.18.0.0/15 198.51.100.0/24 203.0.113.0/24 224.0.0.0/4
240.0.0.0/4""".split()]


def local_name(host):
    """Whether only a local network answers this name: no dot, or one of LOCAL. A final dot, spaces and case do not count.
    core/kernel/tests/local_name_cases.json is the table both languages are held to."""
    host = host.strip().lower().removesuffix(".")
    return "." not in host or host.endswith(LOCAL)


def system(host):
    """The system resolver; None for no answer within LOOKUP_LIMIT."""
    answer = []

    def ask():
        try:
            answer.append([a[4][0] for a in socket.getaddrinfo(host, 443, type=socket.SOCK_STREAM)])
        except (OSError, UnicodeError):
            pass

    asking = threading.Thread(target=ask, daemon=True)
    asking.start()
    asking.join(LOOKUP_LIMIT)
    return answer[0] if answer else None


def public_v4(ip):
    return not any(ip in net for net in PRIVATE_V4)


def public_v6(ip):
    """An address that carries an IPv4 one is judged by it; otherwise only global unicast, less Teredo and documentation."""
    n = int(ip)
    # ::a.b.c.d, ::ffff:a.b.c.d and 64:ff9b::a.b.c.d (NAT64).
    if n >> 32 in (0, 0xffff, 0x0064ff9b << 64):
        return public_v4(ipaddress.IPv4Address(n & 0xffffffff))
    if n >> 112 == 0x2002:   # 6to4
        return public_v4(ipaddress.IPv4Address(n >> 80 & 0xffffffff))
    if n >> 96 in (0x20010000, 0x20010db8):
        return False
    return n >> 125 == 1


def public(address):
    try:
        ip = ipaddress.ip_address(address.split("%")[0])
    except ValueError:
        return False
    return public_v4(ip) if ip.version == 4 else public_v6(ip)


def port(p):
    return 0 < len(p) <= 5 and set(p) <= DIGITS and int(p) <= 65535


def decoded(host):
    """host percent-decoded and in lower case, or None. ASCII only: there is no safe IDNA conversion to hand here."""
    out, i = [], 0
    while i < len(host):
        c = host[i]
        i += 1
        if c == "%":
            pair = host[i:i + 2]
            i += 2
            if len(pair) != 2 or not set(pair) <= HEX:
                return None
            c = chr(int(pair, 16))
        if c not in NAME:
            return None
        out.append(c.lower())
    return "".join(out)


def host_of(url):
    """("address" | "name", host) of an absolute http(s) URL with no user part, or None."""
    # A parser that drops or rewrites one of these would read another host than this one does.
    if any(c.isspace() or c == "\\" or unicodedata.category(c) in ("Cc", "Cs") for c in url):
        return None
    scheme, found, rest = url.partition("://")
    # isascii: lower() folds some letters from other alphabets into ASCII ones.
    if not found or not scheme.isascii() or scheme.lower() not in ("http", "https"):
        return None
    for end in "/?#":
        rest = rest.split(end, 1)[0]
    if "@" in rest:
        return None
    if rest.startswith("["):
        inside, closed, after = rest[1:].partition("]")
        if not closed or (after and not (after[0] == ":" and port(after[1:]))):
            return None
        if not set(inside) <= HEX | {":", "."}:   # no zone id
            return None
        try:
            ipaddress.IPv6Address(inside)
        except ValueError:
            return None
        return "address", inside
    host, colon, number = rest.partition(":")
    if colon and not port(number):
        return None
    host = decoded(host)
    if host is None:
        return None
    if host.endswith("."):
        host = host[:-1]
    labels = host.split(".")
    if not all(labels):
        return None
    # A last label like this makes clients read the whole host as an IPv4 address, in decimal, hex, octal or short form.
    if labels[-1].startswith("0x") or set(labels[-1]) <= DIGITS:
        plain = len(labels) == 4 and all(
            set(p) <= DIGITS and len(p) <= 3 and int(p) <= 255 and str(int(p)) == p for p in labels)
        return ("address", host) if plain else None
    if len(labels) < 2 or host.endswith(LOCAL):
        return None
    return "name", host


def allowed(given, resolve=system):
    """Whether this WebFetch input may pass. resolve is only asked about a name that passed every other rule."""
    url = given.get("url") if isinstance(given, dict) else None
    found = host_of(url) if isinstance(url, str) else None
    if found is None:
        return False
    kind, host = found
    if kind == "address":
        return public(host)
    addresses = resolve(host)
    return bool(addresses) and all(public(a) for a in addresses)
