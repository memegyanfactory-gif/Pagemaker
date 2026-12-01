//! Knuth–Plass optimum-fit line breaking (F-04, LAY-01).
//!
//! The paragraph is a list of boxes (unbreakable content), glue (stretchable
//! space) and penalties (possible breaks with a cost). The breaker chooses the
//! set of breaks with the lowest total demerits over the whole paragraph, so
//! spacing is even from line to line instead of good-then-terrible as with
//! greedy, line-at-a-time breaking.
//!
//! Three passes, as in TeX: (1) no hyphenation, tight tolerance; (2) hyphenation
//! allowed, looser tolerance; (3) emergency: anything goes, overfull lines
//! allowed, so a result always exists.

/// Penalty value that forces a break.
pub const FORCE_BREAK: f64 = -10_000.0;
/// Penalty value that forbids a break.
pub const NO_BREAK: f64 = 10_000.0;

#[derive(Debug, Clone, PartialEq)]
pub enum Item<T> {
    Box {
        width: f64,
        content: T,
    },
    Glue {
        width: f64,
        stretch: f64,
        shrink: f64,
    },
    /// `content` is what to draw at the end of the line if we break here
    /// (e.g. a hyphen). `flagged` marks hyphen breaks for the double-hyphen rule.
    Penalty {
        width: f64,
        penalty: f64,
        flagged: bool,
        content: Option<T>,
    },
}

