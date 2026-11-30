//! Print the glyph runs of one page of a corpus PDF's layout, in display-list
//! order: `cargo run -p pm-eval --release --example runs -- <document> <page> [x0 y0 x1 y1]`.
use pm_eval::corpus::{build, recipes};
use pm_eval::emit::pdf::lay_out;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let name = &args[1];
    let page: usize = args[2].parse().expect("page index (0-based)");
    let clip: Vec<f64> = args[3..].iter().filter_map(|a| a.parse().ok()).collect();
    let r = recipes()
        .into_iter()
        .find(|r| &r.name == name)
        .expect("no such document");
    let s = build(&r);
    let l = lay_out(&s.truth);
    let p = &l.pages[page];
    for f in &p.frames {
        println!("frame {:?}", f.rect);
    }
    for g in p.runs.iter().chain(p.folio.iter()) {
        if clip.len() == 4
            && !(g.x >= clip[0] && g.x <= clip[2] && g.y >= clip[1] && g.y <= clip[3])
        {
            continue;
        }
        println!("{:8.2} {:8.2} {:5.2} {:?}", g.x, g.y, g.size, g.shaped.text);
    }
}
