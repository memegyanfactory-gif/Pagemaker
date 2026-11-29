# Research: PageMaker, modern DTP, page sizes, and AI document layout

_Compiled 2026-11-29. Companion to [`TODO.md`](./TODO.md), which turns this into a roadmap._

## How to read this document

Evidence is labelled so you know how far to trust each claim:

| Label | Meaning |
|---|---|
| (no label) | Backed by the sources listed at the end of that section |
| **[bk]** | Background knowledge, not confirmed against a fetched source in this session. Usually reliable for well-known facts, but check before relying on it |
| **[unverified]** | A source said it, but it is secondary, conflicting, or could not be opened |

**Coverage caveat — PageMaker section.** Parts 2–4 (competitors, page sizes, AI/layout tech) come from dedicated research passes with fetched sources. The dedicated PageMaker research pass was stopped before it reported, so Part 1 rests on a smaller set of web searches plus background knowledge, and carries many **[bk]** labels. The feature inventory is complete enough to plan from, but exact limits and per-version attributions should be checked against the PageMaker 7.0 User Guide before they are quoted anywhere public.

---

## Part 0. Key conclusions

1. **PageMaker's lasting strengths were its metaphor and its approachability**: a pasteboard, free-form text blocks you pull down like a window shade, and visible threading. Its weaknesses were typography depth, long-document robustness, tables, single undo, and no character styles. A successor should keep the metaphor and fix the weaknesses.
2. **The market has moved to "agent in the layout app".** InDesign 22.0 (Nov 2026) ships an AI Assistant beta, Canva AI 2.0 generates layered designs, and Affinity (now free) exposes a scripting connector. "AI integrated" alone is no longer a differentiator; doing it *well* is.
3. **The gap nobody fills is import.** InDesign's Word import is widely reported as flaky, and no major DTP tool turns an arbitrary PDF into a structured, threaded, editable layout. This is exactly the product's killer flow.
4. **Two user groups are underserved right now**: former Microsoft Publisher users (retired Oct 2026) and Canva-level users who hit print-readiness problems (RGB, bleed, spot colour).
5. **Parse natively first, use models second.** Born-digital PDFs and DOCX files carry real structure; small specialist vision models (about 1B parameters) now beat frontier general LLMs at page parsing. LLMs are best used for *labelling* (IDs and roles), never for re-typing content.
6. **A hybrid document model is required**: a semantic story tree (so content can re-flow to any page size) plus frames and threads derived from it (so users can edit like a DTP app), with user edits stored as overrides that survive re-layout.
7. **No off-the-shelf engine fits.** Typst is the best open reference but has no threaded frames and no PDF/X. Expect to build the frame/thread layout engine and the PDF/X-4 output layer.
8. **Licensing is a real constraint.** MuPDF, iText, Ghostscript are AGPL; Marker/Surya weights are revenue-gated; Pandoc, Poppler and Scribus are GPL. Docling, PaddleOCR, PDFium, pdf.js, Typst, krilla, Parley, HarfBuzz and LittleCMS are permissive.

---

## Part 1. Adobe PageMaker

### 1.1 History and versions

| Version | Date | Notable additions |
|---|---|---|
| Aldus PageMaker 1.0 (Mac) | July 1985 | Free-form drag-and-drop page assembly, type and drawing tools, EPS and third-party graphics import. With the Apple LaserWriter and PostScript it created "desktop publishing" (term coined by Aldus founder Paul Brainerd **[bk]**) |
| 1.0 for IBM PC | Dec 1986 (Wikipedia) | Ran on a Windows 1.x runtime **[bk]**. Sources conflict on PC numbering: one describes a PC 2.0 in 1987, WinWorld says 2.0 was skipped on PC to sync with Mac 3.0 |
| 3.0 | Apr 1988 (Mac), May 1988 (PC) | Style sheets, text wrap around graphics, autoflow, templates **[bk]** |
| 4.0 | 1990 | Word-processing capabilities (Story Editor with spell check and find/change **[bk]**), expanded typographic controls, better long-document handling (book list, index, TOC **[bk]**), inline graphics, Table Editor **[bk]** |
| 4.2 | 1991 **[bk]** | "Additions" — the plug-in architecture **[bk]** |
| 5.0 | Jan 1993 | Control palette, free rotation, multiple open publications, built-in process-colour separations, colour libraries (PANTONE, TOYO), Build Booklet **[bk]**. Sources disagree on which of story editor/booklet/tables arrived here vs 4.0 **[unverified]** |
| Adobe acquires Aldus | 1994 | |
| Adobe PageMaker 6.0 | 1995 | Multiple master pages, PDF creation via Distiller, HTML export, Kodak colour management, hi-fi colour, masking, group/lock/align, polygon tool, automatic trapping, scripting **[bk]**. Which of 6.0/6.5 first had PDF export is disputed between sources **[unverified]** |
| 6.5 | 1996 | **Frames** (hold text or images), **document layers**, hyperlinks and improved HTML/PDF export, tabbed palettes, automatic layout adjustment, QuarkXPress converter **[bk for the last three]** |
| 6.5 Plus | 1999 | Repositioned for business users: templates, stock art, bundled Photoshop LE **[bk]** |
| 7.0 | 9 July 2001 | Integrated Adobe PDF export (tagged PDF **[bk]**), better interchange with Photoshop/Illustrator (native PSD/AI, placing PDF **[bk]**), Data Merge **[bk]**. Never native on Mac OS X **[bk]** |
| 7.0.2 | 30 Mar 2004 | Last update. Development ended; Adobe offered "InDesign CS PageMaker Edition" (InDesign CS plus a PageMaker Plug-in Pack), and later bundled those features in InDesign CS2 at half price for PageMaker owners |

**Why it lost the pro market.** Development "flagged" in the late Aldus years and under Adobe; by 1998 QuarkXPress had nearly the whole professional market. Quark had multiple master pages and precise placement first, was more stable for PostScript output, and prepress shops steered customers to it. Adobe's answer was a new product (InDesign 1.0 in 1999; InDesign CS in 2003 was the first true Quark competitor), not a PageMaker rewrite.

