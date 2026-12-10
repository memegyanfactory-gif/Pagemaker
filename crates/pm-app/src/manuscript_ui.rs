//! Manuscript autopilot in the app: typesetting and re-typesetting (MAN-30,
//! MAN-34), the manuscript report with per-item toggles, "Show me" and
//! accept all / one by one (MAN-51), suggestion marks on the page with an
//! accept/reject popover (MAN-52), the privacy summary before anything is
//! sent (MAN-53), and the follow-up AI passes: consistency of names and
//! numbers (MAN-16), style suggestion (MAN-23) and polish (MAN-33).

use std::sync::atomic::AtomicBool;
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use eframe::egui::{self, vec2, Color32, CornerRadius, RichText, Ui};
use pm_ai::editorial::{ConsistencyResult, GenreSuggestion, PolishFix, PolishProblem};
use pm_import::consistency::{Variant, VariantKind};
use pm_import::suggest;
use pm_layout::FlowOptions;
use pm_model::doc::{BlockId, Role};
use pm_model::edit::Command;
use pm_model::manuscript::{Placement, Source, Status, Suggestion, SuggestionKind};
use pm_model::stylepack::StylePack;

use crate::app::{App, Job, JobResult, TypesetDialog};
use crate::caret::CaretMap;
use crate::widgets::*;

/// An AI pass of the manuscript autopilot, run one after another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiTask {
    /// Inline meaning, block kinds, glosses, notes to the editor.
    Read,
    /// Names and numbers written more than one way.
    Consistency,
    /// House style and trim for the open Typeset sheet.
    Genre,
    /// Follow-up on chapter endings the rules could not fix; round number.
    Polish(u8),
}

/// What a manuscript AI job brings back.
pub enum ManuscriptJob {
    Consistency(ConsistencyResult),
    Genre(GenreSuggestion),
    Polish {
        fixes: Vec<PolishFix>,
        usd: f64,
        round: u8,
    },
}

/// Rounds of AI polish follow-up at most.
const POLISH_ROUNDS: u8 = 2;

/// A mark on the page: suggestion `id`, page, rectangle in page points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mark {
    pub id: u32,
    pub page: usize,
    pub rect: pm_layout::Rect,
    pub color: Color32,
}

/// UI state of the manuscript autopilot.
pub struct ManuscriptUi {
    /// Draw suggestion marks on the page.
    pub marks: bool,
    /// Popover for a clicked mark: suggestion id and where (screen).
    pub popover: Option<(u32, egui::Pos2)>,
    /// AI passes waiting for the user's consent (privacy summary shown).
    pub confirm: Option<Vec<AiTask>>,
    /// AI passes waiting to run (one job at a time).
    pub queue: Vec<AiTask>,
    /// Report groups opened or closed by the user.
    pub open: Vec<(String, bool)>,
    /// Re-typeset choices: pack index and trim (None = the pack's).
    pub pack: Option<usize>,
    pub trim: Option<Option<String>>,
    /// The suggestion last shown with "Show me" (drawn stronger).
    pub flash: Option<u32>,
    cache: Option<(u64, Vec<Mark>)>,
}

impl Default for ManuscriptUi {
    fn default() -> Self {
        ManuscriptUi {
            marks: true,
            popover: None,
            confirm: None,
            queue: Vec::new(),
            open: Vec::new(),
            pack: None,
            trim: None,
            flash: None,
            cache: None,
        }
    }
}

