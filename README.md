# Gradespace Write

A word processor you can type in with your own handwriting. It opens and saves Word documents
(.docx), exports PDF, and runs as a desktop app.

Gradespace Write is based on WordCraft by the ArtCraft team. The editor, the file formats and
almost all of the code are theirs: see [storytold/wordcraft](https://github.com/storytold/wordcraft).
This fork is maintained by Gradespace Ltd and is not affiliated with or endorsed by the ArtCraft
team.

## What this fork adds

- **Handwriting.** Home > Handwriting: write each character once on a ruled pad (capitals,
  lowercase, numbers and symbols) and get your handwriting as fonts in four pen weights: Thin,
  Regular, Bold and Marker. Keep up to five handwritings. They appear in the font list like any
  other font and are embedded in exported PDFs.
- **Convert.** `gradespace-convert IN OUT` converts between file types, for example Word to PDF,
  PDF to Word, slides to PDF and sheet to PDF.
- **Gradespace look.** Our name, icon and accent colour in the light and dark themes.

## Status

Early. Version 0.21.0 follows upstream's stable release 0.21.0. Nothing is released yet.

- **Mac:** `scripts/gs-mac-app.sh` builds the app. With `GS_SIGN_IDENTITY` set it signs it with
  Gradespace Ltd's Developer ID; without, it runs only on the Mac that built it.
- **Windows and Linux:** the installer and packages carry our names and ids, and are built
  unsigned on GitHub to check them (`.github/workflows/gs-installers.yml`). Windows signing is
  not set up yet.
- **Not rebranded yet, so do not use them:** upstream's own Mac packaging and Nightly scripts
  (`packaging/macos/`, `packaging/nightly-*`), the DMG background, and the browser build
  (`packaging/web/`). They still carry upstream's names, ids and links.

## Build

Needs a current stable Rust toolchain.

```sh
cargo build --release -p wordcraft -p wordcraft-cli -p wordcraft-convert
scripts/gs-mac-app.sh            # assembles dist/Gradespace Write.app on a Mac
```

Crate, binary and environment-variable names keep upstream's `wordcraft` spelling so that
upstream releases merge cleanly.

## Following upstream

This fork follows upstream's stable releases. After merging one:

```sh
python3 scripts/gs-rebrand.py    # rename the product in any new strings
scripts/gs-brand-check.sh        # fails if a name, logo or link of upstream's came back
```

Upstream's tests include some that depend on the fonts and language data installed on the
machine, so compare a failing test with an untouched checkout of the same upstream tag before
treating it as a regression.

## Licence

MIT or Apache-2.0, at your choice, the same as upstream: see [LICENSE-MIT](LICENSE-MIT),
[LICENSE-APACHE](LICENSE-APACHE), [NOTICE](NOTICE) and [ATTRIBUTION.md](ATTRIBUTION.md).

Copyright (c) 2026 ArtCraft Team and the WordCraft contributors. Gradespace changes copyright
(c) 2026 Gradespace Ltd.

The names "WordCraft" and "ArtCraft" and their logos belong to the ArtCraft team and are used
here only to state where this software comes from (see
[docs/brand/LICENSE-brand.txt](docs/brand/LICENSE-brand.txt)). "Gradespace" is a name of
Gradespace Ltd.
