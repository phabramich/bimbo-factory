use super::{plan::Item, *};

// Compare either direction, and any starting vertex on a closed loop.
fn path_error(a: &[Point2], b: &[Point2], closed: bool) -> f64 {
    let n = a.len();
    if n == 0 || b.len() != n {
        return f64::INFINITY;
    }
    let mut best = f64::INFINITY;
    for start in 0..n {
        if !closed && start != 0 && start != n - 1 {
            continue;
        }
        if dist2(a[0], b[start]) >= best {
            continue;
        }
        for reverse in [false, true] {
            if !closed && reverse != (start == n - 1) {
                continue;
            }
            let mut max: f64 = 0.;
            for (i, p) in a.iter().enumerate() {
                let j = if reverse {
                    (start + n - i) % n
                } else {
                    (start + i) % n
                };
                max = max.max(dist2(*p, b[j]));
                if max >= best {
                    break;
                }
            }
            best = best.min(max);
        }
    }
    best
}

fn error(a: &Item, b: &Item) -> f64 {
    if a.paths.len() != b.paths.len() || a.dims.len() != b.dims.len() {
        return f64::INFINITY;
    }
    a.paths
        .iter()
        .zip(&b.paths)
        .map(|(p, r)| path_error(p, r, a.closed))
        .chain(a.dims.iter().zip(&b.dims).map(|(v, w)| (v - w).abs()))
        .fold(0., f64::max)
}

