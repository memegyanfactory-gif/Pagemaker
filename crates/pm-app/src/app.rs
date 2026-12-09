//! Application state and actions. Every document change goes through a
//! `pm_model::edit::Command` so undo, the AI assistant and the UI share one path.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use eframe::egui::{self, Frame, Margin, Stroke, Ui};
use pm_ai::{AiConfig, AssistantTurn, Conversation, LayoutFacts, LineIssue, SemanticResult, Spend};
use pm_file::{Package, Source};
use pm_layout::{layout, FlowOptions, Fonts, LayoutCache, LayoutResult};
use pm_model::doc::{Block, BlockId, Document, Role, Run, StyleSheet};
use pm_model::edit::{replace_text, Command, History};
use pm_model::import::{ImportReport, Imported, SourceKind};
use pm_model::page::{builtin_presets, PageSetup, Preset};
use pm_model::templates;
use pm_model::units::Unit;
use pm_text::font::{load_bundled, FontBook};

use crate::canvas::{Canvas, ItemView, Overlay, Tool};
use crate::settings::{self, Settings};
use crate::theme::{self, Palette};
use pm_model::items::{Fit, ItemId, ItemKind, PageItem, Paint};

const SAMPLE: &str = include_str!("../../../assets/samples/welcome.md");

/// In-place text editing state.
pub struct TextEdit {
    pub block: BlockId,
    pub buffer: String,
    pub group: String,
    /// Current selection as byte offsets into `buffer`.
    pub selection: Option<(usize, usize)>,
    /// Caret (moving end) and anchor of the selection, byte offsets.
    pub head: usize,
    pub anchor: usize,
    /// Selection (anchor, head) to push into the text field next frame.
    pub pending: Option<(usize, usize)>,
    /// Offset of the text field's own cursor from its top-left, so the hidden
    /// field (and the IME window) sits at the caret on the page.
    pub ime_shift: egui::Vec2,
    /// A drag selection on the page is in progress.
    pub dragging: bool,
}

/// Inline formatting actions on the editor selection.
#[derive(Debug, Clone, PartialEq)]
pub enum Fmt {
    Bold,
    Italic,
    Underline,
    Strike,
    Super,
    CharStyle(Option<String>),
}

/// Work running off the UI thread.
pub enum JobResult {
    Imported {
        result: Result<Box<Imported>, String>,
        path: PathBuf,
        bytes: Arc<Vec<u8>>,
    },
    Semantic {
        result: Result<SemanticResult, String>,
        spend: Spend,
    },
    Layout {
        result: pm_ai::LayoutSuggestion,
        spend: Spend,
    },
    Assistant {
        result: Result<AssistantTurn, String>,
        conversation: Conversation,
        spend: Spend,
    },
    /// Online style research for the Typeset sheet (MAN-21).
    Research {
        result: Result<pm_ai::manuscript::Research, String>,
        dialog: Box<TypesetDialog>,
        spend: Spend,
    },
    /// AI understanding pass over the typeset manuscript (MAN-10..16).
    Understand {
        result: Result<pm_ai::manuscript::Understanding, String>,
        spend: Spend,
    },
}

pub struct Job {
    pub label: String,
    pub rx: Receiver<JobResult>,
    pub progress: Arc<Mutex<String>>,
    pub cancel: Arc<AtomicBool>,
    pub started: Instant,
}

/// "Typeset this manuscript" sheet state.
#[derive(Clone)]
pub struct TypesetDialog {
    pub pack: usize,
    /// Trim override; `None` = the pack's own.
    pub trim: Option<String>,
    pub smart_quotes: bool,
    /// AI: label inline meaning and suggest glosses.
    pub understand: bool,
    /// AI: research the conventions of this kind of book online.
    pub research: bool,
    pub topic: String,
    /// A researched pack replacing the chosen built-in one.
    pub custom: Option<pm_model::stylepack::StylePack>,
    /// Generate a table of contents (MAN-32).
    pub contents: bool,
    /// The style editor is open (MAN-22).
    pub editing: bool,
}

/// Folder of saved house styles.
pub(crate) fn styles_dir() -> PathBuf {
    settings::data_dir().join("styles")
}

fn load_user_packs() -> Vec<pm_model::stylepack::StylePack> {
    let mut v = Vec::new();
    if let Ok(rd) = std::fs::read_dir(styles_dir()) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) == Some(pm_model::stylepack::PACK_EXTENSION) {
                if let Ok(pack) = std::fs::read_to_string(&p)
                    .map_err(|e| e.to_string())
                    .and_then(|s| pm_model::stylepack::pack_from_json(&s))
                {
                    v.push(pack);
                }
            }
        }
    }
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
}

/// PDF export dialog state (EXP-05 presets).
#[derive(Clone)]
pub struct ExportDialog {
    pub preset: usize,
    pub crop_marks: bool,
    pub bleed: bool,
    pub all_pages: bool,
    pub from: usize,
    pub to: usize,
}

pub struct App {
    pub(crate) book: FontBook,
    pub(crate) fonts: Fonts,
    pub(crate) doc: Document,
    pub(crate) history: History,
    pub(crate) cache: LayoutCache,
    pub(crate) layout: LayoutResult,
    pub(crate) generation: u64,
    pub(crate) layout_ms: f64,
    pub(crate) presets: Vec<Preset>,
    pub(crate) unit: Unit,
    pub(crate) canvas: Canvas,
    pub(crate) dark: bool,
    pub(crate) status: Option<(String, Instant)>,
    shown: bool,

    pub(crate) path: Option<PathBuf>,
    pub(crate) dirty: bool,
    pub(crate) source: Option<Source>,

    pub(crate) selected: Option<BlockId>,
    pub(crate) selected_item: Option<ItemId>,
    /// 9-point reference for X/Y fields: (0..=2, 0..=2).
    pub(crate) ref_point: (u8, u8),
    pub(crate) editing: Option<TextEdit>,
    /// Where each character of the edited block is on the page (UI-06).
    pub(crate) caret: crate::caret::CaretMap,
    caret_key: (u64, u64),
    pub(crate) flagged: Vec<BlockId>,
    pub(crate) review_notes: Vec<String>,
    pub(crate) report: Option<ImportReport>,

    pub(crate) left_tab: usize,
    pub(crate) right_tab: usize,
    pub(crate) style_target: usize,

    pub(crate) settings: Settings,
    pub(crate) ai: AiConfig,
    pub(crate) spend: Spend,
    pub(crate) conversation: Conversation,
    pub(crate) chat_input: String,
    pub(crate) proposal: Option<AssistantTurn>,
    pub(crate) key_input: String,
    pub(crate) job: Option<Job>,

    pub(crate) show_start: bool,
    pub(crate) recover: Vec<PathBuf>,
    last_autosave: Instant,
    autosave_path: PathBuf,
    pub(crate) confirm_close: bool,
    /// Autosave and settings writes enabled (off in tests).
    persistent: bool,
    allow_close: bool,
    pub(crate) export_dialog: Option<ExportDialog>,
    pub(crate) margins_linked: bool,
    /// "Typeset this manuscript" sheet (MAN-50).
    pub(crate) typeset: Option<TypesetDialog>,
    /// Manuscript report lines (MAN-51).
    pub(crate) manuscript_report: Vec<String>,
    /// Gloss suggestions waiting for review (MAN-13).
    pub(crate) glosses: Vec<pm_ai::manuscript::Gloss>,
    /// Words written more than one way (MAN-16).
    pub(crate) variants: Vec<pm_import::consistency::Variant>,
    /// Saved house styles (data folder `styles/*.pmstyle`, MAN-22).
    pub(crate) user_packs: Vec<pm_model::stylepack::StylePack>,
    /// Installed font families, scanned on a worker thread at start-up.
    pub(crate) system_fonts: Arc<Mutex<Option<Vec<String>>>>,
    pub(crate) missing_fonts: Vec<String>,
    pub(crate) font_search: String,
    pub(crate) bleed_per_side: bool,
    pub(crate) preset_name: String,
}

