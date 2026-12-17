#!/usr/bin/env python3
"""`kith schedule ls|add|rm|pause|resume|run|log` once the schedules are the Kith core's. kith-sched hands these verbs here
when <machine>/core/cutover/schedules.switch says so (`takes`), whoever called it (bin/kith, a skill, kith-chain): its own
state.json is a tombstone by then, and its jobs.json editor must not write beside the core.

The words, the text and the --json shapes are kith-sched's (see its help), so callers, skills and the app do not notice which
one answered. The work is the core's, over the owner socket: `kith kernel core-call METHOD --params-stdin` with
schedule.jobs, .runs, .put, .drop, .setPaused and .runNow. Without a daemon nothing runs and the line says so: there is no
fallback to the files, which the core owns.

Differences, because the core fires and the host runs: `run` queues the job's turn (the host starts it), so its answer has
`pid` and `log` null and a `turn`; `ls` always says `ticking`. Jobs that carry a `trigger` (interval, one-time, a cron in a
zone, a webhook or an event) are listed and added here (`add --trigger JSON`, `--tz`, `--name`, `--timeout`); kith-sched itself
has no such jobs. A webhook or event job has a `hook` (its URL id, shown in the row) and a key, which only `key AGENT ID
[--rotate]` prints (rotating drops the deliveries the cloud queued under the old key).

KITH_BIN names the kith program (else the one kith_paths finds). KITH_PERSON is the person whose run adds a job (none is
the owner). Like kith-sched, a change to a job is told to the app through the run's outbox (the Schedule card)."""
import datetime as dt
import json
import os
import re
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.realpath(__file__)))
import kith_paths  # noqa: E402

KITH = os.path.dirname(os.path.dirname(os.path.realpath(__file__)))
EXIT_BAD = 1
VERBS = ('ls', 'add', 'rm', 'pause', 'resume', 'run', 'log', 'key')
tell_app = lambda agent, jid, op: None   # set by main(): kith-sched's, which leaves the card in the run's outbox
# core-call: 0 answered, 3 nothing ran (no daemon), 4 the core refused, 5 lost after the call went out.
NO_CORE = 'the Kith core is not answering, so nothing was done (is `kith serve` running?)'


class Fail(Exception):
    pass


def takes(argv, machine):
    """Whether `kith-sched ARGV` is the core's: one of its verbs, with the schedules switched on this Mac (the switch file
    exists and does not say `stepping`, as kith_cutover_refuse reads it)."""
    words = [a for a in argv if a != '--json']
    if not words or words[0] not in VERBS:
        return False
    try:
        with open(os.path.join(str(machine), 'core', 'cutover', 'schedules.switch')) as f:
            return 'state=stepping' not in f.read().split()
    except FileNotFoundError:
        return False
    except OSError:
        return True   # a switch file that exists and cannot be read counts as switched (as kith_claims does)


def core(method, params, lost='the Kith core went away before it answered; `kith schedule ls` shows whether it was done',
         timeout=60):
    """One owner call; the answer as a dict. Fail with the core's own words when it refuses."""
    bin_ = os.environ.get('KITH_BIN') or kith_paths.kith_bin()
    if not bin_:
        raise Fail('the schedules are the Kith core\'s on this Mac, and there is no kith program to ask it with')
    try:
        r = subprocess.run([bin_, 'kernel', 'core-call', method, '--params-stdin'], input=json.dumps(params),
                           capture_output=True, text=True, timeout=timeout)
    except subprocess.TimeoutExpired:
        raise Fail(lost)   # the request went out
    except (OSError, subprocess.SubprocessError) as e:
        raise Fail('%s (%s)' % (NO_CORE, e))
    if r.returncode == 0:
        try:
            return json.loads(r.stdout)
        except ValueError:
            raise Fail('the Kith core answered something that is not JSON')
    if r.returncode == 3:
        raise Fail(NO_CORE)
    if r.returncode == 5:
        raise Fail(lost)
    if r.returncode == 2:
        raise Fail('this kith program does not know the core\'s schedule calls (kith update)')
    msg = re.sub(r'^kith-core: (schedule: )?', '', (r.stderr.strip().splitlines() or ['refused'])[-1])
    raise Fail(msg)


def minute(text):
    """'2026-11-04T08:00' as the text mode prints it ('Wed 04 Nov 08:00')."""
    try:
        return dt.datetime.strptime(text, '%Y-%m-%dT%H:%M').strftime('%a %d %b %H:%M')
    except (TypeError, ValueError):
        return str(text)


