//! Document-revision-cached per-column profiling cache (`docs/pitfalls.md` #20),
//! subtle column-header cue painting, and Trailing Studio column profile summary card (`R36.8`).

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

use curvebook_doc::{
    ColumnProfile, ColumnProfileKind, ColumnProfileSeverity, DataSheet, SheetId, profile_data_column, profile_x_column, sheet_populated_row_count,
};
use curvebook_math::SafeClamp;
use egui::{Align, CornerRadius, FontId, Rect, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use serde_json::{Value, json};

use crate::i18n::tr;
use crate::inspect::ZLayer;

use super::ui_kit::{StatusBadgeSpec, StatusBadgeTone, TooltipSpec, elided_galley, show_tooltip, status_badge};
use super::{FrameInspectEntryInput, FrameInspectMeta, Tokens};

/// Lazily populated revision-cached column profiles for a single [`DataSheet`] (`R36.8`).
///
/// Only columns actually queried (visible grid header columns + active Trailing Studio column) are
/// scanned on demand, keeping first-frame and edit latency `O(visible_cols × rows)` even on
/// million-cell tables (`docs/pitfalls.md` #20).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CachedSheetColumnProfiles {
    pub used_rows: usize,
    pub x_columns: BTreeMap<usize, ColumnProfile>,
    pub data_columns: BTreeMap<usize, ColumnProfile>,
}

impl CachedSheetColumnProfiles {
    /// Borrow the cached profile for data column `col`, if computed.
    #[must_use]
    pub fn data_column(&self, col: usize) -> Option<&ColumnProfile> {
        self.data_columns.get(&col)
    }

    /// Borrow the cached profile for X/time subcolumn `subcol`, if computed.
    #[must_use]
    pub fn x_column(&self, subcol: usize) -> Option<&ColumnProfile> {
        self.x_columns.get(&subcol)
    }
}

/// Shared lazy per-sheet column profiling cache keyed strictly by `(sheet_id, mutation_seq)`
/// (`docs/pitfalls.md` #20, `R36.8`).
///
/// Owned by [`super::EguiShellViewState`] and shared by `data_grid/headers.rs`,
/// `trailing_studio/table_selection.rs`, and `trailing_studio/mv_formula.rs` so repeated UI frames
/// reuse cached profiles with zero full-table scans while edits, pastes, role changes, and
/// Undo/Redo invalidate stale snapshots cleanly in `O(1)`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ColumnProfileCache {
    pub mutation_seq: Option<u64>,
    pub per_sheet: BTreeMap<SheetId, Arc<CachedSheetColumnProfiles>>,
    /// Deterministic instrumentation counter incremented once per `(sheet_id, mutation_seq)` entry.
    pub recompute_count: u64,
    /// Deterministic instrumentation counter incremented once per individual column scanned.
    pub column_scan_count: u64,
}

impl ColumnProfileCache {
    fn sync_revision(&mut self, mutation_seq: u64) {
        if self.mutation_seq != Some(mutation_seq) {
            self.mutation_seq = Some(mutation_seq);
            self.per_sheet.clear();
        }
    }

    fn entry_mut(&mut self, ds: &DataSheet, mutation_seq: u64) -> &mut Arc<CachedSheetColumnProfiles> {
        self.sync_revision(mutation_seq);
        let counter = &mut self.recompute_count;
        self.per_sheet.entry(ds.id.clone()).or_insert_with(|| {
            *counter = counter.saturating_add(1);
            Arc::new(CachedSheetColumnProfiles {
                used_rows: sheet_populated_row_count(ds),
                x_columns: BTreeMap::new(),
                data_columns: BTreeMap::new(),
            })
        })
    }

