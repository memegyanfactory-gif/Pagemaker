# Roadmap and to-do list

> ## Status — updated 2026-11-30 (read this first)
>
> **Legend:** `[x] … ✅ DONE` = finished and tested · `[ ] … ◐ PARTIAL` = started; the note says exactly what is missing · `[ ]` with no note = not started.
>
> **Where we are:** Phase 0 done (except paperwork items). **Phase 1 is in progress — see the ✅/◐ marks below; the main remaining gaps are on-canvas caret editing, side-by-side text wrap, the typography UI, and real-world test documents.** A few Phase 2 items were done early (ODT/RTF/HTML import, endnotes, crop marks, running heads). Overall 270 items: 46 done, 64 partial.
>
> **What exists (all 100% Rust, on `main` at github.com/memegyanfactory-gif/Pagemaker):**
> - `pm-model` — schema v1, undoable command layer (`edit.rs`), templates, import types
> - `pm-text` — shaping, hyphenation, Knuth–Plass; per-run size/rise/colour/decoration
> - `pm-layout` — autoflow with lists, tables (header repeat), figures, footnotes, endnotes, code, page breaks, running heads, outline, hit areas
> - `pm-render` / `pm-pdf` — screen and PDF from one display list; images, links, bookmarks, crop marks
> - `pm-import` — DOCX, Markdown, text, ODT, RTF, HTML, images (36 tests)
> - `pm-ai` — Claude client, semantic pass, assistant with 19 tools, layout suggestions (35 tests)
> - `pm-file` — native `.pmd2` format, atomic save, autosave/recovery, hand-off package
> - `pm-pdfin` — pure-Rust PDF importer (19 tests); `pm-eval` — synthetic 62-document corpus, accuracy metrics (`docs/eval.md`), page-size matrix, fuzzing, perf budgets
> - Manual layout: text frames with threading, shapes, image frames, move/resize, jump-over text wrap (`pm-model/src/items.rs`)
> - `pm-app` — start screen, file menu, pages/outline panel, Design/Styles/AI inspector, selection, floating text editor, undo/redo, export dialog
> - Tests: **264 passing** (`cargo test --workspace`; clippy clean). PDF import accuracy in `docs/eval.md` (headings 1.000, tables 0.965, notes 0.994, lost words 3 of 71,549).
>
> **Manuscript autopilot in progress** (section MAN below, plan in `docs/ai-manuscript-plan.md`): offline part done (Typeset sheet, 10 house styles, rule-based detection, chapter openers, sections) and the AI part is wired: `pm-ai/src/manuscript.rs` labels inline meaning (foreign words, titles, terms, thoughts, emphasis) as character styles, suggests glosses reviewed in the Design tab (accepted = footnote), and researches a genre's conventions online with web search. Since then: block semantics, AI notes to the editor and name/number consistency, style suggestion, AI polish follow-up, re-typeset keeping decisions, and the review UI (report toggles, "Show me", canvas marks with popover, privacy summary) — MAN-11..53 done; evaluation corpus and metrics (MAN-60..62) done except a live run and a human-rated gloss sample (MAN-61).
>
> **Not finished / next steps, in order:**
> 1. ~~PDF import~~ — done and merged (pm-pdfin); end-to-end test exports the sample to PDF and re-imports it in the app.
> 2. ~~Click-test the new UI~~ — done with headless egui_kittest tests (`cargo test -p pm-app`; set `PM_UI_SHOTS=1` for screenshots in `target/ui-shots/`). They found and fixed: shortcuts dead after clicking a button, a missing-glyph button.
> 3. ~~Start-screen overlap~~ — fixed.
> 4. Then the remaining Phase 1 gaps listed as ◐ below (on-canvas caret editing, frames and handles, rulers, character-style UI, font subsetting/krilla, system fonts, test corpus TEST-01/02/06).
>
> **Environment notes:** Smart App Control was switched off by the owner on 2026-11-30 (it was blocking every freshly built program with os error 4551). Git author is set per-repo. Edits via shell heredocs break on quotes in this harness; write a script file instead.

_Written 2026-11-29. Built on [`research.md`](./research.md); section references like (R 4.7) point there._

**Working title:** "Page Maker" (name to be decided — see D10).
**One-line goal:** everything PageMaker did, done well, plus an AI that turns any PDF, Word or text file into a properly laid-out, fully editable publication at any page size.

## How this list is organised

- **Phases**: 0 Foundations → 1 MVP → 2 v1.0 → 3 Pro.
- Within each phase, tasks are grouped by area with stable IDs (`IMP-` import, `LAY-` layout engine, `PAGE-` page setup, `UI-` editor, `TYPO-` typography, `IMG-` images, `STY-` styles and masters, `EXP-` export and print, `AI-` assistant, `FILE-` file format, `TEST-` testing).
- Every item is a checkable task with a visible result.

| Phase | Outcome | Exit test |
|---|---|---|
| 0 Foundations | Risky decisions made and proven with spikes | A hard-coded story lays out into threaded frames on screen and in a PDF, with identical line breaks |
| 1 MVP | The killer flow works end to end for text-led documents | Drop a 50-page DOCX or born-digital PDF, pick 6 × 9 in, get a clean editable book; change to A5 and it re-flows; export a print-ready PDF |
| 2 v1.0 | A complete PageMaker replacement | A designer can build a newsletter, a brochure and a 300-page book without leaving the app; every PageMaker 7 feature in R Part 1 has an equivalent |
| 3 Pro | Meets InDesign-class expectations | PDF/X-4 passes a commercial preflight; IDML round-trips; long-document and accessibility features are complete |

---

## Recommended tech stack

