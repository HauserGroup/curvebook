//! Decides whether a resting control paints something a user can see, for the GUI sanity sweeps.
#![forbid(unsafe_code)]

use crate::prelude::*;

/// A segmented control paints one track behind all its options. Any other rectangle wider than the
/// radio (a table row, a card) says nothing about whether the radio itself is visible.
fn is_shared_radio_track(track: Rect, radios: &[Rect]) -> bool {
    let (count, covered_w) = radios.iter().filter(|radio| track.contains(radio.center())).fold((0, 0.0), |(n, w), radio| (n + 1, w + radio.width()));
    count >= 2 && covered_w >= track.width() * 0.8
}

/// Rectangles of every radio option on this frame, for [`is_shared_radio_track`].
pub(crate) fn radio_rects(meta: &FrameInspectMeta) -> Vec<Rect> {
    meta.entries.iter().filter(|e| e.role.eq_ignore_ascii_case("radio") && e.clipped_rect.is_positive()).map(|e| e.clipped_rect).collect()
}

#[test]
fn a_wide_painted_row_does_not_make_an_invisible_radio_pass_the_affordance_check() {
    let filled = |r: Rect| egui::Shape::rect_filled(r, 0.0, egui::Color32::GRAY);
    let row = Rect::from_min_size(Pos2::new(0.0, 0.0), egui::vec2(400.0, 28.0));
    let radio = |x: f32, w: f32| Rect::from_min_size(Pos2::new(x, 2.0), egui::vec2(w, 24.0));
    let visible = |radios: &[Rect]| shape_has_visible_affordance(&filled(row), radios[0], None, "radio", radios);
    assert!(!visible(&[radio(150.0, 80.0)]), "one radio on a painted row");
    assert!(!visible(&[radio(10.0, 80.0), radio(100.0, 80.0)]), "two radios that leave most of the row uncovered");
    assert!(visible(&[radio(2.0, 198.0), radio(200.0, 198.0)]), "segments filling their shared track");
}

pub(crate) fn shape_has_visible_affordance(
    shape: &egui::Shape,
    target: Rect,
    modal_bg: Option<egui::Color32>,
    role_lc: &str,
    radios: &[Rect],
) -> bool {
    match shape {
        egui::Shape::Rect(rs) => {
            let r = rs.rect;
            let has_stroke = rs.stroke.width > 0.0 && rs.stroke.color.a() > 0;
            let has_fill = rs.fill.a() > 0 && modal_bg.is_none_or(|bg| rs.fill != bg);
            if !(has_stroke || has_fill) {
                return false;
            }
            if role_lc == "spinbutton" {
                // `unit_spinners` records the full label + stepper row rect; accept a bordered/filled
                // value box painted inside that row.
                return r.intersects(target)
                    && r.width() >= 20.0
                    && r.height() >= 14.0
                    && r.width() <= target.width() + 12.0
                    && r.height() <= target.height() + 12.0;
            }
            if role_lc == "radio"
                && r.contains(target.center())
                && r.height() >= (target.height() * 0.5).max(8.0)
                && r.height() <= target.height() + 16.0
                && r.width() >= target.width()
                && is_shared_radio_track(r, radios)
            {
                return true;
            }
            if role_lc == "tab" && r.intersects(target.expand(4.0)) && r.height() <= 4.0 && r.width() >= (target.width() * 0.4).max(12.0) {
                return true;
            }
            r.intersects(target)
                && r.width() <= target.width() + 24.0
                && r.height() <= target.height() + 20.0
                && r.width() >= (target.width() * 0.5).max(8.0)
                && r.height() >= (target.height() * 0.5).max(8.0)
        }
        egui::Shape::LineSegment { points, stroke } if role_lc == "disclosure" => {
            stroke.width > 0.0 && stroke.color.a() > 0 && target.contains(points[0]) && target.contains(points[1])
        }
        egui::Shape::LineSegment { points, stroke } if role_lc == "tab" => {
            if stroke.width <= 0.0 || stroke.color.a() == 0 {
                return false;
            }
            let (min_x, max_x) = (points[0].x.min(points[1].x), points[0].x.max(points[1].x));
            let (min_y, max_y) = (points[0].y.min(points[1].y), points[0].y.max(points[1].y));
            Rect::from_min_max(Pos2::new(min_x, min_y), Pos2::new(max_x, max_y)).intersects(target.expand(6.0))
                && (max_x - min_x) >= (target.width() * 0.4).max(12.0)
        }
        egui::Shape::Circle(cs) => {
            target.contains(cs.center)
                && ((cs.stroke.width > 0.0 && cs.stroke.color.a() > 0) || (cs.fill.a() > 0 && modal_bg.is_none_or(|bg| cs.fill != bg)))
        }
        egui::Shape::Vec(v) => v.iter().any(|s| shape_has_visible_affordance(s, target, modal_bg, role_lc, radios)),
        _ => false,
    }
}
