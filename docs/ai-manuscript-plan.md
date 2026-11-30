# Manuscript autopilot: plan

_Owner request, 2026-11-30: "The user just uploads the manuscript; the AI reads and understands everything, categorises it properly, explains words that need explaining at the bottom of the page, applies the right conventions (italics etc.), can go online to learn how manuscripts like this are typeset, and then lays everything out automatically in the chosen style."_

This plan turns that into concrete work on top of what already exists. Task IDs are `MAN-xx` and are tracked in [`TODO.md`](./TODO.md#manuscript-autopilot-man).

## 1. What the user sees

1. **Drop a manuscript** (DOCX, PDF, ODT, RTF, Markdown or text). That much already works today.
2. A short **"Typeset this manuscript"** sheet appears, with sensible defaults already picked by the AI:
   - **What it is:** novel, memoir, non-fiction, academic, poetry, children's, cookbook or report. The AI guesses; the user can change it.
   - **Trim size:** 5 × 8, 5.5 × 8.5, 6 × 9, A5, Royal, A4 or Letter.
   - **House style:** Chicago (default for books), Oxford/New Hart's, APA, MLA, or "Research online".
   - **Notes:** footnotes, endnotes per chapter, endnotes at the back, or a glossary.
   - **How bold the AI may be:** *Only structure* (headings, lists, breaks), *Structure and typography*, or *Full editor's pass* (also suggests glosses, italics and consistency fixes, always as suggestions).
3. **One click: Typeset.** A progress line shows each stage: reading, understanding, applying the style, laying out, checking.
4. A **Manuscript report** opens next to the pages. It lists everything that was detected and applied, grouped, each with a toggle and "Show me". Examples: "37 chapter headings", "12 scene breaks → ornament", "48 foreign words → italic", "9 terms → footnote glosses (suggested)", "4 notes to the editor removed from print".
5. **Accept all**, or accept one by one. Everything is a single undo step, and the original text is never silently changed.

## 2. Pipeline

```
import (existing) ──► structure pass (existing, IMP-21..24)
                    ──► manuscript understanding pass (MAN-10..17)
                    ──► style pack: built-in or researched online (MAN-20..24)
                    ──► apply: roles, inline semantics, notes, front/back matter (MAN-30..35)
                    ──► auto-layout + typographic polish loop (MAN-40..44)
                    ──► report and review (MAN-50..53)
```

Every stage outputs `pm_model::edit::Command`s. The UI, undo and the assistant already share these, so each stage can be reviewed, partly accepted and undone.

### 2.1 Understanding pass (beyond headings)

A new AI pass (`pm-ai::manuscript`) works through the document chapter by chapter. Like the existing semantic pass it labels by block ID and character offsets, so it cannot invent or alter text. It returns:

| Kind | Examples | Becomes |
|---|---|---|
| **Book structure** | part/chapter titles, chapter numbers, epigraphs, scene breaks (`***`, `#`, blank lines), front matter (title page, dedication, epigraph, contents, foreword, preface), back matter (acknowledgements, about the author, glossary, bibliography, index) | roles and sections (new `Section` kinds), chapter openers |
| **Block semantics** | dialogue, letters/emails, poetry/verse (keep line breaks), song lyrics, block quotes, lists, recipes (ingredients/steps), sidebars, captions | roles and named paragraph styles |
| **Inline semantics** | foreign words and phrases, titles of books/films/ships, emphasis, terms being defined, abbreviations at first use, thoughts in a narrator's voice, URLs, numbers/dates | character styles (*Foreign*, *Title*, *Term*…) instead of raw italics, so the house style decides how they look |
| **Words that need explaining** | dialect, jargon, archaic or foreign words, place names, acronyms | **suggested glosses**: a short definition drafted by the AI, shown as a suggestion and inserted as a footnote, endnote or glossary entry only when accepted |
| **Editorial markers** | `[TK]`, `[insert figure 3]`, `NOTE TO EDITOR:`, comments, highlighted text, tracked changes | flagged, kept out of print, listed in the report |
| **Consistency** | "e-mail" vs "email", spelling variants, number style, quote style, ellipses and dashes | suggestions only (AI-24) |

Long manuscripts are batched by chapter, with a running *manuscript profile* (genre, voice, recurring names, terms already glossed). This keeps decisions consistent across chapters and lets chapters be cached by content hash. Cost is estimated and shown before anything is sent; the existing estimate and privacy summary are reused.

### 2.2 Style packs and "Research online"

A **style pack** is data, not code: one JSON-serialisable `StylePack` in `pm-model`. It holds:
- the template choice, base size range and trim
- chapter opener rules (recto start, sink, drop cap, small caps for the first line)
- the scene break ornament
- note style and numbering
- the italics policy per inline kind
- quote, dash and number style
- running heads and folios: verso shows the title or author, recto the chapter; roman numerals in front matter
- widow/orphan strictness and hyphenation limits

Applying a pack is deterministic and fast.

- **Built-in packs** (offline, always available): *Trade fiction (Chicago)*, *Literary fiction*, *Memoir*, *Non-fiction with notes*, *Academic (Chicago notes-bibliography)*, *APA paper*, *Poetry*, *Children's picture book*, *Cookbook*, *Report*. They are written from well-known conventions, such as Chicago Manual of Style practice and standard book-design rules (Bringhurst-style measure, leading, chapter openers).
- **Research online** (opt-in, needs an API key): the AI uses Claude's **web search tool** to look up conventions for this genre and market, or a specific publisher's or journal's submission guidelines the user names (e.g. "Penguin house style", "Journal of X author guidelines"). It returns a **pack plus citations**. The user sees each rule with its source, edits anything, and can save the pack for reuse. Nothing from the web is applied without being shown. Text read from the web is treated as data, never as instructions (prompt-injection guard).

### 2.3 Auto-layout loop

After applying the pack, the existing layout engine runs. Then a **polish loop** of at most N rounds makes deterministic fixes first and asks the AI only when needed. It addresses:
- overset text
- widows and orphans
- stranded headings
- chapter openers not on a right-hand page
- loose justified lines and stacked hyphens (from layout facts)
- figure placement
- running-head clashes

Each round is one command batch. The loop stops when the checks pass or nothing improves.

## 3. Task list

**Foundations**
- [ ] **MAN-01** `StylePack` type in pm-model (serde, versioned) and `apply_style_pack(doc, pack) -> Command`.
- [ ] **MAN-02** Sections: front matter / body / back matter, with page-number restart and roman numerals (PAGE-23 folded in).
- [ ] **MAN-03** Character styles for inline kinds (Foreign, Title, Term, Thought, Emphasis, Abbreviation), created by packs; layout already supports character styles.
- [ ] **MAN-04** Chapter openers: start on recto, sink, drop cap (LAY-28), small caps first line; scene-break ornament block.

**Understanding**
- [ ] **MAN-10** `pm-ai::manuscript` pass: chapter batching, running manuscript profile, ID and offset labelling with JSON-schema output.
- [ ] **MAN-11** Book structure detection (parts, chapters, epigraphs, scene breaks, front and back matter).
- [ ] **MAN-12** Block semantics (dialogue, letters, verse, recipes, sidebars, lists, quotes).
- [ ] **MAN-13** Inline semantics as offset ranges mapped to character styles; validator: offsets in range, no overlaps conflicting, text unchanged.
- [ ] **MAN-14** Gloss suggestions: term, offset, a draft definition, and placement (footnote, endnote or glossary); never inserted without acceptance.
- [ ] **MAN-15** Editorial markers and comments detection; kept out of print.
- [ ] **MAN-16** Consistency suggestions (AI-24 subset).
- [ ] **MAN-17** Rules-only fallback: scene breaks, `CHAPTER n` patterns, `*word*` emphasis and common markers without AI.

**Style**
- [ ] **MAN-20** Ten built-in style packs (listed above), with tests that each lays out the sample manuscripts cleanly at its trim sizes.
- [ ] **MAN-21** "Research online": web-search-backed pack builder (Claude web search tool) returning rules plus citations; injection-safe prompt; cost cap.
- [ ] **MAN-22** Pack editor UI: every rule with its source; save and load packs (`.pmstyle`).
- [ ] **MAN-23** Genre and trim auto-suggestion from the manuscript profile (extends AI-04).
- [ ] **MAN-24** Notes policy: footnotes, chapter endnotes, book endnotes or glossary, switchable after the fact.

**Apply and layout**
- [ ] **MAN-30** One "Typeset" command chaining all stages, with progress, cancel and a per-stage cost and time readout.
- [ ] **MAN-31** Glossary block generation (back matter) from accepted glosses.
- [ ] **MAN-32** Table of contents generation from chapters (EXP-30 folded in).
- [ ] **MAN-33** Polish loop (deterministic fixes first, then the assistant with layout facts), with a round cap.
- [ ] **MAN-34** Re-typeset after edits: changing the pack or trim re-applies everything in one step, keeping accepted suggestions.
- [ ] **MAN-35** Keep the original manuscript inside the file (already done: FILE-03) for "show original".

**Review UI**
- [ ] **MAN-50** "Typeset this manuscript" sheet with the five options and AI-chosen defaults.
- [ ] **MAN-51** Manuscript report panel: grouped findings, toggles, "Show me", accept all / one by one.
- [ ] **MAN-52** Suggestion marks on the canvas (gloss, italic, consistency), with an accept/reject popover.
- [ ] **MAN-53** Privacy and cost preview before sending; works with the existing monthly cap.

**Quality**
- [ ] **MAN-60** Manuscript corpus in pm-eval: generated novels, memoirs and academic chapters with ground-truth front matter, scene breaks, foreign words, terms and editorial markers.
- [ ] **MAN-61** Metrics: structure F1, inline-kind F1, gloss precision (human-rated sample), "no text changed" (must be 100%), layout checks clean at 4 trims.
- [ ] **MAN-62** Live evaluation (ignored test, needs a key): cost and time per 100 pages.

## 4. Order of work

1. MAN-01..04 and MAN-17 (works offline, no AI needed): packs, sections, chapter openers, rule-based manuscript detection.
2. MAN-20 built-in packs, MAN-30 Typeset command, MAN-50/51 sheet and report.
3. MAN-10..16 AI understanding, MAN-14 glosses, MAN-52 suggestion marks.
4. MAN-21..24 online research, pack editor, notes policy.
5. MAN-31..34 glossary, contents, polish loop, re-typeset.
6. MAN-60..62 evaluation.

## 5. Guardrails

- The AI never rewrites the author's words. It only labels, styles and moves blocks, or proposes additions (glosses) that the user accepts.
- Every stage is one undoable command batch; the report shows exactly what changed.
- Web research is opt-in, cited, and its output is reviewed before use.
- Works without AI: built-in packs and rule-based detection give a good result offline; AI makes it better.