fn spend_path() -> PathBuf {
    settings::data_dir().join("ai-spend.json")
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> App {
        App::build(cc, Settings::load(), true)
    }

    /// Fresh settings, no stored key, no crash recovery or autosave (UI tests).
    #[cfg(test)]
    pub fn new_for_tests(cc: &eframe::CreationContext<'_>) -> App {
        let settings = Settings {
            dark: Some(false),
            ..Settings::default()
        };
        let mut app = App::build(cc, settings, false);
        app.ai.api_key = None;
        app
    }

    fn build(cc: &eframe::CreationContext<'_>, settings: Settings, persistent: bool) -> App {
        theme::install_fonts(&cc.egui_ctx);
        let dark = settings
            .dark
            .unwrap_or_else(|| cc.egui_ctx.global_style().visuals.dark_mode);
        theme::apply(
            &cc.egui_ctx,
            if dark { &theme::DARK } else { &theme::LIGHT },
            dark,
        );

        let mut book = FontBook::default();
        let fonts = load_bundled(&mut book).expect("bundled fonts");
        let mut presets = builtin_presets();
        presets.extend(custom_presets(&settings));
        let mut ai = AiConfig::default().with_stored_key();
        ai.ask_before_sending = settings.ask_before_sending;
        ai.monthly_cap_usd = settings.monthly_cap_usd;
        let mut canvas = Canvas::default();
        canvas.show_guides = settings.show_guides;
        let recover = if persistent {
            pm_file::recoverable()
        } else {
            Vec::new()
        };
        let autosave_path = pm_file::autosave_dir().join(format!(
            "session-{}.{}",
            std::process::id(),
            pm_file::EXTENSION
        ));

        let mut app = App {
            book,
            fonts,
            doc: sample_document(&presets),
            history: History::default(),
            cache: LayoutCache::default(),
            layout: LayoutResult::default(),
            generation: 0,
            layout_ms: 0.0,
            presets,
            unit: Unit::Mm,
            canvas,
            dark,
            status: None,
            shown: false,
            path: None,
            dirty: false,
            source: None,
            selected: None,
            selected_item: None,
            ref_point: (0, 0),
            editing: None,
            caret: crate::caret::CaretMap::default(),
            caret_key: (0, 0),
            flagged: Vec::new(),
            review_notes: Vec::new(),
            report: None,
            left_tab: 0,
            right_tab: 0,
            style_target: 0,
            settings,
            ai,
            spend: Spend::load(&spend_path()),
            conversation: Conversation::new(),
            chat_input: String::new(),
            proposal: None,
            key_input: String::new(),
            job: None,
            show_start: true,
            recover,
            last_autosave: Instant::now(),
            autosave_path,
            confirm_close: false,
            persistent,
            allow_close: false,
            export_dialog: None,
            margins_linked: false,
            typeset: None,
            manuscript_report: Vec::new(),
            glosses: Vec::new(),
            variants: Vec::new(),
            user_packs: if persistent {
                load_user_packs()
            } else {
                Vec::new()
            },
            system_fonts: {
                let slot = Arc::new(Mutex::new(None));
                let s2 = slot.clone();
                std::thread::spawn(move || {
                    let fams = FontBook::system_families();
                    if let Ok(mut g) = s2.lock() {
                        *g = Some(fams);
                    }
                });
                slot
            },
            missing_fonts: Vec::new(),
            font_search: String::new(),
            bleed_per_side: false,
            preset_name: String::new(),
        };
        app.relayout();
        app
    }

    pub(crate) fn palette(&self) -> &'static Palette {
        if self.dark {
            &theme::DARK
        } else {
            &theme::LIGHT
        }
    }

    pub(crate) fn title(&self) -> String {
        if !self.doc.meta.title.trim().is_empty() {
            self.doc.meta.title.clone()
        } else if let Some(p) = &self.path {
            p.file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default()
        } else {
            "Untitled".into()
        }
    }

    pub(crate) fn relayout(&mut self) {
        let t = Instant::now();
        // Load any installed families the styles name (TYPO-01); missing ones fall
        // back to the generic family and are reported by the cache.
        for name in self.doc.styles.family_names() {
            if self.book.family(&name).is_none() {
                let _ = self.book.load_family(&name);
            }
        }
        self.layout = layout(
            &self.doc,
            &self.book,
            &self.fonts,
            &mut self.cache,
            &FlowOptions::default(),
        );
        self.layout_ms = t.elapsed().as_secs_f64() * 1000.0;
        self.missing_fonts = self.cache.missing_fonts();
        self.generation += 1;
        self.canvas.invalidate();
        self.canvas.current_page = self
            .canvas
            .current_page
            .min(self.layout.pages.len().saturating_sub(1));
        if let Some(sel) = self.selected {
            if self.doc.block(sel).is_none() {
                self.selected = None;
            }
        }
        if let Some(it) = self.selected_item {
            if self.doc.item(it).is_none() {
                self.selected_item = None;
            }
        }
    }

    pub(crate) fn notify(&mut self, msg: impl Into<String>) {
        self.status = Some((msg.into(), Instant::now()));
    }

    // ---- editing ----------------------------------------------------------

    /// Apply a command as one undo step.
    pub(crate) fn apply(&mut self, label: &str, cmd: Command) {
        match self.history.apply(&mut self.doc, label, cmd) {
            Ok(()) => {
                self.dirty = true;
                self.relayout();
            }
            Err(e) => self.notify(format!("{label} failed: {e}")),
        }
    }

    /// Apply a command, merged with the previous step of the same group.
    pub(crate) fn apply_grouped(&mut self, label: &str, group: &str, cmd: Command) {
        match self.history.apply_grouped(&mut self.doc, label, group, cmd) {
            Ok(()) => {
                self.dirty = true;
                self.relayout();
            }
            Err(e) => self.notify(format!("{label} failed: {e}")),
        }
    }

    pub(crate) fn set_setup(&mut self, label: &str, group: &str, setup: PageSetup) {
        if setup != self.doc.setup {
            self.apply_grouped(label, group, Command::SetSetup(Box::new(setup)));
        }
    }

    pub(crate) fn set_styles(&mut self, label: &str, group: &str, styles: StyleSheet) {
        if styles != self.doc.styles {
            self.apply_grouped(label, group, Command::SetStyles(Box::new(styles)));
        }
    }

    pub(crate) fn undo(&mut self) {
        self.finish_edit();
        if let Some(l) = self.history.undo(&mut self.doc) {
            self.dirty = true;
            self.relayout();
            self.notify(format!("Undo {l}"));
        }
    }

    pub(crate) fn redo(&mut self) {
        self.finish_edit();
        if let Some(l) = self.history.redo(&mut self.doc) {
            self.dirty = true;
            self.relayout();
            self.notify(format!("Redo {l}"));
        }
    }

    /// Page items with their rects on the current page size.
    pub(crate) fn item_views(&self) -> Vec<ItemView> {
        let (w, h) = (self.doc.setup.size.width.0, self.doc.setup.size.height.0);
        self.doc
            .items
            .iter()
            .map(|i| {
                let [x, y, rw, rh] = i.rect_on(w, h);
                ItemView {
                    id: i.id,
                    page: i.page,
                    rect: pm_layout::Rect { x, y, w: rw, h: rh },
                    locked: i.locked,
                }
            })
            .collect()
    }

    /// Apply a moved/resized rect to an item (live while dragging, one undo step).
    pub(crate) fn move_item(&mut self, id: ItemId, r: pm_layout::Rect, done: bool) {
        let Some(mut it) = self.doc.item(id).cloned() else {
            return;
        };
        let size = [self.doc.setup.size.width.0, self.doc.setup.size.height.0];
        it.rect = [r.x, r.y, r.w, r.h];
        it.placed_on = size;
        self.apply_grouped(
            "Move",
            &format!("item-{}", id.0),
            Command::SetItem(Box::new(it)),
        );
        if done {
            self.history.close_group();
        }
    }

    /// Create a frame or shape drawn with a tool (UI-04).
    pub(crate) fn create_item(&mut self, tool: Tool, page: usize, r: pm_layout::Rect) {
        let size = [self.doc.setup.size.width.0, self.doc.setup.size.height.0];
        let rect = [r.x, r.y, r.w, r.h];
        let no_paint = Paint {
            fill: None,
            stroke: None,
            stroke_width: 0.0,
        };
        let mut cmds = Vec::new();
        let mut new_story_block = None;
        let kind = match tool {
            Tool::Frame => {
                if let Some(story) = self.canvas.loaded.take() {
                    let order = self
                        .doc
                        .frames_of(story)
                        .iter()
                        .filter_map(|f| match f.kind {
                            ItemKind::Text { order, .. } => Some(order),
                            _ => None,
                        })
                        .max()
                        .unwrap_or(0)
                        + 1;
                    ItemKind::Text {
                        story,
                        order,
                        columns: 1,
                        gutter: 12.0,
                        inset: 0.0,
                    }
                } else {
                    let sid = pm_model::doc::StoryId(self.doc.fresh());
                    let bid = BlockId(self.doc.fresh());
                    cmds.push(Command::AddStory(Box::new(pm_model::doc::Story {
                        id: sid,
                        blocks: vec![Block::new(
                            bid,
                            Role::Paragraph,
                            vec![Run::plain("Type here")],
                        )],
                    })));
                    new_story_block = Some(bid);
                    ItemKind::Text {
                        story: sid,
                        order: 1,
                        columns: 1,
                        gutter: 12.0,
                        inset: 0.0,
                    }
                }
            }
            Tool::Rect => ItemKind::Rect { radius: 0.0 },
            Tool::Ellipse => ItemKind::Ellipse,
            Tool::Line => ItemKind::Line { rising: false },
            _ => return,
        };
        let paint = match tool {
            Tool::Frame => no_paint,
            Tool::Line => Paint {
                fill: None,
                stroke: Some([0x1a, 0x1a, 0x1a]),
                stroke_width: 1.0,
            },
            _ => Paint {
                fill: Some([0xe8, 0xee, 0xf6]),
                stroke: Some([0x1a, 0x1a, 0x1a]),
                stroke_width: 0.75,
            },
        };
        let id = ItemId(self.doc.fresh());
        cmds.push(Command::AddItem(Box::new(PageItem {
            id,
            page,
            rect,
            placed_on: size,
            kind,
            paint,
            locked: false,
            wrap: Default::default(),
            standoff: 6.0,
        })));
        let label = match tool {
            Tool::Frame => "Text frame",
            Tool::Rect => "Rectangle",
            Tool::Ellipse => "Ellipse",
            _ => "Line",
        };
        self.apply(label, Command::Batch(cmds));
        self.canvas.tool = Tool::Select;
        self.select(None);
        self.selected_item = Some(id);
        if let Some(b) = new_story_block {
            self.start_edit(b);
            if let Some(e) = &mut self.editing {
                e.buffer.clear();
            }
            self.update_edit();
        }
    }

    /// Delete the selected item; a story whose last frame goes is removed too.
    pub(crate) fn delete_selected_item(&mut self) {
        let Some(id) = self.selected_item.take() else {
            return;
        };
        let mut cmds = vec![Command::RemoveItem(id)];
        if let Some(ItemKind::Text { story, .. }) = self.doc.item(id).map(|i| i.kind.clone()) {
            if self.doc.frames_of(story).len() == 1 {
                cmds.push(Command::RemoveStory(story));
            }
        }
        self.apply("Delete", Command::Batch(cmds));
    }

    /// Nudge the selected item by points.
    pub(crate) fn nudge_item(&mut self, dx: f64, dy: f64) {
        let Some(id) = self.selected_item else { return };
        let Some(v) = self.item_views().into_iter().find(|v| v.id == id) else {
            return;
        };
        if v.locked {
            return;
        }
        let mut r = v.rect;
        r.x += dx;
        r.y += dy;
        self.move_item(id, r, false);
    }

    /// Place an image as a free frame on the current page (IMG-01).
    pub(crate) fn place_image_item(&mut self, bytes: Vec<u8>, path: &Path) {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "image".into());
        let Ok(imp) = pm_import::import(
            &bytes,
            &name,
            self.doc.setup.clone(),
            self.doc.styles.clone(),
        ) else {
            self.notify("That file is not an image this app can read");
            return;
        };
        let Some(asset) = imp.doc.assets.first() else {
            return;
        };
        let aid = self.doc.add_asset(
            asset.name.clone(),
            asset.mime.clone(),
            asset.bytes.to_vec(),
            asset.width_px,
            asset.height_px,
        );
        let page = self
            .canvas
            .current_page
            .min(self.layout.pages.len().saturating_sub(1));
        let (pw, ph) = (self.doc.setup.size.width.0, self.doc.setup.size.height.0);
        let w = pw * 0.5;
        let h = w * asset.height_px.max(1) as f64 / asset.width_px.max(1) as f64;
        let rect = [
            (pw - w) / 2.0,
            (ph - h.min(ph * 0.6)) / 2.0,
            w,
            h.min(ph * 0.6),
        ];
        let id = ItemId(self.doc.fresh());
        self.apply(
            "Place image",
            Command::AddItem(Box::new(PageItem {
                id,
                page,
                rect,
                placed_on: [pw, ph],
                kind: ItemKind::Image {
                    asset: aid,
                    fit: Fit::Fit,
                    offset: [0.0, 0.0],
                    scale: 1.0,
                },
                paint: Paint {
                    fill: None,
                    stroke: None,
                    stroke_width: 0.0,
                },
                locked: false,
                wrap: Default::default(),
                standoff: 6.0,
            })),
        );
        self.select(None);
        self.selected_item = Some(id);
    }

    pub(crate) fn select(&mut self, b: Option<BlockId>) {
        if self.editing.as_ref().map(|e| e.block) != b {
            self.finish_edit();
        }
        self.selected = b;
        if b.is_some() {
            self.selected_item = None;
        }
        self.history.close_group();
    }

    pub(crate) fn start_edit(&mut self, block: BlockId) {
        let Some(b) = self.doc.block(block) else {
            return;
        };
        if matches!(b.role, Role::Table | Role::PageBreak) {
            return;
        }
        let text = b.text();
        self.finish_edit();
        self.selected = Some(block);
        self.editing = Some(TextEdit {
            block,
            buffer: text,
            group: format!("text-{}-{}", block.0, self.generation),
            selection: None,
            head: 0,
            anchor: 0,
            pending: None,
            ime_shift: egui::Vec2::ZERO,
            dragging: false,
        });
    }

    /// Rebuild the caret map when the edited block or the layout changed.
    pub(crate) fn refresh_caret_map(&mut self) {
        let Some(e) = &self.editing else {
            return;
        };
        let key = (e.block.0, self.generation);
        if key == self.caret_key && self.caret.block == Some(e.block) {
            return;
        }
        let text = self
            .doc
            .block(e.block)
            .map(|b| b.text())
            .unwrap_or_default();
        self.caret = crate::caret::CaretMap::build(&self.layout, &self.book, e.block, &text);
        self.caret_key = key;
    }

    /// A click on the page while editing: put the caret there (or select the
    /// word on a double-click; extend the selection with Shift).
    pub(crate) fn caret_click(&mut self, page: usize, x: f64, y: f64, word: bool, shift: bool) {
        self.refresh_caret_map();
        let Some(off) = self.caret.nearest(page, x, y) else {
            return;
        };
        if let Some(e) = &mut self.editing {
            let off = off.min(e.buffer.len());
            e.pending = Some(if word {
                crate::caret::CaretMap::word_at(&e.buffer, off)
            } else if shift {
                (e.anchor, off)
            } else {
                (off, off)
            });
        }
    }

    /// Drag on the page: select text from where the drag started.
    pub(crate) fn caret_drag(&mut self, page: usize, x: f64, y: f64, started: bool) {
        if started {
            let b = self.layout.block_at(page, x, y);
            let editing = self.editing.as_ref().map(|e| e.block);
            match b {
                Some(b) if editing == Some(b) || self.canvas.tool == Tool::Text => {
                    if editing != Some(b) {
                        self.start_edit(b);
                    }
                }
                _ => return,
            }
        }
        if !started && !self.editing.as_ref().is_some_and(|e| e.dragging) {
            return;
        }
        self.refresh_caret_map();
        let Some(off) = self.caret.nearest(page, x, y) else {
            return;
        };
        if let Some(e) = &mut self.editing {
            let off = off.min(e.buffer.len());
            if started {
                e.dragging = true;
                e.pending = Some((off, off));
            } else {
                e.pending = Some((e.anchor, off));
            }
        }
    }

    /// Caret and selection marks for the canvas.
    pub(crate) fn caret_marks(&mut self) -> Vec<(usize, pm_layout::Rect, bool)> {
        self.refresh_caret_map();
        let Some(e) = &self.editing else {
            return Vec::new();
        };
        let (a, h) = e.pending.unwrap_or((e.anchor, e.head));
        if a != h {
            return self
                .caret
                .selection_rects(a, h)
                .into_iter()
                .map(|(p, r)| (p, r, false))
                .collect();
        }
        match self.caret.at(h) {
            Some(s) => vec![(
                s.page,
                pm_layout::Rect {
                    x: s.x,
                    y: s.y - s.size * 0.85,
                    w: 0.0,
                    h: s.size * 1.1,
                },
                true,
            )],
            None => Vec::new(),
        }
    }

    /// Push the edit buffer into the document (live, as one grouped undo step).
    pub(crate) fn update_edit(&mut self) {
        let Some(e) = &self.editing else {
            return;
        };
        let Some(b) = self.doc.block(e.block) else {
            self.editing = None;
            return;
        };
        if b.text() == e.buffer {
            return;
        }
        let typed = if self.settings.smart_quotes && b.role != Role::Code {
            let lang = if self.doc.meta.language.is_empty() {
                "en"
            } else {
                self.doc.meta.language.as_str()
            };
            pm_text::smart_punctuation(&e.buffer, lang)
        } else {
            e.buffer.clone()
        };
        let runs = replace_text(&b.runs, &typed);
        let (id, group) = (e.block, e.group.clone());
        if typed != e.buffer {
            if let Some(ed) = &mut self.editing {
                ed.buffer = typed;
            }
        }
        self.apply_grouped("Edit text", &group, Command::SetRuns { block: id, runs });
    }

    /// Toggle formatting on a byte range of a block (TYPO-02, STY-01).
    pub(crate) fn format_selection(&mut self, block: BlockId, a: usize, b: usize, f: Fmt) {
        use pm_model::edit::{format_range, range_all};
        let Some(runs) = self.doc.block(block).map(|x| x.runs.clone()) else {
            return;
        };
        let label = match &f {
            Fmt::Bold => "Bold",
            Fmt::Italic => "Italic",
            Fmt::Underline => "Underline",
            Fmt::Strike => "Strikethrough",
            Fmt::Super => "Superscript",
            Fmt::CharStyle(_) => "Character style",
        };
        let new = match f {
            Fmt::Bold => {
                let v = !range_all(&runs, a, b, |r| r.emphasis.bold);
                format_range(&runs, a, b, |r| r.emphasis.bold = v)
            }
            Fmt::Italic => {
                let v = !range_all(&runs, a, b, |r| r.emphasis.italic);
                format_range(&runs, a, b, |r| r.emphasis.italic = v)
            }
            Fmt::Underline => {
                let v = !range_all(&runs, a, b, |r| r.emphasis.underline);
                format_range(&runs, a, b, |r| r.emphasis.underline = v)
            }
            Fmt::Strike => {
                let v = !range_all(&runs, a, b, |r| r.emphasis.strike);
                format_range(&runs, a, b, |r| r.emphasis.strike = v)
            }
            Fmt::Super => {
                let v = !range_all(&runs, a, b, |r| r.emphasis.superscript);
                format_range(&runs, a, b, |r| {
                    r.emphasis.superscript = v;
                    r.emphasis.subscript = false;
                })
            }
            Fmt::CharStyle(name) => format_range(&runs, a, b, |r| r.char_style = name.clone()),
        };
        self.history.close_group();
        self.apply(label, Command::SetRuns { block, runs: new });
        if let Some(e) = &mut self.editing {
            // Typing after a format change starts a new undo group.
            e.group = format!("text-{}-{}-f", block.0, self.generation);
        }
    }

    /// Close the editor; text typed with Enter becomes separate paragraphs.
    pub(crate) fn finish_edit(&mut self) {
        let Some(e) = self.editing.take() else {
            return;
        };
        self.history.close_group();
        let Some(b) = self.doc.block(e.block).cloned() else {
            return;
        };
        if b.role == Role::Code || b.role == Role::Figure || !b.text().contains('\n') {
            return;
        }
        // Split at line breaks: the first part keeps the block (and its id).
        let story = self
            .doc
            .stories
            .iter()
            .find(|s| s.blocks.iter().any(|x| x.id == b.id))
            .map(|s| s.id);
        let Some(story) = story else {
            return;
        };
        let index = self
            .doc
            .stories
            .iter()
            .find(|s| s.id == story)
            .map_or(0, |s| {
                s.blocks.iter().position(|x| x.id == b.id).unwrap_or(0)
            });
        let parts: Vec<String> = b
            .text()
            .split('\n')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if parts.len() < 2 {
            return;
        }
        let mut cmds = vec![Command::SetRuns {
            block: b.id,
            runs: replace_text(&b.runs, &parts[0]),
        }];
        let next_role = if b.role.is_heading() {
            Role::Paragraph
        } else {
            b.role
        };
        for (k, p) in parts[1..].iter().enumerate() {
            let mut nb = Block::new(BlockId(0), next_role, vec![Run::plain(p.clone())]);
            nb.style = b.style.clone();
            cmds.push(Command::Insert {
                story,
                index: index + 1 + k,
                block: Box::new(nb),
            });
        }
        self.apply("Split paragraph", Command::Batch(cmds));
    }

    pub(crate) fn story_of(&self, id: BlockId) -> Option<(pm_model::doc::StoryId, usize)> {
        self.doc
            .stories
            .iter()
            .find_map(|s| s.blocks.iter().position(|b| b.id == id).map(|i| (s.id, i)))
    }

    pub(crate) fn delete_selected(&mut self) {
        if let Some(id) = self.selected {
            let next = self.story_of(id).and_then(|(s, i)| {
                let st = self.doc.stories.iter().find(|x| x.id == s)?;
                st.blocks
                    .get(i + 1)
                    .or(i.checked_sub(1).and_then(|j| st.blocks.get(j)))
                    .map(|b| b.id)
            });
            self.editing = None;
            self.apply("Delete", Command::Delete { block: id });
            self.selected = next;
        }
    }

    pub(crate) fn insert_after_selected(&mut self, role: Role, text: &str) {
        let (story, index) = match self.selected.and_then(|id| self.story_of(id)) {
            Some((s, i)) => (s, i + 1),
            None => match self.doc.stories.first() {
                Some(s) => (s.id, s.blocks.len()),
                None => return,
            },
        };
        let id = BlockId(self.doc.fresh());
        let block = Block::new(id, role, vec![Run::plain(text)]);
        self.apply(
            "Insert",
            Command::Insert {
                story,
                index,
                block: Box::new(block),
            },
        );
        self.start_edit(id);
    }

    // ---- files ------------------------------------------------------------

    fn reset_with(&mut self, doc: Document, path: Option<PathBuf>, source: Option<Source>) {
        self.doc = doc;
        self.history.clear();
        self.path = path;
        self.source = source;
        self.dirty = false;
        self.selected = None;
        self.selected_item = None;
        self.editing = None;
        self.flagged.clear();
        self.review_notes.clear();
        self.report = None;
        self.proposal = None;
        self.conversation.clear();
        self.cache = LayoutCache::default();
        self.canvas.images.clear();
        self.show_start = false;
        self.relayout();
        self.canvas.fit_requested = true;
    }

    pub(crate) fn new_document(&mut self) {
        if !self.confirm_discard() {
            return;
        }
        let mut setup = self.doc.setup.clone();
        setup.size = self.doc.setup.size;
        let (setup, styles) = templates::apply(&self.doc.styles.template, &setup);
        let mut d = Document::new(setup, styles);
        let s = d.add_story();
        d.push_block(s, Role::Heading(1), vec![Run::plain("Untitled")]);
        d.push_block(s, Role::Paragraph, vec![Run::plain("Start typing here.")]);
        self.reset_with(d, None, None);
    }

    pub(crate) fn load_sample(&mut self) {
        if !self.confirm_discard() {
            return;
        }
        let d = sample_document(&self.presets);
        self.reset_with(d, None, None);
    }

    /// Ask before throwing away unsaved work (native dialog).
    fn confirm_discard(&self) -> bool {
        if !self.dirty {
            return true;
        }
        matches!(
            rfd::MessageDialog::new()
                .set_title("Unsaved changes")
                .set_description("Discard the changes to the current document?")
                .set_buttons(rfd::MessageButtons::OkCancel)
                .show(),
            rfd::MessageDialogResult::Ok
        )
    }

    pub(crate) fn open_dialog(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter(
                "Documents",
                &[
                    pm_file::EXTENSION,
                    "docx",
                    "pdf",
                    "md",
                    "markdown",
                    "txt",
                    "odt",
                    "rtf",
                    "html",
                    "htm",
                    "png",
                    "jpg",
                    "jpeg",
                ],
            )
            .add_filter("All files", &["*"])
            .pick_file()
        else {
            return;
        };
        self.open_path(&path);
    }

    /// Open a native document, or import anything else.
    pub(crate) fn open_path(&mut self, path: &Path) {
        if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(pm_file::EXTENSION))
        {
            if !self.confirm_discard() {
                return;
            }
            match pm_file::open(path) {
                Ok(pkg) => {
                    self.reset_with(pkg.doc, Some(path.to_path_buf()), pkg.source);
                    self.settings.add_recent(path.to_path_buf());
                    self.notify(format!("Opened {}", path.display()));
                }
                Err(e) => self.notify(format!("Could not open {}: {e}", path.display())),
            }
            return;
        }
        match std::fs::read(path) {
            Ok(bytes) => self.import_bytes(bytes, path.to_path_buf()),
            Err(e) => self.notify(format!("Could not read {}: {e}", path.display())),
        }
    }

    /// Import on a worker thread (the killer flow, step 1).
    pub(crate) fn import_bytes(&mut self, bytes: Vec<u8>, path: PathBuf) {
        if self.job.is_some() {
            self.notify("Please wait for the current task to finish");
            return;
        }
        if !self.confirm_discard() {
            return;
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "document".into());
        let setup = self.doc.setup.clone();
        let template = self.doc.styles.template.clone();
        let (tx, rx) = channel();
        let progress = Arc::new(Mutex::new(format!("Reading {name}")));
        let cancel = Arc::new(AtomicBool::new(false));
        let bytes = Arc::new(bytes);
        let b2 = bytes.clone();
        let p2 = path.clone();
        std::thread::spawn(move || {
            let (_, styles) = templates::apply(&template, &setup);
            let base = p2.parent().map(Path::to_path_buf);
            let result = match pm_import::sniff(&b2, &name) {
                Some(SourceKind::Pdf) => crate::pdf::import(&b2, &name, setup, styles),
                _ => pm_import::import_with_base(&b2, &name, setup, styles, base.as_deref()),
            }
            .map(Box::new)
            .map_err(|e| e.to_string());
            let _ = tx.send(JobResult::Imported {
                result,
                path: p2,
                bytes: b2,
            });
        });
        let _ = bytes;
        self.job = Some(Job {
            label: format!(
                "Importing {}",
                path.file_name().unwrap_or_default().to_string_lossy()
            ),
            rx,
            progress,
            cancel,
            started: Instant::now(),
        });
        self.show_start = false;
    }

    fn finish_import(&mut self, imported: Imported, path: PathBuf, bytes: Arc<Vec<u8>>) {
        let Imported {
            mut doc, report, ..
        } = imported;
        if self.settings.smart_quotes_on_import {
            let lang = if doc.meta.language.is_empty() {
                "en".to_string()
            } else {
                doc.meta.language.clone()
            };
            for b in doc.stories.iter_mut().flat_map(|s| s.blocks.iter_mut()) {
                if b.role != Role::Code {
                    for r in &mut b.runs {
                        if !r.emphasis.code {
                            r.text = pm_text::smart_punctuation(&r.text, &lang);
                        }
                    }
                }
            }
        }
        // Lay it out at the current page size with a suggested template (AI-04 rules).
        let s = pm_ai::suggest_layout_rules(&doc, doc.setup.size);
        if let Ok(inv) = s.to_command(&doc).apply(&mut doc) {
            let _ = inv;
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.reset_with(
            doc,
            None,
            Some(Source {
                name: name.clone(),
                bytes,
            }),
        );
        self.dirty = true;
        self.flagged = report.flags.iter().map(|f| f.block).collect();
        self.review_notes = report.warnings.clone();
        let summary = report.summary();
        self.notify(format!("Imported {name}: {summary}"));
        let pages = report.image_only_pages.clone();
        self.report = Some(report);
        if !pages.is_empty() {
            self.review_notes.insert(
                0,
                format!(
                    "{} page(s) are scanned images and need OCR (coming in v1.0)",
                    pages.len()
                ),
            );
        }
        // A manuscript (chapters, scene breaks, front matter) gets the Typeset sheet.
        let (_, found) = pm_import::manuscript::detect(&self.doc);
        if found.chapters + found.parts >= 2 || found.scene_breaks >= 2 {
            self.open_typeset(Some(&found));
        }
        if self.ai.is_configured() && self.settings.ai_on_import && !self.ai.ask_before_sending {
            self.run_semantic_pass();
        } else if !self.ai.is_configured() {
            if let Some(r) = &self.report {
                let ro = pm_ai::rules_only(r);
                self.review_notes.extend(ro.summary.notes);
            }
        }
    }

    /// Run the AI structure pass on the current document (IMP-22).
    pub(crate) fn run_semantic_pass(&mut self) {
        if self.job.is_some() {
            return;
        }
        let report = self.report.clone().unwrap_or_default();
        let doc = self.doc.clone();
        let cfg = self.ai.clone();
        let spend = self.spend.clone();
        let (tx, rx) = channel();
        let progress = Arc::new(Mutex::new("Understanding the document…".to_string()));
        let cancel = Arc::new(AtomicBool::new(false));
        let (p2, c2) = (progress.clone(), cancel.clone());
        let cache_dir = settings::data_dir().join("ai-cache");
        std::thread::spawn(move || {
            let provider = match pm_ai::connect(&cfg, spend.clone()) {
                Ok(p) => p,
                Err(e) => {
                    let _ = tx.send(JobResult::Semantic {
                        result: Err(e.to_string()),
                        spend,
                    });
                    return;
                }
            };
            let opts = pm_ai::SemanticOptions {
                cache_dir: Some(cache_dir),
                ..Default::default()
            };
            let result = pm_ai::run_semantic_pass(&provider, &cfg, &doc, &report, &opts, &|p| {
                if let Ok(mut m) = p2.lock() {
                    *m = format!("{} ({}/{})", p.message, p.batch + 1, p.batches.max(1));
                }
                !c2.load(Ordering::Relaxed)
            })
            .map_err(|e| e.to_string());
            let _ = tx.send(JobResult::Semantic {
                result,
                spend: provider.spend(),
            });
        });
        self.job = Some(Job {
            label: "AI is reading the structure".into(),
            rx,
            progress,
            cancel,
            started: Instant::now(),
        });
    }

    /// Facts about the current layout for the assistant.
    pub(crate) fn facts(&self) -> LayoutFacts {
        let mut f = LayoutFacts {
            pages: self.layout.pages.len() as u32,
            overset: self.layout.overset_lines > 0,
            ..LayoutFacts::default()
        };
        let mut seen = std::collections::HashSet::new();
        for p in &self.layout.pages {
            for a in &p.blocks {
                if seen.insert(a.block) {
                    f.block_pages.push((a.block, p.index as u32 + 1));
                }
            }
            // A heading whose area ends the last frame of the page is stranded.
            if let Some(last) = p.blocks.last() {
                if self
                    .doc
                    .block(last.block)
                    .is_some_and(|b| b.role.is_heading())
                    && p.index + 1 < self.layout.pages.len()
                {
                    f.stranded_headings.push(LineIssue {
                        page: p.index as u32 + 1,
                        block: last.block,
                    });
                }
            }
        }
        if self.layout.widows_orphans > 0 {
            f.notes.push(format!(
                "{} paragraph breaks leave a single line at a column edge",
                self.layout.widows_orphans
            ));
        }
        f
    }

    /// Suggest template, size, margins and columns for the page size (AI-04):
    /// Claude when a key is set, otherwise the rules.
    pub(crate) fn suggest_layout(&mut self) {
        if !self.ai.is_configured() {
            let s = pm_ai::suggest_layout_rules(&self.doc, self.doc.setup.size);
            let reason = s.reason.clone();
            let cmd = s.to_command(&self.doc);
            self.apply("Suggested layout", cmd);
            self.notify(reason);
            return;
        }
        if self.job.is_some() {
            return;
        }
        let doc = self.doc.clone();
        let cfg = self.ai.clone();
        let spend = self.spend.clone();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let (result, spend) = match pm_ai::connect(&cfg, spend.clone()) {
                Ok(p) => {
                    let r = pm_ai::suggest_layout(Some(&p), &cfg, &doc, doc.setup.size);
                    (r, p.spend())
                }
                Err(_) => (pm_ai::suggest_layout_rules(&doc, doc.setup.size), spend),
            };
            let _ = tx.send(JobResult::Layout { result, spend });
        });
        self.job = Some(Job {
            label: "Designing a layout".into(),
            rx,
            progress: Arc::new(Mutex::new("Choosing a layout…".into())),
            cancel: Arc::new(AtomicBool::new(false)),
            started: Instant::now(),
        });
    }

    /// Send a message to the assistant (AI-02).
    pub(crate) fn send_to_assistant(&mut self, msg: String) {
        if self.job.is_some() || msg.trim().is_empty() {
            return;
        }
        if !self.ai.is_configured() {
            self.notify("Add a Claude API key in the AI tab first");
            return;
        }
        let doc = self.doc.clone();
        let cfg = self.ai.clone();
        let spend = self.spend.clone();
        let facts = self.facts();
        let mut conv = self.conversation.clone();
        let (tx, rx) = channel();
        let progress = Arc::new(Mutex::new("Thinking…".to_string()));
        let cancel = Arc::new(AtomicBool::new(false));
        std::thread::spawn(move || {
            let provider = match pm_ai::connect(&cfg, spend.clone()) {
                Ok(p) => p,
                Err(e) => {
                    let _ = tx.send(JobResult::Assistant {
                        result: Err(e.to_string()),
                        conversation: conv,
                        spend,
                    });
                    return;
                }
            };
            let result = pm_ai::Assistant::send(&provider, &cfg, &doc, &facts, &mut conv, &msg)
                .map_err(|e| e.to_string());
            let _ = tx.send(JobResult::Assistant {
                result,
                conversation: conv,
                spend: provider.spend(),
            });
        });
        self.job = Some(Job {
            label: "Assistant".into(),
            rx,
            progress,
            cancel,
            started: Instant::now(),
        });
    }

    fn poll_job(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.job else {
            return;
        };
        let Ok(res) = job.rx.try_recv() else {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
            return;
        };
        self.job = None;
        match res {
            JobResult::Imported {
                result,
                path,
                bytes,
            } => match result {
                Ok(imp) => self.finish_import(*imp, path, bytes),
                Err(e) => {
                    self.show_start = self.layout.pages.is_empty();
                    self.notify(format!("Import failed: {e}"));
                }
            },
            JobResult::Semantic { result, spend } => {
                self.spend = spend;
                let _ = self.spend.save(&spend_path());
                match result {
                    Ok(r) => {
                        let headline = r.summary.headline();
                        self.apply("AI structure", r.command);
                        self.flagged = r.summary.low_confidence.clone();
                        self.review_notes.extend(r.summary.notes.clone());
                        self.notify(format!("AI: {headline}"));
                    }
                    Err(e) => self.notify(format!("AI structure pass failed: {e}")),
                }
            }
            JobResult::Layout { result, spend } => {
                self.spend = spend;
                if self.persistent {
                    let _ = self.spend.save(&spend_path());
                }
                let reason = result.reason.clone();
                let who = if result.from_ai { "AI" } else { "Rules" };
                let cmd = result.to_command(&self.doc);
                self.apply("Suggested layout", cmd);
                self.notify(format!("{who}: {reason}"));
            }
            JobResult::Research {
                result,
                mut dialog,
                spend,
            } => {
                self.spend = spend;
                if self.persistent {
                    let _ = self.spend.save(&spend_path());
                }
                match result {
                    Ok(r) => {
                        dialog.custom = Some(r.pack);
                        self.run_typeset(&dialog);
                    }
                    Err(e) => {
                        self.notify(format!(
                            "Style research failed ({e}); used the built-in style"
                        ));
                        dialog.research = false;
                        self.run_typeset(&dialog);
                    }
                }
            }
            JobResult::Understand { result, spend } => {
                self.spend = spend;
                if self.persistent {
                    let _ = self.spend.save(&spend_path());
                }
                match result {
                    Ok(u) => {
                        let cmd = pm_ai::manuscript::understanding_command(&self.doc, &u);
                        if !matches!(&cmd, Command::Batch(v) if v.is_empty()) {
                            self.apply("AI inline styles", cmd);
                        }
                        self.manuscript_report.extend(u.lines());
                        self.glosses = u.glosses;
                        self.right_tab = 0;
                        self.notify(format!("AI read the manuscript (${:.2})", u.usd));
                    }
                    Err(e) => self.notify(format!("AI reading failed: {e}")),
                }
            }
            JobResult::Assistant {
                result,
                conversation,
                spend,
            } => {
                self.spend = spend;
                let _ = self.spend.save(&spend_path());
                match result {
                    Ok(turn) => {
                        self.conversation = conversation;
                        if turn.proposed.is_some() {
                            self.proposal = Some(turn);
                        }
                    }
                    Err(e) => self.notify(format!("Assistant: {e}")),
                }
            }
        }
    }

    pub(crate) fn accept_proposal(&mut self) {
        if let Some(turn) = self.proposal.take() {
            if let Some(cmd) = turn.proposed {
                self.apply("Assistant edit", cmd);
                self.conversation.mark_applied(true);
            }
        }
    }

    pub(crate) fn reject_proposal(&mut self) {
        if self.proposal.take().is_some() {
            self.conversation.mark_applied(false);
        }
    }

    fn package(&self) -> Package {
        Package {
            doc: self.doc.clone(),
            source: self.source.clone(),
            thumbnail: self.thumbnail(),
        }
    }

    /// First page as a small PNG for file browsers.
    fn thumbnail(&self) -> Option<Vec<u8>> {
        let page = self.layout.pages.first()?;
        let mut glyphs = pm_render::GlyphCache::default();
        let mut images = pm_render::ImageCache::default();
        let scale = (256.0 / page.height) as f32;
        let pm = pm_render::render_page_with(
            page,
            &self.book,
            &mut glyphs,
            &mut images,
            &self.doc.assets,
            scale,
            pm_render::Ink::default(),
        )?;
        pm.encode_png().ok()
    }

    pub(crate) fn save(&mut self) -> bool {
        self.finish_edit();
        match self.path.clone() {
            Some(p) => self.save_to(&p),
            None => self.save_as(),
        }
    }

    pub(crate) fn save_as(&mut self) -> bool {
        self.finish_edit();
        let name = format!("{}.{}", sanitize(&self.title()), pm_file::EXTENSION);
        let Some(mut path) = rfd::FileDialog::new()
            .add_filter("Page maker document", &[pm_file::EXTENSION])
            .set_file_name(name)
            .save_file()
        else {
            return false;
        };
        if path.extension().is_none() {
            path.set_extension(pm_file::EXTENSION);
        }
        self.save_to(&path)
    }

    fn save_to(&mut self, path: &Path) -> bool {
        match pm_file::save(path, &self.package()) {
            Ok(()) => {
                self.path = Some(path.to_path_buf());
                self.dirty = false;
                let _ = std::fs::remove_file(&self.autosave_path);
                self.settings.add_recent(path.to_path_buf());
                self.notify(format!("Saved {}", path.display()));
                true
            }
            Err(e) => {
                self.notify(format!("Save failed: {e}"));
                false
            }
        }
    }

    fn autosave(&mut self) {
        if !self.persistent || !self.dirty || self.last_autosave.elapsed().as_secs() < 30 {
            return;
        }
        self.last_autosave = Instant::now();
        if let Some(d) = self.autosave_path.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let pkg = Package {
            doc: self.doc.clone(),
            source: self.source.clone(),
            thumbnail: None,
        };
        let _ = pm_file::save(&self.autosave_path, &pkg);
    }

    pub(crate) fn recover_from(&mut self, path: &Path) {
        match pm_file::open(path) {
            Ok(pkg) => {
                self.reset_with(pkg.doc, None, pkg.source);
                self.dirty = true;
                let _ = std::fs::remove_file(path);
                self.recover.retain(|p| p != path);
                self.notify("Recovered unsaved document — save it to keep it");
            }
            Err(e) => self.notify(format!("Could not recover: {e}")),
        }
    }

    pub(crate) fn discard_recovery(&mut self) {
        for p in self.recover.drain(..) {
            let _ = std::fs::remove_file(p);
        }
    }

    pub(crate) fn export_pdf(&mut self, d: &ExportDialog) {
        self.finish_edit();
        let name = format!("{}.pdf", sanitize(&self.title()));
        let Some(path) = rfd::FileDialog::new()
            .add_filter("PDF", &["pdf"])
            .set_file_name(name)
            .save_file()
        else {
            return;
        };
        let bytes = self.pdf_bytes(d);
        match std::fs::write(&path, bytes) {
            Ok(()) => self.notify(format!(
                "Exported {} pages to {}",
                self.layout.pages.len(),
                path.display()
            )),
            Err(e) => self.notify(format!("Export failed: {e}")),
        }
    }

    pub(crate) fn pdf_bytes(&self, d: &ExportDialog) -> Vec<u8> {
        // "Print shop" (preset 2) is PDF/X-4: CMYK through the output profile.
        // The "Printer's marks" box turns on crop, bleed and registration marks
        // and the page-information line.
        let print_shop = d.preset == 2;
        pm_pdf::export_document(
            &self.doc,
            &self.layout,
            &self.book,
            &pm_pdf::PdfOptions {
                title: self.title(),
                author: self.doc.meta.author.clone(),
                language: self.doc.meta.language.clone(),
                include_bleed: d.bleed,
                pages: (!d.all_pages).then_some((d.from, d.to)),
                bookmarks: true,
                file_name: self
                    .path
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                color: if print_shop {
                    pm_pdf::PdfColor::Cmyk
                } else {
                    pm_pdf::PdfColor::Rgb
                },
                standard: if print_shop {
                    pm_pdf::PdfStandard::X4
                } else {
                    pm_pdf::PdfStandard::None
                },
                tagged: true,
                ..pm_pdf::PdfOptions::default().with_printer_marks(d.crop_marks)
            },
        )
    }

    /// Print through the system PDF viewer (EXP-04).
    pub(crate) fn print(&mut self) {
        let d = ExportDialog {
            preset: 1,
            crop_marks: false,
            bleed: false,
            all_pages: true,
            from: 1,
            to: self.layout.pages.len(),
        };
        let path = std::env::temp_dir().join(format!("{}-print.pdf", sanitize(&self.title())));
        if let Err(e) = std::fs::write(&path, self.pdf_bytes(&d)) {
            self.notify(format!("Print failed: {e}"));
            return;
        }
        let opened = if cfg!(windows) {
            std::process::Command::new("cmd")
                .args(["/C", "start", ""])
                .arg(&path)
                .spawn()
        } else if cfg!(target_os = "macos") {
            std::process::Command::new("open").arg(&path).spawn()
        } else {
            std::process::Command::new("xdg-open").arg(&path).spawn()
        };
        match opened {
            Ok(_) => self.notify("Opened in your PDF viewer — print from there"),
            Err(e) => self.notify(format!("Could not open the PDF viewer: {e}")),
        }
    }

    pub(crate) fn package_for_handoff(&mut self) {
        let Some(dir) = rfd::FileDialog::new().pick_folder() else {
            return;
        };
        let stem = sanitize(&self.title());
        let target = dir.join(format!("{stem} package"));
        match pm_file::package_for_handoff(&target, &self.package(), &stem) {
            Ok(_) => {
                let pdf = self.pdf_bytes(&ExportDialog {
                    preset: 2,
                    crop_marks: true,
                    bleed: true,
                    all_pages: true,
                    from: 1,
                    to: self.layout.pages.len(),
                });
                let _ = std::fs::write(target.join(format!("{stem}.pdf")), pdf);
                self.notify(format!("Packaged into {}", target.display()));
            }
            Err(e) => self.notify(format!("Packaging failed: {e}")),
        }
    }

    /// Place an image after the selection (IMG-01).
    pub(crate) fn place_image_dialog(&mut self, into_text: bool) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter(
                "Images",
                &["png", "jpg", "jpeg", "gif", "webp", "tif", "tiff", "bmp"],
            )
            .pick_file()
        else {
            return;
        };
        match std::fs::read(&path) {
            Ok(bytes) if into_text => self.place_image(bytes, &path),
            Ok(bytes) => self.place_image_item(bytes, &path),
            Err(e) => self.notify(format!("Could not read image: {e}")),
        }
    }

    pub(crate) fn place_image(&mut self, bytes: Vec<u8>, path: &Path) {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "image".into());
        let Ok(imp) = pm_import::import(
            &bytes,
            &name,
            self.doc.setup.clone(),
            self.doc.styles.clone(),
        ) else {
            self.notify("That file is not an image this app can read");
            return;
        };
        let Some(asset) = imp.doc.assets.first() else {
            return;
        };
        let (story, index) = match self.selected.and_then(|id| self.story_of(id)) {
            Some((s, i)) => (s, i + 1),
            None => match self.doc.stories.first() {
                Some(s) => (s.id, s.blocks.len()),
                None => return,
            },
        };
        // Assets are not part of undo; adding one is harmless if the insert is undone.
        let id = self.doc.add_asset(
            asset.name.clone(),
            asset.mime.clone(),
            asset.bytes.to_vec(),
            asset.width_px,
            asset.height_px,
        );
        let mut b = Block::new(BlockId(0), Role::Figure, vec![]);
        b.figure = Some(pm_model::doc::Figure {
            asset: id,
            alt: String::new(),
            width: 1.0,
        });
        self.apply(
            "Place image",
            Command::Insert {
                story,
                index,
                block: Box::new(b),
            },
        );
    }

    // ---- input --------------------------------------------------------------

    fn handle_drops(&mut self, ctx: &egui::Context) {
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        let Some(f) = dropped.into_iter().next() else {
            return;
        };
        let path = f.path().to_path_buf();
        let bytes = match f.bytes() {
            Ok(b) => b,
            Err(e) => {
                self.notify(format!("Could not read dropped file: {e}"));
                return;
            }
        };
        let name = path.to_string_lossy().into_owned();
        let is_image = matches!(pm_import::sniff(&bytes, &name), Some(SourceKind::Image));
        if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(pm_file::EXTENSION))
        {
            self.open_path(&path);
        } else if is_image && !self.show_start {
            // Dropped next to a selected paragraph: into the text; else a free frame.
            if self.selected.is_some() {
                self.place_image(bytes, &path);
            } else {
                self.place_image_item(bytes, &path);
            }
        } else {
            self.import_bytes(bytes, path);
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context, view: egui::Vec2) {
        let typing = ctx.egui_wants_keyboard_input();
        let k = ctx.input(|i| {
            let c = i.modifiers.command;
            let sh = i.modifiers.shift;
            let free = !c && !typing;
            Keys {
                fit: c && i.key_pressed(egui::Key::Num0),
                one: c && i.key_pressed(egui::Key::Num1),
                zin: c && (i.key_pressed(egui::Key::Plus) || i.key_pressed(egui::Key::Equals)),
                zout: c && i.key_pressed(egui::Key::Minus),
                v: free && i.key_pressed(egui::Key::V),
                w: free && i.key_pressed(egui::Key::W),
                t: free && i.key_pressed(egui::Key::T),
                h: free && i.key_pressed(egui::Key::H),
                export: c && i.key_pressed(egui::Key::E),
                open: c && !sh && i.key_pressed(egui::Key::O),
                import: c && i.key_pressed(egui::Key::I),
                save: c && !sh && i.key_pressed(egui::Key::S),
                save_as: c && sh && i.key_pressed(egui::Key::S),
                new: c && i.key_pressed(egui::Key::N),
                print: c && i.key_pressed(egui::Key::P),
                undo: c && !sh && i.key_pressed(egui::Key::Z) && !typing,
                redo: c
                    && ((sh && i.key_pressed(egui::Key::Z)) || i.key_pressed(egui::Key::Y))
                    && !typing,
                delete: free
                    && (i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace)),
                enter: free && i.key_pressed(egui::Key::Enter),
                escape: i.key_pressed(egui::Key::Escape),
                up: free && i.key_pressed(egui::Key::ArrowUp),
                down: free && i.key_pressed(egui::Key::ArrowDown),
                left: free && i.key_pressed(egui::Key::ArrowLeft),
                right: free && i.key_pressed(egui::Key::ArrowRight),
                shift: i.modifiers.shift,
                f: free && i.key_pressed(egui::Key::F),
                r: free && i.key_pressed(egui::Key::R),
                e: free && i.key_pressed(egui::Key::E),
                l: free && i.key_pressed(egui::Key::L),
                alt: i.modifiers.alt,
            }
        });
        if k.fit {
            self.canvas.fit_requested = true;
        }
        if k.one {
            self.canvas.set_zoom_centered(1.0, view);
        }
        if k.zin {
            self.canvas.zoom_by(1.25, view);
        }
        if k.zout {
            self.canvas.zoom_by(0.8, view);
        }
        if k.v {
            self.canvas.tool = Tool::Select;
        }
        if k.w {
            self.canvas.preview = !self.canvas.preview;
        }
        if k.t {
            self.canvas.tool = Tool::Text;
        }
        if k.h {
            self.canvas.tool = Tool::Hand;
        }
        if k.export {
            self.open_export_dialog();
        }
        if k.open || k.import {
            self.open_dialog();
        }
        if k.save {
            self.save();
        }
        if k.save_as {
            self.save_as();
        }
        if k.new {
            self.new_document();
        }
        if k.print {
            self.print();
        }
        if k.undo {
            self.undo();
        }
        if k.redo {
            self.redo();
        }
        if k.escape {
            self.canvas.loaded = None;
            if self.canvas.tool.draws() {
                self.canvas.tool = Tool::Select;
            }
            self.selected_item = None;
            if self.editing.is_some() {
                self.finish_edit();
            } else {
                self.select(None);
            }
        }
        if k.delete && self.editing.is_none() {
            if self.selected_item.is_some() {
                self.delete_selected_item();
            } else {
                self.delete_selected();
            }
        }
        if self.selected_item.is_some() && self.editing.is_none() {
            let step = if k.shift { 10.0 } else { 1.0 };
            let (dx, dy) = (
                f64::from(k.right as i8 - k.left as i8) * step,
                f64::from(k.down as i8 - k.up as i8) * step,
            );
            if dx != 0.0 || dy != 0.0 {
                self.nudge_item(dx, dy);
                self.history.close_group();
                return;
            }
        }
        if k.f {
            self.canvas.tool = Tool::Frame;
        }
        if k.r {
            self.canvas.tool = Tool::Rect;
        }
        if k.e {
            self.canvas.tool = Tool::Ellipse;
        }
        if k.l {
            self.canvas.tool = Tool::Line;
        }
        if k.enter {
            if let Some(id) = self.selected {
                self.start_edit(id);
            }
        }
        if (k.up || k.down) && self.editing.is_none() && self.selected_item.is_none() {
            if let Some((s, i)) = self.selected.and_then(|id| self.story_of(id)) {
                let len = self
                    .doc
                    .stories
                    .iter()
                    .find(|x| x.id == s)
                    .map_or(0, |x| x.blocks.len());
                let j = if k.up {
                    i.checked_sub(1)
                } else {
                    (i + 1 < len).then_some(i + 1)
                };
                if let Some(j) = j {
                    if k.alt {
                        let id = self.selected.unwrap_or(BlockId(0));
                        self.apply("Move", Command::Move { block: id, to: j });
                    } else {
                        let id = self
                            .doc
                            .stories
                            .iter()
                            .find(|x| x.id == s)
                            .map(|x| x.blocks[j].id);
                        self.select(id);
                    }
                }
            }
        }
    }

    /// Save the current page size as a named preset (PAGE-09).
    pub(crate) fn save_custom_preset(&mut self) {
        let name = self.preset_name.trim().to_string();
        let s = self.doc.setup.size;
        self.settings.custom_presets.retain(|(n, _, _)| *n != name);
        self.settings
            .custom_presets
            .push((name.clone(), s.width.0, s.height.0));
        if self.persistent {
            self.settings.save();
        }
        self.presets
            .retain(|p| !(p.group == "Custom" && p.name == name));
        self.presets.extend(custom_presets(&Settings {
            custom_presets: vec![(name.clone(), s.width.0, s.height.0)],
            ..Settings::default()
        }));
        self.preset_name.clear();
        self.notify(format!("Saved page size “{name}”"));
    }

    /// Undo back to (and including) history step `index` (0 = oldest).
    pub(crate) fn undo_to(&mut self, index: usize) {
        self.finish_edit();
        let n = self.history.labels().count();
        for _ in index..n {
            if self.history.undo(&mut self.doc).is_none() {
                break;
            }
        }
        self.dirty = true;
        self.relayout();
    }

    /// Open the Typeset sheet with a suggested pack (MAN-23, rules version).
    pub(crate) fn open_typeset(&mut self, found: Option<&pm_import::manuscript::Findings>) {
        let found = match found {
            Some(f) => f.clone(),
            None => pm_import::manuscript::detect(&self.doc).1,
        };
        let packs = self.all_packs();
        let name = if found.chapters + found.parts >= 2 || found.scene_breaks > 0 {
            if self.doc.notes.len() > 5 {
                "Non-fiction"
            } else {
                "Trade fiction"
            }
        } else if self.doc.stories.first().is_some_and(|s| {
            s.blocks
                .iter()
                .any(|b| b.role == pm_model::doc::Role::Table)
        }) {
            "Report"
        } else {
            "Trade fiction"
        };
        let pack = packs.iter().position(|p| p.name == name).unwrap_or(0);
        self.typeset = Some(TypesetDialog {
            pack,
            trim: None,
            smart_quotes: true,
            understand: self.ai.is_configured(),
            research: false,
            topic: String::new(),
            custom: None,
            contents: found.chapters + found.parts >= 3,
            editing: false,
        });
    }

    /// Typeset: rule-based manuscript detection + style pack, one undo step (MAN-30).
    pub(crate) fn run_typeset(&mut self, d: &TypesetDialog) {
        self.finish_edit();
        if d.research && d.custom.is_none() && self.ai.is_configured() && !d.topic.trim().is_empty()
        {
            self.start_research(d.clone());
            return;
        }
        let mut pack = match &d.custom {
            Some(p) => p.clone(),
            None => {
                let all = self.all_packs();
                all[d.pack.min(all.len() - 1)].clone()
            }
        };
        if d.trim.is_some() {
            pack.trim = d.trim.clone();
        }
        pack.smart_quotes = d.smart_quotes;
        let (detect, found) = pm_import::manuscript::detect(&self.doc);
        // Build the pack command against the document as detection leaves it.
        let mut scratch = self.doc.clone();
        let _ = detect.clone().apply(&mut scratch);
        let mut cmds = vec![detect];
        if pack.smart_quotes {
            let lang = if scratch.meta.language.is_empty() {
                "en".to_string()
            } else {
                scratch.meta.language.clone()
            };
            let mut quoted = Vec::new();
            for b in scratch.stories.iter().flat_map(|s| s.blocks.iter()) {
                if b.role == Role::Code {
                    continue;
                }
                let mut runs = b.runs.clone();
                let mut changed = false;
                for r in &mut runs {
                    if r.emphasis.code {
                        continue;
                    }
                    let t = pm_text::smart_punctuation(&r.text, &lang);
                    if t != r.text {
                        r.text = t;
                        changed = true;
                    }
                }
                if changed {
                    quoted.push(Command::SetRuns { block: b.id, runs });
                }
            }
            let q = Command::Batch(quoted);
            let _ = q.clone().apply(&mut scratch);
            cmds.push(q);
        }
        let styled = pm_model::stylepack::apply(&scratch, &pack);
        let _ = styled.clone().apply(&mut scratch);
        cmds.push(styled);
        if d.contents {
            let c = pm_model::stylepack::contents_command(&scratch, 1);
            let _ = c.clone().apply(&mut scratch);
            cmds.push(c);
        }
        // Deterministic polish on the typeset result (MAN-33), same undo step.
        let (polish, polished) = pm_layout::polish::polish(
            &scratch,
            &self.book,
            &self.fonts,
            &FlowOptions::default(),
            4,
        );
        cmds.push(polish);
        self.apply("Typeset manuscript", Command::Batch(cmds));
        let mut report = vec![format!(
            "Style: {} — {}",
            pack.name,
            pm_model::stylepack::summary(&pack)
        )];
        report.extend(found.lines());
        if found.lines().is_empty() {
            report.push("No chapter headings or scene breaks were recognised; the style was applied to the existing structure.".into());
        }
        if !pack.sources.is_empty() {
            report.push(format!(
                "Researched from {} source(s): {}",
                pack.sources.len(),
                pack.sources
                    .iter()
                    .take(3)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        self.manuscript_report = report;
        self.glosses.clear();
        self.variants = pm_import::consistency::check(&self.doc);
        self.manuscript_report.extend(polished.lines());
        self.right_tab = 0;
        self.canvas.fit_requested = true;
        self.notify(format!("Typeset as {}", pack.name));
        if d.understand && self.ai.is_configured() {
            self.start_understanding();
        }
    }

    /// Research a kind of book online, then typeset with the result (MAN-21).
    fn start_research(&mut self, d: TypesetDialog) {
        if self.job.is_some() {
            self.notify("The AI is busy; try again in a moment");
            return;
        }
        let cfg = self.ai.clone();
        let spend = self.spend.clone();
        let all = self.all_packs();
        let base = all[d.pack.min(all.len() - 1)].clone();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let (result, spend) = match pm_ai::connect(&cfg, spend.clone()) {
                Ok(p) => {
                    let r = pm_ai::manuscript::research_style_pack(&p, &cfg, &d.topic, &base)
                        .map_err(|e| e.to_string());
                    (r, p.spend())
                }
                Err(e) => (Err(e.to_string()), spend),
            };
            let _ = tx.send(JobResult::Research {
                result,
                dialog: Box::new(d),
                spend,
            });
        });
        self.job = Some(Job {
            label: "Researching the style online".into(),
            rx,
            progress: Arc::new(Mutex::new("Searching publishers' conventions…".into())),
            cancel: Arc::new(AtomicBool::new(false)),
            started: Instant::now(),
        });
    }

    /// Label inline meaning and collect gloss suggestions (MAN-10..16).
    pub(crate) fn start_understanding(&mut self) {
        if self.job.is_some() {
            self.notify("The AI is busy; run the reading again from the manuscript report");
            return;
        }
        let doc = self.doc.clone();
        let cfg = self.ai.clone();
        let spend = self.spend.clone();
        let (tx, rx) = channel();
        let (n, _, usd) = pm_ai::manuscript::estimate(&doc, &cfg);
        let progress = Arc::new(Mutex::new(format!(
            "Reading the manuscript (about {n} part(s), ~${usd:.2})…"
        )));
        let cancel = Arc::new(AtomicBool::new(false));
        let (p2, c2) = (progress.clone(), cancel.clone());
        std::thread::spawn(move || {
            let (result, spend) = match pm_ai::connect(&cfg, spend.clone()) {
                Ok(p) => {
                    let r = pm_ai::manuscript::understand(
                        &p,
                        &cfg,
                        &doc,
                        &|done, total| {
                            if let Ok(mut m) = p2.lock() {
                                *m = format!("Reading the manuscript ({done}/{total})…");
                            }
                        },
                        &c2,
                    )
                    .map_err(|e| e.to_string());
                    (r, p.spend())
                }
                Err(e) => (Err(e.to_string()), spend),
            };
            let _ = tx.send(JobResult::Understand { result, spend });
        });
        self.job = Some(Job {
            label: "AI is reading the manuscript".into(),
            rx,
            progress,
            cancel,
            started: Instant::now(),
        });
    }

    /// Accept one gloss suggestion as a footnote (MAN-13).
    pub(crate) fn accept_gloss(&mut self, i: usize) {
        if i >= self.glosses.len() {
            return;
        }
        let g = self.glosses.remove(i);
        match pm_ai::manuscript::gloss_command(&self.doc, &g, pm_model::doc::NoteKind::Footnote) {
            Some(cmd) => self.apply("Add gloss", cmd),
            None => self.notify(format!(
                "\u{201c}{}\u{201d} is no longer in the text",
                g.term
            )),
        }
    }

    /// Accept every gloss as one undo step.
    /// Put every gloss suggestion in a glossary at the back (MAN-31, MAN-24).
    pub(crate) fn glosses_to_glossary(&mut self) {
        let mut entries: Vec<(String, String)> = std::mem::take(&mut self.glosses)
            .into_iter()
            .map(|g| (g.term, g.definition))
            .collect();
        // Keep the entries of an existing generated glossary.
        if let Some(story) = self.doc.stories.first() {
            if let Some(i) = story
                .blocks
                .iter()
                .position(|b| b.role.is_heading() && b.text().trim() == "Glossary")
            {
                for b in story.blocks[i + 1..]
                    .iter()
                    .take_while(|b| !b.role.is_heading())
                {
                    if let (Some(t), Some(rest)) = (b.runs.first(), b.runs.get(1)) {
                        entries.push((
                            t.text.clone(),
                            rest.text.trim_start_matches('\u{2002}').to_string(),
                        ));
                    }
                }
            }
        }
        let n = entries.len();
        let cmd = pm_model::stylepack::glossary_command(&self.doc, &entries);
        self.apply("Glossary", cmd);
        self.notify(format!(
            "Glossary with {n} entr{} at the back",
            if n == 1 { "y" } else { "ies" }
        ));
    }

    /// Use one form of an inconsistently written word everywhere (MAN-16).
    pub(crate) fn unify_variant(&mut self, i: usize, keep: String) {
        if i >= self.variants.len() {
            return;
        }
        let v = self.variants.remove(i);
        let cmd = pm_import::consistency::unify(&self.doc, &v, &keep);
        self.apply("Consistent spelling", cmd);
        self.notify(format!("\u{201c}{keep}\u{201d} used throughout"));
    }

    /// Built-in house styles followed by the user's saved ones.
    pub(crate) fn all_packs(&self) -> Vec<pm_model::stylepack::StylePack> {
        let mut v = pm_model::stylepack::builtin_packs();
        v.extend(self.user_packs.iter().cloned());
        v
    }

    /// Save a house style to the styles folder (and optionally elsewhere).
    pub(crate) fn save_pack(&mut self, pack: &pm_model::stylepack::StylePack, export: bool) {
        let json = pm_model::stylepack::pack_to_json(pack);
        let file: String = pack
            .name
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == ' ' || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let target = if export {
            rfd::FileDialog::new()
                .add_filter("House style", &[pm_model::stylepack::PACK_EXTENSION])
                .set_file_name(format!("{file}.{}", pm_model::stylepack::PACK_EXTENSION))
                .save_file()
        } else {
            let dir = styles_dir();
            let _ = std::fs::create_dir_all(&dir);
            Some(dir.join(format!("{file}.{}", pm_model::stylepack::PACK_EXTENSION)))
        };
        let Some(path) = target else { return };
        match std::fs::write(&path, json) {
            Ok(()) => {
                if !export || path.parent() == Some(styles_dir().as_path()) {
                    self.user_packs.retain(|p| p.name != pack.name);
                    self.user_packs.push(pack.clone());
                }
                self.notify(format!("Saved style \u{201c}{}\u{201d}", pack.name));
            }
            Err(e) => self.notify(format!("Could not save the style: {e}")),
        }
    }

    /// Load a `.pmstyle` file into the open Typeset sheet.
    pub(crate) fn load_pack_file(&mut self) -> Option<pm_model::stylepack::StylePack> {
        let path = rfd::FileDialog::new()
            .add_filter("House style", &[pm_model::stylepack::PACK_EXTENSION])
            .pick_file()?;
        match std::fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|s| pm_model::stylepack::pack_from_json(&s))
        {
            Ok(p) => Some(p),
            Err(e) => {
                self.notify(format!("Could not open the style: {e}"));
                None
            }
        }
    }

    /// Polish the layout (MAN-33): runt chapter endings are pulled back by
    /// setting a few paragraphs one line tighter. A separate undo step.
    pub(crate) fn polish(&mut self) {
        self.finish_edit();
        let (cmd, p) = pm_layout::polish::polish(
            &self.doc,
            &self.book,
            &self.fonts,
            &FlowOptions::default(),
            4,
        );
        if !matches!(&cmd, Command::Batch(v) if v.is_empty()) {
            self.apply("Polish", cmd);
        }
        self.manuscript_report
            .retain(|l| !l.starts_with("Polish:") && !l.contains("chapter ending"));
        self.manuscript_report.extend(p.lines());
    }

    /// Add a live table of contents (MAN-32).
    pub(crate) fn add_contents(&mut self) {
        let cmd = pm_model::stylepack::contents_command(&self.doc, 1);
        self.apply("Table of contents", cmd);
        self.notify("Table of contents added; page numbers update as you edit");
    }

    pub(crate) fn accept_all_glosses(&mut self) {
        let mut scratch = self.doc.clone();
        let mut cmds = Vec::new();
        for g in std::mem::take(&mut self.glosses) {
            if let Some(c) =
                pm_ai::manuscript::gloss_command(&scratch, &g, pm_model::doc::NoteKind::Footnote)
            {
                if c.clone().apply(&mut scratch).is_ok() {
                    cmds.push(c);
                }
            }
        }
        if !cmds.is_empty() {
            let n = cmds.len();
            self.apply("Add glosses", Command::Batch(cmds));
            self.notify(format!("Added {n} gloss(es) as footnotes"));
        }
    }

    pub(crate) fn open_export_dialog(&mut self) {
        self.export_dialog = Some(ExportDialog {
            preset: 1,
            crop_marks: false,
            bleed: true,
            all_pages: true,
            from: 1,
            to: self.layout.pages.len().max(1),
        });
    }

    pub(crate) fn set_dark(&mut self, ctx: &egui::Context, dark: bool) {
        self.dark = dark;
        theme::apply(ctx, self.palette(), dark);
        self.settings.dark = Some(dark);
        self.settings.save();
    }
}

