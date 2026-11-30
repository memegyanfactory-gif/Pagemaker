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
