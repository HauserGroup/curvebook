use curvebook_doc::{Cell, CellValue, SequenceProgression, SubcolumnMode, TableKind, XColumnMode, validate_subcolumns};
use curvebook_format_core::error::{FormatError, ImportWarning, ImportWarningKind};
use curvebook_format_core::xml::XmlElement;

use crate::richtext::{pzfx_element_to_markup, pzfx_element_to_plain_text};

use super::cell_parse::{
    LoneCommaReading, NumericParseScope, ParsedScalar, PzfxTokenClass, SeparatorGuess, classify_pzfx_numeric_token, extract_raw_subcolumn_strings,
    parse_pzfx_scalar_f64,
};
use super::sheet_id::clamp_title;
use super::{ParsedXColumn, ParsedYColumn};

pub(super) fn parse_subcolumns_attr(
    el: &XmlElement,
    table_id: &str,
    col_label: &str,
    warnings: &mut Vec<ImportWarning>,
) -> Result<Option<usize>, FormatError> {
    let Some(raw) = el.attr("Subcolumns").map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let Ok(count) = raw.parse::<usize>() else {
        warnings.push(ImportWarning::new(
            ImportWarningKind::CoercedValue,
            table_id,
            format!("invalid Subcolumns=\"{raw}\" on `{col_label}` in table `{table_id}`; ignoring attribute"),
        ));
        return Ok(None);
    };
    if count == 0 {
        warnings.push(ImportWarning::new(
            ImportWarningKind::CoercedValue,
            table_id,
            format!("Subcolumns=\"0\" on `{col_label}` in table `{table_id}` is invalid; ignoring attribute"),
        ));
        return Ok(None);
    }
    validate_subcolumns(count)?;
    Ok(Some(count))
}

pub(super) fn widen_y_subcolumn_mode(kind: TableKind, resolved: SubcolumnMode, parsed_y: &[ParsedYColumn]) -> Result<SubcolumnMode, FormatError> {
    let max_requested = parsed_y.iter().map(|col| col.subcolumns.len().max(col.declared_subcolumns.unwrap_or(0))).max().unwrap_or(0);
    if matches!(kind, TableKind::Xy | TableKind::Grouped) && !resolved.is_pre_summarized() {
        let widened = resolved.subcolumn_count().max(max_requested).max(usize::from(kind == TableKind::Grouped));
        if widened > 1 || matches!(resolved, SubcolumnMode::RawReplicates(_)) {
            validate_subcolumns(widened)?;
            return Ok(SubcolumnMode::RawReplicates(widened));
        }
    }
    Ok(resolved)
}

pub(super) fn warn_discarded_subcolumns(
    warnings: &mut Vec<ImportWarning>,
    table: (&str, &str),
    col_label: &str,
    actual_subs: usize,
    declared_subs: Option<usize>,
    allowed_subs: usize,
    mode_desc: &str,
) {
    let (table_id, table_title) = table;
    let requested = actual_subs.max(declared_subs.unwrap_or(0));
    if requested <= allowed_subs {
        return;
    }
    let discarded = actual_subs.saturating_sub(allowed_subs);
    let declared_note = declared_subs.map_or_else(String::new, |k| format!(", Subcolumns=\"{k}\""));
    let action = if discarded > 0 {
        format!("discarded {discarded} subcolumn(s) (kept {allowed_subs} of {actual_subs})")
    } else {
        let excess = requested.saturating_sub(allowed_subs);
        format!("ignored {excess} declared subcolumn slot(s) beyond capacity ({allowed_subs})")
    };
    warnings.push(ImportWarning::new(
        ImportWarningKind::CoercedValue,
        table_id,
        format!(
            "table `{table_id}` (`{table_title}`) column `{col_label}` has {actual_subs} subcolumn(s){declared_note} exceeding {mode_desc} capacity ({allowed_subs}); {action}"
        ),
    ));
}

pub(super) fn warn_discarded_x_subcolumns(
    warnings: &mut Vec<ImportWarning>,
    table: (&str, &str),
    kind: TableKind,
    parsed_x: &ParsedXColumn<'_>,
    has_row_titles: bool,
) {
    let x_mode = &parsed_x.mode;
    let x_title = parsed_x.title.as_str();
    let x_cols = &parsed_x.cols;
    let x_declared_subs = parsed_x.declared_subs;
    let col_label = format!("XColumn ({x_title})");
    match kind {
        TableKind::Xy => {
            if matches!(x_mode, XColumnMode::GeneratedSequence { .. })
                && x_cols.len() <= 1
                && x_declared_subs.unwrap_or(0) <= 1
                && x_cols.iter().all(|s| s.iter().all(|c| c.is_empty() && !c.excluded))
            {
                return;
            }
            if matches!(x_mode, XColumnMode::DateOrElapsedTime { .. })
                && parsed_x.is_start_end_date
                && x_cols.len() <= 2
                && x_declared_subs.unwrap_or(0) <= 2
                && (parsed_x.has_end_dates || x_cols.get(1).is_none_or(|end| end.iter().all(|c| c.is_empty() && !c.excluded)))
            {
                return;
            }
            warn_discarded_subcolumns(
                warnings,
                table,
                &col_label,
                x_cols.len(),
                x_declared_subs,
                x_mode.subcolumn_count(),
                &format!("XY X-column mode {x_mode:?}"),
            );
        }
        TableKind::Survival => {
            warn_discarded_subcolumns(warnings, table, &col_label, x_cols.len(), x_declared_subs, 1, "Survival time column");
        }
        TableKind::PartsOfWhole => {
            if !has_row_titles {
                warn_discarded_subcolumns(warnings, table, &col_label, x_cols.len(), x_declared_subs, 1, "PartsOfWhole slice-label column");
            } else if x_cols.iter().any(|s| !s.is_empty()) || x_declared_subs.is_some() {
                warn_discarded_subcolumns(warnings, table, &col_label, x_cols.len(), x_declared_subs, 0, "PartsOfWhole table with RowTitlesColumn");
            }
        }
        TableKind::Column | TableKind::Grouped | TableKind::Contingency | TableKind::MultipleVariables | TableKind::Nested => {
            if x_cols.iter().any(|s| !s.is_empty()) || x_declared_subs.is_some() {
                warn_discarded_subcolumns(warnings, table, &col_label, x_cols.len(), x_declared_subs, 0, &format!("{kind:?} table (no X column)"));
            }
        }
    }
}

