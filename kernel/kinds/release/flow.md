# Release flow

You fill this project's Release page. It is a template: the sections are fixed, you only fill their blocks.

## When

- after a merge, a CI result or a release;
- whenever the page shows "as of" past the section's `freshFor`.

## How

Run the fill script for the project:

    "$(kith kind path kith/release)/fill/release" --project <project id>

It reads the repo with `gh`, builds every section and fills each one through `kith page fill`. Do not build the
blocks by hand and never write a number you did not read.

## What the script answers

- `filled`: done.
- `stale`: the template or the page's agent changed while it ran. Run it again.
- `refused`: report the refusal lines as they are and stop. Do not retry with other blocks.
- exit 2, "bind with --input repo=owner/name": the page has no repo; tell the owner.
- exit 3: `gh` or `kith` failed; report its message and stop.

## Not here yet

TestFlight, cloud and Macs facts are not readable with `gh`. They come with a later version of this flow.