    /// Ensure profiles exist for the currently visible `0..vis_x_count` X subcolumns and
    /// `vis_data_cols` data columns of `ds`, returning a zero-copy [`Arc`] snapshot (`R36.8`).
    #[must_use]
    pub fn ensure_visible_columns(
        &mut self,
        ds: &DataSheet,
        mutation_seq: u64,
        vis_x_count: usize,
        vis_data_cols: Range<usize>,
    ) -> Arc<CachedSheetColumnProfiles> {
        let vis_x_count = vis_x_count.min(x_subcolumn_count(ds));
        let data_col_count = ds.archetype.column_count();
        let vis_data_cols = vis_data_cols.start.min(data_col_count)..vis_data_cols.end.min(data_col_count);
        let _ = self.entry_mut(ds, mutation_seq);
        let col_scans = &mut self.column_scan_count;
        let Some(entry_arc) = self.per_sheet.get_mut(&ds.id) else {
            return Arc::new(CachedSheetColumnProfiles::default());
        };
        let needs_x = (0..vis_x_count).any(|sx| !entry_arc.x_columns.contains_key(&sx));
        let needs_data = vis_data_cols.clone().any(|col| !entry_arc.data_columns.contains_key(&col));
        if needs_x || needs_data {
            let entry = Arc::make_mut(entry_arc);
            let used_rows = entry.used_rows;
            if needs_x {
                for sx in 0..vis_x_count {
                    entry.x_columns.entry(sx).or_insert_with(|| {
                        *col_scans = col_scans.saturating_add(1);
                        profile_x_column(ds, used_rows, sx).unwrap_or_default()
                    });
                }
            }
            if needs_data {
                for col in vis_data_cols {
                    entry.data_columns.entry(col).or_insert_with(|| {
                        *col_scans = col_scans.saturating_add(1);
                        profile_data_column(ds, used_rows, col).unwrap_or_default()
                    });
                }
            }
        }
        Arc::clone(entry_arc)
    }

    /// Return the cached profile for a single data column `col`, scanning only `col` on miss.
    #[must_use]
    pub fn data_column_profile(&mut self, ds: &DataSheet, mutation_seq: u64, col: usize) -> Option<ColumnProfile> {
        if col >= ds.archetype.column_count() {
            return None;
        }
        let snap = self.ensure_visible_columns(ds, mutation_seq, 0, col..col.saturating_add(1));
        snap.data_column(col).cloned()
    }

    /// Return the cached profile for a single X/time subcolumn `subcol`, scanning only `subcol` on miss.
    #[must_use]
    pub fn x_column_profile(&mut self, ds: &DataSheet, mutation_seq: u64, subcol: usize) -> Option<ColumnProfile> {
        if subcol >= x_subcolumn_count(ds) {
            return None;
        }
        let snap = self.ensure_visible_columns(ds, mutation_seq, subcol.saturating_add(1), 0..0);
        snap.x_column(subcol).cloned()
    }

    /// Compute and cache profiles for all columns of `ds` at `mutation_seq` (used by unit tests).
    #[must_use]
    pub fn profiles_for_sheet(&mut self, ds: &DataSheet, mutation_seq: u64) -> Arc<CachedSheetColumnProfiles> {
        let x_count = x_subcolumn_count(ds);
        self.ensure_visible_columns(ds, mutation_seq, x_count, 0..ds.archetype.column_count())
    }
}

fn x_subcolumn_count(ds: &DataSheet) -> usize {
    match &ds.archetype {
        curvebook_doc::TableArchetype::Xy(xy) => xy.x_mode.subcolumn_count(),
        curvebook_doc::TableArchetype::Survival(_) => 1,
        _ => 0,
    }
}

/// Borrowed revision-keyed caches shared between the shell and Trailing Studio (`R10.54`, `R36.8`).
pub(crate) struct StudioCaches<'a> {
    pub(crate) excluded: &'a mut super::ExcludedCellCountCache,
    pub(crate) column_profiles: &'a mut ColumnProfileCache,
}

impl StudioCaches<'_> {
    /// Invoke `f` with fresh per-frame local caches (used by standalone test/harness entry points).
    pub(crate) fn with_fresh<R>(f: impl FnOnce(&mut StudioCaches<'_>) -> R) -> R {
        let (mut excluded, mut column_profiles) = Default::default();
        let mut caches = StudioCaches { excluded: &mut excluded, column_profiles: &mut column_profiles };
        f(&mut caches)
    }
}

/// Width reserved on the right side of a Tier 1 column header when a subtle profiling cue is shown,
/// leaving a clean `4–6 pt` gap from both the column title and the right column divider without
/// crowding standard column titles (`Response`, `Treated`).
pub(in crate::egui_shell) const HEADER_PROFILE_CUE_SLOT_W_PT: f32 = 21.0;