pub(super) struct XModeResolution {
    pub(super) mode: XColumnMode,
    pub(super) is_plus_minus: bool,
    pub(super) is_text_x: bool,
    pub(super) is_no_n: bool,
    pub(super) is_start_end_date: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SummaryFormatInfo {
    /// Native v9 2-subcolumn no-N summary format (`SD` -> `MeanSd`, `SE`/`SEM` -> `MeanSem`),
    /// upgrading to `three_sub_mode` only when a file contradicts the format with 3 subcolumns.
    NativeTwoSubcolumn { two_sub_mode: SubcolumnMode, three_sub_mode: SubcolumnMode },
    /// No-N 2-subcolumn `%CV` format (no `MeanCv` mode per §3.5; stored in 3-subcolumn `MeanCvN`
    /// with empty N + `MissingMetadata` warning).
    PaddedNoNCv,
    /// Symmetric 2-subcolumn `PlusMinus` error format, expanded into `MeanLowHigh`.
    PlusMinus,
    /// Standard 3-subcolumn summary format (`SDN`, `SEN`/`SEMN`, `CVN`, `low-high`, `upper-lower-limits`, `median-iqr`).
    ThreeSubcolumn(SubcolumnMode),
}

impl SummaryFormatInfo {
    const fn expected_subcolumns(self) -> usize {
        match self {
            Self::NativeTwoSubcolumn { .. } | Self::PaddedNoNCv | Self::PlusMinus => 2,
            Self::ThreeSubcolumn(_) => 3,
        }
    }
}

fn classify_summary_format(fmt_lower: &str) -> Option<SummaryFormatInfo> {
    match fmt_lower {
        "sd" => Some(SummaryFormatInfo::NativeTwoSubcolumn { two_sub_mode: SubcolumnMode::MeanSd, three_sub_mode: SubcolumnMode::MeanSdN }),
        "se" | "sem" => Some(SummaryFormatInfo::NativeTwoSubcolumn { two_sub_mode: SubcolumnMode::MeanSem, three_sub_mode: SubcolumnMode::MeanSemN }),
        "cv" => Some(SummaryFormatInfo::PaddedNoNCv),
        "plus-minus" | "plusminus" | "meanplusminus" => Some(SummaryFormatInfo::PlusMinus),
        "sdn" | "meansdn" => Some(SummaryFormatInfo::ThreeSubcolumn(SubcolumnMode::MeanSdN)),
        "sen" | "semn" | "meansemn" => Some(SummaryFormatInfo::ThreeSubcolumn(SubcolumnMode::MeanSemN)),
        "cvn" | "meancvn" => Some(SummaryFormatInfo::ThreeSubcolumn(SubcolumnMode::MeanCvN)),
        "low-high" | "lowhigh" | "meanlowhigh" => Some(SummaryFormatInfo::ThreeSubcolumn(SubcolumnMode::MeanLowHigh)),
        "upper-lower" | "upper-lower-limits" | "upperlowerlimits" | "upperlower" | "limits" => {
            Some(SummaryFormatInfo::ThreeSubcolumn(SubcolumnMode::UpperLowerLimits))
        }
        "median-iqr" | "medianiqr" | "iqr" => Some(SummaryFormatInfo::ThreeSubcolumn(SubcolumnMode::MedianIqr)),
        _ => None,
    }
}

pub(super) struct PzfxXModeCtx<'a> {
    pub(super) kind: TableKind,
    pub(super) table_el: &'a XmlElement,
    pub(super) x_el: Option<&'a XmlElement>,
    pub(super) explicit_x_title: Option<&'a str>,
    pub(super) x_cols: &'a [Vec<Cell>],
    pub(super) x_declared_subs: Option<usize>,
    pub(super) scope: NumericParseScope,
    pub(super) table_id: &'a str,
}

pub(super) fn resolve_x_mode(ctx: &PzfxXModeCtx<'_>, warnings: &mut Vec<ImportWarning>) -> Result<XModeResolution, FormatError> {
    let PzfxXModeCtx { kind, table_el, x_el, explicit_x_title, x_cols, x_declared_subs, scope, table_id } = *ctx;
    let x_fmt = table_el.attr("XFormat").unwrap_or("").trim();
    if x_fmt.eq_ignore_ascii_case("text") || x_fmt.eq_ignore_ascii_case("labels") || x_fmt.eq_ignore_ascii_case("categories") {
        warnings.push(ImportWarning::new(
            ImportWarningKind::CoercedValue,
            table_id,
            format!(
                "table `{table_id}` uses categorical XFormat=\"{x_fmt}\"; CurveBook XY tables store numeric X values, so text X cells and row labels were preserved as-is"
            ),
        ));
        return Ok(XModeResolution {
            mode: XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single },
            is_plus_minus: false,
            is_text_x: true,
            is_no_n: false,
            is_start_end_date: false,
        });
    }
    let is_start_end_date = x_fmt.eq_ignore_ascii_case("startenddate") || x_fmt.eq_ignore_ascii_case("start-end-date");
    if is_start_end_date
        || x_fmt.eq_ignore_ascii_case("date")
        || x_fmt.eq_ignore_ascii_case("dates")
        || x_fmt.eq_ignore_ascii_case("time")
        || x_fmt.eq_ignore_ascii_case("elapsed-time")
    {
        let unit_label = explicit_x_title
            .map(str::to_owned)
            .or_else(|| x_el.and_then(extract_element_title).map(|raw| clamp_title(&raw, table_id, warnings)))
            .unwrap_or_else(|| String::from("Time"));
        if x_cols.first().is_some_and(|col| col.iter().any(|c| matches!(c.value, CellValue::Text(_)))) {
            warnings.push(ImportWarning::new(
                ImportWarningKind::CoercedValue,
                table_id,
                format!(
                    "table `{table_id}` XFormat=\"{x_fmt}\" contains string date/time entries preserved as text without automatic calendar conversion"
                ),
            ));
        }
        if !x_fmt.to_ascii_lowercase().contains("time") {
            warn_dotted_date_numbers(table_el, x_fmt, table_id, warnings);
        }
        return Ok(XModeResolution {
            mode: XColumnMode::DateOrElapsedTime { unit_label },
            is_plus_minus: false,
            is_text_x: false,
            is_no_n: false,
            is_start_end_date,
        });
    }
    if x_fmt.eq_ignore_ascii_case("series") || x_fmt.eq_ignore_ascii_case("start-step") || x_fmt.eq_ignore_ascii_case("sequence") {
        let start_raw = table_attr_or_x_prop(table_el, x_el, &["StartAt", "X0", "Start"]);
        let step_raw = table_attr_or_x_prop(table_el, x_el, &["Interval", "DeltaX", "Step"]);
        let start = parse_sequence_param(start_raw.as_ref(), 0.0, scope, warnings, table_id);
        let step = parse_sequence_param(step_raw.as_ref(), 1.0, scope, warnings, table_id);
        return Ok(XModeResolution {
            mode: XColumnMode::GeneratedSequence { start, step, progression: SequenceProgression::Arithmetic },
            is_plus_minus: false,
            is_text_x: false,
            is_no_n: false,
            is_start_end_date: false,
        });
    }
    if x_fmt.eq_ignore_ascii_case("replicates") {
        let count = x_cols.len().max(x_declared_subs.unwrap_or(0)).max(1);
        validate_subcolumns(count)?;
        return Ok(XModeResolution {
            mode: XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::RawReplicates(count) },
            is_plus_minus: false,
            is_text_x: false,
            is_no_n: false,
            is_start_end_date: false,
        });
    }
    if kind != TableKind::Xy {
        return Ok(XModeResolution {
            mode: XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single },
            is_plus_minus: false,
            is_text_x: false,
            is_no_n: false,
            is_start_end_date: false,
        });
    }
    let x_ev = table_el.attr("XEVFormat").map(str::trim).filter(|s| !s.is_empty());
    let has_err_x = x_fmt.eq_ignore_ascii_case("err")
        || x_fmt.eq_ignore_ascii_case("error")
        || x_ev.is_some_and(|ev| !ev.is_empty() && (x_cols.len() >= 2 || x_declared_subs.is_some_and(|n| n >= 2)))
        || x_cols.len() == 3;
    if has_err_x {
        return Ok(resolve_err_x_mode(x_fmt, x_ev, x_cols.len(), x_declared_subs, table_id, warnings));
    }
    Ok(XModeResolution {
        mode: XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single },
        is_plus_minus: false,
        is_text_x: false,
        is_no_n: false,
        is_start_end_date: false,
    })
}

