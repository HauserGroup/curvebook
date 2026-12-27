//! Pairwise-complete row distance helper for hierarchical clustering with missing entries (Dixon 1979).

use curvebook_doc::ClusterDistance;
use curvebook_math::SafeClamp;

pub(super) fn pairwise_complete_row_distance(a: &[Option<f64>], b: &[Option<f64>], n_cols: usize, metric: ClusterDistance) -> Option<f64> {
    let shared_pair = |c: usize| -> Option<(f64, f64)> {
        let va = a.get(c).copied().flatten().filter(|x| x.is_finite())?;
        let vb = b.get(c).copied().flatten().filter(|x| x.is_finite())?;
        Some((va, vb))
    };
    match metric {
        ClusterDistance::Euclidean | ClusterDistance::Manhattan => {
            let mut count = 0_usize;
            let mut max_diff = 0.0_f64;
            for c in 0..n_cols {
                let Some((va, vb)) = shared_pair(c) else {
                    continue;
                };
                max_diff = max_diff.max((va - vb).abs());
                count += 1;
            }
            if count == 0 {
                return None;
            }
            if max_diff == 0.0 {
                return Some(0.0);
            }
            if !max_diff.is_finite() {
                let mut half_max = 0.0_f64;
                for c in 0..n_cols {
                    let Some((va, vb)) = shared_pair(c) else {
                        continue;
                    };
                    half_max = half_max.max((0.5 * va - 0.5 * vb).abs());
                }
                if !half_max.is_finite() || half_max == 0.0 {
                    return None;
                }
                let mut sum = 0.0_f64;
                for c in 0..n_cols {
                    let Some((va, vb)) = shared_pair(c) else {
                        continue;
                    };
                    let d = (0.5 * va - 0.5 * vb).abs() / half_max;
                    sum += if matches!(metric, ClusterDistance::Euclidean) { d * d } else { d };
                }
                let factor = (n_cols as f64) / (count as f64);
                let dist = if matches!(metric, ClusterDistance::Euclidean) {
                    2.0 * (half_max * (sum * factor).sqrt())
                } else {
                    2.0 * (half_max * (sum * factor))
                };
                return dist.is_finite().then_some(dist);
            }
            let mut sum = 0.0_f64;
            for c in 0..n_cols {
                let Some((va, vb)) = shared_pair(c) else {
                    continue;
                };
                let d = (va - vb).abs() / max_diff;
                sum += if matches!(metric, ClusterDistance::Euclidean) { d * d } else { d };
            }
            let factor = (n_cols as f64) / (count as f64);
            let dist = if matches!(metric, ClusterDistance::Euclidean) { max_diff * (sum * factor).sqrt() } else { max_diff * (sum * factor) };
            dist.is_finite().then_some(dist)
        }
        ClusterDistance::Cosine => {
            let (mut count, mut max_a, mut max_b) = (0_usize, 0.0_f64, 0.0_f64);
            for c in 0..n_cols {
                let Some((va, vb)) = shared_pair(c) else {
                    continue;
                };
                max_a = max_a.max(va.abs());
                max_b = max_b.max(vb.abs());
                count += 1;
            }
            if count == 0 {
                return None;
            }
            if max_a == 0.0 && max_b == 0.0 {
                return Some(0.0);
            }
            if max_a == 0.0 || max_b == 0.0 {
                return Some(1.0);
            }
            let (mut dot, mut norm_a, mut norm_b) = (0.0_f64, 0.0_f64, 0.0_f64);
            for c in 0..n_cols {
                let Some((va, vb)) = shared_pair(c) else {
                    continue;
                };
                let sa = va / max_a;
                let sb = vb / max_b;
                dot += sa * sb;
                norm_a += sa * sa;
                norm_b += sb * sb;
            }
            let denom = norm_a.sqrt() * norm_b.sqrt();
            let dist = if !denom.is_finite() || denom <= 0.0 {
                1.0
            } else {
                let cos = (dot / denom).clamp_or_lo(-1.0, 1.0);
                (1.0 - cos).clamp_or_lo(0.0, 2.0)
            };
            dist.is_finite().then_some(dist)
        }
        ClusterDistance::Pearson => {
            let (mut count, mut mean_a, mut mean_b) = (0_usize, 0.0_f64, 0.0_f64);
            for c in 0..n_cols {
                let Some((va, vb)) = shared_pair(c) else {
                    continue;
                };
                count += 1;
                let k = count as f64;
                mean_a += (va - mean_a) / k;
                mean_b += (vb - mean_b) / k;
            }
            if count < 2 {
                return None;
            }
            let (mut max_a, mut max_b) = (0.0_f64, 0.0_f64);
            for c in 0..n_cols {
                let Some((va, vb)) = shared_pair(c) else {
                    continue;
                };
                max_a = max_a.max((va - mean_a).abs());
                max_b = max_b.max((vb - mean_b).abs());
            }
            if max_a == 0.0 || max_b == 0.0 {
                return Some(if max_a == 0.0 && max_b == 0.0 { 0.0 } else { 1.0 });
            }
            let (mut num, mut da, mut db) = (0.0_f64, 0.0_f64, 0.0_f64);
            for c in 0..n_cols {
                let Some((va, vb)) = shared_pair(c) else {
                    continue;
                };
                let xa = (va - mean_a) / max_a;
                let xb = (vb - mean_b) / max_b;
                num += xa * xb;
                da += xa * xa;
                db += xb * xb;
            }
            let denom = da.sqrt() * db.sqrt();
            let dist = if !denom.is_finite() || denom <= 0.0 {
                1.0
            } else {
                let r = (num / denom).clamp_or_lo(-1.0, 1.0);
                (1.0 - r).clamp_or_lo(0.0, 2.0)
            };
            dist.is_finite().then_some(dist)
        }
    }
}