/// Localized human-readable label for a [`ColumnProfileKind`].
#[must_use]
pub fn column_profile_kind_label(locale: &str, kind: ColumnProfileKind) -> &'static str {
    match kind {
        ColumnProfileKind::Numeric => tr(locale, "inspector.table.profile.kind_numeric"),
        ColumnProfileKind::Count => tr(locale, "inspector.table.profile.kind_count"),
        ColumnProfileKind::SurvivalCode => tr(locale, "inspector.table.profile.kind_survival"),
        ColumnProfileKind::SliceValue => tr(locale, "inspector.table.profile.kind_slice"),
        ColumnProfileKind::Categorical => tr(locale, "inspector.mv.categorical"),
        ColumnProfileKind::Label => tr(locale, "inspector.label"),
        ColumnProfileKind::Calculated => tr(locale, "inspector.mv.role_calculated"),
        ColumnProfileKind::IndependentX => "X",
    }
}

#[must_use]
const fn column_profile_kind_slug(kind: ColumnProfileKind) -> &'static str {
    match kind {
        ColumnProfileKind::Numeric => "numeric",
        ColumnProfileKind::Count => "count",
        ColumnProfileKind::SurvivalCode => "survival",
        ColumnProfileKind::SliceValue => "slice",
        ColumnProfileKind::Categorical => "categorical",
        ColumnProfileKind::Label => "label",
        ColumnProfileKind::Calculated => "calculated",
        ColumnProfileKind::IndependentX => "x",
    }
}

#[must_use]
const fn column_profile_badge_tone(kind: ColumnProfileKind) -> StatusBadgeTone {
    match kind {
        ColumnProfileKind::Categorical => StatusBadgeTone::RoleCat,
        ColumnProfileKind::Calculated => StatusBadgeTone::Provenance,
        ColumnProfileKind::Numeric
        | ColumnProfileKind::Count
        | ColumnProfileKind::SurvivalCode
        | ColumnProfileKind::SliceValue
        | ColumnProfileKind::Label
        | ColumnProfileKind::IndependentX => StatusBadgeTone::Neutral,
    }
}

/// Stable severity slug exposed in `ui.inspect` JSON values.
#[must_use]
pub const fn profile_severity_slug(severity: ColumnProfileSeverity) -> &'static str {
    match severity {
        ColumnProfileSeverity::Clean => "clean",
        ColumnProfileSeverity::Info => "info",
        ColumnProfileSeverity::Warning => "warning",
    }
}

/// Structured JSON metadata recorded into [`FrameInspectMeta`] for header cues and studio cards.
#[must_use]
pub fn profile_to_inspect_json(col_title: &str, profile: &ColumnProfile) -> Value {
    json!({
        "column": col_title,
        "kind": column_profile_kind_slug(profile.kind),
        "role_inferred": profile.role_inferred,
        "valid_n": profile.valid_count,
        "missing": profile.missing_count,
        "excluded": profile.excluded_count,
        "mixed_types": profile.mixed_type_count,
        "anomalies": profile.anomaly_count,
        "non_empty": profile.non_empty_count,
        "severity": profile_severity_slug(profile.severity()),
    })
}

/// Build concise localized `(title, summary)` tooltip lines for a column profile.
#[must_use]
pub fn format_profile_tooltip(locale: &str, col_title: &str, profile: &ColumnProfile) -> (String, String) {
    let section = tr(locale, "inspector.table.profile.section");
    let title = if col_title.trim().is_empty() { section.to_owned() } else { format!("{section}: {col_title}") };
    let kind_lbl = column_profile_kind_label(locale, profile.kind);
    let mut parts = Vec::with_capacity(6);
    if profile.role_inferred {
        parts.push(format!("{kind_lbl} ({})", tr(locale, "axes.auto")));
    } else {
        parts.push(kind_lbl.to_owned());
    }
    parts.push(format!("{}: {}", tr(locale, "inspector.table.profile.valid_n"), profile.valid_count));
    if profile.missing_count > 0 {
        parts.push(format!("{}: {}", tr(locale, "inspector.table.profile.missing"), profile.missing_count));
    }
    if profile.excluded_count > 0 {
        parts.push(format!("{}: {}", tr(locale, "inspector.table.profile.excluded"), profile.excluded_count));
    }
    if profile.mixed_type_count > 0 {
        parts.push(format!("{}: {}", tr(locale, "inspector.table.profile.mixed_types"), profile.mixed_type_count));
    }
    if profile.anomaly_count > 0 {
        parts.push(format!("{}: {}", tr(locale, "inspector.table.profile.anomalies"), profile.anomaly_count));
    }
    (title, parts.join(" · "))
}

