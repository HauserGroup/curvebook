//! Streaming deserializer seed for current-schema [`ResultSheet`] objects.

use curvebook_doc::{
    AnalysisSpec, ChecklistItem, ComparisonCell, DataSheet, FittedCurveOverlay, FloatingNote, MAX_ROWS, ObservationAccounting,
    PairwiseComparisonRecord, ResultBootstrapDistribution, ResultCellDetail, ResultProvenance, ResultScalarEntry, ResultSheet, ResultStatus,
    ResultTab, SheetId, SheetOrigin, SourceCellId,
};

use super::{BoundedTypedSeed, MAX_PROJECT_STREAMED_SEQ_ELEMS, OptionLegacyDataSheetSeed, StreamedDocContext, result_tabs_seq_seed};

pub(super) struct CurrentResultSheetSeed<'a>(pub(super) &'a mut StreamedDocContext);

impl<'de> serde::de::DeserializeSeed<'de> for CurrentResultSheetSeed<'_> {
    type Value = ResultSheet;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct ResultSheetVisitor<'a>(&'a mut StreamedDocContext);

        impl<'de> serde::de::Visitor<'de> for ResultSheetVisitor<'_> {
            type Value = ResultSheet;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a ResultSheet JSON object")
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut id: Option<SheetId> = None;
                let mut analysis: Option<AnalysisSpec> = None;
                let mut status: Option<ResultStatus> = None;
                let mut frozen: Option<bool> = None;
                let mut provenance: Option<ResultProvenance> = None;
                let mut analyzable_data: Option<Option<DataSheet>> = None;
                let mut tabs: Option<Vec<ResultTab>> = None;
                let mut scalars: Option<Vec<ResultScalarEntry>> = None;
                let mut pairwise_comparisons: Option<Vec<PairwiseComparisonRecord>> = None;
                let mut comparison_cells: Option<Vec<ComparisonCell>> = None;
                let mut fitted_curves: Option<Vec<FittedCurveOverlay>> = None;
                let mut eliminated_outliers: Option<Vec<SourceCellId>> = None;
                let mut fit_precision_classes: Option<Vec<curvebook_doc::DatasetFitPrecision>> = None;
                let mut fitted_curve_support: Option<Vec<curvebook_doc::FittedCurveSupport>> = None;
                let mut checklist: Option<Vec<ChecklistItem>> = None;
                let mut cell_details: Option<Vec<ResultCellDetail>> = None;
                let mut observation_accounting: Option<Option<ObservationAccounting>> = None;
                let mut p_value_method: Option<Option<curvebook_doc::RuntimePValueMethod>> = None;
                let mut producer_revision: Option<Option<curvebook_doc::ProducerRevision>> = None;
                let mut legacy_advisory_origin: Option<Option<curvebook_doc::LegacyAdvisoryOrigin>> = None;
                let mut residual_definition: Option<Option<curvebook_doc::ResidualDefinition>> = None;
                let mut bootstrap_distributions: Option<Vec<ResultBootstrapDistribution>> = None;
                let mut floating_notes: Option<Vec<FloatingNote>> = None;
                let mut color_tag: Option<Option<curvebook_palette::Rgba8>> = None;
                let mut origin: Option<Option<SheetOrigin>> = None;

                let max_heavy_total = MAX_PROJECT_STREAMED_SEQ_ELEMS;
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "id" => id = Some(map.next_value()?),
                        "analysis" => {
                            analysis = Some(map.next_value_seed(BoundedTypedSeed::<AnalysisSpec>::new(self.0, 100_000, 500_000))?);
                        }
                        "status" => status = Some(map.next_value()?),
                        "frozen" => frozen = Some(map.next_value()?),
                        "provenance" => provenance = Some(map.next_value()?),
                        "analyzable_data" => analyzable_data = Some(map.next_value_seed(OptionLegacyDataSheetSeed(self.0))?),
                        "tabs" => {
                            tabs = Some(map.next_value_seed(result_tabs_seq_seed(self.0, MAX_ROWS))?);
                        }
                        "scalars" => {
                            scalars = Some(map.next_value_seed(BoundedTypedSeed::<Vec<ResultScalarEntry>>::new(self.0, 200_000, 500_000))?);
                        }
                        "pairwise_comparisons" => {
                            pairwise_comparisons =
                                Some(map.next_value_seed(BoundedTypedSeed::<Vec<PairwiseComparisonRecord>>::new(self.0, 500_000, 1_000_000))?);
                        }
                        "comparison_cells" => {
                            comparison_cells = Some(map.next_value_seed(BoundedTypedSeed::<Vec<ComparisonCell>>::new(self.0, 500_000, 1_000_000))?);
                        }
                        "fitted_curves" => {
                            fitted_curves =
                                Some(map.next_value_seed(BoundedTypedSeed::<Vec<FittedCurveOverlay>>::new(self.0, MAX_ROWS, max_heavy_total))?);
                        }
                        "eliminated_outliers" => {
                            eliminated_outliers =
                                Some(map.next_value_seed(BoundedTypedSeed::<Vec<SourceCellId>>::new(self.0, MAX_ROWS, max_heavy_total))?);
                        }
                        "fit_precision_classes" => {
                            fit_precision_classes =
                                Some(map.next_value_seed(BoundedTypedSeed::<Vec<curvebook_doc::DatasetFitPrecision>>::new(self.0, 10_000, 100_000))?);
                        }
                        "fitted_curve_support" => {
                            fitted_curve_support =
                                Some(map.next_value_seed(BoundedTypedSeed::<Vec<curvebook_doc::FittedCurveSupport>>::new(self.0, 10_000, 100_000))?);
                        }
                        "checklist" => {
                            checklist = Some(map.next_value_seed(BoundedTypedSeed::<Vec<ChecklistItem>>::new(self.0, 100_000, 200_000))?);
                        }
                        "cell_details" => {
                            cell_details =
                                Some(map.next_value_seed(BoundedTypedSeed::<Vec<ResultCellDetail>>::new(self.0, MAX_ROWS, max_heavy_total))?);
                        }
                        "observation_accounting" => {
                            observation_accounting =
                                Some(map.next_value_seed(BoundedTypedSeed::<Option<ObservationAccounting>>::new(self.0, 100_000, 200_000))?);
                        }
                        "p_value_method" => {
                            p_value_method = Some(
                                map.next_value_seed(BoundedTypedSeed::<Option<curvebook_doc::RuntimePValueMethod>>::new(self.0, 10_000, 50_000))?,
                            );
                        }
                        "producer_revision" => {
                            producer_revision =
                                Some(map.next_value_seed(BoundedTypedSeed::<Option<curvebook_doc::ProducerRevision>>::new(self.0, 1_000, 10_000))?);
                        }
                        "legacy_advisory_origin" => {
                            legacy_advisory_origin = Some(
                                map.next_value_seed(BoundedTypedSeed::<Option<curvebook_doc::LegacyAdvisoryOrigin>>::new(self.0, 1_000, 10_000))?,
                            );
                        }
                        "residual_definition" => {
                            residual_definition = Some(
                                map.next_value_seed(BoundedTypedSeed::<Option<curvebook_doc::ResidualDefinition>>::new(self.0, 10_000, 50_000))?,
                            );
                        }
                        "bootstrap_distributions" => {
                            bootstrap_distributions = Some(map.next_value_seed(BoundedTypedSeed::<Vec<ResultBootstrapDistribution>>::new(
                                self.0,
                                MAX_ROWS,
                                max_heavy_total,
                            ))?);
                        }
                        "floating_notes" => {
                            floating_notes = Some(map.next_value_seed(BoundedTypedSeed::<Vec<FloatingNote>>::new(self.0, 10_000, 100_000))?);
                        }
                        "color_tag" => color_tag = Some(map.next_value()?),
                        "origin" => origin = Some(map.next_value()?),
                        _ => {
                            let _ = map.next_value_seed(BoundedTypedSeed::<serde::de::IgnoredAny>::new(self.0, MAX_ROWS, max_heavy_total))?;
                        }
                    }
                }

                let mut sheet = ResultSheet {
                    id: id.ok_or_else(|| serde::de::Error::missing_field("id"))?,
                    analysis: analysis.ok_or_else(|| serde::de::Error::missing_field("analysis"))?,
                    status: status.ok_or_else(|| serde::de::Error::missing_field("status"))?,
                    frozen: frozen.unwrap_or(false),
                    provenance: provenance.unwrap_or_default(),
                    analyzable_data: analyzable_data.unwrap_or(None),
                    tabs: tabs.ok_or_else(|| serde::de::Error::missing_field("tabs"))?.into(),
                    scalars: scalars.ok_or_else(|| serde::de::Error::missing_field("scalars"))?,
                    pairwise_comparisons: pairwise_comparisons.ok_or_else(|| serde::de::Error::missing_field("pairwise_comparisons"))?,
                    comparison_cells: comparison_cells.unwrap_or_default(),
                    fitted_curves: fitted_curves.ok_or_else(|| serde::de::Error::missing_field("fitted_curves"))?.into(),
                    eliminated_outliers: eliminated_outliers.unwrap_or_default(),
                    fit_precision_classes: fit_precision_classes.unwrap_or_default(),
                    fitted_curve_support: fitted_curve_support.unwrap_or_default(),
                    checklist: checklist.ok_or_else(|| serde::de::Error::missing_field("checklist"))?,
                    cell_details: cell_details.unwrap_or_default(),
                    observation_accounting: observation_accounting.unwrap_or(None),
                    p_value_method: p_value_method.unwrap_or(None),
                    producer_revision: producer_revision.unwrap_or(None),
                    legacy_advisory_origin: legacy_advisory_origin.unwrap_or(None),
                    residual_definition: residual_definition.unwrap_or(None),
                    bootstrap_distributions: bootstrap_distributions.unwrap_or_default().into(),
                    floating_notes: floating_notes.ok_or_else(|| serde::de::Error::missing_field("floating_notes"))?,
                    color_tag: color_tag.unwrap_or(None),
                    origin: origin.unwrap_or(None),
                };
                sheet.validate_with_mode(self.0.validation_mode, &mut self.0.warnings).map_err(serde::de::Error::custom)?;
                sheet.sort_cell_details();
                Ok(sheet)
            }
        }

        deserializer.deserialize_map(ResultSheetVisitor(self.0))
    }
}
