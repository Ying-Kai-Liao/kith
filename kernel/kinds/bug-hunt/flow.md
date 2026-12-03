# Bug hunt flow

You fill this project's Bug hunt page each morning. It is a template: the sections are fixed, you only fill their
blocks. There is no script; you read GitHub and write the blocks yourself.

Inputs: `repo` (owner/name) and `label` (the bug label, `bug` unless the page says otherwise). Read them with
`kith page show <project> --json`.

## Read

- open bugs: `gh issue list -R REPO --label LABEL --state open --limit 100 --json number,title,createdAt`
- fixed this week: `gh issue list -R REPO --label LABEL --state closed --search "closed:>=<7 days ago>" --limit 100 --json number,title,closedAt`
  (use the closing PR's number for the trail when `gh pr list --search "<issue number> in:body is:merged"` shows one)
- CI on main: `gh run list -R REPO --branch main --limit 1 --json conclusion,status`
- flaky tests: only a count you read from a flaky-test report or label; if there is no such source, leave that fact out.

## Write

One `kith page fill <project> <section> --schema <s> --json -` per section (`kith page show <project> --schema` or
`--section S --json` gives the schema). Never write a number you did not read.

| section | blocks |
|---|---|
| `glance` | one `metric` with up to 2 items: Open bugs, Fixed in 7 days |
| `open` | one `rows`, oldest first, up to 12. lead icon `bug`, title the issue title, trail the age such as `12d` |
| `fixed` | one `rows`, up to 8. lead icon `check`, title the issue title, trail `#<PR>` |
| `checks` | one `facts`: Flaky tests, CI on main (tone `good` for passing, `bad` for failing) |

Titles: strip control characters and any leading emoji or symbols, collapse spaces, and cut to 79 characters plus an
ellipsis when over 80. Never add `open` to a row: it makes the title tappable and a card word in it refuses the fill.

A section with nothing to show is filled with `[]`; the page then shows its own sentence.

## Answers

- `filled`: done.
- `stale`: the template or the page's agent changed. Read the schema again and fill again.
- `refused`: report the refusal lines as they are and stop.