/// Build an AccessKit accessible description combining the column title and notable profile counts.
#[must_use]
pub fn format_profile_a11y_label(locale: &str, col_title: &str, profile: &ColumnProfile) -> String {
    let (title, summary) = format_profile_tooltip(locale, col_title, profile);
    format!("{title} — {summary}")
}

/// Parameter bundle for [`paint_header_profile_cue`].
pub(in crate::egui_shell) struct HeaderProfileCueSpec<'a> {
    pub cue_rect: Rect,
    pub locale: &'a str,
    pub wid: &'a str,
    pub col_title: &'a str,
    pub profile: &'a ColumnProfile,
    pub record_meta: bool,
}

/// Paint a calm, token-styled profiling cue in `spec.cue_rect` (only called when `profile.has_notable_cue()`).
///
/// Uses redundant non-color shapes (`!` badge for mixed/anomalous warnings, frameless muted `∅`
/// empty-set glyph for missing values, frameless `*` for exclusions) paired with a wrapped hover
/// tooltip and AccessKit label (`DP3`, `§9.1`).
pub(in crate::egui_shell) fn paint_header_profile_cue(ui: &mut Ui, tokens: &Tokens, spec: &HeaderProfileCueSpec<'_>, meta: &mut FrameInspectMeta) {
    let cue_rect = spec.cue_rect;
    let profile = spec.profile;
    let locale = spec.locale;
    let wid = spec.wid;
    let col_title = spec.col_title;
    let record_meta = spec.record_meta;
    if !profile.has_notable_cue() || cue_rect.width() < 12.0 || cue_rect.height() < 10.0 {
        return;
    }
    let resp = ui.interact(cue_rect, ui.make_persistent_id(wid), Sense::hover());
    let badge_w = 13.0_f32.min(cue_rect.width() - 4.0).max(10.0);
    let badge_h = 13.0_f32.min(cue_rect.height() - 4.0).max(10.0);
    // Inset cleanly `4.0 pt` from the right column divider so the cue breathes from both the
    // column title on the left and the vertical divider on the right.
    let right_inset = tokens.metrics.space_xs;
    let center_x = (cue_rect.right() - right_inset - badge_w * 0.5).max(cue_rect.left() + badge_w * 0.5);
    let badge_r = Rect::from_center_size(pos2(center_x, cue_rect.center().y), vec2(badge_w, badge_h));
    let rounding = CornerRadius::same(tokens.metrics.radius_sm);
    let painter = ui.painter().with_clip_rect(cue_rect);
    let is_hc = matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast);

    match profile.severity() {
        ColumnProfileSeverity::Warning => {
            painter.rect_filled(badge_r, rounding, tokens.warning_bg);
            painter.rect_stroke(badge_r, rounding, Stroke::new(tokens.metrics.stroke_thin_pt, tokens.warning), StrokeKind::Inside);
            painter.text(
                badge_r.center(),
                egui::Align2::CENTER_CENTER,
                "!",
                FontId::proportional((tokens.metrics.font_ui_small_pt - 1.0).max(9.0)),
                tokens.warning,
            );
        }
        ColumnProfileSeverity::Info => {
            if profile.missing_count > 0 {
                // Calm frameless vector `∅` (empty-set) glyph — unmistakable missingness cue
                // without a camera/record-looking enclosing square box.
                let ink = if is_hc { tokens.text_primary } else { tokens.text_muted };
                let c = badge_r.center();
                let radius = (badge_h * 0.27).clamp_or_lo(3.2, 4.0);
                let stroke = Stroke::new(1.25, ink);
                painter.circle_stroke(c, radius, stroke);
                let slash = radius + 1.5;
                painter.line_segment([pos2(c.x - slash * 0.78, c.y + slash * 0.78), pos2(c.x + slash * 0.78, c.y - slash * 0.78)], stroke);
            } else {
                let ink = if is_hc { tokens.text_primary } else { tokens.excluded_cell_text };
                painter.text(
                    badge_r.center() + vec2(0.0, 1.0),
                    egui::Align2::CENTER_CENTER,
                    "*",
                    FontId::proportional(tokens.metrics.font_ui_small_pt),
                    ink,
                );
            }
        }
        ColumnProfileSeverity::Clean => return,
    }

    let (tip_title, tip_summary) = format_profile_tooltip(locale, col_title, profile);
    let a11y_label = format!("{tip_title} — {tip_summary}");
    let acc = a11y_label.clone();
    resp.widget_info(move || WidgetInfo::labeled(egui::Role::Label, true, acc.clone()));
    let _ = show_tooltip(&resp, tokens, TooltipSpec::new(&tip_title).with_summary(&tip_summary));

    if record_meta {
        let clipped = resp.interact_rect.intersect(ui.clip_rect());
        if clipped.width() > 0.5 && clipped.height() > 0.5 {
            meta.record_response(
                ui,
                &resp,
                FrameInspectEntryInput {
                    widget_id: wid,
                    role: "status",
                    label: &a11y_label,
                    command_id: None,
                    value: Some(profile_to_inspect_json(col_title, profile)),
                    enabled: true,
                    disabled_reason: None,
                    z_layer: ZLayer::Workspace,
                    ellipsized: false,
                    full_label: None,
                },
            );
        }
    }
}