| Layer | Recommendation | Why | Alternative |
|---|---|---|---|
| Core engine | **Rust**: document model, layout, text, PDF, file format | The best permissive building blocks are Rust (Parley, HarfRust, hypher, ICU4X, krilla, pdf-writer); fast enough for incremental layout; one core serves any shell (R 4.6, 4.8) | C++ with HarfBuzz/Skia/Qt |
| App shell | **eframe/egui on wgpu** — 100% Rust (owner requirement, 2026-11-29) | Native GPU UI, immediate-mode so the canvas and panels redraw only on input; one language end to end; runs on Windows, macOS, Linux | GPUI (Zed's framework) if egui's look or text editing proves limiting — the engine crates are UI-independent |
| UI chrome | **egui with a custom theme** (Inter, one accent, hairlines) | Clean, minimal, Figma-like; theme lives in one file | — |
| Page canvas | **Own renderer** (`pm-render`, tiny-skia, real glyph outlines) → page textures | Screen matches PDF glyph for glyph (verified by test against an independent PDF rasteriser) | Vello for GPU rendering at extreme zoom |
| Text | HarfRust/HarfBuzz shaping, ICU4X segmentation, `hypher` hyphenation, **in-house Knuth–Plass composer**, Parley as reference for editing | No maintained standalone Knuth–Plass crate exists (R 4.6) | Embed Typst's layout crates (no threaded frames, unstable API) |
| Layout | **In-house frame/thread engine** using Typst as a design reference | No existing engine combines flow re-layout with editable threaded frames (R 4.6, 4.7) | — |
| PDF read | **PDFium** (+ struct tree) | Permissive, robust (R 4.2) | pdf.js; MuPDF only with a commercial licence |
| DOCX read | **In-house OOXML reader** in Rust | Word import is the competitors' weak spot; needs full control of styles, numbering, footnotes (R 2.4, 4.3) | Docling's DOCX backend |
| DOC/RTF/ODT | **LibreOffice headless** as an optional downloaded component → DOCX | Only reliable normaliser; MPL licence (R 4.3) | Cloud conversion service |
| Scans / hard PDFs | **PaddleOCR-VL / PP-StructureV3** or **Docling** locally (optional download), cloud OCR as an alternative | Permissive, top-tier accuracy at about 1B parameters (R 4.2) | Mistral OCR / Azure Document Intelligence |
| Semantic pass | **Claude API** (latest models; a smaller, faster tier for bulk tagging, the strongest for hard pages and the assistant), ID-and-label structured output | Labelling by ID is cheap and cannot invent content (R 4.5) | Other providers behind the same interface; small local model for offline |
| PDF write | **krilla** for tagged/accessible PDF; **in-house PDF/X-4 layer** on pdf-writer | No permissive PDF/X writer exists (R 4.8) | License PDFlib |
| Colour | **LittleCMS 2** | Standard, MIT | qcms |
| File format | **Zip container**: JSON/CBOR document + assets + previews, versioned schema | Diffable, recoverable, cannot bloat like `.pmd` (R 1.12) | SQLite file |

Everything is Rust; the earlier Tauri/TypeScript plan is retired.

Avoid: MuPDF/PyMuPDF, iText, Ghostscript (AGPL); Poppler, Scribus code (GPL); Marker/Surya/Chandra weights (revenue-gated). Pandoc only as a separate process after legal review (R 4.10).

---

## Decisions needed from you

Each has a recommendation. Phase 0 can start on the recommendations; D1–D5 should be confirmed before Phase 1.

| # | Decision | Options | Recommendation |
|---|---|---|---|
| **D1** | Target platforms and order | Windows only / Windows + macOS / + Linux | Windows first, macOS in v1.0, Linux later |
| **D2** | App shell | ~~Tauri 2 / Electron~~ | **Decided: 100% Rust (eframe/egui)** |
| **D3** | Where AI runs | Cloud only / local only / hybrid | Hybrid: native parsing always local; cloud LLM for the semantic pass by default; optional local model pack for offline and private work |
| **D4** | Who pays for AI | Your API key (bring-your-own) / bundled credits / subscription | Bring-your-own key in MVP (no backend needed); add an account with credits later |
| **D5** | First audience | Self-publishing authors / small business and ex-Publisher users / pro designers | Authors and small business first (books, reports, newsletters). They value the import flow most and tolerate missing pro features |
| **D6** | Business model | Perpetual / subscription / free core + paid AI | Perpetual or free core with paid AI; the market resents forced subscriptions (R 2.4) |
| **D7** | Open or closed source | Closed / open core | Decide early: it changes which licences are acceptable |
| **D8** | Right-to-left, CJK and Indic scripts | MVP / v1.0 / Pro | Design for them from day one (shaping stack handles it); ship LTR Latin in MVP, Indic and RTL in v1.0, vertical CJK in Pro |
| **D9** | PANTONE libraries | License / skip / user-imported swatches | User-imported swatch files in v1.0; negotiate a licence for Pro |
| **D10** | Product name | — | "PageMaker" is an Adobe trademark; pick a distinct name before any public release |
| **D11** | Collaboration | None / review links / real-time co-editing | Review links in Pro; keep block IDs CRDT-friendly so co-editing stays possible |
| **D12** | Legacy imports | `.pmd` (PageMaker), `.pub` (Publisher), IDML, INDD | IDML import in v1.0; `.pub` via LibreOffice in v1.0 (timely: Publisher retired Oct 2026); `.pmd` and INDD in Pro if demand shows |

---

## Phase 0 — Foundations and spikes

Goal: prove the risky parts before building features.

- [ ] **F-01** Confirm D1–D5; record them in `docs/decisions.md`. — ◐ PARTIAL: D2 confirmed by owner; D1, D3–D5, D8, D9, D11, D12 adopted provisionally (docs/decisions.md); D6, D7, D10 still open
- [x] **F-02** Set up the repository: Rust workspace (`pm-model`, `pm-text`, `pm-layout`, `pm-render`, `pm-pdf`, `pm-app`), rustfmt, clippy `-D warnings`, CI on Windows. _(`import` crate arrives with Phase 1.)_
- [x] **F-03** Write `docs/architecture.md`: the three-layer document model (semantic, provenance, presentation), stable block IDs, command-based edits (R 4.4).
- [x] **F-04** Spike — text: shape a paragraph with HarfRust, hyphenate with `hypher`, break lines with a first Knuth–Plass implementation, draw it. Compare against TeX output for the same text and width.
- [x] **F-05** Spike — layout: flow one long story through threaded frames across pages generated from a master; change the page size and re-flow.
- [x] **F-06** Spike — rendering: draw the same display list on screen (`pm-render` in the egui app) and to PDF (`pm-pdf`, pdf-writer); verified by rendering the PDF with an independent rasteriser (hayro) and comparing (0.7% of inked blocks differ = anti-aliasing noise). _Still open: frame-rate measurement on a 200-page document; tiled rendering beyond ~24 Mpx per page._
- [x] **F-07** Spike — PDF read: extract text runs with font, size and position from 10 varied PDFs using PDFium; read the structure tree where present. — ✅ DONE: pure-Rust pm-pdfin (hayro-syntax/font/cmap); checked on 9 real PDFs on this machine (8 imported, 1 was not a PDF)
- [ ] **F-08** Spike — semantic pass: send block lists from F-07 to the LLM with a JSON schema; measure role accuracy, cost and time per page. — ◐ PARTIAL: pm-ai semantic pass built and mock-tested (35 tests); accuracy/cost/time not yet measured on real documents
- [ ] **F-09** Spike — PDF/X-4: write a CMYK page with an output intent, TrimBox and BleedBox using pdf-writer; validate in Acrobat Preflight. — ◐ PARTIAL: PDF/X-4 written (output intent, GTS_PDFXVersion, XMP, Trapped, ID, boxes); not yet validated in Acrobat/callas preflight
- [ ] **F-10** Collect the evaluation corpus (see TEST-01) — at least 60 documents with permission to use. — ◐ PARTIAL: synthetic corpus only (pm-eval); real documents with permission still to collect
- [x] **F-11** Licence audit of every planned dependency; record in `docs/licenses.md` (R 4.10). — ✅ DONE: docs/licenses.md — all 424 crates permissive
- [ ] **F-12** Verify the **[bk]** PageMaker facts in R Part 1 against the PageMaker 7.0 User Guide and update `research.md`.
- [x] **F-13** Decide go/no-go on the in-house engine from spikes F-04 to F-06; if no-go, evaluate embedding Typst crates. — ✅ DONE: Go: the in-house engine is adopted (pm-text, pm-layout); Typst crates not needed

---

## Phase 1 — MVP: the killer flow

Scope: single-story, text-led documents (books, reports, articles, simple newsletters) with images, simple tables, lists, footnotes. Import → understand → lay out at a chosen size → edit → export PDF.

### Import and AI understanding

- [x] **IMP-01** Define the canonical document schema v1: blocks (heading 1–6, paragraph, list item with level and marker type, table, figure, caption, footnote, block quote, code, page break), inlines (bold, italic, underline, super/subscript, link, note reference, inline image), provenance fields. — ✅ DONE: pm-model/src/doc.rs: headings 1–6, lists, code, tables, figures, foot/endnotes, links, assets, provenance, serde
- [x] **IMP-02** Drag-and-drop and File > Import for `.docx`, `.pdf`, `.txt`, `.md`; detect type by content, not extension. — ✅ DONE: content sniffing, drag-and-drop, Open/Import; PDFs go through pm-pdfin
- [x] **IMP-03** DOCX reader: paragraphs and runs with resolved style inheritance. — ✅ DONE: pm-import DOCX reader
- [x] **IMP-04** DOCX reader: heading detection from style outline level; keep original style names as hints. — ✅ DONE: pm-import
- [x] **IMP-05** DOCX reader: numbering definitions → real list items with levels (not typed numbers). — ✅ DONE: pm-import
- [x] **IMP-06** DOCX reader: footnotes and endnotes linked to their reference marks. — ✅ DONE: pm-import
- [x] **IMP-07** DOCX reader: tables (rows, cells, spans, header rows). — ✅ DONE: pm-import
- [x] **IMP-08** DOCX reader: inline and floating images extracted at original resolution, with alt text and captions. — ✅ DONE: pm-import
- [x] **IMP-09** DOCX reader: drop headers, footers and page-number fields into "page furniture", not body text. — ✅ DONE: pm-import (→ doc.furniture)
- [x] **IMP-10** DOCX reader: hand-formatted documents — detect fake headings (bold/large one-line paragraphs), typed list markers, tab-and-space alignment; flag for the semantic pass. — ✅ DONE: pm-import, DOCX only (not yet for ODT/RTF/HTML)
- [x] **IMP-11** Markdown reader (headings, lists, tables, images, footnotes, code). — ✅ DONE: pm-import (pulldown-cmark)
- [x] **IMP-12** Plain-text reader: paragraph detection from blank lines and wrapped lines; encoding detection. — ✅ DONE: pm-import (BOM/UTF-8/UTF-16/1252)
- [x] **IMP-13** PDF reader: text runs with font, size, weight, colour and bounding boxes via PDFium. — ✅ DONE: pm-pdfin interp.rs: font, effective size, weight/italic, colour, boxes; also rules (thin rects, stroked lines)
- [x] **IMP-14** PDF reader: group runs into lines and blocks; detect columns; first-pass reading order. — ✅ DONE: lines (mean-baseline clustering, note marks re-attached), blocks, columns (per page, or borrowed from the document when a page is inconclusive), banded reading order
- [x] **IMP-15** PDF reader: use the tagged structure tree when present; validate against geometry. — ✅ DONE: structure tree H1–H6/P/L/LI/Caption/Code/Table/Figure/Note, used when ≥90% tagged
- [x] **IMP-16** PDF reader: extract images and vector figures (figures as cropped page regions when vector). — ✅ DONE: JPEG passthrough, other images → PNG, figures in reading order; vector figures skipped with warning
- [x] **IMP-17** PDF rules: detect running headers, footers and page numbers across pages; remove from body. — ✅ DONE: repeating top/bottom bands (alternating left/right heads counted per side), bare numbers, artifacts, capital running heads echoing headings
- [x] **IMP-18** PDF rules: join lines into paragraphs; de-hyphenate with a dictionary; join paragraphs split across pages and columns. — ✅ DONE: line joining, dictionary-checked de-hyphenation, cross-page/column joins
- [x] **IMP-19** PDF rules: cluster font sizes and weights into heading levels; detect list markers and indentation levels. — ✅ DONE: size-ranked heading levels, bold and italic body-size headings, list markers with levels, captions, code, footnotes (stacked notes split) linked by number
- [x] **IMP-20** PDF: detect scanned/image-only pages and tell the user OCR is needed (OCR itself is v1.0). — ✅ DONE: image-only pages reported; app shows "OCR needed"
- [x] **IMP-21** Semantic pass: compact page description builder (block ID, text preview, box, font features, optional thumbnail). — ✅ DONE: pm-ai::describe
- [ ] **IMP-22** Semantic pass: LLM call with JSON-schema output — role per block, reading-order fixes, caption↔figure links, footnote mark↔body links, join flags. — ◐ PARTIAL: pm-ai: roles, reading order, joins, captions, furniture done; footnote mark↔body links not in the schema yet
- [x] **IMP-23** Semantic pass: validator — every ID returned exists, none dropped, text never altered; retry or fall back to rules on failure. — ✅ DONE: pm-ai::semantic::validate + retry/escalate/rules fallback
- [x] **IMP-24** Semantic pass: batching, caching by content hash, progress and cancel; cost estimate shown before running on large files. — ✅ DONE: pm-ai: batching, SHA-256 cache, progress/cancel; cost estimate shown in the "ask before sending" dialog
- [ ] **IMP-25** Import review panel: side-by-side original page and detected structure; click a block to change its role; low-confidence items highlighted. — ◐ PARTIAL: amber markers on canvas, "Review import" box with Next / All look right, role dropdown; missing: side-by-side original page view
- [x] **IMP-26** Rules-only mode when no AI is configured, with a clear note on reduced accuracy. — ✅ DONE: pm-ai::rules_only; note shown in the review box when no key
- [x] **IMP-27** Privacy notice and setting: what leaves the machine, per import. — ✅ DONE: "Ask before sending" setting shows pm-ai::privacy_summary + cost
- [x] **IMP-28** Import report: counts of headings, lists, tables, figures, notes; warnings (missing fonts, low-resolution images, unsupported content). — ✅ DONE: ImportReport counts/warnings/flags; summary in status line, warnings in review box

### Layout engine

- [x] **LAY-01** Paragraph composer: Knuth–Plass with hyphenation, justified and ragged modes; fallback to greedy for very long paragraphs. — ✅ DONE: pm-text Knuth–Plass + hyphenation, justified and ragged
- [x] **LAY-02** Line metrics: leading, first-baseline rules, space before/after with collapse at frame top. — ✅ DONE: pm-layout
- [x] **LAY-03** Text frames with columns, gutter and inset; threading between frames. — ✅ DONE: master columns plus free text frames with columns, gutter and inset, threaded per story (pm-layout place_items)
- [x] **LAY-04** Autoflow: generate pages and frames from the master until the story ends; remove empty trailing pages. — ✅ DONE: pm-layout autoflow
- [x] **LAY-05** Page breaking: widow and orphan control, keep-with-next for headings, keep-lines-together, break-before. — ✅ DONE: widows/orphans, keep-with-next, keep-together, break-before (page)
- [x] **LAY-06** Lists: hanging indents, live numbering, nesting. — ✅ DONE: hanging markers, 1./a./i. per level, restart, bullet/number switch
- [ ] **LAY-07** Footnotes at the bottom of the frame/page with a separator rule; split to the next page when too long. — ◐ PARTIAL: footnotes at the column foot with separator; a footnote too long for one page does not split yet
- [ ] **LAY-08** Anchored figures: inline, and block-level "top/bottom of column near reference" placement with captions kept attached. — ◐ PARTIAL: block figures with captions, scaled to column; no inline images, no top/bottom float placement
- [ ] **LAY-09** Simple tables: column widths (auto and fixed), cell padding, borders, header-row repeat when breaking across pages. — ◐ PARTIAL: auto/fixed widths, padding, booktabs rules, header-row repeat; rowspan content not drawn across rows
- [ ] **LAY-10** Incremental layout: cache shaped runs and line breaks; re-paginate from the first changed page; run off the UI thread. — ◐ PARTIAL: composed-paragraph cache; layout still on UI thread (fast: ~5 ms) and always from page 1
- [ ] **LAY-11** Re-layout on page-size, margin or column change, keeping overrides (pinned / anchored / auto) (R 4.7). — ◐ PARTIAL: page items are pinned and scale proportionally with the page size; story text re-flows; no anchored-to-paragraph items or review flags yet
- [x] **LAY-12** Overset detection and reporting per story. — ✅ DONE: overset count for the main story and per extra story (`story_overset`), red marker on the frame
- [x] **LAY-13** Layout presets by document type and size (e.g. novel at 5 × 8, report at A4 two-column): margins, columns, base font size and leading chosen from page size. — ✅ DONE: pm-model/src/templates.rs (size from measure) + pm-ai::suggest_layout_rules

### Page sizes and setup

- [x] **PAGE-01** Preset data file from R Part 3 with name, group, exact dimensions in the defining unit, native orientation, region. — ✅ DONE: pm-model/data/page-presets.tsv
- [ ] **PAGE-02** MVP preset groups: ISO A0–A10 (+2A0, 4A0), ISO B0–B10, US (Letter, Legal, Tabloid, Ledger, Executive, Statement), book trims (all KDP sizes), square (4 × 4, 5 × 5, 6 × 6, 8 × 8, 8.5 × 8.5, 12 × 12 in; 148, 210 mm), small portrait (4 × 5, 4 × 6, 5 × 7, 8 × 10 in). — ◐ PARTIAL: preset table exists; coverage of every listed group not re-verified
- [ ] **PAGE-03** New Document dialog: searchable presets with thumbnails to scale, recent and favourite sizes, custom width × height. — ◐ PARTIAL: grouped preset dropdown + quick size chips; no searchable dialog with to-scale thumbnails, recents or favourites
- [ ] **PAGE-04** Units: mm, cm, in, pt, pica, px; type any unit in any field (`6in`, `148mm`, `36p0`); exact conversion, no rounding to whole points. — ◐ PARTIAL: mm/in/pt switch in UI; parse_length supports cm/pica/px/"6in" but fields do not accept typed units yet
- [ ] **PAGE-05** Orientation toggle (disabled for squares); facing pages on/off; binding side. — ◐ PARTIAL: orientation and facing pages; binding side not in UI
- [ ] **PAGE-06** Margins: top, bottom, inside/outside (or left/right), link toggle; mirrored on facing pages. — ◐ PARTIAL: four margins, inside/outside mirrored; no link toggle
- [x] **PAGE-07** Columns and gutter in document setup. — ✅ DONE: Columns section
- [ ] **PAGE-08** Bleed (default 3 mm metric / 0.125 in imperial) and slug (default 0), per side. — ◐ PARTIAL: uniform bleed in UI; per-side bleed and slug only in the model
- [ ] **PAGE-09** Custom size limits and validation (minimum 10 mm, maximum 5080 mm / 200 in); save custom presets. — ◐ PARTIAL: limits enforced in the model; custom presets cannot be saved
- [ ] **PAGE-10** Change Document Setup at any time → triggers LAY-11 with a before/after preview. — ◐ PARTIAL: change any time, undoable, live re-layout; no before/after preview
- [x] **PAGE-11** "Try another size" switcher in the toolbar for one-click re-layout comparisons. — ✅ DONE: size chips in the Design tab (A4, A5, Letter, 6×9, 5×8, A6) re-fit the template

### Editor UI

- [ ] **UI-01** Application frame: menu bar, toolbox, context control bar, dockable panels, status bar. — ◐ PARTIAL: top bar, file menu (logo), tools, undo/redo, pages/outline panel, inspector tabs, status line; no dockable panels
- [x] **UI-02** Canvas with pasteboard, page shadows, spreads; smooth zoom (5%–6400%) and pan; fit page / fit spread / actual size. — ✅ DONE: pasteboard, shadows, spreads, zoom 5–6400%, pan, fit
- [ ] **UI-03** Pages panel with thumbnails; add, delete, reorder, go to page. — ◐ PARTIAL: thumbnails + go to page + outline tab; add/delete/reorder pages not applicable while layout is autoflow-only
- [ ] **UI-04** Tools: Pointer, Text, Rectangle frame, Image frame, Line, Rectangle, Ellipse, Hand, Zoom. — ◐ PARTIAL: Select, Text, Text frame (F), Rectangle (R), Ellipse (E), Line (L), Hand; no Zoom tool or image-frame tool (images are placed via File › Place image)
- [x] **UI-05** Select, move, resize, rotate with handles; multi-select; nudge with arrow keys; numeric X/Y/W/H with a 9-point reference proxy. — ✅ DONE: click to select items, drag to move, 8 handles to resize, arrow nudge (Shift = 10 pt), X/Y/W/H fields with a 9-point reference proxy, snapping to ruler guides; rotation not yet
- [ ] **UI-06** Text editing on canvas: caret, selection, IME, clipboard (plain and styled), drag selection, double/triple click. — ◐ PARTIAL: on-page caret and selection drawn on the canvas (caret map from laid-out glyphs: hyphens, small caps, drop caps handled); click places the caret, double-click selects a word, drag selects, Shift-click extends; Up/Down/Home/End follow the lines on the page; typing, IME and clipboard through a hidden field kept at the caret; formatting bar floats above the block. Not yet: triple-click, selection across paragraphs, rich clipboard
- [x] **UI-07** Thread indicators on frames: start, continues-from, continues-to, overset (red), end — PageMaker's windowshade idea on frames (R 1.4). — ✅ DONE: top/bottom markers on manual text frames: "+" continues, red "+" overset, empty = end of story
- [ ] **UI-08** Loaded-text cursor: click overset marker then click or drag to create the next threaded frame; Shift for semi-auto, Alt for autoflow. — ◐ PARTIAL: click the red overset marker → loaded cursor → click or drag on a page to place a threaded frame; no Shift semi-auto / Alt autoflow variants
- [ ] **UI-09** Rulers, movable zero point, margin and column guides, draggable ruler guides, snap to guides. — ◐ PARTIAL: margin, column and bleed guides; no rulers or draggable guides
- [ ] **UI-10** **Unlimited undo/redo** with a history panel; every edit is a command. — ◐ PARTIAL: unlimited undo/redo via pm-model::edit::History (grouped drags); history panel UI not built
- [ ] **UI-11** Keyboard shortcuts with a PageMaker/InDesign-familiar default set. — ◐ PARTIAL: Ctrl N/O/S/Shift S/E/P/Z/Y/0/1/±, V/T/H, Enter, Esc, Delete, arrows
- [ ] **UI-12** View modes: normal, preview (no guides, clipped to trim), show bleed. — ◐ PARTIAL: guides on/off; no preview-clipped-to-trim mode
- [x] **UI-13** Light and dark themes; high-DPI rendering. — ✅ DONE: light/dark, high-DPI
- [x] **UI-14** First-run flow: "Drop a file to begin" with sample documents. — ✅ DONE: start screen with drop zone, sample, recents, crash recovery

### Typography

- [ ] **TYPO-01** Font discovery from the system; embedded default open-licence font set; missing-font dialog with substitution. — ◐ PARTIAL: bundled Source Serif 4, Inter, JetBrains Mono (OFL), also registered by name; system discovery via fontdb (`FontBook::system_families`, `load_family`, TTC faces extracted); `family_name` on paragraph/char styles with generic fallback and `LayoutCache::missing_fonts()`. Missing: font picker + missing-font dialog in the app; PDF embedding of CFF (.otf) faces (`Font::is_cff`)
- [ ] **TYPO-02** Character formatting: family, style, size, leading, colour, tracking, kerning (metrics), baseline shift, caps/small caps, super/subscript, underline, strikethrough. — ◐ PARTIAL: bold/italic/underline/strike/super/sub/small caps/colour, paragraph + char-style tracking (in glyph advances, so breaking/screen/PDF agree) and char-style baseline shift in model and layout; no per-run UI, no tracking/baseline-shift controls
- [ ] **TYPO-03** Paragraph formatting: alignment, indents, space before/after, keep options, hyphenation on/off, language. — ◐ PARTIAL: alignment, indents, spacing, keep options, hyphenation in the Styles tab; `ParagraphStyle.language` in the model (no UI yet)
- [ ] **TYPO-04** Hyphenation dictionaries for the launch languages (set by D8); per-paragraph language. — ◐ PARTIAL: 22 languages via hypher (en de fr es it pt nl sv da nb fi pl cs sk sl hr hu ru uk tr el ca), `ParagraphStyle.language` → document language → English; missing: language dropdown in the app (`pm_text::lang::HYPHENATION_LANGUAGES`)
- [ ] **TYPO-05** Smart punctuation on import and while typing (quotes, dashes, ellipsis, non-breaking spaces before units). — ◐ PARTIAL: `pm_text::smart_punctuation(text, lang)` (language-aware quotes, apostrophes/decades, primes, dashes, ellipsis, NBSP before units, French spacing); the composer never breaks at no-break spaces; missing: app hooks (import option, while typing)
- [ ] **TYPO-06** Tabs with alignment and leaders. — ◐ PARTIAL: `ParagraphStyle.tabs` (left/centre/right/decimal, dot/dash/underline leaders, default every 0.5 in) in the composer; ragged lines re-measure tabs per line, justified lines treat them as fixed boxes; missing: tab ruler/editor UI
- [ ] **TYPO-07** Unicode throughout; OpenType ligatures and kerning on by default. — ◐ PARTIAL: kerning, liga, calt via rustybuzz (kept over HarfRust: not drop-in); real small caps (`smcp`) when the font has them, else fake; old-style figures (`onum`) on paragraph/char styles; bundled fonts are Latin subsets (no smcp/onum)

### Images

- [x] **IMG-01** Place images (PNG, JPEG, TIFF, WebP, SVG, PDF page) into frames; drag from the file system. — ✅ DONE: Place image (free frame on the current page), Insert image into text (figure), drag-and-drop; PNG, JPEG, GIF, WebP, TIFF, BMP
- [ ] **IMG-02** Linked by default with an option to embed; relative paths; missing/modified detection. — ◐ PARTIAL: embedded only; no linking
- [x] **IMG-03** Fit modes: fill, fit, centre; crop by moving the image inside its frame. — ✅ DONE: image frames: Fit / Fill / Actual size, zoom %, crop offset; clipped on screen (PDF clip in progress)
- [x] **IMG-04** Effective-resolution readout and low-resolution warning. — ✅ DONE: effective ppi in the inspector, amber under 200 ppi
- [ ] **IMG-05** Display through colour management (sRGB default); ICC profiles honoured.

### Styles and masters

- [ ] **STY-01** Paragraph styles with based-on and next-style; **character styles** (the feature PageMaker never had). — ◐ PARTIAL: named paragraph styles (new/rename/delete/apply); character styles in model + layout but no UI; based-on/next not used
- [ ] **STY-02** Styles panel: apply, edit, duplicate, delete-and-replace; override indicator and clear overrides. — ◐ PARTIAL: Styles tab edits every role style live; no override indicator / clear overrides
- [x] **STY-03** Role-to-style mapping: imported roles (Heading 1, Body, Caption, Footnote…) map to styles of the chosen template. — ✅ DONE: roles map to the template style sheet
- [ ] **STY-04** One master page (left/right) with margins, columns, running header/footer and page-number marker. — ◐ PARTIAL: one automatic master: margins, columns, folio, running heads; not user-editable
- [x] **STY-05** Three or four built-in design templates (novel, report, newsletter, academic paper) = master + style set + layout preset. — ✅ DONE: Book, Report, Newsletter, Academic

### Export and print

- [ ] **EXP-01** PDF export via krilla: embedded subset fonts, images at chosen quality, page range. — ◐ PARTIAL: subset fonts via `subsetter` (−80% file size), CFF as FontFile3, images, page range; image downsampling/quality setting not yet; still pdf-writer, not krilla
- [x] **EXP-02** Correct MediaBox, TrimBox, BleedBox; optional crop marks and bleed. — ✅ DONE: MediaBox/TrimBox/BleedBox + crop marks option
- [x] **EXP-03** Bookmarks from headings; live hyperlinks. — ✅ DONE: bookmarks from headings, live links
- [ ] **EXP-04** Print dialog using the operating system printer, with scale-to-fit and page range. — ◐ PARTIAL: Print exports a PDF and opens the system viewer
- [x] **EXP-05** Export preset: "Screen", "Home/office print", "Print shop (RGB→CMYK with profile)". — ✅ DONE: Screen / Home print / Print shop (PDF/X-4, CMYK, bleed, printer's marks)

### AI assistant (MVP scope)

- [x] **AI-01** Tool layer: every editor command is callable as a typed tool (the same commands the UI and undo use). — ✅ DONE: pm-ai: 19 tools mapping to pm-model::edit::Command
- [x] **AI-02** Assistant panel: chat that can read document structure and call tools; every action is one undo step and shown as a reviewable change. — ✅ DONE: AI tab: chat, proposed-changes review, Apply = one undo step (not yet tried against the live API)
- [x] **AI-03** "Fix this" actions: resolve overset, tidy widows/orphans, fix a heading level, re-run role detection on a selection. — ✅ DONE: Fix overset, Tidy widows, Check selected block
- [ ] **AI-04** Layout suggestions on import: propose template, base size and margins for the chosen page size, with a reason. — ◐ PARTIAL: rules version wired ("Suggest a layout", and on import); AI version exists in pm-ai but is not wired
- [x] **AI-05** Settings: provider, API key (stored in the OS credential store), model tier, monthly spend cap, "ask before sending". — ✅ DONE: API key in OS credential store, models, monthly cap, ask-before-sending

### File format and saving

- [x] **FILE-01** Native format v1: zip container with document JSON, assets folder, thumbnail, manifest with schema version. — ✅ DONE: pm-file: .pmd2 zip (manifest, document.json, assets, source, thumbnail)
- [x] **FILE-02** Atomic save (write-then-rename), autosave, crash recovery on next launch. — ✅ DONE: atomic save, 30 s autosave, recovery on the start screen, save prompt on close
- [x] **FILE-03** Keep the import source and the provenance layer inside the file, so re-import and "show original" work later. — ✅ DONE: source file + provenance kept
- [x] **FILE-04** Schema migration framework with tests from v1 onward. — ✅ DONE: migration framework (no steps yet, schema 1)
- [x] **FILE-05** Package for hand-off: copy document, linked images and fonts into a folder. — ✅ DONE: Package for print shop: document, Links folder, source, fonts list, print PDF

### Testing

- [ ] **TEST-01** Evaluation corpus with ground-truth structure: 20 DOCX (clean and hand-formatted), 30 born-digital PDFs (single and multi-column, with footnotes, tables, figures), 10 Markdown/text. — ◐ PARTIAL: pm-eval generates 62 ground-truth documents (styled and hand-formatted DOCX, Markdown, text, 30 PDFs); real-world documents with permission still needed (F-10)
- [x] **TEST-02** Import metrics tracked in CI: heading F1, list-item F1, reading-order errors, footnote-link accuracy, header/footer removal rate, text loss (must be zero). — ✅ DONE: pm-eval metrics with raised PDF floors after the importer fixes; the 11 former known bugs are now regression tests
- [ ] **TEST-03** Layout golden tests: fixed documents → page images compared within a pixel tolerance. — ◐ PARTIAL: headless UI tests (crates/pm-app/src/ui_tests.rs, egui_kittest) render screenshots to target/ui-shots with PM_UI_SHOTS=1; no pixel-diff golden comparison yet
- [ ] **TEST-04** Composer unit tests against known Knuth–Plass results. — ◐ PARTIAL: composer unit tests in pm-text
- [x] **TEST-05** Screen-vs-PDF consistency test: rasterise both and compare. — ✅ DONE: pm-pdf test renders our PDF with hayro and compares
- [x] **TEST-06** Page-size matrix: every corpus document × 8 sizes (A3, A4, A5, Letter, 6 × 9, 5 × 8, 4 × 5, 4 × 4) must lay out with no overset, no overlap, no lost content. — ✅ DONE: pm-eval page-size matrix: 62 documents × 8 sizes, no overset/overlap/out-of-trim/lost letters
- [ ] **TEST-07** Performance budgets in CI: keystroke under 16 ms, 100-page re-flow under 200 ms, 300-page open under 3 s. — ◐ PARTIAL: release-only perf tests (107-page reflow 22 ms, 319-page layout 78 ms); keystroke latency not measured
- [ ] **TEST-08** File round-trip and migration tests; fuzzing of the importers against malformed files. — ◐ PARTIAL: file round-trip, migration framework, mutation fuzzing of all importers (100k files, no panics); no cargo-fuzz
- [ ] **TEST-09** Usability test with five target users performing the killer flow unaided.

---

## Manuscript autopilot (MAN)

_Owner request 2026-11-30 — upload a manuscript; the AI understands and categorises everything, explains words at the foot of the page, applies conventions such as italics, can research how manuscripts like it are typeset online, then lays it out automatically. Full plan: [`ai-manuscript-plan.md`](./ai-manuscript-plan.md). This is the next big piece of work after the current Phase 1 gaps._

**Foundations**
- [x] **MAN-01** `StylePack` type in pm-model (serde, versioned) and `apply_style_pack(doc, pack) -> Command`. — ✅ DONE: pm-model/src/stylepack.rs: `StylePack` (serde) + `apply(doc, pack) -> Command`
- [x] **MAN-02** Sections: front matter / body / back matter, with page-number restart and roman numerals (PAGE-23 folded in). — ✅ DONE: `Document.sections` (front/body/back, Arabic/Roman/None, restart); folios follow sections; blank pages carry no folio
- [x] **MAN-03** Character styles for inline kinds (Foreign, Title, Term, Thought, Emphasis, Abbreviation), created by packs; layout already supports character styles. — ✅ DONE: packs create character styles Foreign, Title, Term, Thought, Emphasis, Lead-in
- [x] **MAN-04** Chapter openers: start on recto, sink, drop cap (LAY-28), small caps first line; scene-break ornament block. — ✅ DONE: chapter styles: new page, start on recto (blank verso inserted), sink, drop cap (2+ lines), small-caps lead-in; `Role::SceneBreak` drawn as the pack ornament

**Understanding**
- [x] **MAN-10** `pm-ai::manuscript` pass: chapter batching, running manuscript profile, ID and offset labelling with JSON-schema output. — ✅ DONE: pm-ai/src/manuscript.rs: batches split at chapters (~12k chars), block ids + exact-substring labelling with JSON-schema output, fast model, cached system prompt, progress/cancel, a failed batch is skipped not fatal; cost estimate shown in the Typeset sheet. No running profile across batches yet
- [x] **MAN-11** Book structure detection (parts, chapters, epigraphs, scene breaks, front and back matter). — ✅ DONE: rules find parts and chapters (words, digits, roman, bare "7"/"VII" lines when there are several), chapter titles on the line under a bare number ("Chapter subtitle" style), numbered sections ("1 Introduction", "2.1 …") as headings, epigraphs after the title or a chapter/part heading (quote + "— attribution"), prologue/prelude/interlude/coda/epilogue, scene breaks, and more front/back matter (Abstract, Also by, Author's note, Discussion questions, Chronology…); layout and lead-ins skip a subtitle or epigraph so the first paragraph still gets the drop cap; the text importer no longer reads an "— attribution" line as a bullet
- [x] **MAN-12** Block semantics (dialogue, letters, verse, recipes, sidebars, lists, quotes). — ✅ DONE: packs create paragraph styles Epigraph, Verse, Letter, Dedication, Sidebar, Dialogue (set exactly like the body), Ingredients, Method, Chapter subtitle; rules style dialogue paragraphs (quotes, «», dialogue dashes), recipes (Ingredients/Method heads or 3+ quantity lines) and dedication/epigraph text; the AI pass labels the same kinds (validated, only body-like paragraphs); lists and quotes keep their imported roles
- [x] **MAN-13** Inline semantics as offset ranges mapped to character styles; validator: offsets in range, no overlaps conflicting, text unchanged. — ✅ DONE: spans become character styles (Foreign/Title/Term/Thought/Emphasis) in one undo step; validator: block in batch, substring present, no overlaps, whole-paragraph spans rejected, text never changed; existing styles/links/notes/lead-ins are left alone
- [x] **MAN-14** Gloss suggestions: term, offset, a draft definition, and placement (footnote, endnote or glossary); never inserted without acceptance. — ✅ DONE: gloss suggestions kept in the document (`ManuscriptState`), reviewed in the report or the canvas popover: Add as footnote / endnote / Add to glossary, or All as …; an accepted gloss can be moved between placements or removed in one undo step; the generated glossary is back matter (opens a back section) and is rebuilt from accepted glosses
- [x] **MAN-15** Editorial markers and comments detection; kept out of print. — ✅ DONE: rules hide [TK], [TBD], [insert …], NOTE TO EDITOR, {{…}} paragraphs; the AI pass also lists notes to the editor (validated: block in batch, text present): a whole-paragraph note is hidden (a suggestion that can be turned back on), a note inside a paragraph is listed in the report for the author to remove (words never changed)
- [x] **MAN-16** Consistency suggestions (AI-24 subset). — ✅ DONE: rules (hyphenation, British/American spelling, mid-sentence capitals) plus an AI pass for names and numbers (pm-ai/src/editorial.rs): only a list of candidate names and number expressions with counts is sent, every form the model groups must be a listed candidate; groups appear as "Written more than one way" suggestions with "Use X" (exact whole-word replace, one undo step) / Ignore, and as marks on the page
- [x] **MAN-17** Rules-only fallback: scene breaks, `CHAPTER n` patterns, `*word*` emphasis and common markers without AI. — ✅ DONE: pm-import/src/manuscript.rs: scene breaks, Chapter/Part lines (words, digits, roman), title line, front/back matter, editorial markers, sections

**Style**
- [x] **MAN-20** Ten built-in style packs (listed above), with tests that each lays out the sample manuscripts cleanly at its trim sizes. — ✅ DONE: 10 built-in packs: Trade fiction, Literary fiction, Memoir, Non-fiction, Academic, Report, Poetry, Children's, Cookbook, Newsletter
- [x] **MAN-21** "Research online": web-search-backed pack builder (Claude web search tool) returning rules plus citations; injection-safe prompt; cost cap. — ✅ DONE: research_style_pack: Opus 5.5 with web_search_20260209 (max 5 searches), pause_turn handled, JSON answer validated value by value onto a base pack, cited URLs kept in pack.sources and shown in the report; topic and web pages treated as data. Typeset sheet option "research how this kind of book is set"
- [x] **MAN-22** Pack editor UI: every rule with its source; save and load packs (`.pmstyle`). — ✅ DONE: Typeset sheet "Edit style…": every rule (chapters, sink, drop cap, lead-in, ornament, body, front matter, how foreign words/titles/terms/thoughts are set) plus the research sources; "Save to my styles" (data folder styles/*.pmstyle, listed after the built-ins), Export…, Load style…; `.pmstyle` is versioned JSON, values clamped on load
- [x] **MAN-23** Genre and trim auto-suggestion from the manuscript profile (extends AI-04). — ✅ DONE: rules pick the default pack; "AI: suggest a style" in the Typeset sheet sends the profile (counts only) and the first 2,500 characters, the answer is validated against the pack and trim lists and fills the sheet with a one-line reason
- [x] **MAN-24** Notes policy: footnotes, chapter endnotes, book endnotes or glossary, switchable after the fact. — ✅ DONE: glosses go to footnotes (one by one or all) or a back-of-book glossary; the Design tab switches all notes between footnotes and endnotes at any time (`Command::SetNoteKinds`, one undo step)

**Apply and layout**
- [x] **MAN-30** One "Typeset" command chaining all stages, with progress, cancel and a per-stage cost and time readout. — ✅ DONE: "Typeset" runs detection + smart quotes + pack as one undo step
- [x] **MAN-31** Glossary block generation (back matter) from accepted glosses. — ✅ DONE: `glossary_command`: sorted "Glossary" at the back from gloss suggestions (term in bold, hanging indent), regenerated not duplicated; "All to a glossary" in the gloss review
- [x] **MAN-32** Table of contents generation from chapters (EXP-30 folded in). — ✅ DONE: `Document.toc` + `contents_command`: reuses the manuscript's own "Contents" heading (hiding the typed list) or inserts one before the first chapter; layout lists the chapters with right-aligned page numbers and dot leaders, laid out twice so numbers are live (roman/arabic labels). Typeset sheet option (on for 3+ chapters) and "Add table of contents" button
- [x] **MAN-33** Polish loop (deterministic fixes first, then the assistant with layout facts), with a round cap. — ✅ DONE: deterministic polish (up to 4 rounds) runs in Typeset; then, with AI on, chapters that still end with 1–2 lines alone are sent as facts (title, lines alone, last paragraphs' ids, line counts, first six words) and the model picks paragraphs to set a line tighter or looser ("Body tight"/"Body loose" styles); applied only if fewer runts remain, at most 2 AI rounds, never changes words
- [x] **MAN-34** Re-typeset after edits: changing the pack or trim re-applies everything in one step, keeping accepted suggestions. — ✅ DONE: the report's Re-typeset row (house style + trim) re-runs strip → detection (leaving what the user turned off) → smart quotes → pack → contents → suggestions → polish as one undo step; accepted styles, glosses and consistency fixes are kept, turned-off ones stay off; warns when the page size was changed by hand
- [x] **MAN-35** Keep the original manuscript inside the file (already done: FILE-03) for "show original". — ✅ DONE: already covered by FILE-03 (source kept in the file)

**Review UI**
- [x] **MAN-50** "Typeset this manuscript" sheet with the five options and AI-chosen defaults. — ✅ DONE: Typeset sheet: 10 packs with summaries, trim override, smart quotes; opens automatically after importing a manuscript, or from Design › "Typeset as a book…"
- [x] **MAN-51** Manuscript report panel: grouped findings, toggles, "Show me", accept all / one by one. — ✅ DONE: report groups (Dialogue, Foreign, Glosses, Written more than one way, Notes to the editor…) with counts, a group on/off checkbox, per-item checkboxes or review buttons, "Show me" (scrolls to the block, selects it, highlights its mark), Accept all / Skip all; every decision is one undo step and stored in the file
- [x] **MAN-52** Suggestion marks on the canvas (gloss, italic, consistency), with an accept/reject popover. — ✅ DONE: pending glosses (accent), consistency variants (warning colour) and AI inline styles (violet) are underlined on the page; clicking a mark opens a popover with the same choices as the report; "Marks on the page" switch; marks cached per layout generation
- [x] **MAN-53** Privacy and cost preview before sending; works with the existing monthly cap. — ✅ DONE: the Typeset sheet lists what each chosen AI pass sends (destination, full text vs. names list vs. counts + opening, what is never sent) with a cost estimate; with "Ask before sending" on, passes started from the report wait behind a "Before sending to the AI" window; the monthly cap still applies

**Quality**
- [x] **MAN-60** Manuscript corpus in pm-eval: generated novels, memoirs and academic chapters with ground-truth front matter, scene breaks, foreign words, terms and editorial markers. — ✅ DONE: pm-eval/src/manuscript.rs: 48 generated manuscripts (24 novels, 12 memoirs, 12 academic chapters) with ground truth for title, front/back matter, parts, chapters, chapter titles, epigraphs, dialogue, numbered sections, scene breaks, editorial notes, planted variants and planted inline kinds (Foreign, Title, Term, Emphasis)
- [ ] **MAN-61** Metrics: structure F1, inline-kind F1, gloss precision (human-rated sample), "no text changed" (must be 100%), layout checks clean at 4 trims. — ◐ PARTIAL: structure scores 1.000 on all 48 (floors 0.95–0.98), 0 words changed, 0 layout problems at 4 trims; `inline_f1` (precision/recall/F1 on (kind, text) pairs) runs offline on the real reading pass with a scripted model (1.000, invented spans rejected). Missing: a real-model inline F1 figure (needs the MAN-62 run with a key) and gloss precision, which needs a human-rated sample
- [x] **MAN-62** Live evaluation (ignored test, needs a key): cost and time per 100 pages. — ✅ DONE: pm-eval/tests/live_manuscript.rs (`--ignored`, skipped without ANTHROPIC_API_KEY, $2 cap): reads novels, memoirs and academic chapters with the real model, prints inline P/R/F1, glosses, rejected items, cost and time per 100 pages; requires F1 ≥ 0.5 and no words changed. Not yet run (no key during development)

---

## Phase 2 — v1.0: complete PageMaker parity

### Import and AI understanding

- [ ] **IMP-30** `.doc`, `.rtf`, `.odt` through LibreOffice headless, delivered as an optional component with progress and sandboxed execution. — ◐ PARTIAL: ODT and RTF read in-house (pm-import, no LibreOffice); .doc not supported
- [ ] **IMP-31** `.pub` (Publisher) import via the same route, with a fidelity warning (D12).
- [ ] **IMP-32** Scanned PDFs and images (PNG, JPEG, TIFF): local OCR/layout model pack (PaddleOCR-VL or Docling) as an optional download; cloud OCR as an alternative.
- [ ] **IMP-33** OCR confidence overlay and correction in the review panel.
- [ ] **IMP-34** Table structure recognition for PDF tables (ruled and unruled), including spans; flag multi-page tables for joining. — ◐ PARTIAL: ruled tables from born-digital PDFs (rows between rules, columns from empty x-ranges, header row) — table F1 0.965 on the corpus; unruled tables, spans and multi-page joins not yet
- [ ] **IMP-35** Multi-story documents: detect sidebars, pull quotes and boxed text as separate stories.
- [ ] **IMP-36** Magazine and multi-column reading-order repair, with article segmentation.
- [ ] **IMP-37** Equations: recognise and keep as MathML/LaTeX objects.
- [ ] **IMP-38** DOCX extras: tracked changes (accept/reject on import), comments, fields, cross-references, text boxes, section breaks with different page setups. — ◐ PARTIAL: tracked changes resolved, fields, text boxes, content controls handled; comments/cross-refs not
- [ ] **IMP-39** HTML and EPUB import. — ◐ PARTIAL: HTML import done (pm-import); EPUB not
- [ ] **IMP-40** Place text into an existing story (new story / replace / insert) with style-mapping dialog — PageMaker's Place options (R 1.4).
- [ ] **IMP-41** Re-import updated source and merge with existing layout edits.
- [ ] **IMP-42** Batch import: several files into chapters of one publication.
- [ ] **IMP-43** IDML import (stories, styles, frames, masters) (D12).

### Layout engine

- [ ] **LAY-20** Text wrap around frames: none, bounding box, custom contour, jump over, column break; standoff per side (R 1.7). — ◐ PARTIAL: wrap modes Auto / Around / Jump / None per item (inspector "Text wrap"); Around: lines beside the item are recomposed on its wider side with the standoff, the flow is repeated until positions settle (max 5 passes), too-narrow gaps fall back to running under; jump-over as before. No contour wrap or per-side standoff yet
- [ ] **LAY-21** Editable wrap contours and auto-contour from image alpha.
- [ ] **LAY-22** Baseline grid with align-to-grid per paragraph and first-baseline options.
- [ ] **LAY-23** Balance columns (live); span and split columns within a frame.
- [ ] **LAY-24** Vertical justification and alignment in frames.
- [ ] **LAY-25** Float placement as a cost search (near reference, top/bottom preference, full-width figures in multi-column pages).
- [ ] **LAY-26** Full tables: merged cells, cell styles, rotated text, header and footer rows, tables threading across frames.
- [ ] **LAY-27** Live bullets and numbering with custom formats, multi-level lists, continued numbering. — ◐ PARTIAL: multi-level lists with restart; no custom formats
- [ ] **LAY-28** Live drop caps and raised caps. — ◐ PARTIAL: drop caps (2+ lines) for the first paragraph after chapter headings; no raised caps or per-paragraph UI yet
- [ ] **LAY-29** Paragraph rules above/below, paragraph shading and borders.
- [ ] **LAY-30** Jump lines ("continued on/from page X") as live variables (R 1.4).
- [ ] **LAY-31** Endnotes; footnote options (numbering style, restart per page/section, spanning columns). — ◐ PARTIAL: endnotes gathered under "Notes"; no footnote options
- [ ] **LAY-32** Multiple stories per document with independent threading; frame-first workflow (draw frames, then fill).
- [ ] **LAY-33** Layout adjustment rules for manual layouts when page size changes (guide-based and proportional), preview before applying (R 1.6).
- [ ] **LAY-34** Non-rectangular text frames (ellipse, polygon, any path); text on a path.
- [ ] **LAY-35** Optical margin alignment (hanging punctuation).

### Page sizes and setup

- [ ] **PAGE-20** Remaining preset groups from R Part 3: JIS B, ISO C and envelopes, US envelopes, ANSI C–E and Arch, Lulu/Blurb/IngramSpark trims (after verification), UK book formats, comics and magazine, business cards, postcards, posters, greeting cards, folded leaflets, screen and social sizes.
- [ ] **PAGE-21** Book profiles: KDP margin rules that update the gutter with page count; warnings when margins fall below the printer's minimum.
- [ ] **PAGE-22** Folded formats: panel guides and fold marks for bi-fold, tri-fold, gate-fold, with unequal panel widths.
- [ ] **PAGE-23** Sections: restart numbering, numbering style (Arabic, Roman, alphabetic), section prefix. — ◐ PARTIAL: sections with roman/arabic/none numbering and restart (MAN-02); no section prefix or UI to edit sections yet
- [ ] **PAGE-24** Multiple page sizes in one document (e.g. cover + interior, fold-out).
- [ ] **PAGE-25** Preset manager: import/export presets; regional preset packs; updatable social-size list.
- [ ] **PAGE-26** Cover calculator: spine width from page count and paper type; full-cover template for the chosen trim.

### Editor UI

- [ ] **UI-20** Story Editor: distraction-free text view with style names in the margin, synchronised with layout (R 1.2).
- [ ] **UI-21** Find/Change across selection, story, document: text, formatting, styles, special characters, regular expressions.
- [ ] **UI-22** Spell check with user dictionary and per-language dictionaries; autocorrect.
- [ ] **UI-23** Layers panel: show, hide, lock, reorder, colour-code; move objects between layers (R 1.8).
- [ ] **UI-24** Remaining tools: Polygon/star, Pen (Bézier), Crop, Rotate, Constrained line, Eyedropper, Measure.
- [ ] **UI-25** Arrange: group/ungroup, lock, bring forward/send back, align and distribute, smart guides and spacing hints.
- [ ] **UI-26** Transform: scale, rotate, skew, flip numerically; transform again; step and repeat.
- [ ] **UI-27** Links panel: status, relink, update, embed/unembed, reveal in folder (R 1.7).
- [ ] **UI-28** Object library panel for reusable items; snippets.
- [ ] **UI-29** Guide and grid manager: create column/row/baseline grids, save and apply to page ranges (R 1.6).
- [ ] **UI-30** Sort pages view: large thumbnails for drag reordering across spreads.
- [ ] **UI-31** Glyphs panel and special-character insertion.
- [ ] **UI-32** Table editing UI: insert/delete rows and columns, merge/split, drag-resize, tab navigation, cell and table inspector.
- [ ] **UI-33** Workspaces: save panel layouts; "Essentials" and "Classic PageMaker" presets.
- [ ] **UI-34** Accessibility of the app itself: keyboard reachability, screen-reader labels, contrast.
- [ ] **UI-35** Localisation framework; first non-English UI language.
- [ ] **UI-36** macOS build with native menus and shortcuts (D1).

### Typography

- [ ] **TYPO-20** OpenType feature panel: ligature sets, small caps, figure styles, fractions, stylistic sets, swashes; variable-font axes.
- [ ] **TYPO-21** Kerning: metrics, optical, manual; range kerning; tracking presets.
- [ ] **TYPO-22** Hyphenation and justification settings: word/letter/glyph spacing min/desired/max, hyphen limits, zone, exceptions dictionary (R 1.5).
- [ ] **TYPO-23** Composer choice per paragraph: paragraph (Knuth–Plass) or single-line; highlight loose/tight lines and H&J violations.
- [ ] **TYPO-24** Leading models: auto %, fixed, baseline-to-baseline options.
- [ ] **TYPO-25** Complex scripts: Indic shaping, Arabic and Hebrew with bidirectional text; language-specific justification (D8).
- [ ] **TYPO-26** Font management: document fonts list, find/replace font, font activation from a project folder.
- [ ] **TYPO-27** Text variables: running heads from style, chapter title, date, file name, page count. — ◐ PARTIAL: automatic running heads (title / chapter)
- [ ] **TYPO-28** Change case, non-breaking controls, discretionary hyphen, white-space characters.

### Images and graphics

- [ ] **IMG-20** More formats: PSD (flattened composite), AI/EPS via PDF conversion, HEIC, multi-page PDF placement.
- [ ] **IMG-21** Clipping: mask with any shape, use embedded clipping path or alpha.
- [ ] **IMG-22** Non-destructive adjustments: brightness, contrast, levels, greyscale and tint for placed images (R 1.7).
- [ ] **IMG-23** Fills and strokes: solid, tint, gradient; stroke styles, corners, arrowheads.
- [ ] **IMG-24** Transparency, blend modes, drop shadow, feather.
- [ ] **IMG-25** Inline and anchored objects with position options relative to text.
- [ ] **IMG-26** Edit original / round-trip to an external editor with auto-update.
- [ ] **IMG-27** Preview quality settings and proxy rendering for large images.

### Styles and masters

- [ ] **STY-20** Multiple master pages; based-on masters; apply to pages or ranges; override master items per page (R 1.3).
- [ ] **STY-21** Object styles (frame fill, stroke, wrap, inset, effects); table and cell styles.
- [ ] **STY-22** Nested styles and pattern (regular-expression) styles.
- [ ] **STY-23** Import/export styles between documents; load from DOCX; style groups.
- [ ] **STY-24** Templates: save as template, template browser, starter library (newsletter, brochure, flyer, report, book, poster, card, menu, certificate — a Publisher-style set).
- [ ] **STY-25** Colour swatches: process, spot, tint, mixed; swatch import (ASE/ACB); default [None], [Paper], [Black], [Registration] (R 1.8).
- [ ] **STY-26** Document themes: font pairing + colour palette applied across styles in one step.

### Export, print and long documents

- [ ] **EXP-20** Colour-managed output: document CMYK/RGB working profiles, rendering intent, RGB→CMYK conversion with LittleCMS. — ◐ PARTIAL: sRGB → CMYK with moxcms and a generated "PM Generic CMYK" profile; grey/near-black text on K only; custom output profile via API only (no UI); no rendering-intent choice
- [ ] **EXP-21** **PDF/X-4** export with output intent, spot colours preserved, overprint attributes (R 4.8). — ◐ PARTIAL: PDF/X-4 export; no spot colours or overprint; external preflight not run
- [ ] **EXP-22** Printer's marks: crop, bleed, registration, colour bars, page information; slug included on request. — ◐ PARTIAL: crop, bleed and registration marks, page information in the slug; no colour bars
- [ ] **EXP-23** Separations and overprint preview; ink list; convert spot to process at export.
- [ ] **EXP-24** Live preflight panel with profiles (KDP, IngramSpark, generic offset, office printer): fonts, image resolution, colour space, bleed, overset, hairlines, minimum margins.
- [ ] **EXP-25** Booklet imposition (successor to Build Booklet): 2-up saddle stitch, perfect bound, consecutive; creep; sheet size presets incl. SRA3 (R 1.11).
- [ ] **EXP-26** Print: tiling, thumbnails/n-up, reader's spreads, printer presets.
- [ ] **EXP-27** Tagged PDF with reading order, alt text, headings, lists, tables; PDF/UA-1 via krilla; veraPDF validation in CI. — ◐ PARTIAL: basic structure tree (H1–H6, P, lists, quotes, captions, tables, figures with alt text), artifacts for running heads/folios; no table cells, nested lists or PDF/UA ID
- [ ] **EXP-28** Export to images (PNG/JPEG/TIFF per page), SVG, and DOCX/Markdown of the text.
- [ ] **EXP-29** Reflowable EPUB export from the semantic layer.
- [ ] **EXP-30** Table of contents generated from styles, live update, PDF bookmarks (R 1.9). — ◐ PARTIAL: generated table of contents with live page numbers (MAN-32); PDF bookmarks come from the outline already. No multi-level UI yet (depth is in the model)
- [ ] **EXP-31** Index: mark entries, topic levels, page ranges, see/see-also, generate and update (R 1.9).
- [ ] **EXP-32** Book: multi-document list with continuous numbering, shared styles sync, book-wide TOC/index/export (R 1.9).
- [ ] **EXP-33** Cross-references to headings, figures, tables, pages; captions with automatic numbering.
- [ ] **EXP-34** Data merge from CSV/XLSX: text and image fields, multiple records per page, preview (R 1.10).
- [ ] **EXP-35** Hyperlinks panel; internal anchors; interactive PDF links. — ◐ PARTIAL: links stay live in PDF; no panel

### AI assistant

- [ ] **AI-20** Document-aware agent: multi-step tasks ("make chapter openers start on right-hand pages with a drop cap") with a plan preview and grouped undo.
- [ ] **AI-21** Design from intent: given content and a brief ("friendly school newsletter, A4, two colours"), propose two or three layouts to choose from.
- [ ] **AI-22** Auto-style for pasted or untagged text (any language the model supports — InDesign's Auto Style is English/German only, R 2.1).
- [ ] **AI-23** Copy-fit: shorten or lengthen text to fit a frame, always shown as a tracked suggestion, never applied silently.
- [ ] **AI-24** Proofreading pass: spelling, grammar, consistency (terms, capitalisation, number style), with accept/reject.
- [ ] **AI-25** Alt-text generation for images; reading-order check for accessibility.
- [ ] **AI-26** Plain-language preflight: explain each problem and offer a one-click fix (R 2.4).
- [ ] **AI-27** Typographic clean-up agent: rivers, stacked hyphens, loose lines, bad breaks in headings — fixes by adjusting spacing and breaks, not by rewriting.
- [ ] **AI-28** Image help: smart crop to frame, background removal, upscaling for low-resolution images (provider to be chosen).
- [ ] **AI-29** Translate a publication into another language and re-flow, keeping styles.
- [ ] **AI-30** "Explain this feature" help grounded in the app's own documentation.
- [ ] **AI-31** Guardrails: the assistant never changes text content without an explicit, reviewable suggestion; per-action permission levels; activity log.
- [ ] **AI-32** Offline tier: small local model for role tagging and simple commands (D3).

### File format and saving

- [ ] **FILE-20** Version history inside the file with named checkpoints and restore.
- [ ] **FILE-21** Scripting API (JavaScript) over the same command layer; script panel; sample scripts (R 1.10).
- [ ] **FILE-22** Tagged-text / Markdown-with-styles import and export for stories.
- [ ] **FILE-23** File-association, thumbnails and previews in the OS file browser.
- [ ] **FILE-24** Signed installers and auto-update for Windows and macOS.

### Testing

- [ ] **TEST-20** Corpus grows to 300+ documents including scans, magazines, tables-heavy reports, non-Latin scripts.
- [ ] **TEST-21** PageMaker parity checklist: every feature in R Part 1 mapped to an app feature and a test.
- [ ] **TEST-22** PDF conformance in CI: veraPDF (PDF/UA), preflight tool for PDF/X-4; test prints with two commercial printers and KDP/IngramSpark upload acceptance.
- [ ] **TEST-23** Hyphenation and justification regression suite per language.
- [ ] **TEST-24** Assistant evaluation set: scripted tasks with pass/fail checks on the resulting document; cost and latency tracking.
- [ ] **TEST-25** Long-document stress: 1,000+ pages, 2,000 images; memory and time budgets (PageMaker stopped at 999 pages).
- [ ] **TEST-26** Crash reporting (opt-in) and recovery tests.
- [ ] **TEST-27** Beta programme with authors, small businesses and two print shops.

---

## Phase 3 — Pro

### Import and interchange
- [ ] **IMP-50** IDML export (differentiator: Affinity and Quark cannot) (R 2.3).
- [ ] **IMP-51** INDD import (via IDML conversion or a licensed converter) and PageMaker `.pmd` import, if demand justifies (D12).
- [ ] **IMP-52** PDF import that preserves the original layout as editable frames ("edit this PDF" mode) alongside the re-layout mode.
- [ ] **IMP-53** Google Docs and cloud-drive import; watch-folder automation.
- [ ] **IMP-54** Fine-tuned or distilled role-tagging model trained on the in-house corpus to cut cost and latency.

### Layout and typography
- [ ] **LAY-50** Alternate layouts: several page sizes of one publication kept in sync from the same stories (print + tablet + social).
- [ ] **LAY-51** Conditional text and layers for language or edition variants.
- [ ] **LAY-52** Sidenotes and margin notes; column-spanning footnotes; table footnotes.
- [ ] **LAY-53** Vertical CJK text, ruby, kinsoku rules; Kashida justification (D8).
- [ ] **LAY-54** Global page-level optimisation (whole-chapter breaking to remove widows without loosening lines).
- [ ] **TYPO-50** Maths typesetting (LaTeX/MathML input) with OpenType maths fonts.
- [ ] **TYPO-51** Optical sizes and automatic size-specific tracking; custom tracking tables.

### Colour, print and output
- [ ] **EXP-50** PDF/X-1a (with transparency flattening) and PDF/X-3; PDF/A; PDF/UA-2.
- [ ] **EXP-51** Licensed spot-colour libraries (D9); ink manager with aliasing; mixed-ink swatches.
- [ ] **EXP-52** Trapping controls or documented in-RIP trapping hand-off (R 1.11).
- [ ] **EXP-53** Advanced imposition: custom signatures, gang-up, step-and-repeat, cut-and-stack.
- [ ] **EXP-54** Soft proofing with paper simulation; total-ink-coverage heat map.
- [ ] **EXP-55** Fixed-layout EPUB and HTML export; interactive PDF (buttons, forms).
- [ ] **EXP-56** Direct upload hand-off to KDP, IngramSpark and print-shop portals with spec checks.

### Platform and collaboration
- [ ] **FILE-50** Plug-in SDK and marketplace; the tool layer exposed as an MCP server so external agents can drive the app.
- [ ] **FILE-51** Review links: share a web proof, collect comments back into the document (D11).
- [ ] **FILE-52** Real-time co-editing of stories, or an editorial check-in/check-out workflow (D11).
- [ ] **FILE-53** Headless/server mode for batch re-layout and data-driven publishing.
- [ ] **FILE-54** Linux build.
- [ ] **AI-50** Brand kits: learn fonts, colours and layout habits from existing publications and apply them.
- [ ] **AI-51** Template extraction: drop in a designed PDF and get a reusable template (masters + styles) from it.
- [ ] **AI-52** Series automation: apply one approved design to a folder of manuscripts with a per-title review step.

### Testing
- [ ] **TEST-50** IDML round-trip suite against InDesign.
- [ ] **TEST-51** Certified print workflows with partner printers; colour accuracy measurement.
- [ ] **TEST-52** Security review of importers, scripting and plug-in sandbox.

---

## Suggested first four weeks

1. F-01 to F-03: confirm decisions, set up the repository, write the architecture note.
2. F-04, F-05: paragraph composer and threaded-frame spikes.
3. F-06, F-07: screen/PDF consistency and PDF extraction spikes.
4. F-08 to F-13: semantic-pass spike, PDF/X spike, corpus, licence audit, go/no-go.

## Main risks

| Risk | Mitigation |
|---|---|
| The in-house layout engine takes longer than planned | Phase 0 go/no-go (F-13); MVP limits scope to single-story text-led documents |
| Import quality disappoints on messy PDFs | Evaluation corpus from day one (TEST-01, TEST-02); review panel (IMP-25); set expectations by document type |
| AI cost or privacy concerns | ID-only tagging, caching, spend caps (AI-05), local tier (AI-32) |
| Incumbents ship the same flow | Focus on import fidelity and the override model; serve ex-Publisher and author markets first (D5) |
| Licence contamination | Audit before adding any dependency (F-11) |
| Print output rejected by printers | Early PDF/X spike (F-09) and real test prints (TEST-22) |
