use std::sync::atomic::AtomicBool;

use curvebook_doc::{FileConstantKind, HookSource, ProjectDocument, ResultStatus, SheetId};
use serde_json::json;

use crate::{CommandOutcome, EngineError, Session, dag};

impl Session {
    pub(crate) fn recalculate_file_constant_hooks_if_needed(
        &mut self,
        before: &ProjectDocument,
        res: &mut CommandOutcome,
        cancelled: &AtomicBool,
    ) -> Result<(), EngineError> {
        let data_count_changed = self.doc.data_sheets.len() != before.data_sheets.len();
        let graph_count_changed = self.doc.graph_sheets.len() != before.graph_sheets.len();
        if !data_count_changed && !graph_count_changed {
            return Ok(());
        }
        let mut file_const_seeds: Vec<SheetId> = Vec::new();
        for rs in &mut self.doc.result_sheets {
            let hooks_changed_count = rs.analysis.kind.hooked_sources().iter().any(|h| {
                matches!(h, HookSource::FileConstant(FileConstantKind::DataSheetCount) if data_count_changed)
                    || matches!(h, HookSource::FileConstant(FileConstantKind::GraphSheetCount) if graph_count_changed)
            });
            if !hooks_changed_count {
                continue;
            }
            if rs.frozen {
                if rs.status == ResultStatus::UpToDate {
                    rs.status = ResultStatus::FrozenStale;
                    self.recalc_fingerprints.remove(&rs.id);
                }
            } else {
                file_const_seeds.push(rs.id.clone());
            }
        }
        if file_const_seeds.is_empty() {
            return Ok(());
        }
        let (fc_report, _) = dag::recalculate_dirty_with_links_report_cached(
            &mut self.doc,
            &file_const_seeds,
            None,
            Some(cancelled),
            true,
            &mut self.recalc_fingerprints,
        )?;
        let failed = dag::collect_failed_result_sheets_for_ids(&self.doc, &fc_report.failed_result_sheets);
        if !failed.is_empty() {
            let ids: Vec<&str> = failed.iter().map(|f| f.sheet_id.as_str()).collect();
            res.warnings.push(format!("dependent analysis failed after sheet count change: {}", ids.join(", ")));
            if let Some(arr) = res
                .payload
                .as_object_mut()
                .and_then(|obj| obj.entry(String::from("failed_result_sheets")).or_insert_with(|| json!([])).as_array_mut())
            {
                for fjson in failed.iter().map(dag::FailedResultSheet::to_json) {
                    if !arr.iter().any(|e| e.get("sheet_id") == fjson.get("sheet_id")) {
                        arr.push(fjson);
                    }
                }
            }
        }
        Ok(())
    }
}
