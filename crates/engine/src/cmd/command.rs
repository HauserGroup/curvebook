//! Typed [`EngineCommand`] enum, canonical command dispatch, and single-point typed
//! [`ExternalPathPolicy`] enforcement (`R16.22` Stage 1).

use curvebook_doc::{ErrorCode, ProjectDocument};
use serde_json::Value;

use super::command_access::CommandPathAccess;
use super::params::parse_params;
use super::{CommandGroup, CommandSpec, Ctx, Effects, analysis, edit, export, graph, helpers, info, layout, project, registry, sheet, table};
use crate::{CommandOutcome, EngineError, ExternalPathPolicy};

const MUTATE_IDEMPOTENT: Effects = Effects::MUTATES_DOCUMENT.with(Effects::IDEMPOTENT);
const EXPORT_EFFECTS: Effects = Effects::WRITES_FILESYSTEM.with(Effects::IDEMPOTENT);
const READ_ONLY_IDEMPOTENT: Effects = Effects::NONE.with(Effects::IDEMPOTENT);

macro_rules! invoke_define_engine_commands {
    ($($groups:tt)*) => {
        with_analysis_graph_engine_commands!(define_engine_commands!($($groups)*));
    };
}

with_core_engine_commands!(invoke_define_engine_commands!());

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn engine_command_bijects_with_registry() {
        let reg_ids: BTreeSet<&str> = registry().specs().map(|s| s.id).collect();
        let enum_ids: BTreeSet<&str> = EngineCommand::ALL_COMMAND_IDS.iter().copied().collect();
        assert_eq!(EngineCommand::ALL_COMMAND_IDS.len(), enum_ids.len(), "duplicate ID in EngineCommand::ALL_COMMAND_IDS");
        assert_eq!(enum_ids, reg_ids, "EngineCommand variants must match cmd::registry() 1:1");
    }
}
