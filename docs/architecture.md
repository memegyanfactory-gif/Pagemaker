# Architecture

_Status: Phase 0. Describes what exists in `crates/` and the shape it is growing into. Decisions referenced as D# / E# are in [`decisions.md`](./decisions.md); task IDs are in [`TODO.md`](./TODO.md)._

## 1. Principles

1. **100% Rust.** Engine, renderer, PDF writer and UI are all Rust (owner requirement, 2026-11-29). No webview, no JavaScript.
2. **Fast by construction.** Work is cached at the level where it is expensive (shaped words, composed paragraphs, glyph outlines, page textures) and redone only when its inputs change.
3. **One source of truth for pixels.** The layout engine emits a display list; the screen renderer and the PDF writer both consume it, so what you see is what prints (E3).
4. **Semantics first, geometry derived.** The document stores *what the content is*; frames, lines and pages are computed from it. This is what lets the same story re-flow to any page size.
5. **Quiet UI.** Few colours, hairlines instead of boxes, one accent, Inter for interface text, the page as the hero.

## 2. Crates

```
pm-model   units, page sizes & presets, page setup, semantic document, styles
   │
pm-text    fonts (rustybuzz shaping, cached), hyphenation (hypher),
   │       Knuth–Plass composer, paragraph setting
   │
pm-layout  autoflow of stories through master-derived frames → display list
   │
   ├── pm-render  display list → pixels (tiny-skia, real glyph outlines)
   ├── pm-pdf     display list → PDF (pdf-writer, embedded CID fonts, page boxes)
   │
pm-app     eframe/egui desktop app: chrome + canvas
```

| Crate | Depends on | Key types |
|---|---|---|
| `pm-model` | — | `Pt`, `Unit`, `parse_length`, `Preset`, `PageSetup`, `Document`, `Story`, `Block`, `Role`, `StyleSheet` |
| `pm-text` | rustybuzz, hypher | `FontBook` (fonts + shaping cache), `Item`, `break_lines`, `ParagraphSpec`, `compose`, `Line` |
| `pm-layout` | pm-model, pm-text | `layout()`, `LayoutCache`, `LayoutResult`, `PageLayout`, `TextFrame`, `GlyphRun` |
| `pm-render` | pm-layout, tiny-skia | `render_page()`, `GlyphCache` |
| `pm-pdf` | pm-layout, pdf-writer, miniz_oxide | `export()` |
| `pm-app` | all of the above, eframe (wgpu), rfd | `App`, `Canvas` |

All third-party dependencies are MIT/Apache/BSD/Zlib (D7 keeps open- and closed-source options open).

## 3. Document model (`pm-model`)

### 3.1 Three layers

| Layer | Holds | Status |
|---|---|---|
| **Semantic** | Stories → blocks (`Role`: heading 1–3, paragraph, list item, quote, caption) → runs with emphasis. Stable `BlockId`/`StoryId`, never reused | Implemented (minimal) |
| **Provenance** | Source file, page, bounding box, confidence, which rule/model labelled the block | Planned with importers (IMP-01, IMP-25) |
| **Presentation** | Style sheet (role → paragraph style), page setup (master), user overrides | Style sheet + page setup implemented; overrides planned |

### 3.2 Units

Everything is a PDF point in `f64` (E1). Presets keep their defining unit (mm or in) and convert exactly — A4 is 595.2756 × 841.8898 pt, never 595 × 842. `parse_length` accepts `6in`, `148 mm`, `36pt`, `3p6`, `1.5"`, `2cm`, `96px`.

### 3.3 Pages

`data/page-presets.tsv` is the preset table (PAGE-01), parsed at start-up and validated by tests (ISO A halving rule, exact Letter/A4, unique names per group). `PageSetup` resolves facing-page geometry: inside/outside margins mirror, and **bleed is removed on the spine edge** of book pages.

### 3.4 Edits (planned)

Every change will be a command object (`apply` / `invert`) on the semantic or presentation layer. The UI, the undo stack, scripting and the AI assistant all go through the same commands (UI-10, AI-01). Block IDs make commands stable across re-layout.

## 4. Text (`pm-text`)