Sources:
[Wikipedia: Aldus PageMaker](https://en.wikipedia.org/wiki/Aldus_PageMaker) ·
[Wikiwand: Adobe PageMaker](https://wikiwand.com/EN/Adobe_PageMaker) ·
[WinWorld: Aldus PageMaker](https://www.winworldpc.com/product/aldus-pagemaker) ·
[Mapsoft: History of Aldus/Adobe PageMaker](https://mapsoft.com/history-of-aldus-adobe-pagemaker/) ·
[DOS Days: Aldus PageMaker](https://dosdays.co.uk/topics/Software/aldus_pagemaker.php) ·
[Computer History Museum](https://www.computerhistory.org/revolution/personal-computers/17/306) ·
[TidBITS: PageMaker 5.0 (1993)](https://tidbits.com/1993/02/08/pagemaker-5-0/) ·
[CreativePro: Long Live PageMaker — or Not](https://creativepro.com/for-position-only-long-live-pagemaker-or-not/) ·
[Daring Fireball: The Sticky Business of Page Layout](https://daringfireball.net/2003/04/the_sticky_business_of_page_layout) ·
[Creative Bloq: What happened to Quark?](https://creativebloq.com/features/what-happened-to-quark) ·
[Alphr: A brief history of DTP](https://www.alphr.com/realworld/94537/a-brief-history-of-dtp) ·
[Walsworth: PageMaker 6.5 review](https://www.walsworthyearbooks.com/?p=3077) ·
[Route Fifty: PageMaker 6.5 Plus (1999)](https://www.route-fifty.com/digital-government/1999/04/pagemaker-65-plus-is-not-just-for-the-graphics-expert/309081/)

### 1.2 Workspace

- **Publication window with pasteboard.** The page (or facing-page spread) sits on a large pasteboard. Objects parked on the pasteboard stay visible from every page, so it works as a scratch area shared across the publication **[bk]**. This is the defining PageMaker metaphor: paste-up on a drafting table.
- **Toolbox (7.0)** **[bk]**: Pointer, Text, Rotating, Cropping, Line, Constrained Line, Rectangle, Rectangle Frame, Ellipse, Ellipse Frame, Polygon, Polygon Frame, Hand, Zoom.
- **Control palette** **[bk]**: context-sensitive strip. In object mode: X/Y position with a 9-point reference proxy, width/height, scale %, rotation, skew, flip. In text mode it toggles between character view (font, size, leading, tracking, kerning, baseline shift, case, style) and paragraph view (style, alignment, indents, space before/after, align-to-grid).
- **Other palettes** **[bk]**: Colors, Styles, Layers, Master Pages, Hyperlinks, Scripts, Library, Data Merge (7.0), Template/Picture palettes (6.5 Plus/7.0). Palettes dock into tabbed groups from 6.5.
- **Page icons** at the bottom-left of the window for navigation, with L/R master icons **[bk]**. "Sort Pages" shows thumbnails for reordering **[bk]**.
- **Rulers, zero point, guides**: draggable zero point; ruler guides dragged from rulers; units in inches, millimetres, picas, points, ciceros **[bk]**.
- **Story Editor**: a separate word-processor-style window on the same story, showing style names in a left margin, with spell check and Find/Change (including by text attributes) **[bk]**. Layout view and story view are two views of one story.
- **Single level of undo** **[bk]** — one of the most disliked limits.

### 1.3 Pages, masters and numbering

- **Document Setup**: page size, orientation, double-sided, facing pages, start page number, margins (inside/outside when double-sided), target printer resolution, numbering style **[bk]**.
- **One page size per publication**; maximum page 42 × 42 in **[bk]**.
- **999 pages per publication** **[bk]**; longer works use the Book feature.
- **Master pages**: one "Document Master" until 6.0; multiple named masters from 6.0, applied per page (or separately to left/right) via the Master Pages palette. Masters carry guides, columns and repeating items. "Display master items" can be toggled per page. A master can be created from an existing page. The ability to use multiple masters was called out by reviewers as especially useful.
- **Page-number marker**: a special character placed on masters (shows LM/RM on the master) **[bk]**. Numbering styles: Arabic, upper/lower Roman, upper/lower alphabetic, plus an optional prefix for TOC and index **[bk]**.
- **No sections within a publication** **[bk]**; restart numbering by splitting into publications and using Book.

### 1.4 Text model: text blocks, windowshades, threading

This is the part most worth understanding, because it differs from frame-based apps.

- **Text blocks.** Clicking with a loaded text icon pours text into a *text block* that takes its width from the column guides (or a dragged rectangle). The block is not a container you draw first; it is the visible part of a story.
- **Windowshade handles.** A selected block shows a horizontal line at top and bottom, each with a tab-shaped handle. Corner handles resize width and height; the tabs control flow:

  | Handle | Meaning |
  |---|---|
  | Empty top tab | Start of the story |
  | **+** in top tab | Story continues from a previous block |
  | **+** in bottom tab | Story continues into another block |
  | **Red down-triangle** in bottom tab | Overset: more text not yet placed |
  | Empty bottom tab | End of the story |

  Dragging the bottom tab up or down "rolls" the shade to show less or more text. (The `+`/empty meanings are **[bk]**; the red triangle and roll behaviour are sourced.)
- **Threading.** Blocks of one story are threaded; an edit anywhere re-flows text through all later blocks. Clicking a bottom tab loads the remaining text into the cursor so you can place the next block.
- **Three flow modes**, each with its own loaded-text icon:
  - **Manual**: one block per click; you reload for each block.
  - **Semi-automatic** (hold Shift **[bk]**): text flows to the bottom of the column, then the cursor stays loaded so you choose the next column.
  - **Autoflow** (Layout > Autoflow): fills every column and adds pages until the story ends. Holding Ctrl/Cmd temporarily switches between manual and automatic.
- **Frames (6.5+).** Rectangle, ellipse and polygon frames can hold text or a graphic, can be threaded, and can have inset, stroke and fill. Text blocks and frames coexist, which confused users: two parallel text models with slightly different rules **[bk]**.
- **Placing text**: File > Place with import filters (Word, RTF, text, tagged text, spreadsheets, HTML **[bk]**). Options: *as new story / replacing entire story / inserting text*, *Retain format*, *Convert quotes*, *Read tags* (style names in `<angle brackets>`) **[bk]**. Word styles map to PageMaker styles by name **[bk]**.
- **"Continued on" lines**: an "Add cont'd line" plug-in adds jump lines between threaded blocks.
- **Inline graphics**: a graphic pasted with the text tool becomes a character in the story and moves with the text **[bk]**.

### 1.5 Styles and typography

**Styles** **[bk]**
- **Paragraph styles only. PageMaker never had character styles** — a major gap against QuarkXPress 4 and InDesign.
- Style definition: *Based on* and *Next style*, plus character specs, paragraph specs, tabs and hyphenation.
- Local overrides show a `+` after the style name. Styles can be imported from another publication or from Word. Default styles: Body text, Caption, Hanging indent, Headline, Subhead 1, Subhead 2.

**Character controls** **[bk]**
- Size 4–650 pt in 0.1 pt steps; horizontal scale 5–250%.
- Leading with three methods: *proportional* (default), *top of caps*, *baseline*; auto-leading default 120%.
- Tracking: five named tracks (very loose, loose, normal, tight, very tight) that vary with point size, editable through a track-editing utility.
- Kerning: automatic pair kerning above a chosen size; manual kerning in 1/100-em or 1/25-em steps; range kerning; an "Expert Kerning" plug-in that evaluates glyph outlines for display type.
- Baseline shift, small-caps size and super/subscript size and position (set per publication in Character Options), case, strikethrough, reverse, colour and tint.

**Paragraph controls** **[bk]**
- Left/right/first-line indents, space before/after, alignment (left, centre, right, justify, force justify), dictionary language.
- Keep lines together, column/page break before, keep with next (1–3 lines), widow and orphan control (1–3 lines), *Include in table of contents*.
- Paragraph rules above/below with weight, colour and offset.
- *Align to grid* with a grid size, to keep baselines aligned across columns.
- Tabs with leaders via an Indents/Tabs ruler.

**Hyphenation and justification** **[bk]**
- Hyphenation: on/off; *manual only*, *manual plus dictionary*, or *manual plus algorithm*; limit on consecutive hyphens; hyphenation zone; user dictionary.
- Spacing: word space minimum/desired/maximum, letter space minimum/desired/maximum.
- Single-line composer only: each line is broken on its own, with no paragraph-level optimisation. "Show loose/tight lines" highlights problem lines.
- No optical margin alignment, no OpenType features, no Unicode.

### 1.6 Columns, guides and grids

- Column guides per page or master (number of columns and gutter); equal by default, draggable to unequal widths **[bk]**. Text blocks snap to them when placing.
- Ruler guides, margin guides, snap to guides, snap to rulers, lock guides, guides in front or behind **[bk]**.
- **Grid Manager** plug-in: define column, ruler and baseline grids, save them, and apply across page ranges **[bk]**.
- **Balance Columns** plug-in evens out threaded columns **[bk]**.
- **Layout adjustment** (6.5): when page size, orientation, margins or columns change, objects aligned to guides move and resize with them **[bk]**. This is the 1996 ancestor of the product's "re-lay out at any size" goal, done with geometry rules only.

### 1.7 Graphics and images

- **Place** supports TIFF, EPS, JPEG, GIF, PICT, WMF, and later PDF, PSD and AI **[bk]**.
- **Linking vs embedding**: placed files are linked; an option stores a full copy inside the publication. A Links Manager lists status (up to date, modified, missing) with Link Options for auto-update **[bk]**. PageMaker 5.0's notes describe cross-platform link problems: when it cannot reach a linked file it cannot tell whether the link is stale and cannot use it for high-resolution output.
- **Cropping tool** crops in place and lets you pan the image inside the crop **[bk]**. Scaling with "magic stretch" snaps bitmaps to sizes that suit the printer resolution **[bk]**.
- **Text wrap** (Element > Text Wrap): wrap option (none, rectangular, custom), text flow (column break, jump over, wrap all sides) and standoff per side. The default boundary is rectangular; you add and drag points on it to make a custom shape.
- **Image control** for 1-bit and greyscale TIFFs: lightness, contrast, screen pattern, angle and frequency **[bk]**. Photoshop-compatible effect filters can be applied to TIFFs (6.0+) **[bk]**.
- **Masking**: any drawn shape can mask an object (6.0+) **[bk]**. Group, lock, align and distribute (6.0+) **[bk]**.
- **Drawing**: lines, rectangles (with rounded corners), ellipses, polygons and stars; fill and stroke with tints. No Bézier pen tool, no transparency, no drop shadows **[bk]**.

### 1.8 Layers, tables, colour

- **Layers** (6.5): document-wide layers that can be shown, hidden, locked and reordered — useful for annotations, language versions or background images.
- **Tables**: no native tables. *Adobe Table 3.0* is a separate application; tables are embedded as OLE objects or imported as EPS, and must be edited outside the layout **[bk]**. A constant complaint.
- **Colour**:
  - Spot, process and tint colours in a Colors palette, with defaults [None], [Paper], [Black], [Registration] **[bk]**. A spot colour is a premixed ink; a tint is a spot colour lightened with a dot pattern.
  - Colour libraries: PANTONE, TOYO (the 5.0 notes describe TOYO 88 as a spot library with process simulations), plus DIC, Focoltone, Trumatch, Munsell **[bk]**; a "Create Color Library" plug-in **[bk]**.
  - Overprint per colour or object; spot-to-process conversion at print time **[bk]**.
  - Colour management through the Kodak Precision CMS (6.0+) and hi-fi colour (PANTONE Hexachrome) **[bk]**.

### 1.9 Long documents

- **Book**: a book list of publications gives continuous page numbering, one TOC and one index across all of them, and lets you print the whole book **[bk]**.
- **Table of contents**: generated from paragraphs flagged *Include in table of contents*; produces a new story with generated "TOC" styles and tab leaders **[bk]**.
- **Index**: mark entries in layout or Story Editor; three topic levels; page ranges; cross-references (see, see also); Show Index for review; Create Index generates a styled story **[bk]**.
- **Running headers/footers** plug-in picks up text from each page (dictionary-style heads) **[bk]**.
- **Limits that hurt**: 999 pages, no footnotes, no cross-references in body text, no text variables, no conditional text **[bk]**.

### 1.10 Templates, plug-ins, scripting, data

- **Templates**: publications saved as templates open as untitled copies; 6.5 Plus and 7.0 shipped a large template palette **[bk]**.
- **Plug-ins** (Utilities > Plug-ins) **[bk]**: Add Cont'd Line, Balance Columns, Build Booklet, Bullets and Numbering, Change Case, Create Color Library, Drop Cap, EPS Font Scanner, Global Link Options, Grid Manager, Keyline, Pub Info, Publication Converter, QuarkXPress Converter, Running Headers & Footers, Save for Service Provider, Update PPD, Word Counter.
  - Bullets, numbering and drop caps were *generated as literal text and formatting*, not live paragraph attributes, so they had to be re-run after edits.
- **Scripting**: a PageMaker script language with a Scripts palette; an SDK for plug-ins (a 6.5 SDK exists in software archives).
- **Data Merge** (7.0): merge a comma-delimited data source into text and image placeholders for mailings and catalogues **[bk]**.
- **Tagged text**: a plain-text markup for importing and exporting fully styled stories **[bk]**.

### 1.11 Printing and prepress

- **PostScript-centred printing** with PPD selection; Print dialog panels for Document, Paper, Options, Color and Features **[bk]**. **Printer styles** save settings **[bk]**.
- **Marks and bleed**: crop marks, registration marks, colour bars, page information; bleed is whatever extends past the page edge, with a fixed bleed allowance **[bk]**. No slug area.
- **Separations**: built-in from 5.0; per-ink print toggle, screen angle and frequency, convert spot to process **[bk]**.
- **Trapping**: automatic object-level trapping for PageMaker-drawn objects and text (not imported graphics), with trap width and black-limit settings; heavier work went to Adobe TrapWise or in-RIP trapping **[bk]**.
- **Imposition**: the **Build Booklet** plug-in rearranges pages into printer spreads for the active publication or a whole book list (2-up saddle stitch, perfect bound, consecutive). The InDesign-era replacement added margins, gaps, bleeds, creep and crossover-trap control.
- **Tiling, thumbnails, proof print, reader's spreads** **[bk]**.
- **Save for Service Provider**: preflight (fonts, links) and package for a bureau **[bk]**.
- **PDF**: export through Acrobat Distiller, with bookmarks from TOC/index, hyperlinks, and tagged PDF in 7.0 **[bk]**.
- **HTML export** with a hyperlinks palette (6.0/6.5).

Sources for 1.2–1.11:
[Classroom in a Book 7.0: Placing the text](https://www.oreilly.com/library/view/adobe-pagemaker-70/0201756250/0201756250_ch06lev1sec7.html) ·
[CIB 7.0: Adding the continuation line](https://www.safaribooksonline.com/library/view/adobe-pagemaker-70/0201756250/0201756250_ch06lev1sec9.html) ·
[CIB 7.0: Laying out the next spread (text wrap)](https://www.oreilly.com/library/view/adobe-pagemaker-70/0201756250/0201756250_ch05lev1sec6.html) ·
[CIB 7.0: Building a booklet](https://www.safaribooksonline.com/library/view/adobe-pagemaker-70/0201756250/0201756250_ch04lev1sec8.html) ·
[CIB 7.0: Review questions (spot colour, tints)](https://www.oreilly.com/library/view/adobe-pagemaker-70/0201756250/0201756250_ch02lev1sec7.html) ·
[BrainKart: PageMaker text block](https://brainkart.com/article/Text-Block_37350/) ·
[How to Use Adobe PageMaker 7](https://pdfcoffee.com/how-to-use-adobe-pagemaker-7-pdf-free.html) ·
[PageMaker 4.0 Instant Reference (1991)](https://www.vintageapple.org/macbooks/pdf/PageMaker_4.0_Macintosh_Version_Instant_Reference_1991.pdf) ·
[Personal Publishing with the Macintosh (1987)](https://www.vintageapple.org/macbooks/pdf/Personal_Publising_With_the_Macintosh_1987.pdf) ·
[PageMaker 5.0 ReadMe (links, TOYO)](https://discmaster.textfiles.com/view/29118/ARPL-Jan94-Disc2of2-Partner-Edition.iso/Applications/Technical%20Publishing/Aldus%20PageMaker%205.0/ReadMe2) ·
[PageMaker 6.5 SDK docs](https://discmaster.textfiles.com/file/4544/Adobe%20Graphics%20&%20Publishing%20SDK%201996%20December.iso/mac/PageMaker%206.5%20SDK%20Mac/Docs/PDF/PM65SDK.pdf) ·
[Scribd: Document layers](https://www.scribd.com/document/403159738/DOCUMENT-LAYERS-docx) ·
[CreativePro: Plugging PageMaker into InDesign](https://creativepro.com/the-digital-dish-plugging-pagemaker-into-indesign/) ·
[CreativePro: Print Booklet in InDesign CS3](https://creativepro.com/print-booklet-in-indesign-cs3/)

### 1.12 What users loved, and what hurt

**Loved** **[bk unless noted]**
- The pasteboard and paste-up metaphor; you could start placing things without planning boxes first.
- Windowshades make threading and overset visible at a glance.
- Autoflow: a whole manuscript poured into pages in one click.
- Story Editor for fast text work on slow machines.
- Low learning curve; friendlier than Quark for non-specialists.

**Hurt** **[bk unless noted]**
- Single undo.
- No character styles; bullets, numbering and drop caps not live.
- Tables in a separate application.
- Single-line composer and coarse H&J; Quark offered more precise placement and typography (sourced).
- 999-page limit; long documents needed Book, and big files were prone to bloat and corruption (the folk remedy was "Save As" to compact, and a hidden diagnostic recompose).
- Less reliable PostScript output than Quark in production (sourced), so service bureaus pushed Quark.
- Two overlapping text models after 6.5 (blocks and frames).
- One page size per publication; no footnotes, no body cross-references.
- No transparency, no Bézier drawing, no OpenType/Unicode; never native on Mac OS X.
- Stalled development for years (sourced).

**Design lessons for the new app**
1. Keep the pasteboard, the visible thread/overset indicators and one-click autoflow.
2. Offer one text model: frames that *behave* like text blocks (click-to-pour creates a frame sized to the column).
3. Make every "plug-in" feature live: bullets, numbering, drop caps, jump lines, running heads, balanced columns.
4. Unlimited undo with history, crash-safe saving and a file format that cannot bloat or corrupt silently.
5. Native tables, footnotes, cross-references, character/object styles from day one of v1.

---

## Part 2. InDesign and modern competitors

### 2.1 Product profiles

**Adobe InDesign** (v21.x from Oct 2025; **v22.0 from 10 Nov 2026**)
- Windows and macOS (native Windows ARM in 22.0). Subscription only: about US$22.99/month single app, annual plan.
- Formats: INDD (proprietary, not backward-compatible), **IDML** (open zipped XML, the interchange format), INDT, INDB, ICML.
- AI timeline: Generative Expand and Text to Image (Firefly, v20.0, Oct 2024); **Auto Style** with Style Packs (detects headings/subheads/body/bullets; English and German only; needs about 1000+ characters; runs offline); Generate Alt Text; Rewrite; Flex Layout (v21.0); **AI Assistant beta, Check Document, grammar suggestions (v22.0)**. Adobe reportedly uses partner models for the assistant **[unverified]**. Early testers say the assistant can be slower than doing the task by hand.
- Standouts: Paragraph Composer, GREP and nested styles, long-document tools, InCopy, UXP/ExtendScript, InDesign Server.

**Affinity by Canva** (unified app replacing Publisher/Designer/Photo 2; launched 30 Oct 2025; 3.3 on 15 Sep 2026; iPad 2 Nov 2026)
- Windows, macOS, iPad. **Free**, Canva account and one-time online activation required. Generative AI needs a paid Canva plan.
- `.af` format; imports IDML and (since 3.3) **INDD**; cannot export either. PDF/X-1a/3/4 export.
- Linked frames with autoflow, master-on-master, text styles, OpenType, optical alignment, baseline grid, data merge (with QR codes), tables, TOC, index, books, footnotes/endnotes/sidenotes, ICC/CMYK/Pantone, live preflight.
- New JavaScript Scripting Studio and a local Claude connector (`execute_script`, `render_spread`, …).
- Users who bought V2 perpetual licences were unhappy with the switch.

**QuarkXPress 2026** (v22.0, Oct 2025)
- macOS and Windows. Sold both ways: about $279/yr subscription or about $699 perpetual **[unverified, aggregator prices]**.
- `.qxp`; imports IDML; exports PDF (including tagged PDF/UA), EPUB (reflowable and fixed), HTML5; converts PDF/EPS content to native objects.
- 2026: LaTeX/MathML equations, usability work. AI (2025 Spring update): text generation, tone, simplification; other claims (translation, font pairing) **[unverified]**.
- Standouts: conditional styles, Job Jackets preflight, perpetual licence.

**Scribus 1.6.x** (1.6.6 reported Apr 2026 **[unverified]**)
- Linux, BSD, Windows, macOS. GPL, free. Open XML `.sla` format.
- 1.6: new UI, rewritten text engine, footnotes/endnotes, cross-references, text variables, orphan/widow control, PDF/X-4, Python 3 scripting.
- Weak: typography depth, long documents, UX; no EPUB, AI or collaboration.

**Canva**
- Web/desktop/mobile; Free, Pro (about $144/yr), Business, Enterprise. Cloud-only proprietary format.
- AI: Canva Design Model (layered, editable designs from a prompt), Canva AI 2.0 agent (Apr 2026), Magic Layers (flat image to editable layers), Magic Write/Design/Switch, Bulk Create.
- Strong on collaboration, brand kits, templates. Weak on print: approximate CMYK, no spot colours, no preflight, no threading or long-document features. Print shops report RGB PDFs and missing bleed.

**Adobe Express**
- Web/mobile. AI Assistant beta (MAX 2026), Firefly, CMYK-profile PDF export, **IDML export** as an on-ramp to InDesign.

**Microsoft Publisher — retired**
- Microsoft 365 access ended 1 Oct 2026; perpetual support ended 13 Oct 2026. Microsoft suggests Word, PowerPoint or Designer. A large base of small-business, school and church users now holds orphaned `.pub` files.

### 2.2 Feature comparison

Key: Y yes · P partial · N no · ? unverified.

| Feature | InDesign 22 | Affinity 3.3 | QuarkXPress 2026 | Scribus 1.6 | Canva / Express | PageMaker 7 |
|---|---|---|---|---|---|---|
| Frames and threading | Y (+ Flex Layout) | Y | Y | Y | P (no threading) | Y (blocks + frames) |
| Master/parent pages | Y (nested) | Y (nested) | Y | Y | N | Y (multiple, not nested) |
| Paragraph and character styles | Y | Y | Y | Y | P | Paragraph only |
| Object, table, cell styles | Y | P ? | Y | P ? | N | N |
| Nested / GREP styles | Y | N ? | Conditional styles | N | N | N |
| OpenType features | Y | Y | Y | Y | P | N |
| Optical margin alignment | Y | Y | Y | Y | N | N |
| Multi-line paragraph composer | Y | ? | ? | N ? | N | N |
| Baseline grid | Y | Y | Y | Y | N | Y (align to grid) |
| Liquid / alternate / responsive layout | Y | N | P ? | N | Resize only | P (layout adjustment) |
| Data merge | Y | Y (+QR) | P ? | P | Y (Bulk Create) | Y (7.0) |
| Tables | Y | Y | Y | Y basic | P | External app |
| Footnotes / endnotes | Y | Y (+sidenotes) | Y | Y | N | N |
| Cross-references | Y | Y ? | Y ? | Y | N | Index only |
| Index / TOC | Y / Y | Y / Y | Y / Y | P / Y | N | Y / Y |
| Book (multi-document) | Y | Y | Y | N | N | Y |
| ICC, CMYK, spot, overprint preview | Y | Y | Y | Y | P | P (no overprint preview) |
| Preflight | Y live | Y live | Y Job Jackets | Y | N | P (Save for Service Provider) |
| PDF/X export | Y | Y | Y | Y | N | N (via Distiller) |
| EPUB reflow / fixed | Y / Y | ? | Y / Y | N | N | N |
| Interactive PDF | Y | P | P | Y | P | P (links, bookmarks) |
| Tagged PDF / PDF/UA | Y (needs Acrobat fixes) | P ? | Y | P/N ? | P | Tagged (7.0) |
| Scripting / plug-ins | Y | Y (new JS) | Y | Y (Python) | Y (Apps SDK) | Y |
| Collaboration | P (review, InCopy) | N | P ? | N | Y real-time | N |
| AI | Agent beta + Firefly + Auto Style | Gen fill/expand; Claude scripts | Text generation | None | Agent + design model | — |
| IDML | Read/write | Import (+INDD) | Import | Import (limited ?) | Express exports | — |

### 2.3 What a modern user expects beyond PageMaker

1. Unlimited undo and non-destructive everything (effects, crops, live styles).
2. Character, object, table and cell styles; nested or pattern-based styles for pros.
3. Unicode, OpenType features, variable fonts, optical margins, paragraph-level composition.
4. Native tables, footnotes/endnotes, cross-references, text variables, live TOC/index.
5. Transparency, blend modes, effects, vector pen tool, anchored objects.
6. ICC colour management end to end, overprint and separations preview, live preflight.
7. Direct PDF/X export, tagged accessible PDF, EPUB, and often HTML.
8. IDML import as a minimum; INDD import is now a competitive bar (Affinity). **IDML export would be a differentiator** — neither Affinity nor Quark offers it.
9. Multiple page sizes per document, and some form of adaptive re-layout.
10. Templates, brand kits, stock integration; cloud sharing and review links.
11. A scripting/plug-in API — which in 2026 also means an agent-callable tool surface.
12. An AI assistant that acts on the document, not just a text generator.

### 2.4 Pain points = opportunities

- **Word import**: InDesign forum threads report lost footnotes and index markers, vanishing text, mangled style mapping and 5–15-minute imports on books.
- **PDF import**: no major tool yields structured, threaded, editable layouts; Quark and Scribus produce fragmented objects.
- **Price and licensing**: InDesign is subscription-only; Affinity's free-with-account model angered perpetual buyers; Quark markets its perpetual option. Users want a clear, fair core licence and transparent AI pricing.
- **Learning curve**: InDesign's depth intimidates the PageMaker/Publisher crowd.
- **Accessibility**: PDF/UA usually needs remediation in Acrobat afterwards.
- **Print-readiness at the consumer end**: an AI preflight that explains and fixes problems in plain language is valuable.
- **Orphaned Publisher users**: `.pub` import plus Publisher-style templates is timely.

Sources for Part 2:
[InDesign 22.0 announcement](https://community.adobe.com/announcements-670/indesign-22-0-is-here-ai-assistant-check-document-flex-layout-upgrades-and-native-windows-arm-1646117) ·
[InDesign AI Assistant beta](https://community.adobe.com/announcements-670/meet-ai-assistant-beta-in-indesign-22-0-edit-layouts-and-run-multi-step-workflows-just-by-asking-1647709) ·
[InDesign What's New 2025](https://helpx.adobe.com/indesign/using/whats-new/2025.html) ·
[InDesign Auto Style](https://helpx.adobe.com/indesign/using/auto-style-text.html) ·
[CreativePro: Style Packs](https://creativepro.com/format-text-automatically-with-style-packs-in-indesign/) ·
[InDesign generative AI FAQ](https://helpx.adobe.com/indesign/using/generative-ai-faq-indesign.html) ·
[InDesign plans](https://www.adobe.com/products/indesign/plans.html) ·
[InDesign text composition](https://helpx.adobe.com/indesign/using/text-composition.html) ·
[InDesign supported file formats](https://helpx.adobe.com/indesign/using/supported-file-formats.html) ·
[InDesign accessible PDFs](https://helpx.adobe.com/indesign/desktop/interactive-elements-and-forms/forms-and-pdfs/accessible-pdfs.html) ·
[CreativePro: EPUB accessibility in InDesign 2026](https://creativepro.com/epub-accessibility-updates-in-indesign-2026/) ·
[MacRumors: Canva relaunches Affinity free](https://www.macrumors.com/2025/10/31/canva-relaunches-affinity-free-app/) ·
[TechRadar: Affinity "free forever"](https://www.techradar.com/computing/affinity-says-its-new-adobe-rivaling-creative-app-is-free-forever-heres-how-that-really-works) ·
[TidBITS: Canva's Affinity](https://tidbits.com/2025/10/31/canvas-affinity-combines-photo-designer-and-publisher-into-one-free-app/) ·
[Affinity update Sept 2026](https://www.affinity.studio/en/blog/affinity-update-september-2026) ·
[CG Channel: Affinity 3.3](https://www.cgchannel.com/2026/09/canva-releases-affinity-3-3/) ·
[PetaPixel: Affinity iPad](https://petapixel.com/2026/11/02/all-new-free-affinity-app-brings-photo-editing-sketching-and-vectors-to-ipad/) ·
[Affinity Publisher 2 key features](https://affinity.help/publisher2/en-US.lproj/pages/Introduction/keyFeatures.html) ·
[Affinity IDML import](https://affinity.help/publisher2/en-US.lproj/pages/GetStarted/importInDesign.html) ·
[Affinity Claude connector](https://claude.com/connectors/affinity-106b90) ·
[QuarkXPress 2026 press release](https://www.generation-nt.com/communiques-presse/quarkxpress-2026-delivers-advanced-mathematical-publishing-power-for-2064326) ·
[QuarkXPress 2025 Spring update](https://martechseries.com/predictive-ai/ai-platforms-machine-learning/spring-update-of-quarkxpress-2025-provides-new-generative-ai-power-ground-breaking-typography-workflows-and-an-improved-user-experience/) ·
[Capterra: QuarkXPress pricing](https://www.capterra.com/p/178598/QuarkXPress/pricing) ·
[It's FOSS: Scribus 1.6](https://itsfoss.com/news/scribus-1-6-release/) ·
[Wikipedia: Scribus](https://en.wikipedia.org/wiki/Scribus) ·
[UbuntuHandbook: Scribus 1.6.5](https://ubuntuhandbook.org/index.php/2025/12/scribus-1-6-5-released-with-dozens-of-fixes-ubuntu-ppa/) ·
[Canva pricing](https://www.canva.com/pricing/) ·
[Canva Create 2026](https://canva.com/newsroom/news/canva-create-2026-ai) ·
[Fortune: Canva AI 2.0](https://fortune.com/2026/04/16/canva-ai-agentic-design-suite-coo-cliff-obrecht/) ·
[TechCrunch: Canva Design Model](https://techcrunch.com/2025/10/30/canva-launches-its-own-design-model-adds-new-ai-features-to-the-platform/) ·
[BusinessWire: Magic Layers](https://secure.businesswire.com/news/home/20260311951174/en/Canva-Introduces-Magic-Layers-Turning-Static-AI-Outputs-Into-Editable-Designs) ·
[StationeryHQ: Canva to print](https://www.stationeryhq.com/pages/canva-to-print-the-complete-workflow-guide-for-designers-2026) ·
[Adobe Express: MAX 2026 takeaways](https://www.adobe.com/express/learn/blog/takeaways-adobe-max-2026) ·
[Adobe Express CMYK PDF export](https://helpx.adobe.com/express/web/print-and-export/export-pdfs-with-cmyk-color-profile.html) ·
[Microsoft: Publisher retirement](https://support.microsoft.com/en-us/office/microsoft-publisher-will-no-longer-be-supported-after-october-2026-ee6302a2-4bc7-4841-babf-8e9be3acbfd7) ·
[Adobe forum: trouble importing Word](https://community.adobe.com/questions-671/trouble-importing-word-documents-into-indesign-878056) ·
[Adobe forum: footnotes not importing](https://community.adobe.com/questions-671/footnotes-not-importing-from-word-878942) ·
[Adobe forum: Word import corrupts styles](https://community.adobe.com/questions-671/importing-a-word-document-indesign-2023-corrupts-the-paragraph-styes-badly-881636) ·
[Markzware IDMarkz](https://markzware.com/idmarkz/open-indesign-files-illustrator-pdf-affinity-publisher-without-indesign-app-indd-converter-idmarkz-markzware-white-paper/)

---

## Part 3. Page sizes a pro DTP tool should ship

**Rules for the preset table**
- 1 in = 25.4 mm = 72 pt. ISO sizes are defined in mm; US sizes in inches. **Store each preset in its defining unit** and convert exactly; never round A4 to 595 × 842 pt (exact is 595.28 × 841.89), because MediaBox mismatches trip prepress checks.
- Sizes are width × height in portrait unless the size is natively landscape.
- Inch values for metric sizes below are rounded to 2 decimals.

### 3.1 ISO 216 A series (plus DIN 476 oversizes)

| Name | mm | in |
|---|---|---|
| 4A0 | 1682 × 2378 | 66.22 × 93.62 |
| 2A0 | 1189 × 1682 | 46.81 × 66.22 |
| A0 | 841 × 1189 | 33.11 × 46.81 |
| A1 | 594 × 841 | 23.39 × 33.11 |
| A2 | 420 × 594 | 16.54 × 23.39 |
| A3 | 297 × 420 | 11.69 × 16.54 |
| A4 | 210 × 297 | 8.27 × 11.69 |
| A5 | 148 × 210 | 5.83 × 8.27 |
| A6 | 105 × 148 | 4.13 × 5.83 |
| A7 | 74 × 105 | 2.91 × 4.13 |
| A8 | 52 × 74 | 2.05 × 2.91 |
| A9 | 37 × 52 | 1.46 × 2.05 |
| A10 | 26 × 37 | 1.02 × 1.46 |

4A0 and 2A0 come from DIN 476, not ISO 216 itself.
Sources: [papersizes.org A sizes](https://www.papersizes.org/a-paper-sizes.htm) · [Wikipedia: ISO 216](https://en.wikipedia.org/wiki/ISO_216)

### 3.2 ISO 216 B series

| Name | mm | in |
|---|---|---|
| B0 | 1000 × 1414 | 39.37 × 55.67 |
| B1 | 707 × 1000 | 27.83 × 39.37 |
| B2 | 500 × 707 | 19.69 × 27.83 |
| B3 | 353 × 500 | 13.90 × 19.69 |
| B4 | 250 × 353 | 9.84 × 13.90 |
| B5 | 176 × 250 | 6.93 × 9.84 |
| B6 | 125 × 176 | 4.92 × 6.93 |
| B7 | 88 × 125 | 3.46 × 4.92 |
| B8 | 62 × 88 | 2.44 × 3.46 |
| B9 | 44 × 62 | 1.73 × 2.44 |
| B10 | 31 × 44 | 1.22 × 1.73 |

Source: [papersizes.org B sizes](https://www.papersizes.org/b-paper-sizes.htm)

### 3.3 JIS B series (Japan) — larger than ISO B; label as "JIS B5" etc.

| Name | mm | in |
|---|---|---|
| JIS B0 | 1030 × 1456 | 40.55 × 57.32 |
| JIS B1 | 728 × 1030 | 28.66 × 40.55 |
| JIS B2 | 515 × 728 | 20.28 × 28.66 |
| JIS B3 | 364 × 515 | 14.33 × 20.28 |
| JIS B4 | 257 × 364 | 10.12 × 14.33 |
| JIS B5 | 182 × 257 | 7.17 × 10.12 |
| JIS B6 | 128 × 182 | 5.04 × 7.17 |
| JIS B7 | 91 × 128 | 3.58 × 5.04 |
| JIS B8 | 64 × 91 | 2.52 × 3.58 |
| JIS B9 | 45 × 64 | 1.77 × 2.52 |
| JIS B10 | 32 × 45 | 1.26 × 1.77 |

Source: [papersizes.org Japanese sizes](https://www.papersizes.org/japanese-sizes.htm)

### 3.4 ISO 269 C series and envelopes

| Name | mm | in | Fits |
|---|---|---|---|
| C0 | 917 × 1297 | 36.10 × 51.06 | A0 |
| C1 | 648 × 917 | 25.51 × 36.10 | A1 |
| C2 | 458 × 648 | 18.03 × 25.51 | A2 |
| C3 | 324 × 458 | 12.76 × 18.03 | A3 |
| C4 | 229 × 324 | 9.02 × 12.76 | A4 flat |
| C5 | 162 × 229 | 6.38 × 9.02 | A5 / A4 folded once |
| C6 | 114 × 162 | 4.49 × 6.38 | A6 / A4 folded twice |
| C7 | 81 × 114 | 3.19 × 4.49 | A7 |
| C8 | 57 × 81 | 2.24 × 3.19 | |
| C9 | 40 × 57 | 1.57 × 2.24 | |
| C10 | 28 × 40 | 1.10 × 1.57 | |
| DL | 110 × 220 | 4.33 × 8.66 | A4 folded in thirds |
| C6/C5 | 114 × 229 | 4.49 × 9.02 | A4 folded in thirds |
| C7/C6 | 81 × 162 | 3.19 × 6.38 | |
| E4 | 280 × 400 | 11.02 × 15.75 | |

Envelopes are normally shown landscape (DL as 220 × 110).
Sources: [papersizes.io C series](https://papersizes.io/c/) · [Wikipedia: ISO 269](https://en.wikipedia.org/wiki/ISO_269)

### 3.5 ISO 217 untrimmed press sheets (RA, SRA)

| Name | mm | in |
|---|---|---|
| RA0 | 860 × 1220 | 33.86 × 48.03 |
| RA1 | 610 × 860 | 24.02 × 33.86 |
| RA2 | 430 × 610 | 16.93 × 24.02 |
| RA3 | 305 × 430 | 12.01 × 16.93 |
| RA4 | 215 × 305 | 8.46 × 12.01 |
| SRA0 | 900 × 1280 | 35.43 × 50.39 |
| SRA1 | 640 × 900 | 25.20 × 35.43 |
| SRA2 | 450 × 640 | 17.72 × 25.20 |
| SRA3 | 320 × 450 | 12.60 × 17.72 |
| SRA4 | 225 × 320 | 8.86 × 12.60 |

SRA3 is the common digital-press sheet for imposing A4 with bleed. These belong in the *imposition sheet* list, not the page-size list.
Source: [Wikipedia: ISO 217](https://en.wikipedia.org/wiki/ISO_217)

### 3.6 North American office, engineering and architectural

| Name | in | mm | pt | Notes |
|---|---|---|---|---|
| Letter (ANSI A) | 8.5 × 11 | 215.9 × 279.4 | 612 × 792 | |
| Legal | 8.5 × 14 | 215.9 × 355.6 | 612 × 1008 | |
| Tabloid (ANSI B) | 11 × 17 | 279.4 × 431.8 | 792 × 1224 | |
| Ledger | 17 × 11 | 431.8 × 279.4 | 1224 × 792 | Tabloid in landscape |
| Executive | 7.25 × 10.5 | 184.15 × 266.7 | 522 × 756 | Older sources: 7.5 × 10 |
| Statement / Half Letter | 5.5 × 8.5 | 139.7 × 215.9 | 396 × 612 | |
| Junior Legal | 5 × 8 | 127 × 203.2 | 360 × 576 | Often shown landscape |
| Government Letter | 8 × 10.5 | 203.2 × 266.7 | 576 × 756 | papersizes.org says 8 × 10 |
| Government Legal / Folio | 8.5 × 13 | 215.9 × 330.2 | 612 × 936 | |
| ANSI C | 17 × 22 | 431.8 × 558.8 | 1224 × 1584 | |
| ANSI D | 22 × 34 | 558.8 × 863.6 | 1584 × 2448 | |
| ANSI E | 34 × 44 | 863.6 × 1117.6 | 2448 × 3168 | |
| Arch A | 9 × 12 | 228.6 × 304.8 | 648 × 864 | |
| Arch B | 12 × 18 | 304.8 × 457.2 | 864 × 1296 | |
| Arch C | 18 × 24 | 457.2 × 609.6 | 1296 × 1728 | |
| Arch D | 24 × 36 | 609.6 × 914.4 | 1728 × 2592 | |
| Arch E | 36 × 48 | 914.4 × 1219.2 | 2592 × 3456 | |
| Arch E1 | 30 × 42 | 762 × 1066.8 | 2160 × 3024 | |

Sources: [papersizes.org US sizes](https://www.papersizes.org/us-paper-sizes.htm) · [Wikipedia: Paper size](https://en.wikipedia.org/wiki/Paper_size#North_American_paper_sizes)

### 3.7 US envelopes

| Name | in (W × H) | mm |
|---|---|---|
| #6¾ | 6.5 × 3.625 | 165.1 × 92.1 |
| #7¾ Monarch | 7.5 × 3.875 | 190.5 × 98.4 |
| #9 | 8.875 × 3.875 | 225.4 × 98.4 |
| #10 (business) | 9.5 × 4.125 | 241.3 × 104.8 |
| #11 | 10.375 × 4.5 | 263.5 × 114.3 |
| #12 | 11 × 4.75 | 279.4 × 120.7 |
| #14 | 11.5 × 5 | 292.1 × 127.0 |
| A2 | 5.75 × 4.375 | 146.1 × 111.1 |
| A6 | 6.5 × 4.75 | 165.1 × 120.7 |
| A7 | 7.25 × 5.25 | 184.2 × 133.4 |
| A9 | 8.75 × 5.75 | 222.3 × 146.1 |
| A10 | 9.5 × 6 | 241.3 × 152.4 |
| Catalog 6 × 9 | 9 × 6 | 228.6 × 152.4 |
| Catalog 9 × 12 | 12 × 9 | 304.8 × 228.6 |
| Catalog 10 × 13 | 13 × 10 | 330.2 × 254 |

Source: [papersizes.org US envelopes](https://www.papersizes.org/us-envelope-sizes.htm) (A10 and catalog rows are industry convention).

### 3.8 Book trim sizes

**Amazon KDP paperback (official page).** Bleed page size = trim width + 0.125 in, trim height + 0.25 in (no bleed on the spine edge).

| Trim (in) | Trim (mm) | With bleed (in) | Max pages (B/W, white) |
|---|---|---|---|
| 5 × 8 | 127 × 203.2 | 5.125 × 8.25 | 828 |
| 5.06 × 7.81 | 128.5 × 198.4 | 5.185 × 8.06 | 828 |
| 5.25 × 8 | 133.4 × 203.2 | 5.375 × 8.25 | 828 |
| 5.5 × 8.5 | 139.7 × 215.9 | 5.625 × 8.75 | 828 |
| 6 × 9 | 152.4 × 228.6 | 6.125 × 9.25 | 828 |
| 6.14 × 9.21 | 156 × 233.9 | 6.265 × 9.46 | 828 |
| 6.69 × 9.61 | 169.9 × 244.1 | 6.815 × 9.86 | 828 |
| 7 × 10 | 177.8 × 254 | 7.125 × 10.25 | 828 |
| 7.44 × 9.69 | 189 × 246.1 | 7.565 × 9.94 | 828 |
| 7.5 × 9.25 | 190.5 × 235 | 7.625 × 9.5 | 828 |
| 8 × 10 | 203.2 × 254 | 8.125 × 10.25 | 828 |
| 8.25 × 6 (landscape) | 209.6 × 152.4 | 8.375 × 6.25 | 800 |
| 8.25 × 8.25 | 209.6 × 209.6 | 8.375 × 8.5 | 800 |
| 8.5 × 8.5 | 215.9 × 215.9 | 8.625 × 8.75 | 590 |
| 8.5 × 11 | 215.9 × 279.4 | 8.625 × 11.25 | 590 |
| 8.27 × 11.69 (A4) | 210 × 297 | 8.395 × 11.94 | 780 |

- Minimum 24 pages. KDP hardcover trims: 5.5 × 8.5, 6 × 9, 6.14 × 9.21, 7 × 10, 8.25 × 11 (75–550 pages).
- KDP Japan adds (mm): 103 × 182, 105 × 173, 112 × 174, 127 × 188, 128 × 182, 148 × 210, 152 × 218, 152 × 227, 182 × 257, 182 × 206, 210 × 257, 210 × 297.

Source: [KDP: trim size, bleed and margins](https://kdp.amazon.com/en_US/help/topic/GVBQ3CMEQW3W2VL6)

**IngramSpark** **[unverified — official page returned 403]**. Confirmed by third parties: 5 × 8, 5.5 × 8.5, 6 × 9, 6.14 × 9.21, 7 × 10, 8 × 10, 8.5 × 11, 5.83 × 8.27 (A5). Also believed offered: 4 × 6, 4.25 × 7, 4.37 × 7 (mass market), 5.06 × 7.81, 5.25 × 8, 6.69 × 9.61, 7.44 × 9.69, 7.5 × 9.25, 8 × 8, 8.25 × 11, 8.5 × 8.5, A4, 11 × 8.5 landscape. Custom paperback trims 4–8.5 in wide, 6–11 in tall. Bleed 0.125 in. **Check against the IngramSpark File Creation Guide before shipping.**
Source: [Tortora: IngramSpark trim sizes](https://danieljtortora.com/blog/ingramspark-book-trim-sizes)

**Lulu** **[partly unverified]**

| Lulu name | in | mm |
|---|---|---|
| Pocket Book | 4.25 × 6.875 | 108 × 175 |
| Novella | 5 × 8 | 127 × 203 |
| Digest | 5.5 × 8.5 | 140 × 216 |
| A5 | 5.83 × 8.27 | 148 × 210 |
| US Trade | 6 × 9 | 152.4 × 228.6 |
| Royal | 6.14 × 9.21 | 156 × 234 |
| Comic | 6.625 × 10.25 | 168 × 260 |
| Executive | 7 × 10 | 178 × 254 |
| Crown Quarto (Lulu) | 7.5 × 9.25 | 191 × 235 |
| Small Square | 7.5 × 7.5 | 191 × 191 |
| Square | 8.5 × 8.5 | 216 × 216 |
| US Letter / Landscape | 8.5 × 11 / 11 × 8.5 | 216 × 279 |
| A4 / A4 Landscape | 8.27 × 11.69 | 210 × 297 |
| Small Landscape | 9 × 7 | 229 × 178 |

Lulu's "Crown Quarto" is not the UK Crown Quarto (189 × 246 mm). Lulu asks for 0.125 in bleed and a 0.5 in safety margin.
Source: [Lulu: choosing the right book size](https://blog.lulu.com/choosing-the-right-book-size/)

**Blurb** (nominal): Mini Square 5 × 5, Small Square 7 × 7, Standard Portrait 8 × 10, Standard Landscape 10 × 8, Large Square 12 × 12, Large Landscape 13 × 11; trade 5 × 8, 6 × 9, 8 × 10. Exact product specs differ slightly.
Sources: [Blurb book dimensions](https://www.blurb.co.uk/book-dimensions) · [Blurb: choosing trim size](https://ca.blurb.com/blog/choosing-best-trim-size/)

**UK and traditional**

| Name | mm | in |
|---|---|---|
| A-format paperback | 110 × 178 | 4.33 × 7.01 |
| B-format paperback | 129 × 198 | 5.08 × 7.80 |
| C-format / trade paperback | 135 × 216 | 5.31 × 8.50 |
| Demy (modern UK) | 138 × 216 | 5.43 × 8.50 |
| Royal | 156 × 234 | 6.14 × 9.21 |
| Crown Quarto (UK) | 189 × 246 | 7.44 × 9.69 |
| US mass-market paperback | 108 × 175 | 4.25 × 6.875 |

Older imperial octavo/quarto values vary by source; ship only the modern values above.
Sources: [publishing.co.uk: standard UK book sizes](https://publishing.co.uk/guides/standard-book-sizes-uk/) · [papersizes.io books](https://papersizes.io/books) · [Wikipedia: Book size](https://en.wikipedia.org/wiki/Book_size)

### 3.9 Comics, magazines, newspapers

| Name | mm | in |
|---|---|---|
| US comic (modern) | 168 × 260 | 6.625 × 10.25 |
| US magazine | 213 × 276 | 8.375 × 10.875 |
| Broadsheet (UK) | 375 × 597 | 14.8 × 23.5 |
| Broadsheet (US) | 381 × 578 | 15 × 22.75 |
| Berliner | 315 × 470 | 12.4 × 18.5 |
| Tabloid / compact | 280 × 430 | 11.0 × 16.9 |

Newspaper sizes are typical values, not true standards.
Sources: [papersizes.org newspaper sizes](https://www.papersizes.org/newspaper-sizes.htm) · [Wikipedia: Newspaper format](https://en.wikipedia.org/wiki/Newspaper_format)

### 3.10 East Asian local sizes (optional regional pack)

| Name | mm |
|---|---|
| Shiroku-ban (book) | 127 × 188 |
| Kiku-ban | 151 × 227 |
| AB-ban | 210 × 257 |
| Bunko | 105 × 148 (A6) |
| Shinsho | about 103 × 182 |
| China 16K / large 16K | 185 × 260 / 210 × 285 |
| China 32K / large 32K | 130 × 184 / 140 × 203 |
| Taiwan 16K | 197 × 273 |
| Korea 4×6-pan / Shinguk-pan | 128 × 188 / 152 × 225 **[unverified]** |

Microsoft's "PRC 16K/32K" driver sizes (146 × 215, 97 × 151) differ from these book trims.
Sources: [papersizes.io Chinese sizes](https://papersizes.io/chinese) · [Microsoft: paper sizes](https://learn.microsoft.com/en-ie/windows/win32/intl/paper-sizes)

### 3.11 Everyday and commercial print (industry conventions)

| Category | Presets |
|---|---|
| Square (in) | 4 × 4, 5 × 5, 6 × 6, 8 × 8, 8.5 × 8.5, 10 × 10, 12 × 12 |
| Square (mm) | 148 × 148, 200 × 200, 210 × 210, 300 × 300 |
| Small portrait (in) | 4 × 5, 4 × 6, 5 × 7, 8 × 10, 11 × 14, 16 × 20 |
| Photo (cm) | 9 × 13, 10 × 15, 13 × 18, 20 × 30 |
| Business card | US 3.5 × 2 in (88.9 × 50.8 mm); EU 85 × 55 mm; ISO/IEC 7810 ID-1 85.60 × 53.98 mm; Japan 91 × 55 mm; China 90 × 54 mm |
| Postcard | US 4 × 6 in; A6; USPS postcard-rate range 3.5 × 5 to 4.25 × 6 in |
| Flyer / rack card | Letter, Half Letter, A4, A5, A6, DL flyer 99 × 210 mm, rack card 4 × 9 in |
| Poster | 11 × 17, 18 × 24, 24 × 36, 27 × 40 in (one-sheet); A3–A0; B1, B2 |
| Greeting card (folded) | US A2 4.25 × 5.5, A6 4.5 × 6.25, A7 5 × 7 in; UK A6, A5, 150 × 150 mm |
| Media inserts | CD booklet 120 × 120 mm; DVD wrap about 273 × 183 mm |
| Bookmark | 2 × 6 in; 50 × 150 mm |
| Folded leaflets | Tri-fold Letter, tri-fold A4, bi-fold A4/A3 (panel guides needed) |

### 3.12 Screen and digital (px)

| Preset | px |
|---|---|
| HD / FHD / QHD / 4K | 1280 × 720 / 1920 × 1080 / 2560 × 1440 / 3840 × 2160 |
| Presentation 16:9 / 4:3 | 1920 × 1080 / 1024 × 768 |
| Instagram square / portrait / story | 1080 × 1080 / 1080 × 1350 / 1080 × 1920 |
| Facebook post / cover | 1200 × 630 / 851 × 315 |
| X post / header | 1600 × 900 / 1500 × 500 |
| LinkedIn post / banner | 1200 × 627 / 1584 × 396 |
| YouTube thumbnail | 1280 × 720 |
| Pinterest pin | 1000 × 1500 |

Platform sizes change often; keep this list in an updatable data file.
Sources: [Sked Social: Instagram sizes](https://skedsocial.com/blog/best-instagram-image-and-video-size-recommendations) · [Metricool: Instagram sizes](https://metricool.com/instagram-image-size/)

### 3.13 Bleed, slug, margins, orientation

- **Bleed**: default 3 mm for metric presets, 0.125 in for imperial. Offer 5 mm and 0.25 in for large format and packaging. For books, bleed applies to top, bottom and outside only, never the binding edge.
- **Slug**: default 0; suggest 0.5 in / 12.7 mm when enabled.
- **Margins**: default 0.5 in / 12.7 mm (20 mm for A4 office documents). Safe zone for small items: at least 3 mm inside trim, 5 mm preferred.
- **KDP inside (gutter) margin by page count** — make this a book profile that recalculates automatically:

  | Pages | Inside margin |
  |---|---|
  | 24–150 | 0.375 in (9.6 mm) |
  | 151–300 | 0.5 in (12.7 mm) |
  | 301–500 | 0.625 in (15.9 mm) |
  | 501–700 | 0.75 in (19.1 mm) |
  | 701–828 | 0.875 in (22.3 mm) |

  KDP outside/top/bottom: at least 0.25 in without bleed, 0.375 in with bleed.
- **Orientation**: store presets in their canonical orientation with a flag; toggling swaps width and height and keeps the name. Natively landscape presets (Ledger, envelopes, screens) stay landscape. Squares have no toggle.
- **Facing pages** need a binding edge (left for LTR, right for RTL and vertical CJK) and mirrored inside/outside margins.
- **PDF boxes**: MediaBox, BleedBox, TrimBox (and ArtBox/CropBox as needed) must be written from these values.

**Where sources disagree**: Government Letter (8 × 10 vs 8 × 10.5); Executive (7.25 × 10.5 vs 7.5 × 10); A-format paperback (110 vs 111 mm); traditional Demy/Royal/Crown values; China 16K/32K book trims vs Microsoft driver sizes; comic height (10.25 vs 10.1875 in); KDP lists the 5.5 × 8.5 bleed width as 5.626 (a typo for 5.625).

---

## Part 4. AI document understanding and layout technology

### 4.1 The pipeline in one view

```
Input file
  ├─ DOCX ──────────────► OOXML reader (styles, numbering, footnotes, tables, images)
  ├─ DOC / RTF / ODT ──► LibreOffice headless ► DOCX ► same reader
  ├─ MD / TXT ─────────► Markdown parser / plain-text heuristics
  ├─ PDF (born digital) ► text layer + geometry (PDFium) + struct tree if tagged
  └─ PDF scan / image ─► layout + OCR model (local VLM or cloud API)
        │
        ▼
  Block list with geometry, fonts, provenance
        │   rules first: running heads, page numbers, de-hyphenation, list detection
        ▼
  LLM semantic pass (labels and links by block ID only — never rewritten text)
        ▼
  Canonical semantic document (stories, roles, notes, figures, tables)
        ▼
  Style mapping (roles → paragraph/character styles of a chosen template)
        ▼
  Layout engine (line breaking, pagination, floats, footnotes) at the chosen page size
        ▼
  Editable frames + threads on pages  ◄── user overrides feed back into layout
```

### 4.2 PDF parsing

**Low-level libraries**

| Library | Language | Licence | Notes |
|---|---|---|---|
| PDFium | C++ | BSD-3/Apache-2.0 **[bk]** | Chrome's engine; robust; character-level positions; struct-tree API; Rust binding `pdfium-render` |
| pdf.js | JS | Apache-2.0 | Runs in a webview; exposes text runs and marked content; slower |
| MuPDF / PyMuPDF | C / Python | **AGPL-3.0 or commercial** | Fastest and richest; licence is a blocker for a closed app unless bought |
| pdfminer.six / pdfplumber | Python | MIT | Good geometry and tables; slow |
| Poppler | C++ | **GPL** | Avoid linking |

Tagged PDFs (exported from Word or InDesign with tags) carry headings, lists, tables and reading order almost for free, but tags are often missing or wrong: read them, then validate against geometry.

**Structure and OCR pipelines (open)**

| System | Licence | Notes |
|---|---|---|
| **IBM Docling** | MIT; Granite-Docling-258M Apache-2.0 | Layout model + TableFormer + reading order + optional OCR; outputs `DoclingDocument` with roles and provenance. Best permissive end-to-end option. Python |
| **PaddleOCR-VL 1.5/1.6, PP-StructureV3** | Apache-2.0 (verify weights) | Layout and reading order in one network, then a 0.9B recogniser. 96.34 on OmniDocBench v1.6. Strong, small, permissive: good local default |
| **MinerU 2.5 / 4.x** | Custom "Apache-2.0 with additional conditions" (was AGPL) | 95.75 on OmniDocBench; also parses DOC/DOCX/RTF/ODT. Read the licence thresholds |
| **Marker / Surya / Chandra** (Datalab) | Weights: modified OpenRAIL-M, free only under $5M ($2M for Chandra) revenue, not for competitors | Chandra 2 tops olmOCR-bench (85.9). **Licensing risk** |
| **dots.ocr / dots.mocr** | MIT or MIT-plus-terms (conflicting) | 3B single model; 90.77 OmniDocBench |
| **olmOCR 2** | Apache-2.0 **[unverified]** | 7B; text-oriented, no layout boxes |
| **Nougat** | Weights CC-BY-NC **[unverified]** | Superseded; non-commercial |
| **Unstructured** | Apache-2.0 | RAG-oriented chunks, not faithful layout |

**Cloud APIs**

| API | Structure output | Indicative price |
|---|---|---|
| Azure Document Intelligence Layout | Roles incl. pageHeader, pageFooter, pageNumber, footnote; sections; tables; figures | Per page |
| Google Document AI layout parser | Layout blocks with heading ancestry | Per page |
| AWS Textract LAYOUT | Title, header, footer, page number, list, table, figure blocks in reading order | Per page |
| Mistral OCR | Markdown + images | About $1–4 per 1k pages |
| LlamaParse v2 | Tiered agentic parsing | Up to about $28 per 1k pages |
| Frontier vision LLMs on page images | Free-form with structured output | Tens of dollars per 1k pages for full transcription; risk of plausible invented text |

**Benchmarks**
- **OmniDocBench** (v1.6/1.7): the de facto end-to-end benchmark. Specialist 1B models score 95–97; Gemini 3 Pro 92.91, GPT-5.2 86.59, Marker 78.44. Top scores are within noise; a 2026 paper warns of saturation and contamination.
- **olmOCR-bench**: 1,403 PDFs, 7,010 pass/fail checks (reading order, tables, maths, header/footer removal).
- **Neither measures what re-layout needs most**: role accuracy for headers/footers/footnotes, caption-to-figure linking, list nesting, cross-page paragraph joins. **Build an in-house evaluation set.**

**Still weak everywhere**: merged-cell and multi-page tables, footnote mark-to-body linking, magazine-style multi-column reading order, and telling decorative from content images.

### 4.3 DOCX, DOC, RTF, ODT, Markdown, text

| Tool | Language | Licence | Use |
|---|---|---|---|
| Custom OOXML reader | Rust | own | Full control of styles, numbering, footnotes, fields, tracked changes. `docx-rust` parses; `docx-rs` mainly writes |
| Mammoth | JS/Python/Java | BSD-2 **[bk]** | Semantic DOCX→HTML via style maps; discards visual formatting. Good reference for the "structure, not looks" stance |
| python-docx | Python | MIT | Weak on fields, footnotes, numbering |
| docx4j / Apache POI | Java | Apache-2.0 | Most complete OOXML models; POI is one of few native `.doc` readers |
| **LibreOffice headless** | C++ | MPL-2.0 | Best normaliser for `.doc`, `.rtf`, `.odt`, `.wpd`, `.pub` (limited) → DOCX. About 300 MB; one profile per worker |
| Pandoc | Haskell | **GPL-2+** | Many readers; use only as a separate process, with legal review |
| pulldown-cmark / comrak | Rust | MIT | Markdown; treat headings and lists as authoritative |

DOCX is the *easy* input: paragraph styles and outline levels state the structure. The hard cases are documents formatted by hand (bold 14 pt "headings", typed numbers, tabs and spaces for layout) — that is where the semantic pass earns its keep.

### 4.4 Canonical document model

| Candidate | Good | Bad |
|---|---|---|
| Pandoc AST | Stable, many converters | No geometry or provenance; weak figure/caption semantics |
| DoclingDocument | Roles, provenance (page + bbox), body vs page furniture, caption links | Python schema, not built for editing or styling |
| JATS / DocBook | Rich scholarly/book semantics | Verbose, poor fit for flyers and magazines |
| ProseMirror / Lexical | Built for editing, transactions, collaboration | No pages, frames, floats |
| Typst content tree | Same model as a layout engine | Internal, unstable |

**Recommendation: own versioned schema with three layers.**
1. **Semantic**: stories made of blocks (heading with level, paragraph, list item with nesting, table, figure, caption, footnote, quote, code, equation) and inlines (emphasis, links, note references, inline images).
2. **Provenance**: source file, page, bounding box, confidence, and which rule or model set each label — powers "show original" and review of low-confidence items.
3. **Presentation**: style assignment, layout intent and user overrides.

Stable block IDs throughout, so layout results, AI edits and undo all refer to the same things.

### 4.5 LLM semantic pass

- **Send compact page descriptions**, not raw pages: block ID, first ~100 characters, bounding box, font size/weight, plus a page thumbnail where useful.
- **Ask for labels and links only**: role per block ID, corrected order as a list of IDs, caption→figure and note-mark→note pairs, "join with next block" flags. Never accept rewritten text; this removes the invented-content failure.
- **Rules first**: running heads and page numbers (repeated position + text, incrementing numbers), de-hyphenation (dictionary handles most), list markers, font-size clustering into heading levels. Use the LLM to break ties and handle the irregular cases.
- **Structured output** with a JSON schema; validate that every returned ID exists and none is lost.
- **Cost**: ID-only tagging is roughly 10× cheaper than transcription because output is tiny.
- **Local vs cloud**: local small VLM for OCR/layout (privacy, offline); cloud LLM for the semantic pass with a smaller local model as fallback. Expose as a user choice.
- **Confidence and review**: surface low-confidence labels in an import review panel rather than guessing silently.

### 4.6 Layout and typesetting engines

| Engine | Language | Licence | Fit |
|---|---|---|---|
| **Typst** 0.15 | Rust | Apache-2.0 | Best open reference: flow into regions, columns, floats, footnotes, widow/orphan control, optimised justification, incremental compilation. **No threaded frames, no wrap around arbitrary shapes, no PDF/X; unstable API** |
| TeX / LuaTeX | C/Lua | various | Gold standard for paragraphs; batch-only; reference |
| SILE | Lua/Rust | MIT | Frame-based with Knuth–Plass; niche |
| Paged.js | JS | MIT | CSS paged media polyfill; slow and fragile on long documents |
| Vivliostyle | JS | **AGPL** **[unverified]** | Good CSS paged media; licence risk |
| WeasyPrint / Prince | Python / closed | BSD / commercial | Output engines, no editing model |
| Scribus | C++ | **GPL** | Reference only |
| **Custom engine** | Rust | own | Most work, full control; needed for InDesign-style editing |

**Building blocks (all permissive)**
- **Shaping**: HarfBuzz, or HarfRust (Rust port now used by Parley).
- **Line-break opportunities and segmentation**: ICU4X (`icu_segmenter`).
- **Paragraph layout / editing helpers**: Parley; cosmic-text.
- **Line breaking**: Knuth–Plass must be implemented in-house (no maintained standalone Rust crate; `tex-linebreak` in JS and Typst's `linebreak.rs` are references).
- **Hyphenation**: `hypher` (Liang patterns, permissive).
- **Constraints**: Cassowary/kiwi for alignment and frame relationships, not text flow.
- **Rasterising**: Skia/CanvasKit, Vello (`vello_cpu`/hybrid usable; main GPU crate still maturing), tiny-skia.

**Problems to solve regardless of engine**
- Float placement (figures/tables near their reference) as a cost search, not just a queue.
- Footnotes on the same page as their reference, with split-to-next-page fallback; this couples page breaking to line breaking.
- Widows, orphans, keep-with-next as penalties in page breaking.
- Column balancing by binary search on height.
- Text wrap around shapes: per-line available-width intervals fed to the line breaker.
- Baseline grid and vertical justification.

### 4.7 Keeping the result editable

| Model | Good | Bad |
|---|---|---|
| Flow (Word, Typst, CSS) | Re-layout to any size is trivial | No dragging boxes; manual tweaks are lost |
| Frame/thread (InDesign, PageMaker) | Precise, familiar | Changing page size breaks the layout |
| **Hybrid (recommended)** | Semantic stories + frames *derived* by the layout engine + user edits stored as **overrides** | Override rules need careful design |

**How it works**
1. The engine lays the story into per-page column regions from the master page.
2. Each region becomes a real text frame threaded to the next; figures and tables become anchored frames.
3. A user edit records an override: *pinned* (fixed position/size), *anchored* (relative to a paragraph), or *auto* (engine decides).
4. On page-size change, auto items re-flow; anchored items follow their paragraph; pinned items are re-mapped proportionally and flagged for review.
5. Incremental performance: cache shaped runs per paragraph and line breaks per (paragraph, width); re-paginate from the first changed page. Targets: under 16 ms for a keystroke within a paragraph, under 200 ms to re-flow 100 pages, off the UI thread.

This is PageMaker's 1996 "layout adjustment" idea rebuilt on semantics instead of guide geometry.

### 4.8 PDF output and prepress

| Library | Licence | PDF/X | Tagged / UA | Notes |
|---|---|---|---|---|
| **krilla** (Typst backend) | MIT/Apache | Not listed | PDF/UA-1, PDF/A-1…4 | High level; font subsetting |
| **pdf-writer** | MIT/Apache | By hand | Manual | Low level, fast |
| PDFlib | Commercial | X-1a…X-6 | Yes | Industry standard; paid |
| iText | **AGPL**/commercial | Yes | Yes | Licence risk |
| Ghostscript | **AGPL**/commercial | Conversion | — | Licence risk |
| Skia PDF | BSD-3 | No | Basic | RGB-centric |

- **No mature permissive library writes PDF/X-4.** Plan to build it: OutputIntent with ICC profile, CMYK and spot (Separation/DeviceN) colours, Trim/Bleed boxes, embedded subset fonts, on pdf-writer or as a contribution to krilla.
- PDF/X-1a needs transparency flattening — hard; defer or license PDFlib.
- **Colour**: LittleCMS 2 (MIT) or `qcms`.
- **Validation**: veraPDF for PDF/A and PDF/UA; Acrobat Preflight or callas pdfToolbox for PDF/X.
- **PANTONE libraries are licensed**; shipping them needs an agreement with Pantone **[bk]**. Open alternatives or user-imported swatch files (ASE/ACB) are the fallback.

### 4.9 App shell and rendering

| Option | Good | Bad |
|---|---|---|
| **Tauri 2** | Small install; Rust core in-process | Webview differs per OS (WebView2, WKWebView, WebKitGTK); WebGPU support varies; Linux is weakest |
| **Electron** | One Chromium everywhere; consistent rendering and WebGPU; huge ecosystem | 150 MB+; more memory; Rust core as a native addon |
| Qt 6 | Native performance; mature print/colour | LGPL/commercial; C++; smaller talent pool |
| Pure Rust UI (egui, iced, Xilem, Slint) | One language | Immature for complex DTP chrome |

**Rule that matters more than the shell**: the page must be drawn by the app's own engine from the same shaped glyph runs used for PDF output. Never rely on browser text layout for page content, or screen and print will disagree.

### 4.10 Licensing risk register

| Component | Licence | Risk for a closed commercial app |
|---|---|---|
| MuPDF / PyMuPDF | AGPL or commercial | High — buy or avoid |
| iText, Ghostscript | AGPL or commercial | High |
| Vivliostyle | AGPL **[unverified]** | High |
| Poppler, Scribus | GPL | High if linked; reference only |
| Pandoc | GPL-2+ | Medium — separate process; legal review |
| Qt | LGPL/GPL/commercial | Medium |
| Marker / Surya / Chandra weights | Revenue-gated, no competitors | High at scale |
| MinerU | Apache-based with conditions | Medium — read thresholds |
| dots.mocr | MIT vs MIT-plus | Medium — verify |
| Nougat weights | CC-BY-NC **[unverified]** | High |
| PANTONE colour libraries | Proprietary | Needs a licence |
| Docling, PaddleOCR, PDFium, pdf.js, Typst, krilla, pdf-writer, Parley, HarfBuzz, hypher, ICU4X, LittleCMS, Tauri, Electron | MIT/Apache/BSD/Unicode | Low |

Sources for Part 4:
[OmniDocBench README](https://raw.githubusercontent.com/opendatalab/OmniDocBench/main/README.md) ·
[OmniDocBench paper](https://arxiv.org/html/2412.07626v2) ·
[Benchmark saturation paper](https://arxiv.org/html/2605.07492) ·
[olmOCR-bench](https://benchmarklist.com/benchmarks/olmocr_bench/) ·
[olmOCR ACL demo](https://aclanthology.org/2026.acl-demo.62.pdf) ·
[Chandra](https://github.com/datalab-to/chandra) ·
[Datalab licensing](https://documentation.datalab.to/docs/on-prem/overview) ·
[MinerU](https://github.com/opendatalab/MinerU) ·
[PaddleOCR-VL paper](https://arxiv.org/html/2601.21957v2) ·
[PaddleOCR-VL-1.5 model card](https://huggingface.co/PaddlePaddle/PaddleOCR-VL-1.5) ·
[dots.mocr](https://huggingface.co/rednote-hilab/dots.mocr/blob/main/README.md) ·
[Granite-Docling](https://huggingface.co/ibm-granite/granite-docling-258M) ·
[Docling paper](https://arxiv.org/abs/2408.09869v4) ·
[DoclingDocument paper](https://arxiv.org/html/2501.17887v1) ·
[PyMuPDF licence](https://pymupdf.readthedocs.io/en/latest/about.html) ·
[Unstructured partitioning](https://unstructured.readthedocs.io/en/latest/core/partition.html) ·
[Azure Document Intelligence markdown elements](https://learn.microsoft.com/en-us/azure/ai-services/document-intelligence/concept/markdown-elements) ·
[Google Document AI layout parser](https://docs.cloud.google.com/document-ai/docs/layout-parse-chunk) ·
[AWS Textract layout](https://docs.aws.amazon.com/textract/latest/dg/layoutresponse.html) ·
[Mistral OCR](https://docs.mistral.ai/models/ocr-3-25-12) ·
[Mistral pricing](https://mistral.ai/pricing/api/) ·
[LlamaParse pricing](https://developers.llamaindex.ai/llamaparse/general/pricing/) ·
[LlamaIndex: LlamaParse vs LLMs](https://www.llamaindex.ai/agents/llamaparse-vs-gpt-claude-and-gemini-for-pdf-parsing-2026) ·
[Mammoth README](https://raw.githubusercontent.com/mwilliamson/mammoth.js/master/README.md) ·
[docx-rust](https://docs.rs/docx-rust) ·
[Pandoc manual](https://pandoc.org/MANUAL) ·
[Pandoc 3.8 changelog](https://hackage.haskell.org/package/pandoc-3.8/src/changelog.md) ·
[LibreOffice parallel conversion](https://ask.libreoffice.org/t/convert-to-commands-in-parallel-possible/90182) ·
[unoserver](https://github.com/unoconv/unoserver) ·
[Typst 0.15 changelog](https://typst.app/docs/changelog/0.15.0/) ·
[Typst 0.15 blog](https://typst.app/blog/2026/typst-0.15) ·
[Typst linebreak.rs](https://docs.rs/crate/typst/0.12.0/source/src/layout/inline/linebreak.rs) ·
[Typst PDF reference](https://typst.app/docs/reference/pdf/) ·
[tex-linebreak](https://npmjs.com/package/tex-linebreak) ·
[bramstein/typeset](https://github.com/bramstein/typeset/) ·
[Parley](https://github.com/linebender/parley) ·
[Linebender update](https://linebender.org/blog/tmil-25/) ·
[hypher](https://laurmaedje.github.io/posts/hypher) ·
[SILE 0.15](https://github.com/sile-typesetter/sile/releases/tag/v0.15.0) ·
[Paged.js](https://pagedjs.org/posts/en/a-new-chapter-in-paged.js-life/) ·
[Vivliostyle footnotes](https://docs.vivliostyle.org/en/cookbook/footnotes/) ·
[CSS GCPM 3](https://www.w3.org/TR/css-gcpm-3/) ·
[vello_gpu](https://docs.rs/vello_gpu) ·
[krilla](https://github.com/LaurenzV/krilla) ·
[Skia PDF/X discussion](https://groups.google.com/g/skia-discuss/c/ze7IAEH5YkA) ·
[PDFlib: PDF/X output intents](https://pdflib.com/pdf-knowledge-base/pdfx-output-intents) ·
[Quarto: PDF accessibility and standards](https://quarto.org/docs/blog/posts/2026-03-05-pdf-accessibility-and-standards) ·
[Figma: WebGPU rendering](https://www.figma.com/blog/figma-rendering-powered-by-webgpu/) ·
[Tauri issue 5889](https://github.com/tauri-apps/tauri/issues/5889) ·
[Tauri vs Electron comparison](https://betterstack.com/community/guides/scaling-nodejs/tauri-vs-electron-vs-deno-vs-electrobun/) ·
[Shopify: WebGPU and Skia](https://shopify.engineering/webgpu-skia-web-graphics)

---

## Part 5. Things to verify before relying on them

1. PageMaker specifics marked **[bk]** — especially numeric limits (999 pages, 42 in, type size range) and which version introduced what — against the PageMaker 7.0 User Guide.
2. IngramSpark and Lulu trim lists against their official guides.
3. Licences of model weights at the time of integration (PaddleOCR-VL, MinerU thresholds, dots.mocr, olmOCR).
4. InDesign 22.0 AI Assistant details and which models it uses.
5. Affinity, Quark and Scribus cells marked `?` in the comparison table.
6. PANTONE licensing terms for shipping colour libraries.
7. Whether pdf-writer exposes everything needed for PDF/X-4 output intents.