fn smart_quotes_command(doc: &pm_model::doc::Document) -> Command {
    let lang = if doc.meta.language.is_empty() {
        "en".to_string()
    } else {
        doc.meta.language.clone()
    };
    let mut quoted = Vec::new();
    for b in doc.stories.iter().flat_map(|s| s.blocks.iter()) {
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
    Command::Batch(quoted)
}

fn is_empty(c: &Command) -> bool {
    matches!(c, Command::Batch(v) if v.is_empty())
}

impl App {
    fn ms_state(&self) -> pm_model::manuscript::ManuscriptState {
        suggest::state(&self.doc)
    }

    /// Everything Typeset does, as one command built on a scratch copy:
    /// clear what an earlier pack derived, detect structure (leaving what the
    /// user turned off), smart quotes, the pack, contents, the suggestions
    /// (accepted ones put back), then polish (MAN-30, MAN-34).
    pub(crate) fn typeset_command(
        &self,
        pack: &StylePack,
        smart_quotes: bool,
        contents: bool,
    ) -> (
        Command,
        pm_import::manuscript::Findings,
        pm_layout::polish::Polished,
    ) {
        let mut scratch = self.doc.clone();
        let mut cmds = Vec::new();
        let mut step = |scratch: &mut pm_model::doc::Document, c: Command| {
            if !is_empty(&c) && c.clone().apply(scratch).is_ok() {
                cmds.push(c);
            }
        };
        let strip = pm_model::stylepack::strip_derived(&scratch);
        step(&mut scratch, strip);
        let keep = suggest::turned_off(&scratch);
        let (detect, found) = pm_import::manuscript::detect_except(&scratch, &keep);
        step(&mut scratch, detect);
        if smart_quotes {
            let q = smart_quotes_command(&scratch);
            step(&mut scratch, q);
        }
        let styled = pm_model::stylepack::apply(&scratch, pack);
        step(&mut scratch, styled);
        if contents {
            let c = pm_model::stylepack::contents_command(&scratch, 1);
            step(&mut scratch, c);
        }
        let mut st = suggest::state(&scratch);
        st.pack = Some(pack.clone());
        st.smart_quotes = smart_quotes;
        st.contents = contents;
        step(&mut scratch, Command::SetManuscript(Some(Box::new(st))));
        let mut items = suggest::from_findings(&found);
        let variants = pm_import::consistency::check(&scratch);
        items.extend(suggest::from_variants(&scratch, &variants, Source::Rules));
        let add = suggest::add(&scratch, items);
        step(&mut scratch, add);
        let re = suggest::reapply(&scratch);
        step(&mut scratch, re);
        let (polish, polished) = pm_layout::polish::polish(
            &scratch,
            &self.book,
            &self.fonts,
            &FlowOptions::default(),
            4,
        );
        step(&mut scratch, polish);
        (Command::Batch(cmds), found, polished)
    }

    /// Typeset (or re-typeset) with `pack` as one undo step and rebuild the report.
    pub(crate) fn typeset_with(
        &mut self,
        pack: &StylePack,
        smart_quotes: bool,
        contents: bool,
        label: &str,
    ) {
        self.finish_edit();
        let (cmd, found, polished) = self.typeset_command(pack, smart_quotes, contents);
        self.apply(label, cmd);
        let mut report = vec![format!(
            "Style: {} — {}",
            pack.name,
            pm_model::stylepack::summary(pack)
        )];
        report.extend(found.lines());
        if found.chapters + found.parts + found.scene_breaks == 0 && found.front_matter.is_empty() {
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
        report.extend(polished.lines());
        self.manuscript_report = report;
        self.ms.pack = None;
        self.ms.trim = None;
        self.right_tab = 0;
        self.canvas.fit_requested = true;
        self.notify(format!("Typeset as {}", pack.name));
    }

    /// Typeset from the sheet (MAN-30), then queue the AI passes asked for.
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
        self.typeset_with(&pack, d.smart_quotes, d.contents, "Typeset manuscript");
        if self.ai.is_configured() {
            // Consent was given in the sheet, which shows the privacy summary.
            if d.understand {
                self.ms.queue.push(AiTask::Read);
            }
            if d.consistency {
                self.ms.queue.push(AiTask::Consistency);
            }
            self.ms.queue.push(AiTask::Polish(1));
            self.run_queue();
        }
    }

    /// Re-typeset with another house style or trim, keeping every accepted
    /// suggestion (MAN-34).
    pub(crate) fn retypeset(&mut self, pack: StylePack) {
        let st = self.ms_state();
        self.typeset_with(&pack, st.smart_quotes, st.contents, "Re-typeset");
        if self.ai.is_configured() && !self.polish_problems().is_empty() {
            self.ask_ai(vec![AiTask::Polish(1)]);
        }
    }

    // ---------------------------------------------------------------- AI

    /// Ask for AI passes: straight away, or after the privacy summary when
    /// "Ask before sending" is on (MAN-53).
    pub(crate) fn ask_ai(&mut self, tasks: Vec<AiTask>) {
        if !self.ai.is_configured() {
            self.notify("Add a Claude API key in the AI tab first");
            return;
        }
        if self.ai.ask_before_sending {
            self.ms.confirm = Some(tasks);
        } else {
            self.ms.queue.extend(tasks);
            self.run_queue();
        }
    }

    /// What the tasks would send.
    pub(crate) fn privacy_lines(&self, tasks: &[AiTask]) -> Vec<String> {
        let mut v = pm_ai::editorial::privacy_summary(
            &self.doc,
            &self.ai,
            tasks.contains(&AiTask::Read),
            tasks.contains(&AiTask::Consistency),
            tasks.contains(&AiTask::Genre),
        );
        if tasks.iter().any(|t| matches!(t, AiTask::Polish(_))) {
            v.insert(
                1,
                "Polish: chapter titles and the first six words of the last paragraphs of chapters that end badly."
                    .into(),
            );
        }
        v
    }

    /// Start the next queued AI pass if none is running.
    pub(crate) fn run_queue(&mut self) {
        while self.job.is_none() && !self.ms.queue.is_empty() {
            let t = self.ms.queue.remove(0);
            match t {
                AiTask::Read => self.start_understanding(),
                AiTask::Consistency => self.start_consistency(),
                AiTask::Genre => self.start_genre(),
                AiTask::Polish(round) => self.start_polish_ai(round),
            }
        }
    }

    fn spawn_ai(
        &mut self,
        label: &str,
        status: String,
        work: impl FnOnce(&dyn pm_ai::Provider, &pm_ai::AiConfig) -> Result<ManuscriptJob, String>
            + Send
            + 'static,
    ) {
        let cfg = self.ai.clone();
        let spend = self.spend.clone();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let (result, spend) = match pm_ai::connect(&cfg, spend.clone()) {
                Ok(p) => {
                    let r = work(&p, &cfg);
                    (r, p.spend())
                }
                Err(e) => (Err(e.to_string()), spend),
            };
            let _ = tx.send(JobResult::Manuscript { result, spend });
        });
        self.job = Some(Job {
            label: label.into(),
            rx,
            progress: Arc::new(Mutex::new(status)),
            cancel: Arc::new(AtomicBool::new(false)),
            started: Instant::now(),
        });
    }

    /// Label inline meaning and collect suggestions (MAN-10..16).
    pub(crate) fn start_understanding(&mut self) {
        if self.job.is_some() {
            self.ms.queue.insert(0, AiTask::Read);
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

    fn start_consistency(&mut self) {
        let doc = self.doc.clone();
        self.spawn_ai(
            "AI is checking names and numbers",
            "Checking names and numbers…".into(),
            move |p, cfg| {
                pm_ai::editorial::consistency_pass(p, cfg, &doc)
                    .map(ManuscriptJob::Consistency)
                    .map_err(|e| e.to_string())
            },
        );
    }

    fn start_genre(&mut self) {
        let doc = self.doc.clone();
        let packs: Vec<(String, String)> = self
            .all_packs()
            .into_iter()
            .map(|p| (p.name, p.description))
            .collect();
        self.spawn_ai(
            "AI is choosing a style",
            "Reading the opening…".into(),
            move |p, cfg| {
                pm_ai::editorial::suggest_genre(p, cfg, &doc, &packs)
                    .map(ManuscriptJob::Genre)
                    .map_err(|e| e.to_string())
            },
        );
    }

    fn polish_problems(&self) -> Vec<PolishProblem> {
        pm_layout::polish::remaining(&self.doc, &self.book, &self.fonts, &FlowOptions::default())
            .into_iter()
            .map(|r| PolishProblem {
                chapter: r.title,
                heading: r.heading,
                lines_on_last_page: r.lines_on_last_page,
                paragraphs: r.paragraphs,
            })
            .collect()
    }

    fn start_polish_ai(&mut self, round: u8) {
        let problems = self.polish_problems();
        if problems.is_empty() {
            return;
        }
        self.spawn_ai(
            "AI is polishing chapter endings",
            "Looking at chapter endings…".into(),
            move |p, cfg| {
                pm_ai::editorial::polish_followup(p, cfg, &problems)
                    .map(|(fixes, usd)| ManuscriptJob::Polish { fixes, usd, round })
                    .map_err(|e| e.to_string())
            },
        );
    }

    /// The understanding pass finished: record its suggestions (styles take
    /// effect, glosses wait) as one undo step.
    pub(crate) fn understanding_done(&mut self, u: pm_ai::manuscript::Understanding) {
        let items = pm_ai::manuscript::suggestions(&u);
        let cmd = suggest::add(&self.doc, items);
        self.apply("AI reading", cmd);
        self.manuscript_report.extend(u.lines());
        self.right_tab = 0;
        self.ms.cache = None;
        self.notify(format!("AI read the manuscript (${:.2})", u.usd));
    }

    /// A manuscript AI job finished.
    pub(crate) fn manuscript_job_done(&mut self, result: Result<ManuscriptJob, String>) {
        match result {
            Ok(ManuscriptJob::Consistency(r)) => {
                let vs: Vec<Variant> = r
                    .groups
                    .iter()
                    .map(|g| Variant {
                        kind: VariantKind::from_label(&g.what).unwrap_or(VariantKind::Names),
                        forms: g.forms.clone(),
                    })
                    .collect();
                let n = vs.len();
                if n > 0 {
                    let items = suggest::from_variants(&self.doc, &vs, Source::Ai);
                    let cmd = suggest::add(&self.doc, items);
                    self.apply("AI consistency check", cmd);
                }
                self.manuscript_report.push(format!(
                    "AI: {n} name or number{} written more than one way (${:.2})",
                    if n == 1 { "" } else { "s" },
                    r.usd
                ));
                self.right_tab = 0;
            }
            Ok(ManuscriptJob::Genre(g)) => {
                if let Some(d) = self.typeset.as_mut() {
                    d.pack = g.pack;
                    d.custom = None;
                    d.trim = g.trim.clone();
                    d.genre_reason = g.reason.clone();
                }
                self.notify(format!("AI suggests a style: {}", g.reason));
            }
            Ok(ManuscriptJob::Polish { fixes, usd, round }) => {
                self.polish_ai_done(&fixes, usd, round)
            }
            Err(e) => self.notify(format!("AI failed: {e}")),
        }
        self.run_queue();
    }

    /// Apply the AI's polish changes if they leave fewer runt chapter endings.
    fn polish_ai_done(&mut self, fixes: &[PolishFix], usd: f64, round: u8) {
        let opts = FlowOptions::default();
        let before = pm_layout::polish::runt_count(&self.doc, &self.book, &self.fonts, &opts);
        let list: Vec<(BlockId, i8)> = fixes.iter().map(|f| (f.block, f.delta)).collect();
        let cmd = pm_layout::polish::fixes_command(&self.doc, &list);
        let mut scratch = self.doc.clone();
        let after = match cmd.clone().apply(&mut scratch) {
            Ok(_) => pm_layout::polish::runt_count(&scratch, &self.book, &self.fonts, &opts),
            Err(_) => before,
        };
        self.manuscript_report
            .retain(|l| !l.starts_with("AI polish"));
        if !list.is_empty() && after < before {
            self.apply("AI polish", cmd);
            self.manuscript_report.push(format!(
                "AI polish: {} of {before} remaining chapter ending{} fixed by setting {} paragraph{} a line tighter or looser (${usd:.2})",
                before - after,
                if before == 1 { "" } else { "s" },
                list.len(),
                if list.len() == 1 { "" } else { "s" }
            ));
            if after > 0 && round < POLISH_ROUNDS {
                self.ms.queue.push(AiTask::Polish(round + 1));
            }
        } else {
            self.manuscript_report.push(format!(
                "AI polish: no change helped the {before} remaining chapter ending{} (${usd:.2})",
                if before == 1 { "" } else { "s" }
            ));
        }
    }

    // ---------------------------------------------------------------- decisions

    /// Accept or reject suggestions as one undo step.
    pub(crate) fn decide(&mut self, ids: &[u32], accept: bool, choice: Option<&str>) {
        if ids.is_empty() {
            return;
        }
        self.finish_edit();
        let cmd = suggest::decide(&self.doc, ids, accept, choice);
        let label = if accept {
            "Accept suggestion"
        } else {
            "Turn suggestion off"
        };
        self.apply(label, cmd);
        self.ms.cache = None;
    }

    /// Accept a gloss with a placement (footnote, endnote or glossary).
    pub(crate) fn accept_gloss_as(&mut self, id: u32, p: Placement) {
        self.finish_edit();
        let mut scratch = self.doc.clone();
        let mut cmds = Vec::new();
        let place = suggest::set_placement(&scratch, id, p);
        if place.clone().apply(&mut scratch).is_ok() {
            cmds.push(place);
        }
        cmds.push(suggest::decide(&scratch, &[id], true, None));
        self.apply("Add gloss", Command::Batch(cmds));
        self.ms.cache = None;
    }

    /// Every pending gloss, one placement, one undo step.
    pub(crate) fn accept_all_glosses_as(&mut self, p: Placement) {
        let ids: Vec<u32> = self
            .ms_state()
            .pending()
            .filter(|s| matches!(s.kind, SuggestionKind::Gloss { .. }))
            .map(|s| s.id)
            .collect();
        if ids.is_empty() {
            return;
        }
        self.finish_edit();
        let mut scratch = self.doc.clone();
        let mut cmds = Vec::new();
        for id in &ids {
            let c = suggest::set_placement(&scratch, *id, p);
            if c.clone().apply(&mut scratch).is_ok() {
                cmds.push(c);
            }
        }
        cmds.push(suggest::decide(&scratch, &ids, true, None));
        self.apply("Add glosses", Command::Batch(cmds));
        self.ms.cache = None;
        self.notify(format!(
            "Added {} gloss(es) as {}",
            ids.len(),
            p.label().to_lowercase()
        ));
    }

    /// Scroll to a suggestion and select its block (MAN-51 "Show me").
    pub(crate) fn show_me(&mut self, id: u32) {
        let st = self.ms_state();
        let Some(s) = st.get(id) else { return };
        let block = suggest::ranges(&self.doc, s)
            .first()
            .map(|r| r.0)
            .unwrap_or(s.block);
        if let Some((page, _)) = self.layout.find_block(block) {
            self.canvas.scroll_to_page = Some(page);
        }
        self.select(Some(block));
        self.ms.flash = Some(id);
    }

    // ---------------------------------------------------------------- marks

    /// Marks for pending glosses and consistency fixes and for the AI's
    /// inline styles (MAN-52), cached per layout generation.
    pub(crate) fn suggestion_marks(&mut self) -> Vec<Mark> {
        if !self.ms.marks || self.canvas.preview || self.doc.manuscript.is_none() {
            return Vec::new();
        }
        if let Some((g, m)) = &self.ms.cache {
            if *g == self.generation {
                return m.clone();
            }
        }
        let pal = *self.palette();
        let st = self.ms_state();
        let mut maps: std::collections::HashMap<BlockId, CaretMap> = Default::default();
        let mut out = Vec::new();
        for s in &st.suggestions {
            let color = match (&s.kind, s.status) {
                (SuggestionKind::Gloss { .. }, Status::Pending) => pal.accent,
                (SuggestionKind::Variant { .. }, Status::Pending) => pal.warn,
                (SuggestionKind::Inline { .. }, Status::Accepted) if s.source == Source::Ai => {
                    Color32::from_rgb(150, 110, 200)
                }
                _ => continue,
            };
            for (block, a, e) in suggest::ranges(&self.doc, s) {
                let map = maps.entry(block).or_insert_with(|| {
                    let text = self.doc.block(block).map(|b| b.text()).unwrap_or_default();
                    CaretMap::build(&self.layout, &self.book, block, &text)
                });
                for (page, rect) in map.selection_rects(a, e) {
                    out.push(Mark {
                        id: s.id,
                        page,
                        rect,
                        color,
                    });
                }
                if out.len() > 3000 {
                    break;
                }
            }
        }
        self.ms.cache = Some((self.generation, out.clone()));
        out
    }

    /// The suggestion whose mark is under a page point.
    pub(crate) fn mark_at(&mut self, page: usize, x: f64, y: f64) -> Option<u32> {
        self.suggestion_marks()
            .into_iter()
            .find(|m| {
                m.page == page
                    && x >= m.rect.x - 1.0
                    && x <= m.rect.x + m.rect.w + 1.0
                    && y >= m.rect.y - 1.0
                    && y <= m.rect.y + m.rect.h + 3.0
            })
            .map(|m| m.id)
    }

    /// Open the popover for a mark clicked on the page.
    pub(crate) fn open_popover(&mut self, id: u32, page: usize, x: f64, y: f64) {
        let r = pm_layout::Rect {
            x,
            y,
            w: 0.0,
            h: 0.0,
        };
        let at = self
            .canvas
            .screen_rect(page, r)
            .map(|r| r.min + vec2(0.0, 14.0))
            .unwrap_or(egui::pos2(400.0, 300.0));
        self.ms.popover = Some((id, at));
    }

    /// The accept/reject popover on the page (MAN-52).
    pub(crate) fn popover_ui(&mut self, ctx: &egui::Context) {
        let Some((id, at)) = self.ms.popover else {
            return;
        };
        let st = self.ms_state();
        let Some(s) = st.get(id).cloned() else {
            self.ms.popover = None;
            return;
        };
        let pal = *self.palette();
        let mut act: Option<Act> = None;
        let mut close = false;
        egui::Area::new(egui::Id::NULL.with("suggestion-popover"))
            .order(egui::Order::Foreground)
            .fixed_pos(at)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_max_width(260.0);
                    ui.label(RichText::new(title(&s)).strong().small());
                    ui.label(RichText::new(s.label()).small());
                    ui.horizontal_wrapped(|ui| {
                        act = suggestion_buttons(ui, &s, &pal);
                        if small_button(ui, "Close", &pal).clicked() {
                            close = true;
                        }
                    });
                });
            });
        if let Some(a) = act {
            self.do_act(a);
            close = true;
        }
        if close {
            self.ms.popover = None;
            ctx.request_repaint();
        }
    }

    fn do_act(&mut self, a: Act) {
        match a {
            Act::Accept(id, choice) => self.decide(&[id], true, choice.as_deref()),
            Act::Reject(id) => self.decide(&[id], false, None),
            Act::Gloss(id, p) => self.accept_gloss_as(id, p),
            Act::Show(id) => self.show_me(id),
        }
    }

    /// Consent window listing what will be sent (MAN-53).
    pub(crate) fn confirm_ui(&mut self, ctx: &egui::Context) {
        let Some(tasks) = self.ms.confirm.clone() else {
            return;
        };
        let pal = *self.palette();
        let lines = self.privacy_lines(&tasks);
        let mut go = None;
        egui::Window::new("Before sending to the AI")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.set_width(420.0);
                for l in &lines {
                    ui.label(RichText::new(format!("• {l}")).small());
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if primary_button(ui, "Send", &pal).clicked() {
                        go = Some(true);
                    }
                    if small_button(ui, "Cancel", &pal).clicked() {
                        go = Some(false);
                    }
                });
            });
        match go {
            Some(true) => {
                self.ms.confirm = None;
                self.ms.queue.extend(tasks);
                self.run_queue();
            }
            Some(false) => self.ms.confirm = None,
            None => {}
        }
    }

    // ---------------------------------------------------------------- report

    fn group_open(&self, g: &str, default: bool) -> bool {
        self.ms
            .open
            .iter()
            .find(|(n, _)| n == g)
            .map_or(default, |x| x.1)
    }

    fn set_group_open(&mut self, g: &str, open: bool) {
        self.ms.open.retain(|(n, _)| n != g);
        self.ms.open.push((g.to_string(), open));
    }

    /// The Manuscript report in the Design tab (MAN-51).
    pub(crate) fn manuscript_report_ui(&mut self, ui: &mut Ui) {
        if self.manuscript_report.is_empty() && self.doc.manuscript.is_none() {
            return;
        }
        let pal = *self.palette();
        ui.add_space(6.0);
        egui::Frame::new()
            .fill(pal.field)
            .corner_radius(CornerRadius::same(8))
            .inner_margin(egui::Margin::same(10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                section_title(ui, "Manuscript report", &pal);
                for l in &self.manuscript_report {
                    ui.label(RichText::new(format!("• {l}")).small());
                }
                self.retypeset_row(ui, &pal);
                self.suggestions_ui(ui, &pal);
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    if self.ai.is_configured() && self.job.is_none() {
                        if small_button(ui, "AI: read inline meaning again", &pal).clicked() {
                            self.ask_ai(vec![AiTask::Read]);
                        }
                        if small_button(ui, "AI: check names and numbers", &pal).clicked() {
                            self.ask_ai(vec![AiTask::Consistency]);
                        }
                    }
                    if small_button(ui, "Polish again", &pal)
                        .on_hover_text(
                            "Pull back chapter endings left with a line or two on a page",
                        )
                        .clicked()
                    {
                        self.polish();
                        if self.ai.is_configured() && !self.polish_problems().is_empty() {
                            self.ask_ai(vec![AiTask::Polish(1)]);
                        }
                    }
                });
                ui.horizontal(|ui| {
                    if small_button(ui, "Undo typesetting", &pal).clicked() {
                        self.undo();
                        self.manuscript_report.clear();
                    }
                    if small_button(ui, "Dismiss", &pal).clicked() {
                        self.manuscript_report.clear();
                    }
                });
            });
    }

    /// House style and trim with "Re-typeset" (MAN-34).
    fn retypeset_row(&mut self, ui: &mut Ui, pal: &crate::theme::Palette) {
        let Some(current) = self.ms_state().pack else {
            return;
        };
        let packs = self.all_packs();
        let chosen = self
            .ms
            .pack
            .or_else(|| packs.iter().position(|p| p.name == current.name));
        ui.add_space(6.0);
        section_title(ui, "Re-typeset", pal);
        let mut pick_pack = None;
        let mut pick_trim = None;
        ui.horizontal_wrapped(|ui| {
            let name = chosen.map_or(current.name.clone(), |i| packs[i].name.clone());
            egui::ComboBox::from_id_salt("retypeset-pack")
                .selected_text(name)
                .width(130.0)
                .show_ui(ui, |ui| {
                    for (i, p) in packs.iter().enumerate() {
                        if ui.selectable_label(chosen == Some(i), &p.name).clicked() {
                            pick_pack = Some(i);
                        }
                    }
                });
            let trim = match &self.ms.trim {
                Some(t) => t.clone(),
                None => current.trim.clone(),
            };
            egui::ComboBox::from_id_salt("retypeset-trim")
                .selected_text(trim.clone().unwrap_or_else(|| "Current size".into()))
                .width(90.0)
                .show_ui(ui, |ui| {
                    for t in pm_ai::editorial::TRIMS {
                        if ui.selectable_label(trim.as_deref() == Some(t), t).clicked() {
                            pick_trim = Some(Some(t.to_string()));
                        }
                    }
                });
        });
        if let Some(i) = pick_pack {
            self.ms.pack = Some(i);
        }
        if let Some(t) = pick_trim {
            self.ms.trim = Some(t);
        }
        // The page size was changed by hand since typesetting.
        let drifted = current
            .trim
            .as_deref()
            .and_then(pm_model::page::find_preset)
            .is_some_and(|p| {
                let s = pm_model::page::PageSetup::for_preset(&p).size;
                (s.width.0 - self.doc.setup.size.width.0).abs() > 0.5
                    || (s.height.0 - self.doc.setup.size.height.0).abs() > 0.5
            });
        if drifted {
            hint(
                ui,
                "The page size changed since typesetting; re-typeset to fit the style to it.",
                pal,
            );
        }
        if small_button(ui, "Re-typeset", pal)
            .on_hover_text("Apply the style again in one step; accepted suggestions are kept")
            .clicked()
        {
            let mut pack = match self.ms.pack {
                Some(i) => packs[i].clone(),
                None => current.clone(),
            };
            // The trim shown in the menu; a page size set by hand since
            // typesetting is kept unless a trim is picked.
            pack.trim = match self.ms.trim.clone() {
                Some(t) => t,
                None if drifted => None,
                None => current.trim.clone(),
            };
            pack.smart_quotes = current.smart_quotes;
            self.retypeset(pack);
        }
    }

    /// Grouped suggestions with toggles, "Show me" and accept all (MAN-51).
    fn suggestions_ui(&mut self, ui: &mut Ui, pal: &crate::theme::Palette) {
        let st = self.ms_state();
        if st.suggestions.is_empty() {
            return;
        }
        let mut acts: Vec<Act> = Vec::new();
        let mut bulk: Option<(Vec<u32>, bool)> = None;
        let mut gloss_all: Option<Placement> = None;
        let mut toggle_open: Option<(String, bool)> = None;
        ui.add_space(6.0);
        section_title(ui, "Suggestions", pal);
        ui.horizontal_wrapped(|ui| {
            let pending: Vec<u32> = st.pending().map(|s| s.id).collect();
            if !pending.is_empty() && small_button(ui, "Accept all", pal).clicked() {
                bulk = Some((pending.clone(), true));
            }
            if !pending.is_empty() && small_button(ui, "Skip all", pal).clicked() {
                bulk = Some((pending, false));
            }
            ui.checkbox(&mut self.ms.marks, "Marks on the page");
        });
        for (group, on, total) in st.groups() {
            let items: Vec<&Suggestion> = st
                .suggestions
                .iter()
                .filter(|s| s.group() == group)
                .collect();
            let review = items[0].needs_review();
            let pending = items.iter().filter(|s| s.status == Status::Pending).count();
            let open = self.group_open(&group, review && pending > 0);
            ui.horizontal(|ui| {
                if !review {
                    let mut all = on == total;
                    if ui
                        .checkbox(&mut all, "")
                        .on_hover_text("Turn the whole group on or off")
                        .changed()
                    {
                        bulk = Some((items.iter().map(|s| s.id).collect(), all));
                    }
                }
                let head = if review {
                    format!("{group} ({pending} to review)")
                } else {
                    format!("{group} ({on} of {total} on)")
                };
                let arrow = if open { "\u{2013}" } else { "+" };
                if ui
                    .selectable_label(false, RichText::new(format!("{arrow} {head}")).small())
                    .clicked()
                {
                    toggle_open = Some((group.clone(), !open));
                }
            });
            if !open {
                continue;
            }
            if group == "Glosses" && pending > 1 {
                ui.horizontal_wrapped(|ui| {
                    if small_button(ui, "All as footnotes", pal).clicked() {
                        gloss_all = Some(Placement::Footnote);
                    }
                    if small_button(ui, "All as endnotes", pal).clicked() {
                        gloss_all = Some(Placement::Endnote);
                    }
                    if small_button(ui, "All to a glossary", pal).clicked() {
                        gloss_all = Some(Placement::Glossary);
                    }
                });
            }
            for s in items.iter().take(60) {
                ui.indent(("sg", s.id), |ui| {
                    if review {
                        ui.label(RichText::new(s.label()).small());
                        ui.horizontal_wrapped(|ui| {
                            if let Some(a) = suggestion_buttons(ui, s, pal) {
                                acts.push(a);
                            }
                            if small_button(ui, "Show me", pal).clicked() {
                                acts.push(Act::Show(s.id));
                            }
                        });
                    } else {
                        ui.horizontal(|ui| {
                            let mut on = s.status == Status::Accepted;
                            let text: String = match s.label() {
                                l if l.is_empty() => self
                                    .doc
                                    .block(s.block)
                                    .map(|b| b.text().chars().take(36).collect())
                                    .unwrap_or_default(),
                                l => l.chars().take(36).collect(),
                            };
                            if ui.checkbox(&mut on, RichText::new(text).small()).changed() {
                                acts.push(if on {
                                    Act::Accept(s.id, None)
                                } else {
                                    Act::Reject(s.id)
                                });
                            }
                            if ui
                                .small_button("Show me")
                                .on_hover_text("Scroll to it on the page")
                                .clicked()
                            {
                                acts.push(Act::Show(s.id));
                            }
                        });
                    }
                });
            }
            if items.len() > 60 {
                hint(ui, &format!("… and {} more", items.len() - 60), pal);
            }
        }
        if let Some((g, o)) = toggle_open {
            self.set_group_open(&g, o);
        }
        if let Some(p) = gloss_all {
            self.accept_all_glosses_as(p);
        } else if let Some((ids, accept)) = bulk {
            self.decide(&ids, accept, None);
        } else if let Some(a) = acts.into_iter().next() {
            self.do_act(a);
        }
    }
}