def log_name(jid):
    """The pattern of a log run-turn names for the job, <job>-<stamp>.log (not another job's <jid>-x-<stamp>.log). The one
    place it is written: kith-sched's own `log` uses it too."""
    return re.compile(re.escape(jid) + r'-(\d{8}-\d{4})\.log')


def log_of(agent, jid, at=None):
    """The newest log file of the job's runs, which the core does not record. With `at` (the run's 'YYYY-MM-DDTHH:MM'), a log
    stamped before that minute is an earlier run's: a run claimed but not yet logging has none of its own."""
    runs = os.path.join(str(kith_paths.paths()['KITH_LOGS']), 'sched', 'runs', agent)
    mine = log_name(jid)
    try:
        names = sorted(n for n in os.listdir(runs) if mine.fullmatch(n))
    except OSError:
        return None
    if not names:
        return None
    digits = re.sub(r'\D', '', at or '')   # 202611040200: the minute, as run-turn stamps it (a same-minute log is the run's)
    if len(digits) >= 12 and mine.fullmatch(names[-1]).group(1) < digits[:8] + '-' + digits[8:12]:
        return None
    return os.path.join(runs, names[-1])


def runs_of(agent=None, jid=None, timeout=60, **kw):
    """The newest run of each job, from the core: {(agent, id): run} with `log` filled in."""
    params = {}
    if agent:
        params['agent'] = agent
    if jid:
        params['id'] = jid
    out = {}
    for v in core('schedule.runs', params, timeout=timeout, **kw).get('runs', []):
        run = {'agent': v['agent'], 'id': v['id'], 'at': v.get('at'), 'why': v.get('why'), 'pid': v.get('pid'),
               'log': v.get('log') or (None if v.get('state') in ('queued', 'cancelled') else log_of(v['agent'], v['id'], v.get('at'))),
               'running': bool(v.get('running')), '_state': v.get('state')}
        for k in ('startedAt', 'finishedAt'):   # ms; a run still going, or an old row, has no finish
            if v.get(k) is not None:
                run[k] = v[k]
        if v.get('state') == 'failed':
            run['error'] = v.get('outcome') or 'failed'
        out[(v['agent'], v['id'])] = run
    return out


def job_row(r, last=None):
    """The core's row in kith-sched's shape and key order; `last` is the job's newest run (runs_of)."""
    row = {k: r.get(k) for k in ('agent', 'id', 'cron', 'task')}
    row['paused'] = bool(r.get('paused'))
    for k in ('person', 'model', 'effort', 'harness'):
        if r.get(k):
            row[k] = r[k]
    for k in ('trigger', 'name', 'timeout', 'hook'):   # only the jobs that have them: a plain cron job keeps kith-sched's row
        if r.get(k) is not None:
            row[k] = r[k]
    if r.get('error'):
        row['error'] = r['error']
    row['next'] = r.get('next')
    row['last'] = {k: last[k] for k in ('at', 'why', 'pid', 'log', 'running', 'error') if k in last} if last else None
    return row


def listing(agent=None, timeout=60, **kw):
    """Every job of the core: the cron ones and the ones that have a trigger (interval, one-time, a cron in a zone)."""
    ans = core('schedule.jobs', {'agent': agent} if agent else {}, timeout=timeout, **kw)
    return ans.get('jobs', [])


def when(r):
    """What the ls line says a job runs on: its cron, or a short form of its trigger."""
    if r.get('cron') is not None:
        return r['cron']
    t = r.get('trigger') or {}
    kind = t.get('type')
    if kind == 'interval':
        return 'every %ss' % t.get('every')
    if kind == 'once':
        try:
            return 'once ' + dt.datetime.fromtimestamp(t['at'] / 1000).strftime('%Y-%m-%d %H:%M')
        except (KeyError, TypeError, ValueError, OverflowError, OSError):
            return 'once'
    if kind == 'cron':
        return '%s %s' % (t.get('expr'), t.get('tz'))
    return kind or '-'


def note(ans):
    """The write is done; when the core could not bring its index up to it right away, the next fire does."""
    if ans.get('indexed') is False:
        print('(done; the core will pick it up at its next tick: %s)' % ans.get('indexNote', 'not indexed yet'))
    if ans.get('warning'):
        print('warning: %s' % ans['warning'])