/// Unless elapsed numbers stand beside their display dates, nothing tells `9.10` the date from 9.1 the number.
fn warn_dotted_date_numbers(table_el: &XmlElement, x_fmt: &str, table_id: &str, warnings: &mut Vec<ImportWarning>) {
    let filled_column = |name: &str| {
        let first = extract_raw_subcolumn_strings(table_el.first_child(name)?).into_iter().next()?;
        first.iter().any(|raw| !raw.trim().is_empty()).then_some(first)
    };
    let x_values = match (filled_column("XColumn"), filled_column("XAdvancedColumn")) {
        (Some(_), Some(_)) | (None, None) => return,
        (Some(only), None) | (None, Some(only)) => only,
    };
    let mut dotted = x_values.iter().map(|raw| raw.trim()).filter(|raw| {
        raw.contains('.') && matches!(classify_pzfx_numeric_token(raw), PzfxTokenClass::DotNumber(_) | PzfxTokenClass::AmbiguousThreeDigitDot { .. })
    });
    let Some(example) = dotted.next() else { return };
    let count = 1 + dotted.count();
    warnings.push(ImportWarning::new(
        ImportWarningKind::CoercedValue,
        table_id,
        format!(
            "table `{table_id}` XFormat=\"{x_fmt}\" read {count} X value(s) such as `{example}` as numbers; if they are day.month dates, enter them again as text"
        ),
    ));
}

fn resolve_err_x_mode(
    x_fmt: &str,
    x_ev: Option<&str>,
    actual_subs: usize,
    declared_subs: Option<usize>,
    table_id: &str,
    warnings: &mut Vec<ImportWarning>,
) -> XModeResolution {
    let Some(raw_ev) = x_ev else {
        return resolve_unspecified_err_x_mode(x_fmt, actual_subs, declared_subs, table_id, warnings);
    };
    let ev_lower = raw_ev.to_ascii_lowercase();
    let Some(info) = classify_summary_format(&ev_lower) else {
        let is_two = declared_subs == Some(2) || (declared_subs.is_none() && actual_subs == 2);
        let fallback_mode = if is_two { SubcolumnMode::MeanSd } else { SubcolumnMode::MeanSdN };
        warnings.push(ImportWarning::new(
            ImportWarningKind::CoercedValue,
            table_id,
            format!("table `{table_id}` has unrecognized XEVFormat=\"{raw_ev}\", defaulting to {fallback_mode:?}"),
        ));
        return XModeResolution {
            mode: XColumnMode::Numbers { subcolumn_mode: fallback_mode },
            is_plus_minus: false,
            is_text_x: false,
            is_no_n: false,
            is_start_end_date: false,
        };
    };

    let expected = info.expected_subcolumns();
    if let Some(decl) = declared_subs
        && decl != expected
    {
        warnings.push(ImportWarning::new(
            ImportWarningKind::CoercedValue,
            table_id,
            format!(
                "table `{table_id}` XColumn declares Subcolumns=\"{decl}\" which contradicts XEVFormat=\"{raw_ev}\" (expected {expected} subcolumns)"
            ),
        ));
        if decl == 1 && actual_subs <= 1 {
            return XModeResolution {
                mode: XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single },
                is_plus_minus: false,
                is_text_x: false,
                is_no_n: false,
                is_start_end_date: false,
            };
        }
    }

    let effective_subs = declared_subs.unwrap_or(actual_subs);
    match info {
        SummaryFormatInfo::NativeTwoSubcolumn { two_sub_mode, three_sub_mode } => {
            if effective_subs >= 3 {
                if declared_subs.is_none() {
                    warnings.push(ImportWarning::new(
                        ImportWarningKind::CoercedValue,
                        table_id,
                        format!("table `{table_id}` XColumn has {actual_subs} subcolumns contradicting 2-subcolumn XEVFormat=\"{raw_ev}\"; stored as {three_sub_mode:?}"),
                    ));
                }
                XModeResolution {
                    mode: XColumnMode::Numbers { subcolumn_mode: three_sub_mode },
                    is_plus_minus: false,
                    is_text_x: false,
                    is_no_n: false,
                    is_start_end_date: false,
                }
            } else {
                XModeResolution {
                    mode: XColumnMode::Numbers { subcolumn_mode: two_sub_mode },
                    is_plus_minus: false,
                    is_text_x: false,
                    is_no_n: false,
                    is_start_end_date: false,
                }
            }
        }
        SummaryFormatInfo::PaddedNoNCv => {
            if declared_subs.is_none() && actual_subs >= 3 {
                warnings.push(ImportWarning::new(
                    ImportWarningKind::CoercedValue,
                    table_id,
                    format!("table `{table_id}` XColumn has {actual_subs} subcolumns contradicting no-N XEVFormat=\"{raw_ev}\" (expected 2); stored as MeanCvN"),
                ));
            }
            if effective_subs <= 2 {
                warnings.push(ImportWarning::new(
                    ImportWarningKind::MissingMetadata,
                    table_id,
                    format!("table `{table_id}` XColumn uses no-N `%CV` summary XEVFormat=\"{raw_ev}\" (2 subcolumns without N); stored in MeanCvN with empty N slot"),
                ));
                return XModeResolution {
                    mode: XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::MeanCvN },
                    is_plus_minus: false,
                    is_text_x: false,
                    is_no_n: true,
                    is_start_end_date: false,
                };
            }
            XModeResolution {
                mode: XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::MeanCvN },
                is_plus_minus: false,
                is_text_x: false,
                is_no_n: false,
                is_start_end_date: false,
            }
        }
        SummaryFormatInfo::PlusMinus => {
            if effective_subs == 3 {
                if declared_subs.is_none() {
                    warnings.push(ImportWarning::new(
                        ImportWarningKind::CoercedValue,
                        table_id,
                        format!(
                            "table `{table_id}` XColumn has 3 subcolumns contradicting 2-subcolumn XEVFormat=\"{raw_ev}\"; stored as MeanLowHigh"
                        ),
                    ));
                }
                return XModeResolution {
                    mode: XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::MeanLowHigh },
                    is_plus_minus: false,
                    is_text_x: false,
                    is_no_n: false,
                    is_start_end_date: false,
                };
            }
            XModeResolution {
                mode: XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::MeanLowHigh },
                is_plus_minus: true,
                is_text_x: false,
                is_no_n: false,
                is_start_end_date: false,
            }
        }
        SummaryFormatInfo::ThreeSubcolumn(base_mode) => {
            if declared_subs == Some(2) && actual_subs < 2 {
                warnings.push(ImportWarning::new(
                    ImportWarningKind::MissingMetadata,
                    table_id,
                    format!(
                        "table `{table_id}` XColumn declares 2 subcolumns for 3-subcolumn mode {base_mode:?}; third subcolumn (N/limit) left empty"
                    ),
                ));
            }
            XModeResolution {
                mode: XColumnMode::Numbers { subcolumn_mode: base_mode },
                is_plus_minus: false,
                is_text_x: false,
                is_no_n: false,
                is_start_end_date: false,
            }
        }
    }
}