/// A decision taken in the report or the popover.
#[derive(Debug, Clone, PartialEq)]
enum Act {
    Accept(u32, Option<String>),
    Reject(u32),
    Gloss(u32, Placement),
    Show(u32),
}

fn title(s: &Suggestion) -> String {
    let who = if s.source == Source::Ai {
        "AI"
    } else {
        "Rules"
    };
    match &s.kind {
        SuggestionKind::Inline { style, .. } => format!("{who}: set as {style}"),
        SuggestionKind::Block { style } => format!("{who}: {style} paragraph"),
        SuggestionKind::Gloss { .. } => format!("{who}: suggested gloss"),
        SuggestionKind::Variant { what, .. } => {
            format!("{who}: written more than one way ({what})")
        }
        SuggestionKind::Marker { .. } => format!("{who}: note to the editor, kept out of print"),
    }
}

/// Accept / reject buttons for one suggestion.
fn suggestion_buttons(ui: &mut Ui, s: &Suggestion, pal: &crate::theme::Palette) -> Option<Act> {
    let mut act = None;
    match (&s.kind, s.status) {
        (SuggestionKind::Gloss { placement, .. }, st) => {
            for p in Placement::ALL {
                if st == Status::Accepted && *placement == p {
                    continue;
                }
                let label = match (st, p) {
                    (Status::Accepted, Placement::Glossary) => "Move to the glossary".to_string(),
                    (Status::Accepted, _) => format!("Make it an {}", p.label().to_lowercase()),
                    (_, Placement::Glossary) => "Add to glossary".to_string(),
                    _ => format!("Add as {}", p.label().to_lowercase()),
                };
                let label = label.replace("an footnote", "a footnote");
                if small_button(ui, &label, pal).clicked() {
                    act = Some(Act::Gloss(s.id, p));
                }
            }
            let off = if st == Status::Accepted {
                "Remove"
            } else {
                "Skip"
            };
            if st != Status::Rejected && small_button(ui, off, pal).clicked() {
                act = Some(Act::Reject(s.id));
            }
        }
        (SuggestionKind::Variant { forms, keep, .. }, st) => {
            if st == Status::Accepted {
                ui.label(
                    RichText::new(format!(
                        "Using \u{201c}{}\u{201d}",
                        keep.clone().unwrap_or_default()
                    ))
                    .small(),
                );
            } else {
                for (f, _) in forms {
                    if small_button(ui, &format!("Use {f}"), pal).clicked() {
                        act = Some(Act::Accept(s.id, Some(f.clone())));
                    }
                }
                if st == Status::Pending && small_button(ui, "Ignore", pal).clicked() {
                    act = Some(Act::Reject(s.id));
                }
            }
        }
        (_, Status::Accepted) => {
            if small_button(ui, "Turn off", pal).clicked() {
                act = Some(Act::Reject(s.id));
            }
        }
        (_, _) => {
            if small_button(ui, "Turn on", pal).clicked() {
                act = Some(Act::Accept(s.id, None));
            }
        }
    }
    act
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_name_the_source() {
        let s = Suggestion {
            id: 1,
            block: BlockId(1),
            kind: SuggestionKind::Inline {
                style: "Foreign".into(),
                start: 0,
                text: "kist".into(),
            },
            status: Status::Accepted,
            source: Source::Ai,
        };
        assert_eq!(title(&s), "AI: set as Foreign");
    }
}