/// Render a calm, Swiss-grid aligned column profile card inside the Trailing Studio Inspector
/// (`table_selection.rs` and `mv_formula.rs`).
pub(in crate::egui_shell) fn render_column_profile_card(
    ui: &mut Ui,
    tokens: &Tokens,
    col_title: &str,
    profile: &ColumnProfile,
    meta: &mut FrameInspectMeta,
    widget_id: &str,
) {
    let locale = tokens.locale;
    let m = tokens.metrics;
    let border_col = if profile.severity() == ColumnProfileSeverity::Warning { tokens.warning } else { tokens.divider };
    let a11y_label = format_profile_a11y_label(locale, col_title, profile);

    let frame_resp = egui::Frame::NONE
        .fill(tokens.surface_recessed)
        .stroke(Stroke::new(m.stroke_thin_pt, border_col))
        .corner_radius(CornerRadius::same(m.radius_sm))
        .inner_margin(egui::Margin::symmetric(8, 5))
        .show(ui, |ui| {
            ui.set_width((ui.available_width()).max(120.0));
            // Keep inner metric row spacing strictly tighter than outer card padding (`V4.10`).
            ui.spacing_mut().item_spacing.y = m.space_xxs;
            // Row 1: Column name + Role/type badge (measure badge width dynamically for all locales).
            let kind_base = column_profile_kind_label(locale, profile.kind);
            let badge_text = if profile.role_inferred { format!("{kind_base} · {}", tr(locale, "axes.auto")) } else { kind_base.to_owned() };
            let badge_tone = column_profile_badge_tone(profile.kind);
            let badge_galley =
                ui.ctx().fonts_mut(|f| f.layout_no_wrap(badge_text.clone(), FontId::proportional(m.font_ui_small_pt), tokens.text_primary));
            let badge_est_w = badge_galley.size().x + 18.0;
            ui.horizontal(|row| {
                row.spacing_mut().item_spacing.x = m.space_xs;
                let avail = row.available_width();
                let badge_reserve = badge_est_w.min(avail * 0.56);
                let title_budget = (avail - badge_reserve - m.space_xs).max(40.0);
                let (galley, elided) =
                    elided_galley(row.painter(), col_title, FontId::proportional(m.font_ui_body_pt), tokens.text_strong, title_budget, false);
                let row_h = galley.size().y.max(m.font_ui_body_pt + 2.0);
                let (t_rect, t_resp) = row.allocate_exact_size(vec2(title_budget, row_h), Sense::hover());
                if row.is_rect_visible(t_rect) {
                    row.painter().with_clip_rect(t_rect).galley(
                        pos2(t_rect.left(), t_rect.center().y - galley.size().y * 0.5),
                        galley,
                        tokens.text_strong,
                    );
                }
                if elided {
                    let full = col_title.to_owned();
                    t_resp.widget_info(move || WidgetInfo::labeled(egui::Role::Label, true, full.clone()));
                    let _ = show_tooltip(&t_resp, tokens, TooltipSpec::new(col_title));
                }
                row.with_layout(egui::Layout::right_to_left(Align::Center), |r| {
                    let _ = status_badge(r, tokens, StatusBadgeSpec::new(&badge_text, badge_tone).with_dashed_border(profile.role_inferred));
                });
            });

            ui.add_space(m.space_xxs);
            let metric_row = |ui: &mut Ui, label: &str, count: usize, value_color: egui::Color32| {
                ui.horizontal(|row| {
                    let w = row.available_width().max(80.0);
                    let val_str = count.to_string();
                    let val_font =
                        FontId::new(m.font_ui_small_pt, egui::FontFamily::Name(std::sync::Arc::from(super::fonts::ALIGNED_NUMERAL_FONT_FAMILY)));
                    let val_galley = row.ctx().fonts_mut(|f| f.layout_no_wrap(val_str, val_font, value_color));
                    let val_w = val_galley.size().x + 6.0;
                    let lbl_w = (w - val_w).max(40.0);
                    let (lbl_galley, lbl_elided) =
                        elided_galley(row.painter(), label, FontId::proportional(m.font_ui_small_pt), tokens.text_muted, lbl_w, false);
                    let row_h = lbl_galley.size().y.max(val_galley.size().y).max(m.font_ui_small_pt);
                    let (rect, resp) = row.allocate_exact_size(vec2(w, row_h), Sense::hover());
                    if row.is_rect_visible(rect) {
                        let lp = pos2(rect.left(), rect.center().y - lbl_galley.size().y * 0.5);
                        let vp = pos2((rect.right() - val_galley.size().x).max(rect.left() + lbl_w), rect.center().y - val_galley.size().y * 0.5);
                        row.painter().with_clip_rect(rect).galley(lp, lbl_galley, tokens.text_muted);
                        row.painter().with_clip_rect(rect).galley(vp, val_galley, value_color);
                    }
                    if lbl_elided {
                        let full_lbl = label.to_owned();
                        resp.widget_info(move || WidgetInfo::labeled(egui::Role::Label, true, full_lbl.clone()));
                        let _ = show_tooltip(&resp, tokens, TooltipSpec::new(label));
                    }
                });
            };

            metric_row(ui, tr(locale, "inspector.table.profile.valid_n"), profile.valid_count, tokens.text_strong);
            metric_row(
                ui,
                tr(locale, "inspector.table.profile.missing"),
                profile.missing_count,
                if profile.missing_count > 0 { tokens.text_primary } else { tokens.text_muted },
            );
            metric_row(
                ui,
                tr(locale, "inspector.table.profile.excluded"),
                profile.excluded_count,
                if profile.excluded_count > 0 { tokens.excluded_cell_text } else { tokens.text_muted },
            );
            metric_row(
                ui,
                tr(locale, "inspector.table.profile.mixed_types"),
                profile.mixed_type_count,
                if profile.mixed_type_count > 0 { tokens.warning } else { tokens.text_muted },
            );
            if profile.anomaly_count > 0 {
                metric_row(ui, tr(locale, "inspector.table.profile.anomalies"), profile.anomaly_count, tokens.warning);
            }

            if profile.mixed_type_count > 0 || profile.anomaly_count > 0 {
                ui.add_space(m.space_xxs);
                let note = if profile.mixed_type_count > 0 {
                    tr(locale, "inspector.table.profile.mixed_note")
                } else {
                    tr(locale, "inspector.table.profile.anomaly_note")
                };
                ui.add(egui::Label::new(egui::RichText::new(note).size(m.font_ui_small_pt).color(tokens.warning)).wrap());
            }
        });

    let card_resp = frame_resp.response;
    if ui.is_rect_visible(card_resp.rect) {
        let acc = a11y_label.clone();
        card_resp.widget_info(move || WidgetInfo::labeled(egui::Role::Label, true, acc.clone()));
        super::form_ctx::FormCtx::workspace(ui, tokens, meta).record_visible(
            &card_resp,
            FrameInspectEntryInput::new(widget_id, "status", &a11y_label).value(Some(profile_to_inspect_json(col_title, profile))),
        );
    }
}

