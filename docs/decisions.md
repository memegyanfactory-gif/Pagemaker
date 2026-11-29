# Decisions

Status key: **Provisional** = adopted as the working default so Phase 0 can start; the owner has not yet confirmed it. **Confirmed** = signed off by the owner.

The options and the reasoning behind each item are in [`TODO.md`](./TODO.md#decisions-needed-from-you) and [`research.md`](./research.md).

| # | Decision | Current choice | Status | Date |
|---|---|---|---|---|
| D1 | Platforms and order | Windows first, macOS in v1.0, Linux later | Provisional | 2026-11-29 |
| D2 | App shell | **100% Rust**: eframe/egui (wgpu) with a custom, minimal Figma-like theme. Replaces the Tauri/TypeScript plan | **Confirmed** (owner) | 2026-11-29 |
| D3 | Where AI runs | Hybrid: native parsing local; cloud LLM for the semantic pass; optional local model pack | Provisional | 2026-11-29 |
| D4 | Who pays for AI | Bring-your-own API key in MVP | Provisional | 2026-11-29 |
| D5 | First audience | Self-publishing authors and small business / ex-Publisher users | Provisional | 2026-11-29 |
| D6 | Business model | Perpetual or free core + paid AI | Open | — |
| D7 | Open or closed source | Not decided. Until decided, only permissively licensed dependencies (MIT/Apache/BSD/MPL/Unicode) are allowed, which keeps both options open | Open | — |
| D8 | Scripts | Design for all scripts; ship Latin LTR in MVP, Indic and RTL in v1.0, vertical CJK in Pro | Provisional | 2026-11-29 |
| D9 | PANTONE | User-imported swatch files in v1.0; licence later | Provisional | 2026-11-29 |
| D10 | Product name | Codename **"pm"** in code (crate prefix `pm-`). "PageMaker" is an Adobe trademark and must not be the shipped name | Open | — |
| D11 | Collaboration | Review links in Pro; CRDT-friendly IDs from day one | Provisional | 2026-11-29 |
| D12 | Legacy imports | IDML and `.pub` in v1.0; `.pmd`/INDD in Pro if demanded | Provisional | 2026-11-29 |

## Engineering decisions made during Phase 0

| # | Decision | Reason |
|---|---|---|
| E1 | Internal length unit is the **PDF point stored as `f64`**, with presets kept in their defining unit (mm or in) and converted exactly | Avoids rounding A4 to 595 × 842 pt (research §3, rules) |
| E2 | Layout core is pure Rust with **no UI dependency**; shaping uses **rustybuzz** today (HarfRust is the planned successor) behind `FontBook`, so the swap stays local to `pm-text` | Real shaping from day one; tests run headless |
| E3 | Engine output is a **display list** consumed by both the screen renderer and the PDF writer | Screen and print must match (research §4.9) |
| E4 | UI toolkit is **egui 0.37** (immediate mode, wgpu). Re-evaluate GPUI if text editing or visual polish hits egui's limits | Mature, fast, simple to theme; keeps the app 100% Rust |
| E5 | Pages are drawn by our own rasteriser (`pm-render`, tiny-skia) as textures, not by the UI toolkit's text engine | Guarantees screen = print; test `pdf_matches_screen_render` checks it |
