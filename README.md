# Gradespace Video

Video editing, effects, colour and sound on your own computer: a non-linear video editor with a
timeline, colour correction, effects and motion, audio mixing, titles and captions, and export to
the common formats with its own codecs. It has a command-line tool, `filmcraft-cli`, which can
also serve the editor to AI agents over the Model Context Protocol (`filmcraft-cli mcp`).

Gradespace Video is based on FilmCraft by the ArtCraft team. The editor, the codecs, the file
handling and almost all of the code are theirs: see
[storytold/filmcraft](https://github.com/storytold/filmcraft). This fork is maintained by
Gradespace Ltd and is not affiliated with or endorsed by the ArtCraft team.

## What this fork changes

- **Gradespace names and look.** Our name, icon and a teal highlight in the light and dark
  themes. Files it exports name Gradespace Video as the program that wrote them.
- **No upstream services.** It never asks upstream's servers for updates (new versions come from
  Gradespace), and it offers no links to upstream's website or chat.
- **More to edit with.** Layouts to choose from and a page for each job, a Sound Desk, one-click camera moves and film
  looks, map openings, and clips, music and voices made with your own fal, kie.ai or ElevenLabs key.
- **Your settings carry over.** On first start it copies the settings of an earlier FilmCraft
  installation into its own folder, and leaves that installation's folder as it was. Projects
  and keyboard presets saved by FilmCraft open as before.

## Download

Early access, free, for Macs with Apple Silicon (M1 or later) and macOS 11 or later. Get it through
[Gradespace Suite](https://thegradespace.com/suite), which also keeps it up to date, or from this repository's
[releases](https://github.com/thegradespace/video/releases). Builds are signed by Gradespace Ltd and notarised by
Apple. [The guide](docs/guide.md) covers cutting, camera moves, colour, effects and sound.

## Status

Early. The version follows upstream's stable release 0.21.1; our patch number is upstream's plus 100 or more, so our
tags never clash with theirs. Only the Apple Silicon Mac build is made for now. The Windows and Linux packaging
carries our names and ids but has not been built.

Not rebranded, so do not use them: upstream's Nightly channel scripts (`packaging/nightly-*`)
and FreeBSD packaging. This repository runs none of upstream's GitHub workflows; they were
removed.

## Build

Needs a current stable Rust toolchain.

```sh
cargo build --release -p filmcraft -p filmcraft-cli
scripts/gs-mac-app.sh            # assembles dist/Gradespace Video.app on an Apple Silicon Mac
```

Crate, binary and environment-variable names keep upstream's `filmcraft` spelling so that
upstream releases merge cleanly.

## Following upstream

This fork follows upstream's stable releases. After merging one:

```sh
git rm -q --ignore-unmatch .github/workflows/*.yml .github/dependabot.yml   # upstream's own automation
python3 scripts/gs-rebrand.py    # rename the product in any new strings
python3 scripts/gs-packaging.py  # our names and ids in the Windows and Linux packaging
scripts/gs-brand-check.sh        # fails if a name, logo or link of upstream's came back
```

Upstream's tests include some that depend on the machine (graphics adapter, fonts, timing), so
compare a failing test with an untouched checkout of the same upstream tag before treating it as
a regression.

## Licence

MIT or Apache-2.0, at your choice, the same as upstream: see [LICENSE-MIT](LICENSE-MIT),
[LICENSE-APACHE](LICENSE-APACHE), [NOTICE](NOTICE) and [ATTRIBUTION.md](ATTRIBUTION.md).

Copyright (c) 2026 ArtCraft Team and the FilmCraft contributors. Gradespace changes copyright
(c) 2026 Gradespace Ltd.

The names "FilmCraft" and "ArtCraft" and their logos belong to the ArtCraft team and are used
here only to state where this software comes from (see
[docs/brand/LICENSE-brand.txt](docs/brand/LICENSE-brand.txt)). "Gradespace" is a name of
Gradespace Ltd.
