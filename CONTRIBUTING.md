# Contributing to Sifr Engine

For a rendering bug, include the smallest scene that shows the problem, the
frame number, output size, and the result of `cargo sifr check scene.json --json`.
Explain what you expected to see. Use a scene and assets you can share publicly.
For a regression, include the last version that worked if you know it.

For security issues, follow [SECURITY.md](SECURITY.md). For substantial
changes, open an issue first so we can agree on the behavior and test case.

## Pull requests

Keep changes focused. Explain how to reproduce the original behavior and
how you tested the fix. For a rendering change, include a minimal scene
and before and after frames. Identify any third-party material and its
license. Please keep secrets and personal data out of examples and logs.

To check a local change, run the commands in [the README](README.md).
Keep file I/O in hosts, make frame evaluation independent of playback order,
and keep all drawing semantics in the core. A renderer consumes display lists.
For the editor, run `npm --prefix web run typecheck`, then package it and run
its test as [its README](web/local/README.md) shows.

## Contribution terms

Sifr offers the engine under the [AGPL](LICENSE) and separate commercial
terms. To make both possible, we ask each person contributing code, assets
or documentation to read the [contributor agreement](CONTRIBUTOR-AGREEMENT.md).
You keep ownership and grant the maintainer permission to sublicense your
contribution, including in proprietary products.

If you agree, post this comment from your own account on each pull request
that includes your work.

> I agree to the Sifr Engine contributor agreement version 1.0 for my contributions to this pull request.

Each contributor must confirm separately before merge. A sign-off,
automated template or another person's statement cannot substitute for your
own acceptance. You can report issues and discuss ideas without signing.