struct Keys {
    fit: bool,
    one: bool,
    zin: bool,
    zout: bool,
    v: bool,
    w: bool,
    t: bool,
    h: bool,
    export: bool,
    open: bool,
    import: bool,
    save: bool,
    save_as: bool,
    new: bool,
    print: bool,
    undo: bool,
    redo: bool,
    delete: bool,
    enter: bool,
    escape: bool,
    up: bool,
    down: bool,
    left: bool,
    right: bool,
    shift: bool,
    f: bool,
    r: bool,
    e: bool,
    l: bool,
    alt: bool,
}

fn custom_presets(settings: &Settings) -> Vec<Preset> {
    settings
        .custom_presets
        .iter()
        .map(|(name, w, h)| Preset {
            group: "Custom".into(),
            name: name.clone(),
            width: *w,
            height: *h,
            unit: Unit::Pt,
        })
        .collect()
}

fn sanitize(s: &str) -> String {
    let t: String = s
        .chars()
        .map(|c| if "\\/:*?\"<>|".contains(c) { '_' } else { c })
        .collect();
    let t = t.trim().to_string();
    if t.is_empty() {
        "Untitled".into()
    } else {
        t
    }
}

fn sample_document(presets: &[Preset]) -> Document {
    let preset = presets
        .iter()
        .find(|p| p.name == "A5")
        .unwrap_or(&presets[0]);
    let base = PageSetup::for_preset(preset);
    let (setup, styles) = templates::apply("Book", &base);
    let mut d = Document::from_simple_markdown(setup, styles, SAMPLE);
    d.meta.title = "The Art of the Page".into();
    d
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if !self.shown {
            // Some launchers start GUI processes minimised or behind other windows;
            // always come up restored and focused.
            self.shown = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        // Unsaved changes: ask before closing.
        if ctx.input(|i| i.viewport().close_requested()) && self.dirty && !self.allow_close {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.confirm_close = true;
        }
        let title = format!(
            "{}{} — Page maker",
            if self.dirty { "• " } else { "" },
            self.title()
        );
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));

        self.poll_job(&ctx);
        self.handle_drops(&ctx);
        self.autosave();
        let pal = *self.palette();
        let view = ctx.content_rect().size();
        self.shortcuts(&ctx, view);

        let bar = Frame::new()
            .fill(pal.panel)
            .inner_margin(Margin::symmetric(12, 0))
            .stroke(Stroke::NONE);
        egui::Panel::top("top")
            .exact_size(44.0)
            .frame(bar)
            .show(ui, |ui| self.top_bar(ui));

        let side = Frame::new()
            .fill(pal.panel)
            .inner_margin(Margin::symmetric(12, 0));
        if !self.show_start {
            egui::Panel::left("pages")
                .exact_size(216.0)
                .resizable(false)
                .frame(side)
                .show(ui, |ui| self.left_panel(ui));
            egui::Panel::right("inspector")
                .exact_size(272.0)
                .resizable(false)
                .frame(side)
                .show(ui, |ui| self.inspector(ui));
        }

        egui::CentralPanel::no_frame().show(ui, |ui| {
            if self.show_start {
                self.start_screen(ui);
                return;
            }
            let facing = self.doc.setup.facing_pages;
            self.canvas.unit = self.unit;
            let items = self.item_views();
            let marks = if self.canvas.preview {
                Vec::new()
            } else {
                self.caret_marks()
            };
            let overlay = Overlay {
                marks,
                selected: self.selected,
                flagged: &self.flagged,
                editing: self.editing.as_ref().map(|e| e.block),
                items,
                selected_item: self.selected_item,
            };
            let out = self.canvas.show(
                ui,
                &self.layout,
                self.generation,
                facing,
                &self.book,
                &self.doc.assets,
                &overlay,
                &pal,
            );
            if let Some((id, r, done)) = out.item_rect {
                self.move_item(id, r, done);
            }
            if let Some(id) = out.clicked_item {
                self.select(None);
                self.selected_item = Some(id);
            }
            if let Some((tool, page, r)) = out.drawn {
                self.create_item(tool, page, r);
            }
            if let Some(id) = out.overset_clicked {
                // Loaded cursor: the next frame drawn continues this story (UI-08).
                if let Some(ItemKind::Text { story, .. }) =
                    self.doc.item(id).map(|i| i.kind.clone())
                {
                    self.canvas.loaded = Some(story);
                    self.canvas.tool = Tool::Frame;
                    self.notify("Click or drag on a page to continue the story in a new frame");
                }
            }
            // Clicks change the selection or caret after the page was painted.
            if out.clicked.is_some()
                || out.double_clicked.is_some()
                || out.text_drag.is_some()
                || out.clicked_empty
            {
                ctx.request_repaint();
            }
            let handled = out.item_rect.is_some()
                || out.clicked_item.is_some()
                || out.drawn.is_some()
                || out.overset_clicked.is_some();
            if handled {
            } else if let Some((p, x, y, started)) = out.text_drag {
                self.caret_drag(p, x, y, started);
            } else if let Some((p, x, y)) = out.double_clicked {
                if let Some(b) = self.layout.block_at(p, x, y) {
                    if self.editing.as_ref().map(|e| e.block) != Some(b) {
                        self.start_edit(b);
                    }
                    self.caret_click(p, x, y, true, false);
                }
            } else if let Some((p, x, y)) = out.clicked {
                let b = self.layout.block_at(p, x, y);
                let editing = self.editing.as_ref().map(|e| e.block);
                let shift = ui.input(|i| i.modifiers.shift);
                if self.canvas.tool == Tool::Text {
                    if let Some(b) = b {
                        if editing != Some(b) {
                            self.start_edit(b);
                        }
                        self.caret_click(p, x, y, false, shift);
                    }
                } else if b.is_some() && editing == b {
                    self.caret_click(p, x, y, false, shift);
                } else {
                    self.select(b);
                }
            } else if out.clicked_empty {
                self.select(None);
                self.selected_item = None;
            }
            self.text_editor(ui);
        });
        self.dialogs(&ctx);
        if self.allow_close {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn on_exit(&mut self) {
        // Clean exit: the autosave is no longer needed.
        let _ = std::fs::remove_file(&self.autosave_path);
    }
}

impl App {
    /// Called by the close dialog.
    pub(crate) fn close_now(&mut self) {
        self.allow_close = true;
        self.confirm_close = false;
    }
}
