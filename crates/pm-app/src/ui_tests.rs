//! Headless UI tests: drive the real app with egui_kittest (simulated clicks and
//! keys, no window), and render screenshots for visual review.
//!
//! `cargo test -p pm-app` runs the checks; `cargo test -p pm-app shots -- --ignored`
//! also writes PNGs of each screen to `target/ui-shots/`.

use eframe::egui::{vec2, Event, Key, Modifiers, PointerButton, Pos2};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use pm_model::doc::Role;

use crate::app::App;

fn harness() -> Harness<'static, App> {
    Harness::builder()
        .with_size(vec2(1440.0, 900.0))
        .wgpu()
        .build_eframe(|cc| App::new_for_tests(cc))
}

fn shot(h: &mut Harness<App>, name: &str) {
    if std::env::var_os("PM_UI_SHOTS").is_none() {
        return;
    }
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/ui-shots");
    let _ = std::fs::create_dir_all(&dir);
    match h.render() {
        Ok(img) => {
            let _ = img.save(dir.join(format!("{name}.png")));
        }
        Err(e) => eprintln!("render failed: {e}"),
    }
}

fn click_at(h: &mut Harness<App>, p: Pos2, double: bool) {
    let ev = |pressed| Event::PointerButton {
        pos: p,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    h.input_mut().events.push(Event::PointerMoved(p));
    h.run_steps(2);
    let n = if double { 2 } else { 1 };
    for _ in 0..n {
        h.input_mut().events.push(ev(true));
        h.input_mut().events.push(ev(false));
        h.run_steps(1);
    }
    h.run_steps(3);
}

fn key(h: &mut Harness<App>, k: Key, modifiers: Modifiers) {
    h.key_press_modifiers(modifiers, k);
    h.run_steps(4);
}

fn open_sample(h: &mut Harness<App>) {
    h.run_steps(3);
    h.get_by_label("Try the sample").click();
    h.run_steps(6);
    assert!(!h.state().show_start, "start screen should close");
}

/// Screen point at the centre of a block's first area.
fn block_point(h: &Harness<App>, role: Role) -> (pm_model::doc::BlockId, Pos2) {
    let app = h.state();
    let id = app.doc.stories[0]
        .blocks
        .iter()
        .find(|b| b.role == role)
        .expect("block with role")
        .id;
    let (page, area) = app.layout.find_block(id).expect("laid out");
    let r = app.canvas.screen_rect(page, area).expect("on screen");
    (id, r.center())
}

#[test]
fn start_screen_then_sample() {
    let mut h = harness();
    h.run_steps(3);
    assert!(h.state().show_start);
    shot(&mut h, "01-start");
    open_sample(&mut h);
    assert!(h.state().layout.pages.len() >= 2);
    shot(&mut h, "02-sample");
}

#[test]
fn click_selects_and_inspector_shows_it() {
    let mut h = harness();
    open_sample(&mut h);
    let (id, p) = block_point(&h, Role::Paragraph);
    click_at(&mut h, p, false);
    assert_eq!(h.state().selected, Some(id));
    let _ = h.get_by_label("Selection");
    shot(&mut h, "03-selected");
    key(&mut h, Key::Escape, Modifiers::NONE);
    assert_eq!(h.state().selected, None);
}

#[test]
fn double_click_edits_text_live_and_undo_restores() {
    let mut h = harness();
    open_sample(&mut h);
    let (id, p) = block_point(&h, Role::Paragraph);
    let before = h.state().doc.block(id).unwrap().text();
    click_at(&mut h, p, true);
    assert_eq!(h.state().editing.as_ref().map(|e| e.block), Some(id));
    // Type at the end of the paragraph.
    key(&mut h, Key::End, Modifiers::COMMAND);
    h.input_mut()
        .events
        .push(Event::Text(" Added words.".into()));
    h.run_steps(4);
    let after = h.state().doc.block(id).unwrap().text();
    assert!(after.ends_with("Added words."), "{after}");
    shot(&mut h, "04-editing");
    key(&mut h, Key::Escape, Modifiers::NONE);
    assert!(h.state().editing.is_none());
    // One undo step restores the paragraph.
    key(&mut h, Key::Z, Modifiers::COMMAND);
    assert_eq!(h.state().doc.block(id).unwrap().text(), before);
}

#[test]
fn page_size_chip_relayouts_and_undoes() {
    let mut h = harness();
    open_sample(&mut h);
    let w_a5 = h.state().doc.setup.size.width;
    let body_a5 = h.state().doc.styles.body.font_size;
    let gen = h.state().generation;
    h.get_by_label("A6").click();
    h.run_steps(4);
    assert!(h.state().doc.setup.size.width < w_a5);
    // The template re-fits the text to the smaller page.
    assert!(h.state().doc.styles.body.font_size < body_a5);
    assert!(h.state().generation > gen);
    assert_eq!(h.state().layout.overset_lines, 0);
    shot(&mut h, "05-a6");
    key(&mut h, Key::Z, Modifiers::COMMAND);
    assert_eq!(h.state().doc.setup.size.width, w_a5);
}

#[test]
fn template_and_tabs_render() {
    let mut h = harness();
    open_sample(&mut h);
    h.get_by_label("Report").click();
    h.run_steps(4);
    assert_eq!(h.state().doc.styles.template, "Report");
    shot(&mut h, "06-report");
    h.get_by_label("Styles").click();
    h.run_steps(4);
    let _ = h.get_by_label("Paragraph styles");
    shot(&mut h, "07-styles");
    h.get_by_label("AI").click();
    h.run_steps(4);
    shot(&mut h, "08-ai");
    h.get_by_label("Outline").click();
    h.run_steps(4);
    shot(&mut h, "09-outline");
}

#[test]
fn delete_key_removes_block_and_role_change_works() {
    let mut h = harness();
    open_sample(&mut h);
    let (id, p) = block_point(&h, Role::Paragraph);
    click_at(&mut h, p, false);
    {
        let app = h.state_mut();
        app.apply(
            "Make heading",
            pm_model::edit::Command::SetRole {
                block: id,
                role: Role::Heading(2),
            },
        );
    }
    h.run_steps(3);
    assert_eq!(h.state().doc.block(id).unwrap().role, Role::Heading(2));
    key(&mut h, Key::Delete, Modifiers::NONE);
    assert!(h.state().doc.block(id).is_none());
    key(&mut h, Key::Z, Modifiers::COMMAND);
    assert!(h.state().doc.block(id).is_some());
}

#[test]
fn export_dialog_opens() {
    let mut h = harness();
    open_sample(&mut h);
    h.get_by_label("Export PDF").click();
    h.run_steps(4);
    assert!(h.state().export_dialog.is_some());
    let _ = h.get_by_label("Print shop");
    shot(&mut h, "10-export");
    let d = h.state().export_dialog.clone().unwrap();
    let bytes = h.state().pdf_bytes(&d);
    assert!(bytes.starts_with(b"%PDF"));
}

fn wait_for_job(h: &mut Harness<App>) {
    for _ in 0..400 {
        if h.state().job.is_none() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
        h.run_steps(1);
    }
    panic!("job did not finish");
}

#[test]
fn killer_flow_pdf_round_trip() {
    let mut h = harness();
    open_sample(&mut h);
    let d = crate::app::ExportDialog {
        preset: 0,
        crop_marks: false,
        bleed: false,
        all_pages: true,
        from: 1,
        to: 99,
    };
    let pdf = h.state().pdf_bytes(&d);
    let headings_before = h.state().layout.outline.len();
    h.state_mut()
        .import_bytes(pdf, std::path::PathBuf::from("sample.pdf"));
    wait_for_job(&mut h);
    h.run_steps(4);
    let app = h.state();
    assert!(app.report.is_some(), "import report");
    assert_eq!(
        app.source.as_ref().map(|s| s.name.as_str()),
        Some("sample.pdf")
    );
    // Headings come back as headings, and the text re-flows into pages.
    assert!(
        app.layout.outline.len() + 1 >= headings_before,
        "{} vs {headings_before}",
        app.layout.outline.len()
    );
    assert!(app.doc.word_count() > 800, "words {}", app.doc.word_count());
    assert!(
        app.doc.furniture.footers.len() + app.doc.furniture.headers.len() > 0
            || app.doc.word_count() < 1000
    );
    shot(&mut h, "11-pdf-imported");
}

#[test]
fn markdown_import_and_save_round_trip() {
    let mut h = harness();
    open_sample(&mut h);
    let md = "# Report

Intro paragraph.

## Data

| A | B |
|---|---|
| 1 | 2 |

- one
- two

Text with a note.[^1]

[^1]: The note.
";
    h.state_mut()
        .import_bytes(md.as_bytes().to_vec(), std::path::PathBuf::from("r.md"));
    wait_for_job(&mut h);
    h.run_steps(4);
    let app = h.state();
    let roles: Vec<Role> = app.doc.stories[0].blocks.iter().map(|b| b.role).collect();
    assert!(roles.contains(&Role::Table));
    assert_eq!(app.doc.notes.len(), 1);
    let pkg = pm_file::Package {
        doc: app.doc.clone(),
        source: None,
        thumbnail: None,
    };
    let back = pm_file::from_bytes(&pm_file::to_bytes(&pkg).unwrap()).unwrap();
    assert_eq!(back.doc.stories, app.doc.stories);
    shot(&mut h, "12-md-imported");
}

#[test]
fn bold_on_selection_and_char_style() {
    let mut h = harness();
    open_sample(&mut h);
    let (id, p) = block_point(&h, Role::Paragraph);
    click_at(&mut h, p, true);
    // Bold the first word ("Before").
    h.state_mut()
        .format_selection(id, 0, 6, crate::app::Fmt::Bold);
    h.run_steps(3);
    let runs = h.state().doc.block(id).unwrap().runs.clone();
    assert_eq!(runs[0].text, "Before");
    assert!(runs[0].emphasis.bold);
    assert!(!runs[1].emphasis.bold);
    // The bold word is set in the bold face on the page.
    let bold = h.state().fonts.serif.bold;
    assert!(h.state().layout.pages[0]
        .runs
        .iter()
        .any(|g| g.font == bold && "Before".starts_with(g.shaped.text.as_str())));
    shot(&mut h, "13-bold");
    // Character style: create one and apply it.
    h.state_mut().right_tab = 1;
    h.run_steps(3);
    h.get_by_label("New character style").click();
    h.run_steps(3);
    assert_eq!(h.state().doc.styles.char_styles.len(), 1);
    h.state_mut().format_selection(
        id,
        7,
        15,
        crate::app::Fmt::CharStyle(Some("Character 1".into())),
    );
    h.run_steps(3);
    let runs = h.state().doc.block(id).unwrap().runs.clone();
    assert!(runs
        .iter()
        .any(|r| r.char_style.as_deref() == Some("Character 1")));
    shot(&mut h, "14-char-styles");
    // History lists the steps; going back removes bold and the style.
    h.state_mut().left_tab = 2;
    h.run_steps(3);
    assert!(h.get_all_by_label("Bold").count() >= 1);
    shot(&mut h, "15-history");
    h.state_mut().undo_to(0);
    h.run_steps(3);
    let runs = h.state().doc.block(id).unwrap().runs.clone();
    assert!(runs
        .iter()
        .all(|r| !r.emphasis.bold && r.char_style.is_none()));
}

#[test]
fn preview_guides_and_custom_preset() {
    let mut h = harness();
    open_sample(&mut h);
    h.state_mut().canvas.guides.push(crate::canvas::Guide {
        vertical: true,
        pos: 100.0,
    });
    h.run_steps(3);
    shot(&mut h, "16-rulers-guides");
    key(&mut h, Key::W, Modifiers::NONE);
    assert!(h.state().canvas.preview);
    shot(&mut h, "17-preview");
    key(&mut h, Key::W, Modifiers::NONE);
    assert!(!h.state().canvas.preview);
    // Custom size, saved as a preset.
    {
        let app = h.state_mut();
        let mut s = app.doc.setup.clone();
        s.size =
            pm_model::page::PageSize::new(pm_model::units::Pt(400.0), pm_model::units::Pt(500.0))
                .unwrap();
        app.set_setup("Page size", "page-size", s);
        app.preset_name = "Zine".into();
        app.save_custom_preset();
    }
    h.run_steps(3);
    assert!(h
        .state()
        .presets
        .iter()
        .any(|p| p.group == "Custom" && p.name == "Zine"));
}

fn drag(h: &mut Harness<App>, from: Pos2, to: Pos2) {
    let btn = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    h.input_mut().events.push(Event::PointerMoved(from));
    h.run_steps(2);
    h.input_mut().events.push(btn(from, true));
    h.run_steps(2);
    for k in 1..=6 {
        let t = k as f32 / 6.0;
        h.input_mut()
            .events
            .push(Event::PointerMoved(from + (to - from) * t));
        h.run_steps(1);
    }
    h.input_mut().events.push(btn(to, false));
    h.run_steps(4);
}

/// Screen position of a point given in page coordinates (points).
fn page_point(h: &Harness<App>, page: usize, x: f64, y: f64) -> Pos2 {
    let r = h
        .state()
        .canvas
        .screen_rect(
            page,
            pm_layout::Rect {
                x,
                y,
                w: 0.0,
                h: 0.0,
            },
        )
        .unwrap();
    r.min
}

#[test]
fn manual_frames_shapes_threading() {
    use crate::canvas::Tool;
    use pm_model::items::ItemKind;
    let mut h = harness();
    open_sample(&mut h);
    // Draw a text frame on page 1 with the Frame tool.
    h.state_mut().canvas.tool = Tool::Frame;
    let a = page_point(&h, 0, 60.0, 360.0);
    let b = page_point(&h, 0, 220.0, 440.0);
    drag(&mut h, a, b);
    let frame = h.state().doc.items.last().cloned().expect("frame created");
    let ItemKind::Text { story, .. } = frame.kind else {
        panic!("text frame")
    };
    assert!(
        h.state().editing.is_some(),
        "typing starts in the new frame"
    );
    // Type a lot so the frame overflows.
    let long = "Sidebar text flows inside its own frame. ".repeat(12);
    h.run_steps(3);
    h.input_mut().events.push(Event::Text(long));
    h.run_steps(4);
    key(&mut h, Key::Escape, Modifiers::NONE);
    assert!(
        h.state()
            .layout
            .story_overset
            .iter()
            .any(|(s, _)| *s == story),
        "overset"
    );
    shot(&mut h, "18-frame-overset");
    // Loaded cursor: click the red marker, draw the continuation frame on page 2.
    let fr = h.state().layout.pages[0]
        .frames
        .iter()
        .find(|f| f.story == Some(story))
        .unwrap()
        .rect;
    let marker = page_point(&h, 0, fr.x + fr.w / 2.0, fr.bottom());
    click_at(&mut h, marker, false);
    assert_eq!(h.state().canvas.loaded, Some(story));
    let c = page_point(&h, 1, 60.0, 80.0);
    let d = page_point(&h, 1, 300.0, 400.0);
    drag(&mut h, c, d);
    assert_eq!(h.state().doc.frames_of(story).len(), 2);
    assert!(
        h.state()
            .layout
            .story_overset
            .iter()
            .all(|(s, _)| *s != story),
        "continuation absorbed the overset"
    );
    shot(&mut h, "19-threaded");
    // A rectangle, moved by dragging and resized from its corner handle.
    h.state_mut().canvas.tool = Tool::Rect;
    let e = page_point(&h, 0, 60.0, 460.0);
    let f = page_point(&h, 0, 160.0, 520.0);
    drag(&mut h, e, f);
    let rect_id = h.state().doc.items.last().unwrap().id;
    assert!(matches!(
        h.state().doc.item(rect_id).unwrap().kind,
        ItemKind::Rect { .. }
    ));
    assert_eq!(h.state().selected_item, Some(rect_id));
    let mid = page_point(&h, 0, 110.0, 490.0);
    let to = page_point(&h, 0, 130.0, 500.0);
    drag(&mut h, mid, to);
    let r1 = h.state().doc.item(rect_id).unwrap().rect;
    assert!(
        (r1[0] - 80.0).abs() < 2.0 && (r1[1] - 470.0).abs() < 2.0,
        "moved: {r1:?}"
    );
    let corner = page_point(&h, 0, r1[0] + r1[2], r1[1] + r1[3]);
    let out = page_point(&h, 0, r1[0] + r1[2] + 30.0, r1[1] + r1[3] + 20.0);
    drag(&mut h, corner, out);
    let r2 = h.state().doc.item(rect_id).unwrap().rect;
    assert!((r2[2] - (r1[2] + 30.0)).abs() < 2.0, "resized: {r2:?}");
    shot(&mut h, "20-shapes");
    // Text wrap "Around": body text runs beside the rectangle.
    h.get_by_label("Around").click();
    h.run_steps(4);
    assert_eq!(
        h.state().doc.item(rect_id).unwrap().wrap,
        pm_model::items::Wrap::Around
    );
    {
        let app = h.state();
        let r = app.doc.item(rect_id).unwrap().rect;
        let beside = app.layout.pages[0]
            .runs
            .iter()
            .filter(|g| g.y > r[1] && g.y - g.size < r[1] + r[3] && g.x >= r[0] + r[2])
            .count();
        assert!(beside > 3, "text beside the rectangle");
        assert!(!app.layout.pages[0].runs.iter().any(|g| g.y > r[1] + 2.0
            && g.y < r[1] + r[3] - 2.0
            && g.x > r[0] + 1.0
            && g.x < r[0] + r[2] - 1.0));
    }
    shot(&mut h, "20b-wrap-around");
    // Delete and undo.
    key(&mut h, Key::Delete, Modifiers::NONE);
    assert!(h.state().doc.item(rect_id).is_none());
    key(&mut h, Key::Z, Modifiers::COMMAND);
    assert!(h.state().doc.item(rect_id).is_some());
}

#[test]
fn manuscript_typeset_flow() {
    let mut h = harness();
    open_sample(&mut h);
    let mut text =
        String::from("The Lantern Keeper\n\nDedication\n\nFor everyone who keeps a light on.\n\n");
    for c in ["One", "Two", "Three"] {
        text.push_str(&format!("Chapter {c}\n\n"));
        for _ in 0..6 {
            text.push_str("\"It was a bright cold day,\" she said -- and the clocks were striking thirteen... The harbour lay quiet under the lamp while the keeper climbed the long stair, counting the steps as her mother had taught her.\n\n");
        }
        text.push_str(
            "* * *\n\nMorning came slowly over the water. [TK: check the tide tables]\n\n",
        );
    }
    text.push_str("She wrote an e-mail, then another email, then a last email.\n\n");
    text.push_str("Acknowledgements\n\nThanks to the first readers.\n");
    h.state_mut()
        .import_bytes(text.into_bytes(), std::path::PathBuf::from("lantern.txt"));
    wait_for_job(&mut h);
    h.run_steps(4);
    let d = h
        .state()
        .typeset
        .clone()
        .expect("Typeset sheet opens for a manuscript");
    let packs = pm_model::stylepack::builtin_packs();
    assert_eq!(packs[d.pack].name, "Trade fiction");
    shot(&mut h, "21-typeset-sheet");
    h.get_by_label("Typeset").click();
    h.run_steps(6);
    let app = h.state();
    assert!(app.typeset.is_none());
    let b = &app.doc.stories[0].blocks;
    assert_eq!(
        b.iter()
            .filter(|x| x.role == pm_model::doc::Role::SceneBreak)
            .count(),
        3
    );
    assert!(
        b.iter()
            .filter(|x| x.role == pm_model::doc::Role::Heading(1))
            .count()
            >= 3
    );
    assert!(b.iter().any(|x| x.hidden), "editorial note hidden");
    assert!(app.doc.styles.headings[0].drop_cap_lines >= 2);
    assert!(!app.manuscript_report.is_empty());
    assert!(
        app.layout.pages[0].folio.is_empty(),
        "title page carries no folio"
    );
    assert!(app.doc.toc.is_some(), "contents generated for 3 chapters");
    assert!(
        app.manuscript_report
            .iter()
            .any(|l| l.starts_with("Polish:")),
        "polish reported"
    );
    let printed: String = app
        .layout
        .pages
        .iter()
        .flat_map(|p| p.runs.iter())
        .map(|g| g.shaped.text.as_str())
        .collect();
    assert!(printed.contains("Contents"));
    assert_eq!(app.doc.sections[0].kind, pm_model::doc::SectionKind::Front);
    assert!(
        b.iter().any(|x| x.style.as_deref() == Some("Dedication")),
        "dedication text styled"
    );
    let all: String = b.iter().map(|x| x.text()).collect();
    assert!(all.contains('\u{201c}'), "curly quotes");
    assert!(
        all.contains('\u{2014}') || all.contains('\u{2013}'),
        "dashes"
    );
    shot(&mut h, "22-typeset-done");
    assert!(
        pending_count(h.state(), "Written more than one way") > 0,
        "e-mail / email reported"
    );
    h.get_by_label("Use email").click();
    h.run_steps(4);
    let all: String = h.state().doc.stories[0]
        .blocks
        .iter()
        .map(|x| x.text())
        .collect();
    assert!(!all.contains("e-mail"));
    // Undo the consistency fix so the next undo restores the typesetting.
    key(&mut h, Key::Z, Modifiers::COMMAND);
    // One undo step restores everything.
    key(&mut h, Key::Z, Modifiers::COMMAND);
    assert!(h.state().doc.stories[0]
        .blocks
        .iter()
        .all(|x| x.role != pm_model::doc::Role::SceneBreak));
}

/// Manuscript suggestions in report group `group` still waiting for review.
fn pending_count(app: &crate::app::App, group: &str) -> usize {
    pm_import::suggest::state(&app.doc)
        .pending()
        .filter(|s| s.group() == group)
        .count()
}

#[test]
fn ai_reading_applies_styles_and_glosses() {
    use pm_ai::manuscript::{Gloss, InlineSpan, Understanding};
    let mut h = harness();
    open_sample(&mut h);
    let mut text = String::new();
    for c in ["One", "Two"] {
        text.push_str(&format!("Chapter {c}\n\n"));
        text.push_str("The evening was long and the fire burned low in the grate.\n\n");
        text.push_str("She read Moby-Dick again. The kist stood by the door, and she felt a quiet Schadenfreude.\n\n");
        text.push_str("* * *\n\nMorning came.\n\n");
    }
    h.state_mut()
        .import_bytes(text.into_bytes(), std::path::PathBuf::from("kist.txt"));
    wait_for_job(&mut h);
    h.run_steps(4);
    h.get_by_label("Typeset").click();
    h.run_steps(4);
    // Feed an AI answer through the job channel, as the worker thread would.
    let (id, body) = {
        let b = h.state().doc.stories[0]
            .blocks
            .iter()
            .find(|b| b.text().contains("Moby-Dick"))
            .unwrap();
        (b.id, b.text())
    };
    let at = |t: &str| body.find(t).unwrap();
    let u = Understanding {
        spans: vec![
            InlineSpan {
                block: id,
                start: at("Moby-Dick"),
                end: at("Moby-Dick") + 9,
                kind: "Title".into(),
                text: "Moby-Dick".into(),
            },
            InlineSpan {
                block: id,
                start: at("Schadenfreude"),
                end: at("Schadenfreude") + 13,
                kind: "Foreign".into(),
                text: "Schadenfreude".into(),
            },
        ],
        glosses: vec![Gloss {
            block: id,
            term: "kist".into(),
            at: at("kist") + 4,
            definition: "A wooden chest (Scots).".into(),
        }],
        batches: 1,
        ..Default::default()
    };
    let (tx, rx) = std::sync::mpsc::channel();
    tx.send(crate::app::JobResult::Understand {
        result: Ok(u),
        spend: pm_ai::Spend::default(),
    })
    .unwrap();
    h.state_mut().job = Some(crate::app::Job {
        label: "AI is reading the manuscript".into(),
        rx,
        progress: std::sync::Arc::new(std::sync::Mutex::new(String::new())),
        cancel: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        started: std::time::Instant::now(),
    });
    h.run_steps(6);
    {
        let app = h.state();
        let b = app.doc.block(id).unwrap();
        assert_eq!(b.text(), body, "AI never changes the words");
        assert!(b
            .runs
            .iter()
            .any(|r| r.text == "Moby-Dick" && r.char_style.as_deref() == Some("Title")));
        assert!(b
            .runs
            .iter()
            .any(|r| r.text == "Schadenfreude" && r.char_style.as_deref() == Some("Foreign")));
        assert_eq!(pending_count(app, "Glosses"), 1);
        assert!(app
            .manuscript_report
            .iter()
            .any(|l| l.contains("1 title of a work")));
    }
    shot(&mut h, "23-ai-glosses");
    let notes = h.state().doc.notes.len();
    h.get_by_label("Add as footnote").click();
    h.run_steps(4);
    let app = h.state();
    assert_eq!(pending_count(app, "Glosses"), 0);
    assert_eq!(app.doc.notes.len(), notes + 1);
    assert!(app
        .doc
        .block(id)
        .unwrap()
        .runs
        .iter()
        .any(|r| r.note.is_some()));
}

#[test]
fn style_editor_changes_the_typeset_result() {
    let mut h = harness();
    open_sample(&mut h);
    let mut text = String::new();
    for c in ["One", "Two", "Three"] {
        text.push_str(&format!("Chapter {c}\n\nIt was late and the lamps were lit along the quay.\n\n* * *\n\nMorning.\n\n"));
    }
    h.state_mut()
        .import_bytes(text.into_bytes(), std::path::PathBuf::from("edit.txt"));
    wait_for_job(&mut h);
    h.run_steps(4);
    h.get_by_label("Edit style…").click();
    h.run_steps(4);
    {
        let d = h.state_mut().typeset.as_mut().expect("sheet open");
        assert!(d.editing);
        let c = d.custom.as_mut().expect("editable copy");
        c.scene_break = "~".into();
        c.drop_cap_lines = 0;
    }
    h.run_steps(2);
    shot(&mut h, "24-style-editor");
    h.get_by_label("Typeset").click();
    h.run_steps(6);
    let app = h.state();
    assert_eq!(app.doc.scene_break, "~");
    assert_eq!(app.doc.styles.headings[0].drop_cap_lines, 0);
}

#[test]
fn caret_on_the_page_click_type_arrows_and_selection() {
    use crate::canvas::Tool;
    let mut h = harness();
    open_sample(&mut h);
    let (id, _) = block_point(&h, Role::Paragraph);
    let before = h.state().doc.block(id).unwrap().text();
    // Click with the Text tool on the start of the second word of the paragraph.
    h.state_mut().canvas.tool = Tool::Text;
    let map = crate::caret::CaretMap::build(&h.state().layout, &h.state().book, id, &before);
    let second = before.find(' ').unwrap() + 1;
    let s = map
        .stops
        .iter()
        .find(|s| s.offset == second)
        .copied()
        .unwrap();
    let p = page_point(&h, s.page, s.x + 0.3, s.y - s.size * 0.4);
    click_at(&mut h, p, false);
    h.run_steps(3);
    {
        let e = h.state().editing.as_ref().expect("editing");
        assert_eq!(e.block, id);
        assert_eq!((e.head, e.anchor), (second, second), "caret where clicked");
    }
    let marks = h.state_mut().caret_marks();
    assert_eq!(marks.len(), 1);
    assert!(marks[0].2, "a caret, not a selection");
    h.input_mut().events.push(Event::Text("XYZ ".into()));
    h.run_steps(4);
    let after = h.state().doc.block(id).unwrap().text();
    assert_eq!(
        &after[second..second + 4],
        "XYZ ",
        "typed at the caret: {after}"
    );
    shot(&mut h, "25-caret");
    // Arrow down moves to the next line on the page.
    let y0 = {
        let app = h.state_mut();
        app.refresh_caret_map();
        let head = app.editing.as_ref().unwrap().head;
        app.caret.at(head).unwrap().y
    };
    key(&mut h, Key::ArrowDown, Modifiers::NONE);
    h.run_steps(2);
    {
        let app = h.state_mut();
        app.refresh_caret_map();
        let head = app.editing.as_ref().unwrap().head;
        assert!(
            app.caret.at(head).unwrap().y > y0 + 1.0,
            "moved down a line"
        );
    }
    // Double-click a word selects it.
    let text = h.state().doc.block(id).unwrap().text();
    let map = crate::caret::CaretMap::build(&h.state().layout, &h.state().book, id, &text);
    let w = text.find("typesetter").unwrap();
    let s = map
        .stops
        .iter()
        .find(|s| s.offset == w + 2)
        .copied()
        .unwrap();
    let pt = page_point(&h, s.page, s.x, s.y - s.size * 0.4);
    click_at(&mut h, pt, true);
    h.run_steps(3);
    assert_eq!(
        h.state().editing.as_ref().unwrap().selection,
        Some((w, w + "typesetter".len())),
        "word selected"
    );
    let marks = h.state_mut().caret_marks();
    assert!(
        !marks.is_empty() && marks.iter().all(|m| !m.2),
        "selection drawn"
    );
    shot(&mut h, "26-word-selected");
    // Drag across text selects a range.
    let a = map.stops.iter().find(|s| s.offset == 0).copied().unwrap();
    let b = map.stops.iter().find(|s| s.offset == w).copied().unwrap();
    let (pa, pb) = (
        page_point(&h, a.page, a.x + 0.2, a.y - a.size * 0.4),
        page_point(&h, b.page, b.x + 0.2, b.y - b.size * 0.4),
    );
    drag(&mut h, pa, pb);
    h.run_steps(3);
    let sel = h.state().editing.as_ref().unwrap().selection.unwrap();
    assert!(sel.0 <= 1 && sel.1 >= w - 1, "drag selection {sel:?}");
}

/// Import a short manuscript with dialogue, typeset it, and feed an AI
/// reading (a title, a gloss) through the job channel.
fn typeset_with_ai_reading(h: &mut Harness<App>) -> pm_model::doc::BlockId {
    use pm_ai::manuscript::{Gloss, InlineSpan, Understanding};
    open_sample(h);
    let mut text = String::new();
    for c in ["One", "Two", "Three"] {
        text.push_str(&format!("Chapter {c}\n\n"));
        text.push_str("The evening was long and the fire burned low in the grate.\n\n");
        text.push_str("She read Moby-Dick again. The kist stood by the door.\n\n");
        text.push_str("\u{201c}Come in,\u{201d} she said. \u{201c}The kettle is on.\u{201d}\n\n");
        text.push_str("* * *\n\nMorning came.\n\n");
    }
    h.state_mut()
        .import_bytes(text.into_bytes(), std::path::PathBuf::from("kist.txt"));
    wait_for_job(h);
    h.run_steps(4);
    h.get_by_label("Typeset").click();
    h.run_steps(4);
    let (id, body) = {
        let b = h.state().doc.stories[0]
            .blocks
            .iter()
            .find(|b| b.text().contains("Moby-Dick"))
            .unwrap();
        (b.id, b.text())
    };
    let at = |t: &str| body.find(t).unwrap();
    let u = Understanding {
        spans: vec![InlineSpan {
            block: id,
            start: at("Moby-Dick"),
            end: at("Moby-Dick") + 9,
            kind: "Title".into(),
            text: "Moby-Dick".into(),
        }],
        glosses: vec![Gloss {
            block: id,
            term: "kist".into(),
            at: at("kist") + 4,
            definition: "A wooden chest (Scots).".into(),
        }],
        batches: 1,
        ..Default::default()
    };
    let (tx, rx) = std::sync::mpsc::channel();
    tx.send(crate::app::JobResult::Understand {
        result: Ok(u),
        spend: pm_ai::Spend::default(),
    })
    .unwrap();
    h.state_mut().job = Some(crate::app::Job {
        label: "AI is reading the manuscript".into(),
        rx,
        progress: std::sync::Arc::new(std::sync::Mutex::new(String::new())),
        cancel: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        started: std::time::Instant::now(),
    });
    h.run_steps(6);
    id
}

fn has_title(app: &App, id: pm_model::doc::BlockId) -> bool {
    app.doc
        .block(id)
        .unwrap()
        .runs
        .iter()
        .any(|r| r.text == "Moby-Dick" && r.char_style.as_deref() == Some("Title"))
}

fn dialogue_count(app: &App) -> usize {
    app.doc.stories[0]
        .blocks
        .iter()
        .filter(|b| b.style.as_deref() == Some("Dialogue"))
        .count()
}

/// MAN-51: grouped report with per-item toggles, group toggles, "Show me"
/// and gloss placement; MAN-34: re-typeset keeps decisions in one step.
#[test]
fn manuscript_report_toggles_show_me_and_retypeset() {
    use pm_model::manuscript::{Status, SuggestionKind};
    let mut h = harness();
    let id = typeset_with_ai_reading(&mut h);
    assert!(has_title(h.state(), id));
    assert_eq!(dialogue_count(h.state()), 3, "rules styled the dialogue");
    let groups = pm_import::suggest::state(&h.state().doc).groups();
    assert!(
        groups.iter().any(|g| g.0 == "Dialogue" && g.1 == 3),
        "{groups:?}"
    );
    assert!(groups.iter().any(|g| g.0 == "Title"));
    shot(&mut h, "24-manuscript-report");

    // Open the Dialogue group and turn the first paragraph off.
    h.get_by_label_contains("Dialogue (3 of 3 on)").click();
    h.run_steps(3);
    let first = pm_import::suggest::state(&h.state().doc)
        .suggestions
        .iter()
        .find(|s| s.group() == "Dialogue")
        .unwrap()
        .clone();
    let label: String = h
        .state()
        .doc
        .block(first.block)
        .unwrap()
        .text()
        .chars()
        .take(36)
        .collect();
    h.get_all_by_label(&label).next().unwrap().click();
    h.run_steps(3);
    assert_eq!(dialogue_count(h.state()), 2, "one paragraph turned off");
    assert_eq!(h.state().doc.block(first.block).unwrap().style, None);

    // "Show me" scrolls to the block and selects it.
    h.get_all_by_label("Show me")
        .next()
        .unwrap()
        .click_accesskit();
    h.run_steps(3);
    assert_eq!(h.state().selected, Some(first.block));
    assert_eq!(h.state().ms.flash, Some(first.id));

    // The gloss goes to the endnotes.
    h.get_by_label("Add as endnote").click_accesskit();
    h.run_steps(3);
    assert_eq!(h.state().doc.notes.len(), 1);
    assert_eq!(
        h.state().doc.notes[0].kind,
        pm_model::doc::NoteKind::Endnote
    );

    // Re-typeset with another house style in one undo step: the title and
    // the endnote stay, the turned-off dialogue stays off.
    let before_retypeset = h.state().doc.clone();
    let packs = h.state().all_packs();
    let lit = packs
        .iter()
        .position(|p| p.name == "Literary fiction")
        .unwrap();
    h.state_mut().ms.pack = Some(lit);
    h.get_by_role_and_label(eframe::egui::accesskit::Role::Button, "Re-typeset")
        .click_accesskit();
    h.run_steps(4);
    {
        let app = h.state();
        let st = pm_import::suggest::state(&app.doc);
        assert_eq!(st.pack.as_ref().unwrap().name, "Literary fiction");
        assert!(has_title(app, id), "accepted AI style kept");
        assert_eq!(dialogue_count(app), 2, "turned-off paragraph stays off");
        assert_eq!(app.doc.notes.len(), 1, "accepted gloss kept");
        assert!(st.suggestions.iter().any(
            |s| matches!(s.kind, SuggestionKind::Gloss { .. }) && s.status == Status::Accepted
        ));
        let words = |d: &pm_model::doc::Document| -> Vec<String> {
            d.stories[0].blocks.iter().map(|b| b.text()).collect()
        };
        assert_eq!(
            words(&app.doc),
            words(&before_retypeset),
            "no words changed"
        );
    }
    key(&mut h, Key::Z, Modifiers::COMMAND);
    assert_eq!(
        h.state().doc.manuscript,
        before_retypeset.manuscript,
        "one undo step"
    );
    assert_eq!(h.state().doc.styles, before_retypeset.styles);
}

/// MAN-52: marks on the page, clicked for an accept/reject popover; the page
/// redraws in the very next frame.
#[test]
fn suggestion_marks_open_a_popover_that_decides() {
    let mut h = harness();
    let id = typeset_with_ai_reading(&mut h);
    let marks = h.state_mut().suggestion_marks();
    let st = pm_import::suggest::state(&h.state().doc);
    let title = st
        .suggestions
        .iter()
        .find(|s| s.group() == "Title")
        .unwrap()
        .id;
    let gloss = st
        .suggestions
        .iter()
        .find(|s| s.group() == "Glosses")
        .unwrap()
        .id;
    assert!(marks.iter().any(|m| m.id == gloss), "pending gloss marked");
    let m = *marks
        .iter()
        .find(|m| m.id == title)
        .expect("AI title marked");
    // Bring the mark into view, then click it.
    h.state_mut().canvas.scroll_to_page = Some(m.page);
    h.run_steps(4);
    let p = page_point(
        &h,
        m.page,
        m.rect.x + m.rect.w / 2.0,
        m.rect.y + m.rect.h / 2.0,
    );
    click_at(&mut h, p, false);
    assert_eq!(h.state().ms.popover.map(|x| x.0), Some(title));
    shot(&mut h, "25-suggestion-popover");
    h.get_by_label("Turn off").click();
    h.step();
    assert!(
        h.ctx.has_requested_repaint(),
        "the page is redrawn after deciding in the popover"
    );
    h.run_steps(3);
    assert!(h.state().ms.popover.is_none());
    assert!(!has_title(h.state(), id), "style turned off");
    let marks = h.state_mut().suggestion_marks();
    assert!(!marks.iter().any(|m| m.id == title), "no mark once off");
    // Marks can be hidden.
    h.state_mut().ms.marks = false;
    assert!(h.state_mut().suggestion_marks().is_empty());
}

/// MAN-53: with "Ask before sending" on, AI passes wait behind a summary of
/// what would be sent; cancelling sends nothing and redraws at once.
#[test]
fn privacy_summary_before_sending() {
    let mut h = harness();
    typeset_with_ai_reading(&mut h);
    {
        let app = h.state_mut();
        app.ai.api_key = Some(pm_ai::ApiKey::new("test-key-not-used".to_string()));
        app.ai.ask_before_sending = true;
        app.ask_ai(vec![crate::manuscript_ui::AiTask::Consistency]);
    }
    h.run_steps(3);
    assert!(h.state().job.is_none(), "nothing sent before consent");
    h.get_by_label("Before sending to the AI");
    h.get_by_label_contains("no sentences");
    h.get_by_label_contains("Not sent:");
    h.get_by_label_contains("Estimated cost");
    shot(&mut h, "26-privacy-summary");
    h.get_by_label("Cancel").click();
    h.step();
    assert!(h.ctx.has_requested_repaint(), "the window closes at once");
    h.run_steps(2);
    assert!(h.state().ms.confirm.is_none());
    assert!(h.state().job.is_none() && h.state().ms.queue.is_empty());
}