1. **Shaping.** `FontBook::shape(font, text)` runs rustybuzz (HarfBuzz port) with kerning and ligatures and caches the result per (font, text). Font bytes are leaked to `'static` once at load so faces are parsed only once.
2. **Items.** A paragraph becomes boxes (shaped words or syllables), glue (spaces) and penalties (hyphenation points with a hyphen glyph; forced breaks). Hyphenation uses Liang patterns via `hypher`, with minimum 2 letters before and 3 after a break, and punctuation kept on the right syllable. Ragged text uses Knuth's ragged-right glue trick so line lengths are balanced rather than greedy.
3. **Breaking.** `break_lines` is Knuth–Plass with fitness classes, flagged-hyphen demerits and three passes (no hyphenation → hyphenation → emergency). It accepts a per-line width function, so text wrap and varying frame widths slot in later.
4. **Setting.** `compose` applies the adjustment ratio to glue, adds the hyphen glyph at hyphenated breaks, aligns (justify/left/centre/right), and hangs list markers in the indent.
5. **Fonts.** Bundled families are registered by name; installed fonts are indexed with `fontdb` (`FontDatabase::system()`, scanned once) and loaded on demand with `FontBook::load_family(name)` (collection faces are copied out into stand-alone fonts so the PDF writer can embed them). Styles may name a family (`family_name`); layout uses it when the book has it, else the generic Serif/Sans/Mono, and lists the missing names in `LayoutCache::missing_fonts()`. The app loads `StyleSheet::family_names()` before layout.
6. **Tracking and features.** Tracking is added to glyph advances at shaping time (cache key includes it), so measurement, line breaking, the screen and the PDF (TJ adjustments against default widths) all agree. HarfBuzz defaults give kerning, `liga`, `calt`; small caps use `smcp` when the font has it, else capitals at 80 %; `onum` is optional. rustybuzz is kept: HarfRust is not a drop-in replacement (different font backend, read-fonts/skrifa).
7. **Languages.** `ParagraphSpec.language` (BCP 47; paragraph style → document → English) picks hypher patterns for 22 languages; unsupported languages are not hyphenated. No-break spaces (U+00A0, U+202F, U+2007) never break. `smart_punctuation(text, lang)` is a pure helper for import and typing.
8. **Tabs.** A tab is a box sized to reach the next stop (left, centre, right, decimal; default every 0.5 in from the column edge). Widths are estimated from the paragraph start for breaking and re-measured from the real line start when ragged lines are set; in justified lines they are fixed boxes. Leaders (dots on a shared grid, dashes, underline) are emitted as their own fragments.

## 5. Layout (`pm-layout`)