impl<T> Item<T> {
    fn width(&self) -> f64 {
        match self {
            Item::Box { width, .. } | Item::Glue { width, .. } | Item::Penalty { width, .. } => {
                *width
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Params {
    /// Maximum adjustment ratio accepted in pass 1 and 2.
    pub tolerance_first: f64,
    pub tolerance_second: f64,
    pub line_penalty: f64,
    pub flagged_demerits: f64,
    pub fitness_demerits: f64,
    /// TeX's \looseness: ask for this many lines more (or fewer, negative)
    /// than the optimum, when an acceptable set of breaks allows it.
    pub looseness: i32,
}

impl Default for Params {
    fn default() -> Self {
        // Close to TeX's defaults (\linepenalty=10, \doublehyphendemerits=10000,
        // \adjdemerits=10000), with tolerances expressed as adjustment ratios.
        Params {
            tolerance_first: 1.0,
            tolerance_second: 2.5,
            line_penalty: 10.0,
            flagged_demerits: 10_000.0,
            fitness_demerits: 10_000.0,
            looseness: 0,
        }
    }
}

/// One chosen break.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Break {
    /// Index of the item where the line ends (a glue or penalty, or the end).
    pub position: usize,
    /// Adjustment ratio for the line that ends here: >0 stretched, <0 shrunk.
    pub ratio: f64,
    /// True if the line ends with a hyphen.
    pub flagged: bool,
}

/// Candidate key: (fitness class, line count when looseness is asked for).
type CandKey = (u8, usize);
/// Candidate: (demerits, previous node, adjustment ratio).
type Cand = (f64, usize, f64);

#[derive(Debug, Clone, Copy)]
struct Node {
    position: usize,
    line: usize,
    fitness: u8,
    total_width: f64,
    total_stretch: f64,
    total_shrink: f64,
    demerits: f64,
    ratio: f64,
    flagged: bool,
    prev: Option<usize>,
}

/// Break `items` into lines. `line_width(i)` is the available width of line `i`
/// (0-based), so frames with wraps or varying widths are supported.
///
/// The item list should end with the standard finishing sequence
/// (`Glue{0, inf, 0}`, `Penalty{FORCE_BREAK}`); [`finish`] adds it.
pub fn break_lines<T>(
    items: &[Item<T>],
    line_width: &dyn Fn(usize) -> f64,
    params: &Params,
) -> Vec<Break> {
    if items.is_empty() {
        return Vec::new();
    }
    let passes: &[(f64, bool, bool)] = &[
        (params.tolerance_first, false, false),
        (params.tolerance_second, true, false),
        (f64::INFINITY, true, true),
    ];
    for &(tolerance, hyphenate, emergency) in passes {
        if let Some(b) = run_pass(items, line_width, params, tolerance, hyphenate, emergency) {
            return b;
        }
    }
    unreachable!("emergency pass always produces a result")
}

fn run_pass<T>(
    items: &[Item<T>],
    line_width: &dyn Fn(usize) -> f64,
    p: &Params,
    tolerance: f64,
    hyphenate: bool,
    emergency: bool,
) -> Option<Vec<Break>> {
    let mut nodes: Vec<Node> = vec![Node {
        position: 0,
        line: 0,
        fitness: 1,
        total_width: 0.0,
        total_stretch: 0.0,
        total_shrink: 0.0,
        demerits: 0.0,
        ratio: 0.0,
        flagged: false,
        prev: None,
    }];
    let mut active: Vec<usize> = vec![0];

    // Running sums up to (not including) the current item.
    let (mut sum_w, mut sum_y, mut sum_z) = (0.0f64, 0.0f64, 0.0f64);

    for (b, item) in items.iter().enumerate() {
        let (is_break, penalty, flagged, pen_width) = match item {
            Item::Box { .. } => (false, 0.0, false, 0.0),
            Item::Glue { .. } => {
                let after_box = b > 0 && matches!(items[b - 1], Item::Box { .. });
                (after_box, 0.0, false, 0.0)
            }
            Item::Penalty {
                width,
                penalty,
                flagged,
                ..
            } => {
                let allowed = *penalty < NO_BREAK && (!*flagged || hyphenate);
                (allowed, *penalty, *flagged, *width)
            }
        };

        if is_break {
            // Best new candidate per fitness class (and per line count when a
            // looseness is asked for): (demerits, node index, ratio).
            let mut best: Vec<(CandKey, Cand)> = Vec::new();
            let mut i = 0;
            while i < active.len() {
                let ni = active[i];
                let a = nodes[ni];
                let width = sum_w - a.total_width + pen_width;
                let target = line_width(a.line);
                let ratio = if width < target {
                    let y = sum_y - a.total_stretch;
                    if y > 0.0 {
                        (target - width) / y
                    } else {
                        f64::INFINITY
                    }
                } else if width > target {
                    let z = sum_z - a.total_shrink;
                    if z > 0.0 {
                        (target - width) / z
                    } else {
                        f64::NEG_INFINITY
                    }
                } else {
                    0.0
                };

                let forced = penalty <= FORCE_BREAK;
                let overfull = ratio < -1.0;
                if overfull || forced {
                    active.remove(i);
                } else {
                    i += 1;
                }

                let acceptable = (ratio >= -1.0 && ratio <= tolerance)
                    || (emergency && (overfull || ratio.is_infinite()));
                // In an emergency, an underfull line that can't stretch (ratio = +inf)
                // is acceptable only at a forced break or if nothing else works.
                if !acceptable {
                    continue;
                }
                let badness = if ratio.is_infinite() || overfull {
                    10_000.0
                        + if overfull {
                            (width - target) * 100.0
                        } else {
                            0.0
                        }
                } else {
                    100.0 * ratio.abs().powi(3)
                };
                let mut d = (p.line_penalty + badness).powi(2);
                if penalty >= 0.0 {
                    d += penalty * penalty;
                } else if penalty > FORCE_BREAK {
                    d -= penalty * penalty;
                }
                if flagged && a.flagged {
                    d += p.flagged_demerits;
                }
                let fitness = fitness_class(ratio);
                if (fitness as i32 - a.fitness as i32).abs() > 1 {
                    d += p.fitness_demerits;
                }
                d += a.demerits;
                let key = (fitness, if p.looseness != 0 { a.line } else { 0 });
                match best.iter_mut().find(|(k, _)| *k == key) {
                    Some((_, slot)) => {
                        if d < slot.0 {
                            *slot = (d, ni, ratio);
                        }
                    }
                    None => best.push((key, (d, ni, ratio))),
                }
            }

            // Totals after the break: skip glue and penalties up to the next box.
            let (mut tw, mut ty, mut tz) = (sum_w, sum_y, sum_z);
            for (k, it) in items.iter().enumerate().skip(b) {
                match it {
                    Item::Box { .. } => break,
                    Item::Glue {
                        width,
                        stretch,
                        shrink,
                    } => {
                        tw += width;
                        ty += stretch;
                        tz += shrink;
                    }
                    Item::Penalty { penalty, .. } => {
                        if *penalty <= FORCE_BREAK && k != b {
                            break;
                        }
                    }
                }
            }
            for &((fit, _), (d, prev, ratio)) in &best {
                {
                    nodes.push(Node {
                        position: b,
                        line: nodes[prev].line + 1,
                        fitness: fit,
                        total_width: tw,
                        total_stretch: ty,
                        total_shrink: tz,
                        demerits: d,
                        ratio,
                        flagged,
                        prev: Some(prev),
                    });
                    active.push(nodes.len() - 1);
                }
            }
            if active.is_empty() {
                return None;
            }
        }

        match item {
            Item::Box { width, .. } => sum_w += width,
            Item::Glue {
                width,
                stretch,
                shrink,
            } => {
                sum_w += width;
                sum_y += stretch;
                sum_z += shrink;
            }
            Item::Penalty { .. } => {}
        }
    }

    // The final forced break leaves only nodes created at the last item.
    let last = items.len() - 1;
    let finals: Vec<usize> = active
        .iter()
        .copied()
        .filter(|&n| nodes[n].position == last)
        .collect();
    let optimum = finals
        .iter()
        .copied()
        .min_by(|&x, &y| nodes[x].demerits.total_cmp(&nodes[y].demerits))?;
    let best = if p.looseness == 0 {
        optimum
    } else {
        // The line count closest to optimum + looseness, then fewest demerits.
        let want = nodes[optimum].line as i64 + p.looseness as i64;
        finals
            .iter()
            .copied()
            .min_by(|&x, &y| {
                let dx = (nodes[x].line as i64 - want).abs();
                let dy = (nodes[y].line as i64 - want).abs();
                dx.cmp(&dy)
                    .then(nodes[x].demerits.total_cmp(&nodes[y].demerits))
            })
            .unwrap_or(optimum)
    };

    let mut out = Vec::new();
    let mut cur = Some(best);
    while let Some(n) = cur {
        let node = nodes[n];
        if node.prev.is_some() {
            out.push(Break {
                position: node.position,
                ratio: node.ratio,
                flagged: node.flagged,
            });
        }
        cur = node.prev;
    }
    out.reverse();
    Some(out)
}

fn fitness_class(r: f64) -> u8 {
    if r < -0.5 {
        0 // tight
    } else if r <= 0.5 {
        1 // normal
    } else if r <= 1.0 {
        2 // loose
    } else {
        3 // very loose
    }
}

/// Append the standard paragraph ending: infinite fill glue and a forced break.
pub fn finish<T>(items: &mut Vec<Item<T>>) {
    // Drop trailing glue so the last line is not artificially long.
    while matches!(items.last(), Some(Item::Glue { .. })) {
        items.pop();
    }
    items.push(Item::Penalty {
        width: 0.0,
        penalty: NO_BREAK,
        flagged: false,
        content: None,
    });
    items.push(Item::Glue {
        width: 0.0,
        stretch: 1e9,
        shrink: 0.0,
    });
    items.push(Item::Penalty {
        width: 0.0,
        penalty: FORCE_BREAK,
        flagged: false,
        content: None,
    });
}

/// Simple greedy (first-fit) breaking, for comparison and as a fast path.
pub fn break_greedy<T>(items: &[Item<T>], line_width: &dyn Fn(usize) -> f64) -> Vec<usize> {
    let mut breaks = Vec::new();
    let mut line = 0;
    let mut width = 0.0;
    let mut last_break: Option<(usize, f64)> = None;
    let mut i = 0;
    while i < items.len() {
        let it = &items[i];
        let w = it.width();
        match it {
            Item::Glue { .. } => {
                if i > 0 && matches!(items[i - 1], Item::Box { .. }) {
                    last_break = Some((i, width));
                }
                width += w;
            }
            Item::Penalty { penalty, .. } => {
                if *penalty <= FORCE_BREAK {
                    breaks.push(i);
                    break;
                }
            }
            Item::Box { .. } => {
                if width + w > line_width(line) {
                    if let Some((b, _)) = last_break.take() {
                        breaks.push(b);
                        line += 1;
                        // Restart measuring after the break.
                        i = b + 1;
                        while i < items.len() && !matches!(items[i], Item::Box { .. }) {
                            i += 1;
                        }
                        width = 0.0;
                        continue;
                    }
                }
                width += w;
            }
        }
        i += 1;
    }
    breaks
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a paragraph of fixed-width "words" separated by justifiable spaces.
    fn words(ws: &[f64]) -> Vec<Item<usize>> {
        let mut items = Vec::new();
        for (i, &w) in ws.iter().enumerate() {
            if i > 0 {
                items.push(Item::Glue {
                    width: 3.0,
                    stretch: 1.5,
                    shrink: 1.0,
                });
            }
            items.push(Item::Box {
                width: w,
                content: i,
            });
        }
        finish(&mut items);
        items
    }

    fn line_ratios(items: &[Item<usize>], width: f64) -> Vec<f64> {
        break_lines(items, &|_| width, &Params::default())
            .iter()
            .map(|b| b.ratio)
            .collect()
    }

    #[test]
    fn looseness_takes_a_line_out_when_it_can() {
        // 21 words of width 10 with generously shrinkable spaces in a 52-wide
        // measure: the optimum sets 4 words a line (6 lines, the last holding
        // one word); a line of 5 is acceptable, so 5 lines are possible.
        let mut items = Vec::new();
        for i in 0..21 {
            if i > 0 {
                items.push(Item::Glue {
                    width: 3.0,
                    stretch: 1.5,
                    shrink: 3.0,
                });
            }
            items.push(Item::Box {
                width: 10.0,
                content: i,
            });
        }
        finish(&mut items);
        let with = |looseness| {
            break_lines(
                &items,
                &|_| 52.0,
                &Params {
                    looseness,
                    ..Params::default()
                },
            )
            .len()
        };
        assert_eq!(with(0), 6);
        assert_eq!(with(-1), 5);
        assert!(with(1) >= 6);
    }

    #[test]
    fn single_line_paragraph() {
        let items = words(&[10.0, 10.0, 10.0]);
        let b = break_lines(&items, &|_| 100.0, &Params::default());
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].position, items.len() - 1);
    }

    #[test]
    fn every_line_fits() {
        let ws: Vec<f64> = (0..200).map(|i| 8.0 + ((i * 37) % 23) as f64).collect();
        let items = words(&ws);
        let ratios = line_ratios(&items, 120.0);
        assert!(ratios.len() > 10);
        // No line is overfull (squeezed past its shrinkability).
        for r in &ratios[..ratios.len() - 1] {
            assert!(*r >= -1.0, "ratio {r}");
        }
    }

    #[test]
    fn optimum_beats_greedy_on_worst_line() {
        let ws: Vec<f64> = (0..300).map(|i| 6.0 + ((i * 53) % 29) as f64).collect();
        let items = words(&ws);
        let width = 150.0;
        let kp = line_ratios(&items, width);
        let kp_worst = kp[..kp.len() - 1]
            .iter()
            .fold(0.0f64, |m, r| m.max(r.abs()));

        // Compute greedy ratios by hand from its breaks.
        let gb = break_greedy(&items, &|_| width);
        let mut start = 0;
        let mut greedy_worst = 0.0f64;
        for &b in &gb[..gb.len() - 1] {
            let (mut w, mut y, mut z) = (0.0, 0.0, 0.0);
            let mut s = start;
            while s < b && !matches!(items[s], Item::Box { .. }) {
                s += 1;
            }
            for it in &items[s..b] {
                match it {
                    Item::Box { width, .. } => w += width,
                    Item::Glue {
                        width,
                        stretch,
                        shrink,
                    } => {
                        w += width;
                        y += stretch;
                        z += shrink;
                    }
                    _ => {}
                }
            }
            let r: f64 = if w < width {
                (width - w) / y
            } else {
                (width - w) / z
            };
            greedy_worst = greedy_worst.max(r.abs());
            start = b + 1;
        }
        assert!(
            kp_worst <= greedy_worst + 1e-9,
            "kp {kp_worst} greedy {greedy_worst}"
        );
    }

    #[test]
    fn hyphen_points_used_only_when_needed() {
        // A long word with a hyphenation point that is needed to avoid an overfull line.
        let mut items: Vec<Item<usize>> = vec![
            Item::Box {
                width: 40.0,
                content: 0,
            },
            Item::Glue {
                width: 3.0,
                stretch: 1.5,
                shrink: 1.0,
            },
            Item::Box {
                width: 30.0,
                content: 1,
            },
            Item::Penalty {
                width: 4.0,
                penalty: 50.0,
                flagged: true,
                content: Some(99),
            },
            Item::Box {
                width: 30.0,
                content: 2,
            },
        ];
        finish(&mut items);
        // Breaking at the space leaves a hopelessly loose first line; breaking at
        // the hyphen fits (40 + 3 + 30 + 4 = 77 on a 78 measure).
        let b = break_lines(&items, &|_| 78.0, &Params::default());
        assert_eq!(b.len(), 2);
        assert!(b[0].flagged, "should break at the hyphen");
    }

    #[test]
    fn overfull_word_still_produces_lines() {
        // A word wider than the measure must not make the breaker fail.
        let items = words(&[10.0, 500.0, 10.0]);
        let b = break_lines(&items, &|_| 50.0, &Params::default());
        assert!(!b.is_empty());
        assert_eq!(b.last().unwrap().position, items.len() - 1);
    }

    #[test]
    fn varying_line_widths() {
        let ws: Vec<f64> = (0..60).map(|_| 10.0).collect();
        let items = words(&ws);
        // First three lines are short (e.g. beside a picture), then full width.
        let b = break_lines(
            &items,
            &|l| if l < 3 { 40.0 } else { 120.0 },
            &Params::default(),
        );
        assert!(b.len() >= 5);
    }

    #[test]
    fn long_paragraph_is_fast() {
        let ws: Vec<f64> = (0..20_000).map(|i| 5.0 + ((i * 31) % 17) as f64).collect();
        let items = words(&ws);
        let t = std::time::Instant::now();
        let b = break_lines(&items, &|_| 300.0, &Params::default());
        assert!(b.len() > 100);
        // Generous bound for debug builds on CI.
        assert!(t.elapsed().as_secs_f64() < 5.0, "took {:?}", t.elapsed());
    }
}
