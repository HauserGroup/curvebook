//! Which numbers along an axis have room for a label (`F3.5`).

use curvebook_text::RichText;

/// Every `k`-th label, counted from `first`.
#[derive(Clone, Copy)]
pub(super) struct LabelThinning {
    k: usize,
    first: usize,
}

impl LabelThinning {
    pub(super) const NONE: Self = Self { k: 1, first: 0 };

    pub(super) fn shows(self, i: usize) -> bool {
        i % self.k == self.first
    }
}

/// The least thinning with which every shown label clears the one before it (`F3.5`). Each label is
/// given as its value, its centre and half its length along the axis. Zero stays when it has a label.
/// An interval the user typed is not thinned.
pub(super) fn clear_label_thinning(labels: &[(f64, f64, f64)], gap_pt: f64) -> LabelThinning {
    let zero = labels.iter().position(|l| l.0 == 0.0).unwrap_or(0);
    let clears = |t: &LabelThinning| {
        let shown = || labels.iter().skip(t.first).step_by(t.k);
        shown().zip(shown().skip(1)).all(|(a, b)| (b.1 - a.1).abs() >= a.2 + b.2 + gap_pt)
    };
    let n = labels.len().max(1);
    (1..n).map(|k| LabelThinning { k, first: zero % k }).find(clears).unwrap_or(LabelThinning { k: n, first: zero })
}

/// One number under a horizontal axis.
pub(super) struct XTickLabel {
    pub(super) value: f64,
    pub(super) x_pt: f64,
    pub(super) half_w: f64,
    pub(super) rich: RichText,
    pub(super) shown: bool,
}

/// Leave out a number that runs into the one on the other side of an axis break.
///
/// The number after the break stays when it can, because it says where the axis goes on. A part of
/// the axis keeps at least one number.
pub(super) fn clear_labels_across_breaks(segments: &mut [Vec<XTickLabel>]) {
    for k in 1..segments.len() {
        let (before, after) = segments.split_at_mut(k);
        let (Some(before), Some(after)) = (before.last_mut(), after.first_mut()) else { continue };
        let count = |labels: &[XTickLabel]| labels.iter().filter(|l| l.shown).count();
        let (n_before, n_after) = (count(before), count(after));
        let (Some(last), Some(first)) = (before.iter_mut().rev().find(|l| l.shown), after.iter_mut().find(|l| l.shown)) else { continue };
        if (first.x_pt - last.x_pt).abs() >= first.half_w + last.half_w + 1.0 {
            continue;
        }
        if n_before > 1 {
            last.shown = false;
        } else if n_after > 1 {
            first.shown = false;
        }
    }
}
