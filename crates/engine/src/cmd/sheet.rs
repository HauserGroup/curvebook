//! Sheet creation, renaming, deletion, duplication, pipeline cloning, freezing, reordering, and selection commands.

mod apply_pipeline;
mod clone_family;
mod create_delete;
mod create_validate;
mod floating_notes;
mod order_extract;
#[cfg(test)]
mod tests;

pub use apply_pipeline::ApplyPipelineParams;
pub(crate) use apply_pipeline::exec_sheet_apply_pipeline;
pub use clone_family::{ClonePipelineParams, DuplicateFamilyParams, DuplicateSheetParams};
pub(crate) use clone_family::{exec_sheet_clone_pipeline, exec_sheet_duplicate, exec_sheet_duplicate_family};
pub use create_delete::{
    CreateDataParams, DeleteSheetParams, RenameSheetParams, SheetDeletePlan, VariableInitInput, preview_sheet_delete_dependents,
    preview_sheet_delete_plan,
};
pub(crate) use create_delete::{exec_sheet_create_data, exec_sheet_delete, exec_sheet_rename};
pub use floating_notes::{AddFloatingNoteParams, DeleteFloatingNoteParams, RectPtInput, UpdateFloatingNoteParams};
pub(crate) use floating_notes::{exec_sheet_add_floating_note, exec_sheet_delete_floating_note, exec_sheet_update_floating_note};
pub use order_extract::{ClearOriginParams, ExtractResultTabParams, ReorderSheetParams, SelectSheetParams, SetSheetColorTagParams, SheetIdParams};
pub(crate) use order_extract::{
    exec_sheet_clear_origin, exec_sheet_extract_result_tab, exec_sheet_freeze, exec_sheet_reorder, exec_sheet_select, exec_sheet_set_color_tag,
    exec_sheet_unfreeze,
};

use crate::cmd::CommandSpec;

/// Registered command specifications for the `sheet` group.
#[must_use]
pub fn specs() -> &'static [CommandSpec] {
    crate::cmd::command::SHEET_SPECS
}
