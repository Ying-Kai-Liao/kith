#!/usr/bin/env python3
"""List the tests nextest passed only on a retry (FLAKY) in the GitHub job summary and as warnings.

Usage: nextest-flaky-summary.py <junit.xml>...   (a missing file is skipped: the run may not have started)

nextest's JUnit report (serve/host/.config/nextest.toml, [profile.ci.junit]) records a failed attempt that a retry
passed as <flakyFailure> (or <flakyError>) inside the passing <testcase>. Without this, a FLAKY test is one line in
a long log and the job is green.
"""
import os
import sys
import xml.etree.ElementTree as ET

FLAKY_TAGS = ("flakyFailure", "flakyError")


def flaky_tests(path):
    out = []
    for case in ET.parse(path).getroot().iter("testcase"):
        tries = sum(1 for c in case if c.tag in FLAKY_TAGS)
        if tries:
            out.append((f"{case.get('classname', '')} {case.get('name', '')}".strip(), tries))
    return out


def main(paths):
    found = []
    for p in paths:
        if os.path.exists(p):
            found += flaky_tests(p)
    if not found:
        return
    lines = ["### FLAKY: passed only on a retry", ""]
    for name, tries in found:
        lines.append(f"- `{name}` (failed {tries} time{'s' if tries > 1 else ''} first)")
        print(f"::warning title=FLAKY test::{name} failed, then passed on a retry")
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    text = "\n".join(lines) + "\n"
    if summary:
        with open(summary, "a") as f:
            f.write(text)
    else:
        sys.stdout.write(text)


if __name__ == "__main__":
    main(sys.argv[1:])