fn resolve_unspecified_err_x_mode(
    x_fmt: &str,
    actual_subs: usize,
    declared_subs: Option<usize>,
    table_id: &str,
    warnings: &mut Vec<ImportWarning>,
) -> XModeResolution {
    if let Some(decl) = declared_subs {
        if decl == 1 && actual_subs <= 1 {
            warnings.push(ImportWarning::new(
                ImportWarningKind::CoercedValue,
                table_id,
                format!("table `{table_id}` XColumn declares Subcolumns=\"1\" which contradicts XFormat=\"{x_fmt}\"; using Single"),
            ));
            return XModeResolution {
                mode: XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single },
                is_plus_minus: false,
                is_text_x: false,
                is_no_n: false,
                is_start_end_date: false,
            };
        }
        if decl > 3 {
            warnings.push(ImportWarning::new(
                ImportWarningKind::CoercedValue,
                table_id,
                format!("table `{table_id}` XColumn declares Subcolumns=\"{decl}\" which contradicts XFormat=\"{x_fmt}\" (max 3 summary subcolumns)"),
            ));
        }
    }
    let is_two_sub = declared_subs == Some(2) || (declared_subs.is_none() && actual_subs == 2);
    let sub_mode = if is_two_sub { SubcolumnMode::MeanSd } else { SubcolumnMode::MeanSdN };
    XModeResolution {
        mode: XColumnMode::Numbers { subcolumn_mode: sub_mode },
        is_plus_minus: false,
        is_text_x: false,
        is_no_n: false,
        is_start_end_date: false,
    }
}

/// First non-empty property among `names`, with the name the file used.
pub(super) fn table_attr_or_x_prop(table_el: &XmlElement, x_el: Option<&XmlElement>, names: &[&'static str]) -> Option<(&'static str, String)> {
    for &name in names {
        if let Some(v) = table_el.attr(name).map(str::trim).filter(|s| !s.is_empty()) {
            return Some((name, v.to_owned()));
        }
        if let Some(el) = x_el {
            if let Some(v) = el.attr(name).map(str::trim).filter(|s| !s.is_empty()) {
                return Some((name, v.to_owned()));
            }
            if let Some(child) = el.first_child(name) {
                let text = pzfx_element_to_plain_text(child);
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    return Some((name, trimmed.to_owned()));
                }
            }
        }
    }
    None
}

fn parse_sequence_param(
    raw: Option<&(&'static str, String)>,
    default: f64,
    scope: NumericParseScope,
    warnings: &mut Vec<ImportWarning>,
    table_id: &str,
) -> f64 {
    let Some((label, text)) = raw else {
        return default;
    };
    match parse_pzfx_scalar_f64(text, scope, LoneCommaReading::Decimal) {
        Some(ParsedScalar { value, guess }) => {
            if let Some(SeparatorGuess { pattern, reading }) = guess {
                warnings.push(ImportWarning::new(
                    ImportWarningKind::CoercedValue,
                    table_id,
                    format!("read ambiguous `{pattern}` sequence attribute {label}=\"{text}\" in table `{table_id}` as the {reading} number {value}"),
                ));
            }
            value
        }
        None => {
            warnings.push(ImportWarning::new(
                ImportWarningKind::CoercedValue,
                table_id,
                format!("non-finite or invalid sequence attribute {label}=\"{text}\" in table `{table_id}`; defaulted to {default}"),
            ));
            default
        }
    }
}

pub(super) fn extract_element_title(el: &XmlElement) -> Option<String> {
    el.first_child("Title")
        .map(pzfx_element_to_markup)
        .filter(|s| !s.trim().is_empty())
        .or_else(|| el.attr("Title").map(str::to_owned).filter(|s| !s.trim().is_empty()))
}

#[derive(Debug, Clone, Copy)]
pub(super) struct ParsedReplicatesAttr<'a> {
    pub(super) count: usize,
    pub(super) explicit: bool,
    pub(super) malformed: Option<&'a str>,
}

pub(super) fn parse_replicates_attr(raw: Option<&str>) -> ParsedReplicatesAttr<'_> {
    let Some(val) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return ParsedReplicatesAttr { count: 1, explicit: false, malformed: None };
    };
    match val.parse::<usize>() {
        Ok(n) if n >= 1 => ParsedReplicatesAttr { count: n, explicit: true, malformed: None },
        _ => ParsedReplicatesAttr { count: 1, explicit: false, malformed: Some(val) },
    }
}

pub(super) fn detect_decimal_separator_attr(el: &XmlElement) -> Option<bool> {
    match el.attr("DecimalSeparator").map(str::trim) {
        Some(",") | Some("comma") => Some(true),
        Some(".") | Some("dot") | Some("period") => Some(false),
        _ => None,
    }
}

