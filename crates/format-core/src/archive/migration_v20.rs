//! Schema `v19 -> v20` migration canonicalizing six duplicate/legacy fields:
//! 1. `AreaUnderCurveSpec::independent_time_points` -> `replicate_mode`.
//! 2. `MultivariateSpec::CorrelationMatrix::spearman_rank` -> `method`.
//! 3. `OneWayMethod::{RepeatedMeasures, LognormalRepeatedMeasures} { geisser_greenhouse }` -> unit variants + `OneWayAnovaSpec::sphericity_correction`.
//! 4. `SurvivalAnalysisSpec::{KaplanMeier, CoxProportionalHazards}::{event_code, censored_code}` -> `status_codes`.
//! 5. `GroupedTable::replicate_stacking` -> stripped.
//! 6. `NonlinearFitSpec::comparison` -> `(comparison_question, comparison_method)`.

use crate::error::FormatError;

/// Return `true` when raw JSON bytes of a `v14..=v19` document may contain any of the legacy
/// fields that require content rewriting in [`migrate_v19_to_v20`].
pub(super) fn may_need_v19_to_v20_content_migration(doc_bytes: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(doc_bytes) else {
        return true;
    };
    text.contains("\"independent_time_points\"")
        || text.contains("\"spearman_rank\"")
        || text.contains("\"geisser_greenhouse\"")
        || text.contains("\"event_code\"")
        || text.contains("\"censored_code\"")
        || text.contains("\"comparison\"")
}

pub(super) fn migrate_v19_to_v20(value: &mut serde_json::Value) -> Result<(), FormatError> {
    if let Some(obj) = value.as_object_mut() {
        obj.insert(String::from("schema_version"), serde_json::Value::from(20_u32));
        super::migration::backfill_top_level_fields(obj);
        if let Some(data_sheets) = obj.get_mut("data_sheets").and_then(serde_json::Value::as_array_mut) {
            for ds in data_sheets {
                strip_grouped_replicate_stacking(ds);
            }
        }
        if let Some(result_sheets) = obj.get_mut("result_sheets").and_then(serde_json::Value::as_array_mut) {
            for res in result_sheets {
                if let Some(ds) = res.get_mut("analyzable_data") {
                    strip_grouped_replicate_stacking(ds);
                }
                if let Some(kind) = res.get_mut("analysis").and_then(|a| a.get_mut("kind")).and_then(serde_json::Value::as_object_mut) {
                    migrate_auc_v19(kind);
                    migrate_correlation_v19(kind);
                    migrate_one_way_anova_v19(kind);
                    migrate_survival_v19(kind);
                    migrate_nonlinear_v19(kind);
                }
            }
        }
    }
    Ok(())
}

fn strip_grouped_replicate_stacking(ds: &mut serde_json::Value) {
    if let Some(grouped) = ds.get_mut("archetype").and_then(|a| a.get_mut("Grouped")).and_then(serde_json::Value::as_object_mut) {
        grouped.remove("replicate_stacking");
    }
}

fn migrate_auc_v19(kind: &mut serde_json::Map<String, serde_json::Value>) {
    let Some(auc) = kind.get_mut("AreaUnderCurve").and_then(serde_json::Value::as_object_mut) else {
        return;
    };
    let was_indep = auc.remove("independent_time_points").and_then(|v| v.as_bool()) == Some(true);
    if auc.get("replicate_mode").is_none_or(serde_json::Value::is_null) {
        let mode = if was_indep { "IndependentCohortsBailer" } else { "RowMeanOnly" };
        auc.insert(String::from("replicate_mode"), serde_json::Value::String(String::from(mode)));
    }
}

fn migrate_correlation_v19(kind: &mut serde_json::Map<String, serde_json::Value>) {
    let Some(corr) = kind.get_mut("Multivariate").and_then(|m| m.get_mut("CorrelationMatrix")).and_then(serde_json::Value::as_object_mut) else {
        return;
    };
    let was_spearman = corr.remove("spearman_rank").and_then(|v| v.as_bool()) == Some(true);
    if corr.get("method").is_none_or(serde_json::Value::is_null) {
        let method = if was_spearman { "Spearman" } else { "Pearson" };
        corr.insert(String::from("method"), serde_json::Value::String(String::from(method)));
    }
}

