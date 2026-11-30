//! Write the generated corpus to disk for manual inspection:
//! `cargo run -p pm-eval --release --example corpus [-- <dir>]`
//! (default `target/eval-corpus/`). Each source file is accompanied by its
//! ground truth as `<name>.truth.md`.
fn main() {
    let dir = std::env::args()
        .nth(1)
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/eval-corpus")
        });
    let samples = pm_eval::corpus::corpus();
    pm_eval::corpus::write_to(&dir, &samples).expect("write corpus");
    println!("wrote {} documents to {}", samples.len(), dir.display());
}
