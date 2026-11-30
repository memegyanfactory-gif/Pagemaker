# Licence audit (F-11)

_Audited 2026-11-30 from `cargo metadata` (normal and build dependencies of every workspace crate; dev-only test tools excluded). Re-run the audit whenever `Cargo.lock` changes; see "How to re-run" below._

**Result: every third-party dependency is permissively licensed. Nothing is GPL-only, AGPL or commercial.** This keeps both closed- and open-source distribution possible (decision D7).

## Summary

424 third-party crates.

| Licence (as declared) | Crates |
|---|---|
| MIT and/or Apache-2.0 (any combination) | 371 |
| …also offering Zlib, ISC, 0BSD, BSL-1.0, Unlicense or LLVM-exception as alternatives | 33 |
| Zlib | 3 |
| BSD-2-Clause / BSD-3-Clause (alone or with MIT/Apache) | 11 |
| ISC | 3 |
| (MIT OR Apache-2.0) AND Unicode-3.0 | 2 |
| CDLA-Permissive-2.0 (`webpki-roots`) | 1 |

Notes on the few that need a second look:

| Crate | Licence | Why it is acceptable |
|---|---|---|
| `webpki-roots` | CDLA-Permissive-2.0 | Mozilla's CA certificate list (data, not code), pulled in by HTTPS for the Claude API. CDLA-Permissive is a permissive data licence: redistribution allowed, keep the notice. |
| one crate under `MIT OR Apache-2.0 OR LGPL-2.1-or-later` | choose MIT or Apache | Multi-licensed; we take the permissive option. |
| one crate under `Apache-2.0 OR GPL-2.0-only` | choose Apache-2.0 | Multi-licensed; we take Apache-2.0. |
| `epaint` default fonts | `(MIT OR Apache-2.0) AND OFL-1.1 AND Ubuntu-font-1.0` | egui's fallback UI fonts (emoji, symbols). Both font licences allow bundling. |
| `ring` (via `rustls`) | Apache-2.0 AND ISC | Contains C and assembly for cryptography; the only non-Rust code we ship, accepted for HTTPS. |

## Bundled assets

| Asset | Licence |
|---|---|
| Source Serif 4, Inter, JetBrains Mono (`assets/fonts`) | SIL Open Font License 1.1: bundling and PDF embedding allowed |
| Hyphenation patterns (`hypher`, English) | MIT/Apache (patterns derived from TeX hyphenation files under permissive terms) |
| "PM Generic CMYK" ICC output profile (generated at run time by `pm-pdf/src/color.rs` and embedded in PDF/X output intents) | Our own work, no third-party data: an idealised subtractive press model computed in code. Ships under the app's licence; the profile's copyright tag says it may be used freely. Industry characterisations (FOGRA39/51, GRACoL, SWOP) are **not** bundled: their ICC files are free to use but their redistribution terms vary, so users supply them through `PdfOptions::output_profile`. |

## PDF export dependencies (added 2026-11-30)

| Crate | Licence | Use |
|---|---|---|
| `subsetter` 0.2.6 (Typst team; default features off) | MIT OR Apache-2.0 | Font subsetting (EXP-01) |
| `xmp-writer` 0.3.3 (Typst team) | MIT OR Apache-2.0 | XMP metadata for PDF/X-4 |
| `moxcms` 0.8.1 (already in the tree via `image`) | BSD-3-Clause OR Apache-2.0 | ICC colour management, RGB → CMYK (EXP-20) |

## Policy

- Allowed: MIT, Apache-2.0, BSD-2/3, ISC, Zlib, Unicode-3.0, 0BSD, CC0, Unlicense, MPL-2.0 (file-level copyleft; acceptable if unmodified), OFL for fonts, CDLA-Permissive for data.
- Not allowed in the shipped app: GPL, AGPL, LGPL-only, SSPL, "non-commercial" or revenue-gated licences (e.g. MuPDF, iText, Ghostscript, Poppler, Marker/Surya model weights; see research.md §4.10).

## How to re-run

```
cargo metadata --format-version 1 > target/meta.json
```
then list `license` for every package reachable from the workspace members through non-dev dependencies (the script used is in the commit that added this file's history; any tool such as `cargo-deny` with an allow-list does the same job and is planned for CI).