#[cfg(test)]
#[allow(clippy::indexing_slicing, clippy::unwrap_used)]
mod tests {
    use super::*;
    use curvebook_doc::{Cell, ColumnDesignHint, ColumnTable, MultipleVariablesTable, TableArchetype, VariableRole};

    #[test]
    fn column_profile_cache_hits_across_repeated_frames_and_invalidates_on_revision_change() {
        let mut mv = MultipleVariablesTable::new(2, 4).unwrap();
        mv.variables[0].lock_role(VariableRole::Categorical);
        mv.variables[1].lock_role(VariableRole::Continuous);
        mv.variables[0].cells[0] = Cell::text("Na");
        mv.variables[1].cells[0] = Cell::number(10.0);
        mv.variables[1].cells[1] = Cell::text("bad");
        let mut ds = DataSheet::new(SheetId::new("mv-cache"), "Cache", TableArchetype::MultipleVariables(mv)).unwrap();

        let mut cache = ColumnProfileCache::default();
        assert_eq!(cache.recompute_count, 0);

        // First frame at mutation_seq = 1 computes once.
        let p1 = cache.profiles_for_sheet(&ds, 1);
        assert_eq!(cache.recompute_count, 1);
        assert_eq!(cache.column_scan_count, 2);
        assert_eq!(p1.data_column(1).unwrap().mixed_type_count, 1);

        // Repeated frames at the same revision hit the cache with zero scans.
        for _ in 0..10 {
            let p_hit = cache.profiles_for_sheet(&ds, 1);
            assert_eq!(p_hit, p1);
        }
        assert_eq!(cache.recompute_count, 1);
        assert_eq!(cache.column_scan_count, 2);

        // Revision bump (e.g. edit) invalidates and recomputes exactly once.
        ds.set_cell(curvebook_doc::CellCoord::new(1, 1, 0), Cell::number(12.0)).unwrap();
        let p2 = cache.profiles_for_sheet(&ds, 2);
        assert_eq!(cache.recompute_count, 2);
        assert_eq!(cache.column_scan_count, 4);
        assert_eq!(p2.data_column(1).unwrap().mixed_type_count, 0);
        assert_eq!(p2.data_column(1).unwrap().valid_count, 2);

        // Repeated frames at revision 2 do not rescan.
        let _ = cache.profiles_for_sheet(&ds, 2);
        let _ = cache.profiles_for_sheet(&ds, 2);
        assert_eq!(cache.recompute_count, 2);
        assert_eq!(cache.column_scan_count, 4);

        // Undo bumps revision to 3 -> recomputes cleanly.
        ds.set_cell(curvebook_doc::CellCoord::new(1, 1, 0), Cell::text("bad")).unwrap();
        let p3 = cache.profiles_for_sheet(&ds, 3);
        assert_eq!(cache.recompute_count, 3);
        assert_eq!(p3.data_column(1).unwrap().mixed_type_count, 1);

        // Independent second sheet in same revision computes once per sheet without clearing first.
        let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 3).unwrap();
        let ds2 = DataSheet::new(SheetId::new("col-cache"), "Col", TableArchetype::Column(col)).unwrap();
        let _ = cache.profiles_for_sheet(&ds2, 3);
        assert_eq!(cache.recompute_count, 4);
        let _ = cache.profiles_for_sheet(&ds, 3);
        let _ = cache.profiles_for_sheet(&ds2, 3);
        assert_eq!(cache.recompute_count, 4);
    }

    #[test]
    fn cb_1279_x_column_profile_returns_none_for_out_of_bounds_subcol_and_clamps_cache() {
        let mut cache = ColumnProfileCache::default();

        // Non-XY/Survival sheet has 0 X subcolumns.
        let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 3).unwrap();
        let ds_col = DataSheet::new(SheetId::new("col-x"), "Col", TableArchetype::Column(col)).unwrap();
        assert!(cache.x_column_profile(&ds_col, 1, 0).is_none(), "Column table must have no X profile");
        let snap_col = cache.ensure_visible_columns(&ds_col, 1, 3, 0..5);
        assert!(snap_col.x_columns.is_empty(), "ensure_visible_columns must clamp vis_x_count to 0");
        assert_eq!(snap_col.data_columns.len(), 1, "ensure_visible_columns must clamp vis_data_cols to column_count");

        // XY sheet with Numbers mode has 1 X subcolumn (subcol 0 valid, subcol >= 1 None).
        let mut xy = curvebook_doc::XyTable::new(curvebook_doc::SubcolumnMode::RawReplicates(1), 1, 3).unwrap();
        xy.x_cells[0][0] = Cell::number(1.0);
        let ds_xy = DataSheet::new(SheetId::new("xy-x"), "XY", TableArchetype::Xy(xy)).unwrap();
        assert!(cache.x_column_profile(&ds_xy, 1, 0).is_some(), "XY Numbers mode subcol 0 must exist");
        assert!(cache.x_column_profile(&ds_xy, 1, 1).is_none(), "XY Numbers mode subcol 1 must return None");
        let snap_xy = cache.ensure_visible_columns(&ds_xy, 1, 4, 0..4);
        assert_eq!(snap_xy.x_columns.len(), 1);
    }
}