#[derive(Default, Clone)]
struct Best {
    id: Option<usize>,
    score: f64,
    tied: bool,
}
impl Best {
    fn offer(&mut self, idx: usize, score: f64) {
        if self.id.is_none() || score < self.score - 1e-8 {
            *self = Self {
                id: Some(idx),
                score,
                tied: false,
            }
        } else if (self.score - score).abs() <= 1e-8 {
            self.tied = true
        }
    }
    fn unique(&self) -> Option<usize> {
        self.id.filter(|_| !self.tied)
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Pair {
    left: Option<usize>,
    right: Option<usize>,
    pub status: &'static str,
    delta_mm: Option<f64>,
}

pub(super) fn pairs(left: &[Item], right: &[Item], tol: f64, identity: bool) -> Vec<Pair> {
    let mut a = vec![Best::default(); left.len()];
    let mut b = vec![Best::default(); right.len()];
    if identity {
        let ids: BTreeMap<_, _> = right.iter().enumerate().map(|(j, r)| (&r.id, j)).collect();
        for (i, l) in left.iter().enumerate() {
            if let Some(&j) = ids.get(&l.id) {
                a[i].offer(j, 0.);
                b[j].offer(i, 0.)
            }
        }
    } else {
        let mut order: Vec<_> = (0..right.len()).collect();
        order.sort_by(|i, j| right[*i].center[0].total_cmp(&right[*j].center[0]));
        for (i, l) in left.iter().enumerate() {
            let x = l.center[0];
            let start = order.partition_point(|j| right[*j].center[0] < x - 0.5);
            for &j in &order[start..] {
                let r = &right[j];
                if r.center[0] > x + 0.5 {
                    break;
                }
                let d = dist2(l.center, r.center);
                if l.kind != r.kind || d > 0.5 {
                    continue;
                }
                let e = error(l, r);
                let priority = if e <= tol && l.signature == r.signature {
                    0.
                } else if e <= tol {
                    1.
                } else {
                    2.
                };
                let score = priority + d + e.min(0.5) * 0.25;
                a[i].offer(j, score);
                b[j].offer(i, score);
            }
        }
    }
    let mut consumed = vec![false; right.len()];
    let mut rows = Vec::new();
    for (i, l) in left.iter().enumerate() {
        let j = a[i].unique().filter(|j| b[*j].unique() == Some(i));
        let (status, delta_mm) = if let Some(j) = j {
            consumed[j] = true;
            let r = &right[j];
            let e = error(l, r);
            let mode = if e > tol {
                "geometry"
            } else if l.signature != r.signature || l.kind != r.kind {
                "type"
            } else if identity && l.fingerprint != r.fingerprint {
                "fields"
            } else {
                "same"
            };
            (mode, e.is_finite().then_some(e * 1000.))
        } else if a[i].id.is_some() {
            ("ambiguous", None)
        } else {
            ("removed", None)
        };
        rows.push(Pair {
            left: Some(i),
            right: j,
            status,
            delta_mm,
        });
    }
    for (j, used) in consumed.iter().enumerate() {
        if !used {
            rows.push(Pair {
                left: None,
                right: Some(j),
                status: if b[j].id.is_some() {
                    "ambiguous"
                } else {
                    "added"
                },
                delta_mm: None,
            })
        }
    }
    rows
}

/// Only report mutually unique neighbours. Missing levels, different frames,
/// offsets over 250 mm and transfers with several alternatives need judgment.
pub(super) fn vertical(plans: &Plans, tol: f64) -> Value {
    let mut rows = Vec::new();
    let mut checked = 0;
    let mut unmatched = 0;
    let mut ambiguous = 0;
    for levels in plans.levels.values() {
        for w in levels.windows(2) {
            let (lo, hi) = (&w[0].1, &w[1].1);
            if w[1].0 - w[0].0 <= EPS {
                continue;
            }
            let stacks = |id: &str| {
                plans.floors[id]
                    .iter()
                    .filter_map(|i| i.stack.as_ref().map(|s| (i, s)))
                    .collect::<Vec<_>>()
            };
            let a = stacks(lo);
            let b = stacks(hi);
            let mut left = vec![Vec::new(); a.len()];
            let mut right = vec![0; b.len()];
            for (i, (_, (k, _, p))) in a.iter().enumerate() {
                for (j, (_, (t, q, _))) in b.iter().enumerate() {
                    if k == t && dist2(*p, *q) <= 0.25 {
                        left[i].push(j);
                        right[j] += 1
                    }
                }
            }
            unmatched += right.iter().filter(|n| **n == 0).count();
            for (i, (l, (kind, _, p))) in a.iter().enumerate() {
                if left[i].is_empty() {
                    unmatched += 1;
                    continue;
                }
                if left[i].len() != 1 || right[left[i][0]] != 1 {
                    ambiguous += 1;
                    continue;
                }
                let (r, (_, q, _)) = b[left[i][0]];
                checked += 1;
                let d = dist2(*p, *q);
                if d > tol {
                    rows.push(
                        json!({"from":lo,"to":hi,"kind":kind,"left":l.id,"right":r.id,
                        "dx":(q[0]-p[0])*1000.,"dy":(q[1]-p[1])*1000.,"deltaMm":d*1000.}),
                    );
                }
            }
        }
    }
    json!({"rows":rows,"checked":checked,"ambiguous":ambiguous,"unmatched":unmatched})
}

#[cfg(test)]
mod tests {
    use super::*;
    fn door(id: &str, x: f64) -> Item {
        Item {
            id: id.into(),
            name: "Door".into(),
            kind: "Door".into(),
            layer: "openings",
            spec: String::new(),
            paths: vec![vec![[x + 0.8, 0.], [x, 0.]]],
            closed: false,
            center: [x + 0.4, 0.],
            dims: vec![0.8, 2.1],
            signature: "typ".into(),
            stack: None,
            approximate: false,
            fingerprint: String::new(),
        }
    }
    #[test]
    fn reversed_axes_ties_and_identity_matching() {
        let a = [door("first", 0.)];
        let mut b = [door("other", 0.021)];
        b[0].paths[0].reverse();
        assert_eq!(pairs(&a, &b, 0.005, false)[0].status, "geometry");
        assert_eq!(pairs(&a, &b, 0.025, false)[0].status, "same");
        assert_eq!(pairs(&a, &b, 0.025, true)[0].status, "removed");
        let tied = [door("x", 0.), door("y", 0.)];
        assert!(pairs(&a, &tied, 0.005, false)
            .iter()
            .all(|p| p.status == "ambiguous"));
        b[0].dims[1] = 2.2;
        assert_eq!(pairs(&a, &b, 0.025, false)[0].status, "geometry");
        assert_eq!(
            path_error(
                &[[0., 0.], [1., 0.], [0., 1.]],
                &[[0., 1.], [1., 0.], [0., 0.]],
                true
            ),
            0.
        );
    }
}