- **Master → frames.** Each page gets one text frame per column from the page setup (margins, columns, gutter); left/right pages mirror.
- **Autoflow.** The story is poured block by block; when a frame fills, the thread continues in the next frame and pages are added as needed (PageMaker's autoflow). A page limit turns the last frame's overflow into an **overset** marker instead.
- **Rules.** Space-before is dropped at the top of a frame; headings keep with the next paragraph's first lines; widows and orphans (default 2/2); first paragraph after a heading/list/quote is not indented; lists get group spacing.
- **Caching (LAY-10).** Composed paragraphs are cached by a hash of (text, fonts, size, alignment, indents, hyphenation, marker, width). Changing the page size re-composes only paragraphs whose measure changed; returning to a previous size is a pure cache hit.
- **Output.** `LayoutResult` → `PageLayout` per page with frames (thread index, overset, last), positioned `GlyphRun`s (baseline coordinates, top-left origin, y down) and folios.

### 5.1 Editability model (next)

The plan from research §4.7: frames are *derived* from the master and the flow, and user edits are stored as **overrides** — *pinned* (fixed position/size), *anchored* (follows a paragraph), *auto* (engine decides). On a page-size change auto items re-flow, anchored items follow their paragraph, pinned items are re-mapped proportionally and flagged for review. Overrides live in the presentation layer keyed by stable IDs.

## 6. Rendering (`pm-render`)

Glyph outlines from the font are converted to tiny-skia paths once per (font, glyph) and filled with the winding rule at the run's exact positions. Pages render to premultiplied RGBA pixmaps on white.

In the app, `Canvas`:
- uploads one texture per visible page, re-rasterised when the layout generation or the zoom bucket (steps of 2^¼) changes;
- spends at most ~12 ms per frame rasterising, and defers re-rasterising while a zoom gesture is in progress (stale texture is scaled meanwhile), so pan/zoom never stalls;
- caps a page texture at ~24 Mpx (tiled rendering for extreme zoom is future work).

## 7. PDF (`pm-pdf`)

Modules: `lib.rs` (options, page writing), `fonts.rs`, `color.rs`, `marks.rs`, `tags.rs`.

- **Fonts** (`fonts.rs`): subset with `subsetter` to the glyphs used; CIDFontType2 / Identity-H (CIDFontType0 + FontFile3/OpenType for CFF fonts). Glyph IDs are renumbered densely; content streams, `/W` and the ToUnicode CMap (built from shaping clusters) all use the new IDs as CIDs, with `CIDToGIDMap /Identity`. Subset names carry a six-letter tag. Font programs are Flate-compressed. If subsetting fails the whole font is embedded with CID = GID.
- Glyphs written with `TJ`; kerning and other deviations from default advances become TJ adjustments; glyphs with offsets get their own text matrix.
- **Boxes**: `MediaBox` = trim + bleed (+ 18 pt slug per side when printer's marks are on), `BleedBox` = trim + bleed, `TrimBox` = page (EXP-02). Content streams FlateDecode-compressed.
- **Colour** (`color.rs`, EXP-20): `PdfColor::Cmyk` converts text, fills and images from sRGB to DeviceCMYK with `moxcms`. The output profile is either user-supplied or "PM Generic CMYK", an ICC v4 output profile generated in code (idealised subtractive model, full GCR, A2B0/B2A0 CLUTs). Neutral greys, including near-black body text, go to K only. Colour JPEGs are decoded and re-written as Flate CMYK; grey JPEGs pass through (DeviceGray).
- **PDF/X-4** (`PdfStandard::X4`, F-09/EXP-21): implies CMYK; PDF 1.6 header; GTS_PDFX output intent with the ICC profile; `GTS_PDFXVersion` in Info and XMP (`pdfxid`); `Trapped /False`; XMP with dates, DocumentID/InstanceID, VersionID, RenditionClass; trailer `/ID`; link annotations dropped; pages with soft-masked images get a CMYK transparency group. Validated structurally in tests only — an external preflight is still to do.
- **Printer's marks** (`marks.rs`, EXP-22): crop, bleed, registration targets and a page-information line (file, page, date, shaped in a document font so it is embedded), all in the `/All` separation, outside the bleed box.
- **Tagged PDF** (`tags.rs`, EXP-27, basic): with `export_document` and `tagged`, a structure tree Document → H1–H6/P/L–LI–LBody/BlockQuote/Caption/Table/Figure(+Alt, Caption). Runs and images are matched to `PageLayout.blocks` by position; folios and running heads are pagination artifacts, rules and marks artifacts. Not yet: table cells, nested lists, PDF/UA identification.

## 8. App (`pm-app`)

- **Shell:** eframe 0.37 with the wgpu backend; native file dialogs via rfd.
- **Layout:** 44 px top bar (document name, tools, zoom menu, *Export PDF*), 208 px pages panel (spread thumbnails), 248 px inspector (page preset, W/H in mm/in/pt, orientation, facing pages, margins, columns, bleed, text size, live stats), canvas in the middle.
- **Canvas input:** scroll pans; Ctrl/⌘ + scroll or pinch zooms at the pointer; Space-drag, middle-drag or the Hand tool pans; Ctrl 0 fit, Ctrl 1 100%, Ctrl ± zoom; V/T/H tools; Ctrl O import, Ctrl E export.
- **Theme:** `theme.rs` — light and dark palettes, Inter 400/500, 5 px radii, hairline borders, accent #0D99FF.

## 9. Testing

`cargo test --workspace` covers units and parsing, preset table integrity, facing-page geometry and KDP gutter rules, shaping and kerning, Knuth–Plass behaviour (fit, hyphen use, overfull fallback, varying widths, speed), paragraph setting (justified lines fill the measure exactly, ragged lines never overflow, no text lost), autoflow (no lost words, text inside columns, headings never stranded, overset at page limit, cache reuse on resize), PDF structure and exact page boxes, and rasterisation. `cargo run -p pm-layout --release --example bench` times layout; `cargo run -p pm-render --release --example snapshot -- <dir>` writes PNGs and a PDF for visual checks.

## 10. Known limits of the spike

- Single story per document; no images, tables, footnotes yet.
- Paragraphs that continue into a frame of a different width keep their original breaks (all frames share one width today).
- Importer is a Markdown-ish stand-in (`Document::from_simple_markdown`); real DOCX/PDF import is Phase 1.
- Canvas text editing, selection and undo are not built yet.
- Only bundled Latin fonts (Source Serif 4, Inter).