fn migrate_one_way_anova_v19(kind: &mut serde_json::Map<String, serde_json::Value>) {
    let Some(anova) = kind.get_mut("OneWayAnova").and_then(serde_json::Value::as_object_mut) else {
        return;
    };
    let rewritten = anova.get("method").and_then(serde_json::Value::as_object).and_then(|m_obj| {
        for variant in ["RepeatedMeasures", "LognormalRepeatedMeasures"] {
            if let Some(inner) = m_obj.get(variant) {
                let gg = inner.get("geisser_greenhouse").and_then(serde_json::Value::as_bool) == Some(true);
                return Some((variant, gg));
            }
        }
        None
    });
    if let Some((variant, gg)) = rewritten {
        anova.insert(String::from("method"), serde_json::Value::String(String::from(variant)));
        if gg && anova.get("sphericity_correction").is_none_or(serde_json::Value::is_null) {
            anova.insert(String::from("sphericity_correction"), serde_json::Value::String(String::from("GreenhouseGeisser")));
        }
    }
    if anova.get("sphericity_correction").is_some_and(serde_json::Value::is_null) {
        anova.remove("sphericity_correction");
    }
}

fn migrate_survival_v19(kind: &mut serde_json::Map<String, serde_json::Value>) {
    let Some(surv) = kind.get_mut("Survival").and_then(serde_json::Value::as_object_mut) else {
        return;
    };
    for variant in ["KaplanMeier", "CoxProportionalHazards"] {
        let Some(body) = surv.get_mut(variant).and_then(serde_json::Value::as_object_mut) else {
            continue;
        };
        let event_num = body.remove("event_code").and_then(|v| v.as_f64()).filter(|v| v.is_finite());
        let censored_num = body.remove("censored_code").and_then(|v| v.as_f64()).filter(|v| v.is_finite());
        if event_num.is_none() && censored_num.is_none() {
            continue;
        }
        if body.get("status_codes").is_none_or(serde_json::Value::is_null) {
            body.insert(String::from("status_codes"), serde_json::Value::Object(serde_json::Map::new()));
        }
        if let Some(sc_obj) = body.get_mut("status_codes").and_then(serde_json::Value::as_object_mut) {
            if let Some(ev) = event_num
                && sc_obj.get("event").is_none_or(serde_json::Value::is_null)
            {
                sc_obj.insert(String::from("event"), serde_json::json!({ "number": ev }));
            }
            if let Some(cen) = censored_num
                && sc_obj.get("censored").is_none_or(serde_json::Value::is_null)
            {
                sc_obj.insert(String::from("censored"), serde_json::json!({ "number": cen }));
            }
        }
    }
}

fn migrate_nonlinear_v19(kind: &mut serde_json::Map<String, serde_json::Value>) {
    let Some(fit) = kind.get_mut("NonlinearRegression").and_then(serde_json::Value::as_object_mut) else {
        return;
    };
    let Some(cmp) = fit.remove("comparison") else {
        return;
    };
    let Some(cmp_obj) = cmp.as_object() else {
        return;
    };
    for method in ["ExtraSumOfSquaresF", "Aicc", "LikelihoodRatioTest"] {
        if let Some(alt_id) = cmp_obj.get(method).and_then(|v| v.get("alternative_equation_id")).and_then(serde_json::Value::as_str) {
            if fit.get("comparison_question").is_none_or(serde_json::Value::is_null) {
                fit.insert(String::from("comparison_question"), serde_json::json!({ "AlternativeEquation": { "alternative_equation_id": alt_id } }));
            }
            if fit.get("comparison_method").is_none_or(serde_json::Value::is_null) {
                fit.insert(String::from("comparison_method"), serde_json::Value::String(String::from(method)));
            }
            break;
        }
    }
}
