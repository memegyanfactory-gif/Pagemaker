# Page maker (codename `pm`)

A desktop-publishing app in the spirit of PageMaker, with AI that turns any document into a properly laid-out, editable publication at any page size. 100% Rust.

- Research: [`docs/research.md`](docs/research.md)
- Roadmap: [`docs/TODO.md`](docs/TODO.md)
- Decisions: [`docs/decisions.md`](docs/decisions.md)
- Architecture: [`docs/architecture.md`](docs/architecture.md)

## Run

```sh
cargo run -p pm-app --release          # the app (binary: pagemaker)
cargo test --workspace                 # all tests
cargo run -p pm-layout --release --example bench
cargo run -p pm-render --release --example snapshot -- out A5   # PNGs + PDF of the sample
```

Shortcuts: scroll to pan · Ctrl+scroll or pinch to zoom · Space-drag to pan · Ctrl+0 fit · Ctrl+1 100% · V / T / H tools · Ctrl+O import text · Ctrl+E export PDF.

## Status

Phase 0 (foundations). Working: page presets and setup, real font shaping, hyphenation, Knuth–Plass justification, autoflow through threaded frames with widow/orphan and keep-with-next rules, instant re-layout on page-size change, pixel-accurate page rendering, PDF export with embedded fonts and trim/bleed boxes. Next: DOCX/PDF import and the AI structure pass (Phase 1).
