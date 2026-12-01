"""Self-test of kith-difftest: the same line twice is the same; a deliberately different NEW side fails, with a diff;
the same difference listed as intended passes; a listed difference that does not occur is stale.
Run by kernel/tests/kith-difftest-check."""
import io
import os
import stat
import subprocess
import sys
import tempfile
import unittest
from importlib.machinery import SourceFileLoader
from pathlib import Path

HERE = Path(__file__).resolve().parent
D = SourceFileLoader('kith_difftest', str(HERE / 'kith-difftest')).load_module()

CASE = {
    'name': 'ls-one', 'command': 'ls',
    'setup': [{'write': 'kith/agents/echo/role/agent.md', 'text': '---\nname: echo\ndescription: d\nmodel: sonnet\n---\nbody\n'},
              {'mkdir': 'kith/state'}],
    'run': [['ls'], ['ls', '--json']],
}
KITH = [str(D.KERNEL / 'bin' / 'kith')]


def prefixes(new):
    return {'default': {'old': KITH, 'new': KITH}, 'old': None, 'new': new}


def go(case, new=None, intended=()):
    out = io.StringIO()
    failed, stale, summary = D.run_all([case], prefixes(new), list(intended), jobs=1, out=out)
    return failed, stale, summary, out.getvalue()


class SelfTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.tmp = tempfile.TemporaryDirectory()
        t = Path(cls.tmp.name)
        # NEW = the real kith, but it also prints a line, and drops a file and a SQLite row into HOME
        w = t / 'differs'
        w.write_text('#!/bin/sh\n"%s" "$@"; rc=$?\necho "extra line"\necho x > "$HOME/stray.txt"\n'
                     'python3 -c "import sqlite3,os;c=sqlite3.connect(os.environ[\'HOME\']+\'/s.db\');'
                     'c.execute(\'create table if not exists t(a)\');c.execute(\'insert into t values (1)\');c.commit()"\n'
                     'exit $rc\n' % KITH[0])
        w.chmod(w.stat().st_mode | stat.S_IXUSR)
        cls.differs = [str(w)]
        # NEW = the real kith run from another cwd path form: must still be the same after normalising
        s = t / 'same'
        s.write_text('#!/bin/sh\nexec "%s" "$@"\n' % KITH[0])
        s.chmod(s.stat().st_mode | stat.S_IXUSR)
        cls.same = [str(s)]

    @classmethod
    def tearDownClass(cls):
        cls.tmp.cleanup()

    def test_same_line_twice_is_the_same(self):
        failed, stale, summary, out = go(CASE, self.same)
        self.assertEqual((failed, stale), ([], []), out)
        self.assertTrue(summary['ls']['green'])
        self.assertIn('ok    ls-one', out)

    def test_different_side_fails_with_a_diff(self):
        failed, stale, summary, out = go(CASE, self.differs)
        self.assertEqual(failed, ['ls-one'])
        self.assertFalse(summary['ls']['green'])
        self.assertEqual(summary['ls']['cases'], {'ls-one': 'differs'})
        self.assertIn('+extra line', out)                       # stdout
        self.assertIn('state:home/stray.txt', out)              # a file only NEW wrote
        self.assertIn('state:home/s.db', out)                   # a SQLite row only NEW wrote
        self.assertIn('+{"a": 1}', out)

    def test_listed_difference_passes(self):
        intended = [{'case': 'ls-*', 'facet': 'step*.stdout', 'why': 'x'},
                    {'case': 'ls-one', 'facet': 'step*.json', 'why': 'y'},
                    {'case': 'ls-one', 'facet': 'state:home/*', 'why': 'z'}]
        failed, stale, summary, out = go(CASE, self.differs, intended)
        self.assertEqual((failed, stale), ([], []), out)
        self.assertEqual(summary['ls']['cases'], {'ls-one': 'intended'})

    def test_partly_listed_still_fails_and_unused_entry_is_stale(self):
        intended = [{'case': 'ls-one', 'facet': 'step*.stdout', 'why': 'x'},
                    {'case': 'ls-one', 'facet': 'step*.exit', 'why': 'never differs'}]
        failed, stale, _, out = go(CASE, self.differs, intended)
        self.assertEqual(failed, ['ls-one'])
        self.assertEqual([e['facet'] for e in stale], ['step*.exit'])
        self.assertIn('STALE', out)

    def test_same_after_excuses_only_the_rewritten_difference(self):
        sa = {'old': [['<A>', '<X>']], 'new': [['<B>', '<X>']]}
        e = {'case': 'c', 'facet': 'f', 'why': 'w', 'same_after': sa}
        self.assertTrue(D.holds(e, 'hook <A> end', 'hook <B> end'))
        self.assertFalse(D.holds(e, 'hook <A> end', 'hook <B> other'), 'a second difference is not excused')
        self.assertFalse(D.holds(e, 'hook <B> end', 'hook <B> end'), 'each side must hold its own token')
        self.assertFalse(D.holds(e, 'hook <A> end', 'hook <A> end'))
        self.assertTrue(D.holds({'case': 'c', 'facet': 'f', 'why': 'w'}, 'a', 'b'), 'no same_after: the whole facet is listed')

    def test_exit_code_and_stderr_are_compared(self):
        with tempfile.TemporaryDirectory() as t:
            w = Path(t) / 'fail'
            w.write_text('#!/bin/sh\necho oops >&2\nexit 7\n')
            w.chmod(0o755)
            failed, _, _, out = go(CASE, [str(w)])
        self.assertEqual(failed, ['ls-one'])
        self.assertIn('+7', out)
        self.assertIn('+oops', out)

    def test_json_field_compare_and_facet_filter(self):
        """pick: one field of each side's JSON, under its own key; only: the other facets (state, stderr) are left out."""
        def sh(script):
            return ['/bin/sh', '-c', script, 'sh']
        case = {'name': 'pick', 'run': [['a']], 'run_new': [['b']], 'pick': {'old': 'system_prompt', 'new': 'prompt'},
                'only': ['pick', 'exit']}
        old = sh('echo \'{"system_prompt": "hello", "env": 1}\'; echo noise >&2; echo x > "$HOME/stray"')
        same = sh('echo \'{"prompt": "hello", "other": 2}\'')
        differs = sh('echo \'{"prompt": "bye"}\'')
        pre = lambda new: {'default': {'old': KITH, 'new': KITH}, 'old': old, 'new': new}   # noqa: E731
        out = io.StringIO()
        failed, _, _, _ = (lambda r: (r[0], r[1], r[2], None))(D.run_all([case], pre(same), [], jobs=1, out=out))
        self.assertEqual(failed, [], out.getvalue())
        out = io.StringIO()
        failed, _, _, _ = (lambda r: (r[0], r[1], r[2], None))(D.run_all([case], pre(differs), [], jobs=1, out=out))
        self.assertEqual(failed, ['pick'])
        self.assertIn('step0.pick', out.getvalue())
        self.assertIn('+bye', out.getvalue())

    def test_throwaway_roots_never_leak(self):
        # Two different roots and a generated id/time in the output normalise to the same text.
        with tempfile.TemporaryDirectory() as t:
            w = Path(t) / 'noisy'
            w.write_text('#!/bin/sh\necho "$HOME $KITH_HOME $TMPDIR 2026-11-03T10:11:12Z 1762160000 '
                         '123e4567-e89b-12d3-a456-426614174000"\n')
            w.chmod(0o755)
            case = dict(CASE, run=[['x']])
            both = {'default': {}, 'old': [str(w)], 'new': [str(w)]}
            out = io.StringIO()
            failed, _, _ = D.run_all([case], both, [], jobs=1, out=out)
        self.assertEqual(failed, [], out.getvalue())

    def test_unknown_setup_step_is_an_error_not_a_pass(self):
        failed, _, summary, out = go(dict(CASE, setup=[{'bogus': 1}]), self.same)
        self.assertEqual(failed, ['ls-one'])
        self.assertIn('ERROR', out)

    def test_real_home_is_scrubbed(self):
        os.environ['KITH_HOME'] = '/nonexistent/real'
        try:
            failed, _, _, out = go(CASE, self.same)
        finally:
            del os.environ['KITH_HOME']
        self.assertEqual(failed, [], out)

    def test_mask_keys_mask_a_leading_zero_clock_string(self):
        """Deterministic stand-in for the %N clock: one side's value starts with 0, the other's does not. The file must stay
        valid JSON (a bare 012345678 is not), so mask_keys apply and the two sides are equal."""
        def sh(clock):
            return ['/bin/sh', '-c', 'mkdir -p "$HOME/w"; echo "{\\"n\\": 1, \\"at\\": \\"%s\\"}" > "$HOME/w/a.json"' % clock, 'sh']
        case = {'name': 'zero', 'run': [['x']], 'mask_keys': ['at']}
        out = io.StringIO()
        failed, _, _ = D.run_all([case], {'default': {}, 'old': sh('012345678'), 'new': sh('987654321')}, [], jobs=1, out=out)
        self.assertEqual(failed, [], out.getvalue())

    def test_mask_keys_and_masked_file_names(self):
        """mask_keys: a case's own meaningless values (a clock, a pid) are masked in JSON; normalize_paths: a file named by
        an id the program makes up is one facet whatever the id, and two files with one masked name are an error."""
        def sh(script):
            return ['/bin/sh', '-c', script, 'sh']
        prog = sh('id=$(date +%N)$$; mkdir -p "$HOME/w"; echo "{\\"n\\": 1, \\"at\\": \\"$(date +%N)\\", \\"pid\\": $$}" > "$HOME/w/id$id.json"')
        base = {'name': 'mask', 'run': [['x']], 'normalize': [['id\\d+', 'ID']]}
        both = {'default': {}, 'old': prog, 'new': prog}
        out = io.StringIO()
        failed, _, _ = D.run_all([base], both, [], jobs=1, out=out)
        self.assertEqual(failed, ['mask'], 'unmasked, the two runs differ: ' + out.getvalue())
        out = io.StringIO()
        failed, _, _ = D.run_all([dict(base, normalize_paths=True, mask_keys=['at', 'pid'])], both, [], jobs=1, out=out)
        self.assertEqual(failed, [], out.getvalue())
        two = sh('mkdir -p "$HOME/w"; echo 1 > "$HOME/w/id1.json"; echo 2 > "$HOME/w/id2.json"')
        out = io.StringIO()
        failed, _, _ = D.run_all([dict(base, normalize_paths=True)], {'default': {}, 'old': two, 'new': two}, [], jobs=1, out=out)
        self.assertEqual(failed, ['mask'])
        self.assertIn('once masked', out.getvalue())

    def test_mask_keys_mask_any_scalar_and_only_last_started_is_epoch(self):
        # A pid is a number on one machine and null on another: a case's own mask key must give the same text for both.
        with tempfile.TemporaryDirectory() as t:
            n = D.Normalizer(Path(t), mask_keys=['pid'])
        self.assertEqual(n.data({'pid': 1762160000, 'last_started': 1762160000, 'other': 1762160000}),
                         {'pid': '<MASKED>', 'last_started': '<EPOCH>', 'other': 1762160000})
        self.assertEqual(n.data({'pid': None})['pid'], '<MASKED>')
        self.assertEqual(n.data({'pid': {'a': 1}}), {'pid': {'a': 1}})

    def test_old_side_of_a_launch_exec_case_never_routes_to_launch_exec(self):
        # R4: the shipped switch file has the `launch-exec` line on, so OLD (the bash body) must run a kernel copy without it, or every
        # launch-exec-run/term comparison would be the program against itself. The router sends a one-shot to `kith kernel launch-exec`
        # exactly when `kith_switched launch-exec` holds (kernel/lib/kith-core.sh), so that is what is asked of each side's kernel folder.
        def routed(kernel):
            r = subprocess.run(['bash', '-c', '. "$KITH/lib/kith-core.sh"; kith_switched launch-exec'], env={**os.environ, 'KITH': str(kernel)})
            return r.returncode == 0
        case = {'name': 'launch-exec-run-selftest', 'bin_both': True}
        pre = prefixes(None)
        old = Path(D.default_prefix(case, 'old', pre)[0]).parent.parent
        new = Path(D.default_prefix(case, 'new', pre)[0]).parent.parent
        self.assertEqual(new, D.KERNEL, 'NEW keeps the real kernel folder')
        self.assertTrue(routed(D.KERNEL), 'the shipped file has the launch-exec line on (R4)')
        self.assertNotEqual(old, D.KERNEL)
        self.assertFalse(routed(old), "OLD's kernel folder still routes a one-shot to `kernel launch-exec`")
        # a case that is not a launch-exec comparison keeps the real kernel on both sides
        other = {'name': 'ls-one', 'bin_both': True}
        self.assertEqual(D.default_prefix(other, 'old', pre), KITH)
        # and the copy's path is `<KERNEL>` in what a facet records, however it is quoted
        with tempfile.TemporaryDirectory() as t:
            n = D.Normalizer(Path(t))
        self.assertEqual(n.text(f"'{old}/bin/kith' {os.path.realpath(old)}/lib/x"), "<KERNEL>/bin/kith <KERNEL>/lib/x")

    def test_session_date_is_masked_so_a_midnight_straddle_is_not_a_difference(self):
        # The two sides of a launch run a moment apart; across 00:00 UTC they print two days in the session tag.
        with tempfile.TemporaryDirectory() as t:
            n = D.Normalizer(Path(t))
        a = n.text('<session cwd=\\"/h\\" date=\\"2026-11-30\\" person=\\"sam\\"/>')
        b = n.text('<session cwd=\\"/h\\" date=\\"2026-12-01\\" person=\\"sam\\"/>')
        self.assertEqual(a, b)
        self.assertIn('date=\\"<DATE>\\"', a)
        self.assertEqual(n.text('date="2026-11-30"'), 'date="<DATE>"')
        # only the attribute: a date elsewhere in a record is not touched here
        self.assertEqual(n.text('born 2026-11-30 here'), 'born 2026-11-30 here')

    def test_kernel_path_is_unquoted_whatever_the_checkout_path_is(self):
        # A checkout path with a space is shlex-quoted into a command line; the record must read the same without one.
        with tempfile.TemporaryDirectory() as t:
            n = D.Normalizer(Path(t))
        plain = f"api_helper='{D.KERNEL}/bin/kith-auth get --for echo'"
        spaced = "api_helper=''\"'\"'" + f"{D.KERNEL}/bin/kith-auth" + "'\"'\"' get --for echo'"
        want = "api_helper='<KERNEL>/bin/kith-auth get --for echo'"
        self.assertEqual(n.text(plain), want)
        self.assertEqual(n.text(spaced), want)
        # shlex.quote of the root alone, then the rest of the path (the read fence hook's command): same record either way.
        fence = "/usr/bin/python3 -I {}/lib/kith_readfence.py --root /x"
        want = "/usr/bin/python3 -I <KERNEL>/lib/kith_readfence.py --root /x"
        self.assertEqual(n.text(fence.format(D.KERNEL)), want)
        self.assertEqual(n.text(fence.format(f"'{D.KERNEL}'")), want)
        # A quote that a plain path needs too (a space after the path) is kept.
        self.assertEqual(n.text(f"'{D.KERNEL}/bin/x y'"), "'<KERNEL>/bin/x y'")

    def test_unswitched_golden_cases_are_skipped_out_loud_until_required(self):
        """A golden replay on the Rust program skips a case marked unswitched and says so; --require-switched runs it."""
        case = dict(CASE, unswitched='no Rust side yet')
        D.GOLDEN, D.REPLAY_SIDE = Path('/nonexistent-golden'), 'new'
        try:
            out = io.StringIO()
            failed, _, summary = D.run_all([case], prefixes(None), [], jobs=1, out=out)
            self.assertEqual(failed, [])
            self.assertIn('skip  ls-one  (not switched: no Rust side yet)', out.getvalue())
            self.assertEqual(summary['ls']['cases'], {'ls-one': 'unswitched'})
            self.assertFalse(summary['ls']['green'])
            D.REQUIRE_SWITCHED = True
            out = io.StringIO()
            failed, _, _ = D.run_all([case], prefixes(None), [], jobs=1, out=out)
            self.assertEqual(failed, ['ls-one'], 'with --require-switched it runs (here: no record, so it errors)')
        finally:
            D.GOLDEN, D.REPLAY_SIDE, D.REQUIRE_SWITCHED = None, 'old', False


if __name__ == '__main__':
    unittest.main(argv=[sys.argv[0], '-v'])
