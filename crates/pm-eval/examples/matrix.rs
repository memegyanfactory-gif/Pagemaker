//! Page-size matrix (TEST-06): every corpus document, imported, laid out with
//! the Book template at eight sizes. `cargo run -p pm-eval --release --example matrix`
//! (add `-- --truth` to lay out the ground-truth documents instead).
use std::time::Instant;

use pm_eval::corpus::corpus;
use pm_eval::eval::evaluate_all;
use pm_eval::matrix::run;

fn main() {
    let samples = corpus();
    let docs: Vec<(String, pm_model::doc::Document)> = if std::env::args().any(|a| a == "--truth") {
        samples
            .iter()
            .map(|s| (s.name.clone(), s.truth.clone()))
            .collect()
    } else {
        evaluate_all(&samples)
            .into_iter()
            .zip(samples.iter())
            .map(|(e, s)| (e.name, e.imported.unwrap_or_else(|| s.truth.clone())))
            .collect()
    };
    let t = Instant::now();
    let rep = run(&docs);
    print!("{}", rep.summary());
    println!("in {:?}", t.elapsed());
}