fn classify_limit_sign_hint(title: Option<&str>) -> Option<bool> {
    let raw = title?.trim().to_ascii_lowercase();
    if raw.is_empty() {
        return None;
    }
    let is_plus = raw.contains('+') || raw.contains("plus") || raw.contains("upper") || raw.contains("high") || raw.contains("max");
    let is_minus =
        raw.contains('-') || raw.contains('\u{2212}') || raw.contains("minus") || raw.contains("lower") || raw.contains("low") || raw.contains("min");
    match (is_plus, is_minus) {
        (true, false) => Some(true),
        (false, true) => Some(false),
        _ => None,
    }
}

/// Which side the titles of the two error subcolumns give, as `(second subcolumn, third subcolumn)`.
///
/// When only one title names a side, the other subcolumn holds the opposite one. That inference ignores
/// hyphens inside names such as `Anti-X`.
fn error_title_sides(titles: &[Option<String>], subcolumn_count: usize) -> (Option<bool>, Option<bool>) {
    let title = |idx: usize| titles.get(idx).and_then(Option::as_deref);
    let sides = (classify_limit_sign_hint(title(1)), classify_limit_sign_hint(title(2)));
    if subcolumn_count < 3 {
        return (sides.0, None);
    }
    let clear = |idx: usize| {
        let text = title(idx)?;
        let mut prev_alnum = false;
        let without_inner_hyphens: String = text
            .chars()
            .filter(|&c| {
                let keep = !(c == '-' && prev_alnum);
                prev_alnum = c.is_alphanumeric();
                keep
            })
            .collect();
        classify_limit_sign_hint(Some(&without_inner_hyphens))
    };
    match sides {
        (Some(_), Some(_)) => sides,
        (Some(_), None) => clear(1).map_or(sides, |upper| (Some(upper), Some(!upper))),
        (None, Some(_)) => clear(2).map_or(sides, |upper| (Some(!upper), Some(upper))),
        (None, None) => sides,
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct ErrorSubcolumnMeta {
    pub(super) mode: SubcolumnMode,
    pub(super) is_plus_minus: bool,
    pub(super) is_no_n: bool,
    /// The file already stores limits as `[Center, Lower, Upper]`; see [`legacy_limits_are_lower_first`].
    pub(super) limits_lower_first: bool,
    /// CurveBook wrote this file, so untitled `low-high` subcolumns are known to be `[Mean, -Error, +Error]`.
    pub(super) written_by_curvebook: bool,
}

impl ErrorSubcolumnMeta {
    pub(super) fn from_x(res: &XModeResolution, legacy_layout: bool, written_by_curvebook: bool, cols: &[Vec<Cell>]) -> Self {
        let mode = match res.mode {
            XColumnMode::Numbers { subcolumn_mode } => subcolumn_mode,
            _ => SubcolumnMode::Single,
        };
        let limits_lower_first = legacy_layout && legacy_limits_are_lower_first(std::iter::once(cols));
        Self { mode, is_plus_minus: res.is_plus_minus, is_no_n: res.is_no_n, limits_lower_first, written_by_curvebook }
    }
}

fn has_asymmetric_error_cells(subcolumns: &[Vec<Cell>]) -> bool {
    let [_, first, second, ..] = subcolumns else { return false };
    let empty = Cell::empty();
    (0..first.len().max(second.len())).any(|row| first.get(row).unwrap_or(&empty) != second.get(row).unwrap_or(&empty))
}

fn warn_ambiguous_low_high_order(
    subcolumns: &[Vec<Cell>],
    sides: (Option<bool>, Option<bool>),
    meta: ErrorSubcolumnMeta,
    location: (&str, &str),
    warnings: &mut Vec<ImportWarning>,
) {
    if meta.mode != SubcolumnMode::MeanLowHigh || meta.written_by_curvebook || subcolumns.len() < 3 {
        return;
    }
    if sides == (Some(false), Some(true)) || !has_asymmetric_error_cells(subcolumns) {
        return;
    }
    let (table_id, col_label) = location;
    warnings.push(ImportWarning::new(
        ImportWarningKind::MissingMetadata,
        table_id,
        format!(
            "table `{table_id}` column `{col_label}` uses `low-high` without +/- subcolumn titles; assumed [-Error, +Error] order — verify asymmetric error bars"
        ),
    ));
}

/// Whether the limits of a file exported by an older CurveBook release are stored lower-first.
///
/// Those releases wrote `[Center, Lower, Upper]`, but also passed the `[Center, Upper, Lower]` order of
/// imported files straight through, so values that only fit the upper-first order override the default.
pub(super) fn legacy_limits_are_lower_first<'a>(columns: impl Iterator<Item = &'a [Vec<Cell>]>) -> bool {
    let (mut lower_first, mut upper_first) = (0_usize, 0_usize);
    for subcolumns in columns {
        let [center, first, second, ..] = subcolumns else { continue };
        for ((c, a), b) in center.iter().zip(first).zip(second) {
            if let (Some(c), Some(a), Some(b)) = (c.value.finite_f64(), a.value.finite_f64(), b.value.finite_f64())
                && a != b
            {
                lower_first += usize::from(a <= c && c <= b);
                upper_first += usize::from(b <= c && c <= a);
            }
        }
    }
    lower_first >= upper_first
}

/// Reorder summary subcolumns to CurveBook's `[Center, Lower, Upper]`.
///
/// Returns whether the file stores the upper limit first, so that titles kept outside the column can follow.
pub(super) fn normalize_error_subcolumns(
    subcolumns: &mut Vec<Vec<Cell>>,
    sub_titles: &mut Vec<Option<String>>,
    meta: ErrorSubcolumnMeta,
    location: (&str, &str),
    warnings: &mut Vec<ImportWarning>,
) -> bool {
    let (table_id, col_label) = location;
    if !meta.mode.is_pre_summarized() {
        return false;
    }
    let non_empty_count = subcolumns.len();
    let (s1, s2) = error_title_sides(sub_titles, non_empty_count);
    // `.pzfx` `upper-lower-limits` natively stores `[Center, Upper, Lower]`, unless the titles say otherwise.
    let limits_upper_first = meta.mode == SubcolumnMode::UpperLowerLimits
        && !meta.limits_lower_first
        && !(s1 == Some(false) && (s2 == Some(true) || non_empty_count == 2));
    if meta.is_plus_minus && non_empty_count == 2 {
        if let Some(err_col) = subcolumns.get(1).cloned() {
            subcolumns.push(err_col);
            let msg = format!(
                "table `{table_id}` column `{col_label}` used 2-subcolumn PlusMinus format; duplicated ±Error into both -Error and +Error slots"
            );
            warnings.push(ImportWarning::new(ImportWarningKind::CoercedValue, table_id, msg));
        }
        return limits_upper_first;
    }
    let lower_upper_names = match meta.mode {
        SubcolumnMode::MeanLowHigh => Some(("lower error", "upper error")),
        SubcolumnMode::UpperLowerLimits => Some(("lower limit", "upper limit")),
        SubcolumnMode::MedianIqr => Some(("lower quartile", "upper quartile")),
        _ => None,
    };
    let titled_upper_first = matches!(meta.mode, SubcolumnMode::MeanLowHigh | SubcolumnMode::MedianIqr) && s1 == Some(true);
    if non_empty_count == 2 && meta.mode.subcolumn_count() == 3 {
        let only_upper = limits_upper_first || titled_upper_first;
        if !meta.is_no_n {
            let missing = lower_upper_names.map_or("third subcolumn (N)", |(lower, upper)| if only_upper { lower } else { upper });
            let msg = format!("table `{table_id}` column `{col_label}` has 2 summary subcolumns for mode {:?}; {missing} left empty", meta.mode);
            warnings.push(ImportWarning::new(ImportWarningKind::MissingMetadata, table_id, msg));
        }
        if !only_upper {
            return false;
        }
        let rows = subcolumns.get(1).map_or(0, Vec::len);
        subcolumns.push(vec![Cell::empty(); rows]);
        sub_titles.resize(sub_titles.len().max(3), None);
    }
    let reorder_low_high = titled_upper_first && (s2 == Some(false) || non_empty_count == 2);
    if !reorder_low_high && non_empty_count >= 3 {
        warn_ambiguous_low_high_order(subcolumns, (s1, s2), meta, location, warnings);
    }
    if !limits_upper_first && !reorder_low_high || subcolumns.len() < 3 {
        return limits_upper_first;
    }
    subcolumns.swap(1, 2);
    if sub_titles.len() >= 3 {
        sub_titles.swap(1, 2);
    }
    if reorder_low_high && non_empty_count > 2 {
        warnings.push(ImportWarning::new(
            ImportWarningKind::CoercedValue,
            table_id,
            format!("reordered asymmetric error subcolumns in table `{table_id}` column `{col_label}` to place Lower/-Error before Upper/+Error"),
        ));
    }
    true
}

pub(super) fn warn_domain_and_non_numeric_anomalies(
    table_id: &str,
    kind: TableKind,
    x_cols: &[Vec<Cell>],
    parsed_y: &[ParsedYColumn],
    warnings: &mut Vec<ImportWarning>,
) {
    match kind {
        TableKind::Contingency => {
            for col in parsed_y {
                if let Some(sub) = col.subcolumns.first() {
                    let invalid = sub.iter().any(|c| match &c.value {
                        CellValue::Number(v) => *v < 0.0 || v.fract().abs() > 1e-9,
                        CellValue::Text(_) => true,
                        CellValue::Empty => false,
                    });
                    if invalid {
                        warnings.push(ImportWarning::new(
                            ImportWarningKind::CoercedValue,
                            table_id,
                            format!(
                                "contingency table `{table_id}` column `{}` contains negative, fractional, or non-numeric entries preserved verbatim",
                                col.title
                            ),
                        ));
                    }
                }
            }
        }
        TableKind::Survival => {
            if let Some(times) = x_cols.first()
                && times.iter().any(|c| match &c.value {
                    CellValue::Number(t) => *t < 0.0,
                    CellValue::Text(_) => true,
                    CellValue::Empty => false,
                })
            {
                warnings.push(ImportWarning::new(
                    ImportWarningKind::CoercedValue,
                    table_id,
                    format!("survival table `{table_id}` time column contains negative or non-numeric values preserved verbatim"),
                ));
            }
            for col in parsed_y {
                if let Some(sub) = col.subcolumns.first()
                    && sub.iter().any(|c| match &c.value {
                        CellValue::Number(s) => (*s - 0.0).abs() > 1e-9 && (*s - 1.0).abs() > 1e-9,
                        CellValue::Text(_) => true,
                        CellValue::Empty => false,
                    })
                {
                    warnings.push(ImportWarning::new(
                        ImportWarningKind::CoercedValue,
                        table_id,
                        format!("survival table `{table_id}` cohort `{}` contains status codes other than 0/1 preserved verbatim", col.title),
                    ));
                }
            }
        }
        TableKind::PartsOfWhole => {
            for col in parsed_y {
                if let Some(sub) = col.subcolumns.first()
                    && sub.iter().any(|c| matches!(c.value, CellValue::Number(v) if v < 0.0) || matches!(c.value, CellValue::Text(_)))
                {
                    warnings.push(ImportWarning::new(
                        ImportWarningKind::CoercedValue,
                        table_id,
                        format!(
                            "parts-of-whole table `{table_id}` column `{}` contains negative or non-numeric entries preserved verbatim",
                            col.title
                        ),
                    ));
                }
            }
        }
        TableKind::Xy | TableKind::Column | TableKind::Grouped | TableKind::Nested => {
            let x_text = x_cols.iter().flat_map(|col| col.iter()).any(|c| matches!(c.value, CellValue::Text(_)));
            let y_text =
                parsed_y.iter().flat_map(|col| col.subcolumns.iter().flat_map(|sub| sub.iter())).any(|c| matches!(c.value, CellValue::Text(_)));
            if x_text || y_text {
                warnings.push(ImportWarning::new(
                    ImportWarningKind::CoercedValue,
                    table_id,
                    format!("numeric table `{table_id}` contains non-numeric, non-finite, or placeholder cell entries preserved verbatim as text"),
                ));
            }
        }
        TableKind::MultipleVariables => {}
    }
}

pub(super) fn resolve_table_kind(raw: Option<&str>, ext_raw: Option<&str>, is_huge: bool, id: &str, warnings: &mut Vec<ImportWarning>) -> TableKind {
    if let Some(ext) = ext_raw.map(str::trim).filter(|s| !s.is_empty()) {
        if ext.eq_ignore_ascii_case("nested") {
            return TableKind::Nested;
        }
        if ext.eq_ignore_ascii_case("multiplevariables") || ext.eq_ignore_ascii_case("multiple-variables") {
            return TableKind::MultipleVariables;
        }
    }
    let trimmed = raw.map(str::trim).unwrap_or("");
    if is_huge && trimmed.is_empty() {
        warnings.push(ImportWarning::new(
            ImportWarningKind::UnsupportedTableType,
            id,
            format!("`<HugeTable>` `{id}` imported as MultipleVariables table"),
        ));
        return TableKind::MultipleVariables;
    }
    match trimmed.to_ascii_lowercase().as_str() {
        "xy" => TableKind::Xy,
        "oneway" | "column" | "" => TableKind::Column,
        "twoway" | "grouped" => TableKind::Grouped,
        "contingency" => TableKind::Contingency,
        "survival" => TableKind::Survival,
        "partsofwhole" | "parts-of-whole" => TableKind::PartsOfWhole,
        "multiplevariables" | "multiple-variables" | "huge" => {
            if trimmed.eq_ignore_ascii_case("huge") {
                warnings.push(ImportWarning::new(
                    ImportWarningKind::UnsupportedTableType,
                    id,
                    format!("TableType `Huge` on `{id}` mapped to MultipleVariables"),
                ));
            }
            TableKind::MultipleVariables
        }
        "nested" => TableKind::Nested,
        _ => {
            warnings.push(ImportWarning::new(
                ImportWarningKind::UnsupportedTableType,
                id,
                format!("unrecognized TableType `{trimmed}`, defaulting to Column"),
            ));
            TableKind::Column
        }
    }
}

pub(super) struct YSubcolumnModeResolution {
    pub(super) mode: SubcolumnMode,
    pub(super) is_plus_minus: bool,
    pub(super) is_no_n: bool,
}

const fn single_subcolumn_mode_for_kind(kind: TableKind) -> SubcolumnMode {
    if matches!(kind, TableKind::Grouped | TableKind::Nested) { SubcolumnMode::RawReplicates(1) } else { SubcolumnMode::Single }
}

fn warn_declared_y_contradictions(parsed_y: &[ParsedYColumn], expected: usize, attr_desc: &str, id: &str, warnings: &mut Vec<ImportWarning>) {
    for col in parsed_y {
        if let Some(decl) = col.declared_subcolumns
            && decl != expected
        {
            warnings.push(ImportWarning::new(
                ImportWarningKind::CoercedValue,
                id,
                format!(
                    "table `{id}` column `{}` declares Subcolumns=\"{decl}\" which contradicts {attr_desc} (expected {expected} subcolumns)",
                    col.title
                ),
            ));
        }
    }
}

fn resolve_summary_y_mode(
    kind: TableKind,
    fmt: &str,
    info: SummaryFormatInfo,
    reps: ParsedReplicatesAttr<'_>,
    parsed_y: &[ParsedYColumn],
    id: &str,
    warnings: &mut Vec<ImportWarning>,
) -> Result<YSubcolumnModeResolution, FormatError> {
    let expected = info.expected_subcolumns();
    warn_declared_y_contradictions(parsed_y, expected, &format!("YFormat=\"{fmt}\""), id, warnings);

    let any_declared = parsed_y.iter().any(|c| c.declared_subcolumns.is_some());
    let all_declared = !parsed_y.is_empty() && parsed_y.iter().all(|c| c.declared_subcolumns.is_some());
    let max_declared = parsed_y.iter().filter_map(|c| c.declared_subcolumns).max();
    let max_actual = parsed_y.iter().map(|c| c.subcolumns.len()).max().unwrap_or(0);
    let effective = max_declared.unwrap_or(max_actual);

    if all_declared && max_declared == Some(1) && max_actual <= 1 {
        let mode = single_subcolumn_mode_for_kind(kind);
        mode.validate()?;
        return Ok(YSubcolumnModeResolution { mode, is_plus_minus: false, is_no_n: false });
    }

    match info {
        SummaryFormatInfo::NativeTwoSubcolumn { two_sub_mode, three_sub_mode } => {
            let target_mode = if effective >= 3 {
                if !any_declared {
                    warnings.push(ImportWarning::new(
                        ImportWarningKind::CoercedValue,
                        id,
                        format!("table `{id}` has {max_actual} subcolumns contradicting 2-subcolumn YFormat=\"{fmt}\"; stored as {three_sub_mode:?}"),
                    ));
                }
                three_sub_mode
            } else {
                two_sub_mode
            };
            if !kind.allows_subcolumn_mode(target_mode) {
                return Ok(coerce_disallowed_subcolumn_mode(kind, target_mode, reps.count, id, warnings));
            }
            Ok(YSubcolumnModeResolution { mode: target_mode, is_plus_minus: false, is_no_n: false })
        }
        SummaryFormatInfo::PaddedNoNCv => {
            if !kind.allows_subcolumn_mode(SubcolumnMode::MeanCvN) {
                return Ok(coerce_disallowed_subcolumn_mode(kind, SubcolumnMode::MeanCvN, reps.count, id, warnings));
            }
            if !any_declared && max_actual >= 3 {
                warnings.push(ImportWarning::new(
                    ImportWarningKind::CoercedValue,
                    id,
                    format!("table `{id}` has {max_actual} subcolumns contradicting no-N YFormat=\"{fmt}\" (expected 2); stored as MeanCvN"),
                ));
            }
            if effective <= 2 {
                warnings.push(ImportWarning::new(
                    ImportWarningKind::MissingMetadata,
                    id,
                    format!("table `{id}` uses no-N `%CV` summary YFormat=\"{fmt}\" (2 subcolumns without N); stored in MeanCvN with empty N slot"),
                ));
                return Ok(YSubcolumnModeResolution { mode: SubcolumnMode::MeanCvN, is_plus_minus: false, is_no_n: true });
            }
            Ok(YSubcolumnModeResolution { mode: SubcolumnMode::MeanCvN, is_plus_minus: false, is_no_n: false })
        }
        SummaryFormatInfo::PlusMinus => {
            if !kind.allows_subcolumn_mode(SubcolumnMode::MeanLowHigh) {
                return Ok(coerce_disallowed_subcolumn_mode(kind, SubcolumnMode::MeanLowHigh, reps.count, id, warnings));
            }
            if effective == 3 {
                if !any_declared {
                    warnings.push(ImportWarning::new(
                        ImportWarningKind::CoercedValue,
                        id,
                        format!("table `{id}` has 3 subcolumns contradicting 2-subcolumn YFormat=\"{fmt}\"; stored as MeanLowHigh"),
                    ));
                }
                return Ok(YSubcolumnModeResolution { mode: SubcolumnMode::MeanLowHigh, is_plus_minus: false, is_no_n: false });
            }
            Ok(YSubcolumnModeResolution { mode: SubcolumnMode::MeanLowHigh, is_plus_minus: true, is_no_n: false })
        }
        SummaryFormatInfo::ThreeSubcolumn(base_mode) => {
            if !kind.allows_subcolumn_mode(base_mode) {
                return Ok(coerce_disallowed_subcolumn_mode(kind, base_mode, reps.count, id, warnings));
            }
            if max_declared == Some(2) && max_actual < 2 {
                warnings.push(ImportWarning::new(
                    ImportWarningKind::MissingMetadata,
                    id,
                    format!("table `{id}` declares 2 subcolumns for 3-subcolumn mode {base_mode:?}; third subcolumn (N/limit) left empty"),
                ));
            }
            Ok(YSubcolumnModeResolution { mode: base_mode, is_plus_minus: false, is_no_n: false })
        }
    }
}

fn coerce_disallowed_subcolumn_mode(
    kind: TableKind,
    candidate: SubcolumnMode,
    replicates: usize,
    id: &str,
    warnings: &mut Vec<ImportWarning>,
) -> YSubcolumnModeResolution {
    if matches!(kind, TableKind::Grouped | TableKind::Nested) {
        warnings.push(ImportWarning::new(
            ImportWarningKind::CoercedValue,
            id,
            format!("subcolumn mode {candidate:?} is not valid for {kind:?}, using RawReplicates"),
        ));
        YSubcolumnModeResolution { mode: SubcolumnMode::RawReplicates(replicates.max(1)), is_plus_minus: false, is_no_n: false }
    } else {
        warnings.push(ImportWarning::new(
            ImportWarningKind::CoercedValue,
            id,
            format!("subcolumn mode {candidate:?} is not valid for {kind:?}, using Single"),
        ));
        YSubcolumnModeResolution { mode: SubcolumnMode::Single, is_plus_minus: false, is_no_n: false }
    }
}

pub(super) fn resolve_subcolumn_mode(
    kind: TableKind,
    raw_fmt: Option<&str>,
    reps: ParsedReplicatesAttr<'_>,
    parsed_y: &[ParsedYColumn],
    id: &str,
    warnings: &mut Vec<ImportWarning>,
) -> Result<YSubcolumnModeResolution, FormatError> {
    let fmt = raw_fmt.map(str::trim).unwrap_or("");
    let fmt_lower = fmt.to_ascii_lowercase();
    if let Some(info) = classify_summary_format(&fmt_lower) {
        return resolve_summary_y_mode(kind, fmt, info, reps, parsed_y, id, warnings);
    }

    let candidate = match fmt_lower.as_str() {
        "replicates" | "raw" | "raw-replicates" => {
            // Nested groups may hold fewer replicates than the table declares.
            let fits_nested = kind == TableKind::Nested && parsed_y.iter().all(|c| c.declared_subcolumns.is_none_or(|n| n <= reps.count));
            if reps.explicit && !fits_nested {
                warn_declared_y_contradictions(parsed_y, reps.count, &format!("Replicates=\"{}\" on YFormat=\"{fmt}\"", reps.count), id, warnings);
            }
            let all_declared = !parsed_y.is_empty() && parsed_y.iter().all(|c| c.declared_subcolumns.is_some());
            let max_declared = parsed_y.iter().filter_map(|c| c.declared_subcolumns).max();
            let max_actual = parsed_y.iter().map(|c| c.subcolumns.len()).max().unwrap_or(0);
            let target_count = if all_declared && let Some(decl_max) = max_declared { decl_max.max(max_actual).max(1) } else { reps.count.max(1) };
            // One replicate is a single value, which kinds without replicate columns store as is.
            if target_count == 1 && !kind.allows_subcolumn_mode(SubcolumnMode::RawReplicates(1)) {
                SubcolumnMode::Single
            } else {
                SubcolumnMode::RawReplicates(target_count)
            }
        }
        "" | "none" | "single" => {
            if !fmt.is_empty() && matches!(kind, TableKind::Xy | TableKind::Grouped) {
                warn_declared_y_contradictions(parsed_y, 1, &format!("YFormat=\"{fmt}\""), id, warnings);
            }
            if matches!(kind, TableKind::Grouped | TableKind::Nested) {
                SubcolumnMode::RawReplicates(reps.count.max(1))
            } else if kind == TableKind::Xy && reps.count > 1 {
                SubcolumnMode::RawReplicates(reps.count)
            } else {
                if reps.count > 1 {
                    warnings.push(ImportWarning::new(
                        ImportWarningKind::CoercedValue,
                        id,
                        format!("Replicates=\"{}\" is not valid for {kind:?} without a summary YFormat, using Single", reps.count),
                    ));
                }
                SubcolumnMode::Single
            }
        }
        _ => {
            warnings.push(ImportWarning::new(
                ImportWarningKind::CoercedValue,
                id,
                format!("unrecognized YFormat `{fmt}`, falling back to default subcolumn mode"),
            ));
            if matches!(kind, TableKind::Grouped | TableKind::Nested) {
                SubcolumnMode::RawReplicates(reps.count.max(1))
            } else {
                SubcolumnMode::Single
            }
        }
    };

    if kind.allows_subcolumn_mode(candidate) {
        candidate.validate()?;
        Ok(YSubcolumnModeResolution { mode: candidate, is_plus_minus: false, is_no_n: false })
    } else {
        Ok(coerce_disallowed_subcolumn_mode(kind, candidate, reps.count, id, warnings))
    }
}

pub(super) fn warn_ignored_sections(root: &XmlElement, warnings: &mut Vec<ImportWarning>) {
    for tag in ["AnalysisSequence", "GraphSequence", "LayoutSequence", "ScriptSequence"] {
        if let Some(el) = root.first_child(tag)
            && el.child_elements().next().is_some()
        {
            warnings.push(ImportWarning::new(
                ImportWarningKind::IgnoredSection,
                tag,
                format!("section `<{tag}>` is not imported automatically; data tables and info constants were preserved"),
            ));
        }
    }
    for (tag, kind, desc) in [
        ("EquationSequence", ImportWarningKind::UnsupportedEquation, "custom equations"),
        ("UserEquations", ImportWarningKind::UnsupportedEquation, "user-defined equations"),
        ("Equations", ImportWarningKind::UnsupportedEquation, "equations"),
        ("Equation", ImportWarningKind::UnsupportedEquation, "equation definitions"),
        ("ResultsSequence", ImportWarningKind::UnsupportedAnalysis, "cached analysis results"),
        ("AnalysisResults", ImportWarningKind::UnsupportedAnalysis, "cached analysis results"),
        ("Analysis", ImportWarningKind::UnsupportedAnalysis, "top-level analysis definitions"),
        ("Result", ImportWarningKind::UnsupportedAnalysis, "top-level result definitions"),
        ("Graph", ImportWarningKind::UnsupportedGraphOrLayout, "top-level graph definitions"),
        ("Layout", ImportWarningKind::UnsupportedGraphOrLayout, "top-level layout definitions"),
        ("Script", ImportWarningKind::UnsupportedScript, "top-level embedded scripts"),
    ] {
        for el in root.children_named(tag) {
            if el.child_elements().next().is_some() || !el.plain_text().trim().is_empty() || !el.attrs.is_empty() {
                warnings.push(ImportWarning::new(
                    kind,
                    tag,
                    format!("section `<{tag}>` ({desc}) is not imported automatically; data tables and info constants were preserved"),
                ));
                break;
            }
        }
    }
}