def cmd_ls(rest, as_json):
    runs = runs_of(rest[0] if rest else None)
    rows = [job_row(r, runs.get((r['agent'], r['id']))) for r in listing(rest[0] if rest else None)]
    if as_json:
        return {'jobs': rows, 'ticking': True}
    if not rows:
        print('no jobs%s. Add one: kith schedule add <agent> "0 8 * * *" "the task"' % (' for ' + rest[0] if rest else ''))
    for r in rows:
        if r['paused']:
            n = 'paused'
        elif r.get('error'):
            n = r['error']
        else:
            n = minute(r['next']) if r['next'] else 'never'
        print('%-10s %-18s %-16s next %-18s last %s' % (r['agent'], r['id'], when(r), n, (r['last'] or {}).get('at') or '-'))
        label = '%s: ' % r['name'] if r.get('name') else ''
        print('%-10s %s%s' % ('', (label + (r['task'] or ''))[:100].replace('\n', ' '), '  (for %s)' % r['person'] if r.get('person') else ''))
    return None


def cmd_log(rest, as_json):
    agent, jid = (rest[0].split('/', 1) + [None])[:2] if rest and '/' in rest[0] else ((rest + [None, None])[:2])
    n = None
    if rest and '/' in rest[0]:
        n = rest[1] if len(rest) > 1 else None
    elif len(rest) > 2:
        n = rest[2]
    if n is not None and (not n.isdigit() or int(n) < 1):
        raise Fail('n must be a positive number')
    runs = list(runs_of(agent, jid).values())
    states = [r.pop('_state') for r in runs]
    if n:
        runs = runs[-int(n):]
    if as_json:
        return {'agent': agent, 'id': jid, 'runs': runs}
    home = os.path.expanduser('~')
    for r, st in zip(runs, states[-len(runs):] if runs else []):
        state = 'failed' if r.get('error') else 'running' if r['running'] else st if st in ('queued', 'cancelled') else 'done'
        none = 'started, no log yet' if state == 'running' else '-'
        print('%s  %-24s %-7s %s' % (r['at'], '%s/%s' % (r['agent'], r['id']), state, (r['log'] or none).replace(home, '~', 1)))
    if agent and jid and runs and runs[-1]['log']:
        try:
            with open(runs[-1]['log']) as f:
                print('\n' + f.read()[-3000:])
        except OSError:
            pass
    return None


def cmd_add(rest, as_json):
    opts, pos, i = {}, [], 0
    names = {'--id': 'id', '-m': 'model', '--model': 'model', '-e': 'effort', '--effort': 'effort', '-H': 'harness',
             '--harness': 'harness', '--tz': 'tz', '--trigger': 'trigger', '--name': 'name', '--timeout': 'timeout'}
    while i < len(rest):
        if rest[i] in names:
            if i + 1 >= len(rest):
                raise Fail('%s needs a value' % rest[i])
            opts[names[rest[i]]] = rest[i + 1]
            i += 2
        else:
            pos.append(rest[i])
            i += 1
    if 'trigger' in opts:
        try:
            opts['trigger'] = json.loads(opts['trigger'])
        except ValueError as e:
            raise Fail('--trigger must be JSON, like \'{"type":"interval","every":900}\' (%s)' % e)
    if 'timeout' in opts:
        if not re.fullmatch(r'[0-9]{1,9}', opts['timeout']):
            raise Fail('--timeout needs whole seconds, 1 to 86400')
        opts['timeout'] = int(opts['timeout'])
    usage = ('usage: kith-sched add AGENT "CRON" "task" [--tz ZONE] | add AGENT "task" --trigger JSON   '
             '[--id ID] [--name NAME] [--timeout SECS] [-m MODEL] [-e EFFORT] [-H HARNESS]')
    if len(pos) != (2 if 'trigger' in opts else 3):
        raise Fail(usage)
    if 'trigger' in opts:
        agent, task = pos
        params = dict(opts, agent=agent, task=task)
    else:
        agent, cron, task = pos
        params = dict(opts, agent=agent, cron=cron, task=task)
    if os.environ.get('KITH_PERSON'):
        params['person'] = os.environ['KITH_PERSON']
    ans = core('schedule.put', params)
    tell_app(agent, ans['job']['id'], 'updated' if ans.get('replaced') else 'added')
    row = job_row(ans['job'], runs_of(agent, ans['job']['id']).get((agent, ans['job']['id'])))
    if as_json:
        return {'ok': True, 'replaced': bool(ans.get('replaced')), 'job': row}
    print('%s/%s: next run %s' % (agent, row['id'], minute(row['next']) if row['next'] else 'never'))
    note(ans)
    return None


