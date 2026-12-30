//! Five-stage `Import & Paste Special` wizard steps, preview table, and atomic commit pipeline.

mod commit;
mod preview;
mod source;
mod steps;
#[cfg(test)]
mod tests;

use egui::Ui;

use crate::egui_shell::form_ctx::FormCtx;
use crate::egui_shell::widgets;

use super::{ImportModalCtx, ImportWizardStep};

pub(super) use commit::commit_wizard_import;
pub(super) use preview::clear_wizard_preview_cache;
#[cfg(any(test, feature = "test-support"))]
pub(super) use preview::wizard_preview_cache_builds;
pub(super) use steps::{parse_missing_sentinels, sync_column_split_from_drafts, wizard_block_reshape_to_import_reshape_mode};

pub(super) fn render_five_stage_wizard_body(ui: &mut Ui, cx: &mut ImportModalCtx<'_, '_>, avail_w: f32, body_h: f32) {
    // Persistent 5-stage horizontal stepper bar (uses scoped FormCtx across nested layout).
    {
        let mut fc = FormCtx::modal(ui, cx.tokens, cx.meta);
        fc.horizontal_wrapped(|bar_fc| {
            for step in ImportWizardStep::ALL {
                let active = cx.state.wizard.active_step == step;
                let step_lbl = step.label(bar_fc.tokens.locale);
                let resp = bar_fc.choice_pill(step.tab_id(), "tab", step_lbl, active, true);
                if resp.clicked() {
                    cx.state.wizard.active_step = step;
                    cx.wiz.to_mut().stage = step.sync_backend_stage();
                    cx.wiz_dirty = true;
                }
            }
        });
    }
    widgets::divider(ui);

    let scroll_h = (body_h - 34.0).max(100.0);
    egui::ScrollArea::vertical().id_salt("import_wizard_body_scroll").max_height(scroll_h).auto_shrink([false, false]).show(ui, |body| {
        match cx.state.wizard.active_step {
            ImportWizardStep::Source => source::render_step_source(body, cx, avail_w),
            ImportWizardStep::Preview => steps::render_step_preview(body, cx),
            ImportWizardStep::FilterAndUnstack => steps::render_step_filter_unstack(body, cx),
            ImportWizardStep::PlacementAndReshape => steps::render_step_placement(body, cx),
            ImportWizardStep::Metadata => steps::render_step_metadata(body, cx),
        }
    });
}