def cmd_key(rest, as_json):
    """The webhook key of a job that takes deliveries (the one place a key is printed), minted when it has none.
    `--rotate` replaces it for every job that shares the job's hook."""
    rotate = '--rotate' in rest
    pos = [a for a in rest if a != '--rotate']
    if len(pos) != 2:
        raise Fail('usage: kith-sched key AGENT ID [--rotate]')
    params = {'agent': pos[0], 'id': pos[1]}
    if rotate:
        params['rotate'] = True
    if os.environ.get('KITH_PERSON'):   # a guest's run: the core refuses, a key is the owner's
        params['person'] = os.environ['KITH_PERSON']
    ans = core('schedule.key', params)
    out = {k: ans.get(k) for k in ('ok', 'agent', 'id', 'hook', 'key', 'rotated')}
    if ans.get('note'):
        out['note'] = ans['note']
    if as_json:
        return out
    print('hook %s' % out['hook'])
    print('key  %s' % out['key'])
    if out.get('note'):
        print(out['note'])
    return None


def resolve(agent, person):
    """kith-auth's answer for a run of agent for person, as kith-sched asks it."""
    return json.loads(subprocess.run([os.path.join(KITH, 'bin/kith-auth'), 'resolve', agent, '--person', person],
                                     capture_output=True, text=True, timeout=30, check=True).stdout)


def cmd_run(agent, jid, as_json):
    jobs = [r for r in listing(agent) if r['agent'] == agent]
    job = next((r for r in jobs if r['id'] == jid), None)
    if job is None:
        raise Fail('%s has no job %r (have: %s)' % (agent, jid, ' '.join(r['id'] for r in jobs) or 'none'))
    caller = os.environ.get('KITH_PERSON')
    if job.get('person') and caller:   # by hand, never as someone else (the owner may)
        try:
            me, them = resolve(agent, caller), resolve(agent, job['person'])
        except (OSError, ValueError, subprocess.SubprocessError) as e:
            raise Fail("can't check %s with kith-auth (%s)" % (caller, e))
        if not me.get('owner') and me.get('person') != them.get('person'):
            raise Fail('%s/%s runs for %s; only they or the owner can start it by hand' % (agent, jid, job['person']))
    key = 'cli-%d-%d' % (int(time.time() * 1000), os.getpid())
    # A lost answer may have been a run: the same key is the same run if the call is made again.
    ans = core('schedule.runNow', {'agent': agent, 'id': jid, 'key': key},
               lost='the Kith core went away before it answered, so the run may have been queued (run key %s)' % key)
    outcome = ans.get('outcome')
    if outcome != 'fired':
        raise Fail('%s/%s is %s' % (agent, jid, {'busy': 'still running', 'paused': 'paused'}.get(outcome, 'not started (%s)' % outcome)))
    if as_json:
        return {'ok': True, 'agent': agent, 'id': jid, 'pid': None, 'log': None, 'turn': ans.get('turn'), 'queued': True}
    print('queued turn %s (the host starts it)' % ans.get('turn'))
    return None


def cmd_edit(verb, agent, jid, as_json):
    if verb == 'rm':
        ans = core('schedule.drop', {'agent': agent, 'id': jid})
    else:
        ans = core('schedule.setPaused', {'agent': agent, 'id': jid, 'paused': verb == 'pause'})
    tell_app(agent, jid, {'rm': 'removed', 'pause': 'paused', 'resume': 'resumed'}[verb])
    if as_json:
        out = {'ok': True, 'agent': agent, 'id': jid, 'changed': bool(ans.get('changed'))}
        if ans.get('warning'):
            out['warning'] = ans['warning']
        return out
    print('%s/%s %s' % (agent, jid, {'rm': 'removed', 'pause': 'paused', 'resume': 'resumed'}[verb]))
    note(ans)
    return None


def main(argv, tell=None):
    global tell_app
    if tell:
        tell_app = tell
    as_json = '--json' in argv
    argv = [a for a in argv if a != '--json']
    verb, rest = (argv[0], argv[1:]) if argv else ('ls', [])
    try:
        if verb == 'ls':
            out = cmd_ls(rest, as_json)
        elif verb == 'log':
            out = cmd_log(rest, as_json)
        elif verb == 'add':
            out = cmd_add(rest, as_json)
        elif verb == 'key':
            out = cmd_key(rest, as_json)
        elif verb in ('rm', 'pause', 'resume', 'run') and len(rest) == 2:
            out = cmd_run(rest[0], rest[1], as_json) if verb == 'run' else cmd_edit(verb, rest[0], rest[1], as_json)
        else:
            raise Fail('--json: usage: kith-sched ls|add|rm|pause|resume|run|log ... --json' if as_json
                       else 'unknown command; see kith-sched --help')
    except Fail as e:
        if as_json:
            print(json.dumps({'ok': False, 'error': str(e)}, ensure_ascii=False))
        else:
            print('kith-sched: %s' % e, file=sys.stderr)
        return EXIT_BAD
    if as_json:
        print(json.dumps(out, ensure_ascii=False))
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
