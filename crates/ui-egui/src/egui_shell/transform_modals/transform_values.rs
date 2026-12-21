//! Transform Values (math / pharmacology presets, constant K, error propagation, hook picker) modal body.

use curvebook_doc::{AnalysisKind, AnalysisSpec, ErrorPropagationMode, MathTransformPreset, PharmacologyTransformPreset, TransformAnalysisSpec};
use egui::{RichText, Stroke, Ui, vec2};

use crate::grid_view::{format_localized_draft_f64, parse_localized_number_input};
use crate::i18n::tr;

use super::super::form_ctx::FormCtx;
use super::super::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use super::helpers::{TransformModalCtx, choice_pill, modal_pill_with_val, modal_radio_pill, modal_secondary_btn, modal_text_field};
use super::state::{ConstantKOp, TransformModalsEguiState};

pub(super) fn parse_k_constant(raw: &str, locale_preset: &crate::i18n::LocalePreset) -> Option<f64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    parse_localized_number_input(trimmed, locale_preset).filter(|v| v.is_finite())
}

pub(super) fn build_linear_scale_for_k(
    op: ConstantKOp,
    raw_k: &str,
    locale_preset: &crate::i18n::LocalePreset,
) -> Result<MathTransformPreset, String> {
    let trimmed = raw_k.trim();
    if trimmed.is_empty() {
        return Err(String::from("Enter a numeric value for Constant K."));
    }
    let Some(k) = parse_k_constant(trimmed, locale_preset) else {
        return Err(format!("Invalid numeric constant `{trimmed}`."));
    };
    match op {
        ConstantKOp::Add => Ok(MathTransformPreset::LinearScale { slope: 1.0, intercept: k }),
        ConstantKOp::Multiply => Ok(MathTransformPreset::LinearScale { slope: k, intercept: 0.0 }),
        ConstantKOp::Divide => {
            if k.abs() <= f64::EPSILON {
                Err(String::from("Constant K cannot be 0 when dividing (Y / K)."))
            } else {
                Ok(MathTransformPreset::LinearScale { slope: 1.0 / k, intercept: 0.0 })
            }
        }
    }
}

pub(super) fn validate_transform_k(active_k_op: Option<ConstantKOp>, raw_k: &str, locale_preset: &crate::i18n::LocalePreset) -> Option<String> {
    if let Some(op) = active_k_op {
        return build_linear_scale_for_k(op, raw_k, locale_preset).err();
    }
    let trimmed = raw_k.trim();
    if !trimmed.is_empty() && parse_k_constant(trimmed, locale_preset).is_none() {
        return Some(format!("Invalid numeric constant `{trimmed}`."));
    }
    None
}

pub(super) fn render_transform_values_body(form: &mut FormCtx<'_>, cx: &mut TransformModalCtx<'_>) {
    let app = cx.app;
    let ds = cx.ds;
    let from_edit = cx.from_edit;
    let tokens = form.tokens;
    let state = &mut *cx.state;
    let intents = &mut *cx.intents;
    let mut draft_spec = app.canvas_dialogs.edit_params.draft.clone();
    if !from_edit {
        state.values.selected_k_op = state.values.standalone_y_preset.as_deref().and_then(ConstantKOp::from_slug);
    }
    let active_k_op = state.values.selected_k_op;
    let (cur_x, cur_y, cur_ep, cur_pharm) = match draft_spec.as_ref().map(|s| &s.kind) {
        Some(AnalysisKind::Transform(TransformAnalysisSpec::Math { x_transform, y_transform, error_propagation, pharmacology_preset, .. }))
            if from_edit =>
        {
            let eff_y =
                active_k_op.map(|op| build_linear_scale_for_k(op, &state.values.constant_k_draft, &app.locale_preset).ok()).unwrap_or(*y_transform);
            (*x_transform, eff_y, *error_propagation, *pharmacology_preset)
        }
        _ => {
            let eff_y = match active_k_op {
                Some(op) => build_linear_scale_for_k(op, &state.values.constant_k_draft, &app.locale_preset).ok(),
                None => state.values.standalone_y_preset.as_deref().and_then(parse_math_slug),
            };
            (
                state.values.standalone_x_preset.as_deref().and_then(parse_math_slug),
                eff_y,
                state.values.standalone_error_propagation,
                state.values.standalone_pharmacology_preset,
            )
        }
    };

    form.horizontal_wrapped(|row| {
        if modal_pill_with_val(
            row,
            "edit.transform.mode.standard",
            "tab",
            "Standard Functions",
            (!state.values.pharmacology_mode && cur_pharm.is_none(), false),
        ) {
            state.values.pharmacology_mode = false;
            state.values.standalone_pharmacology_preset = None;
            if from_edit {
                apply_math_pharmacology_patch(draft_spec.as_mut(), None, intents);
            }
        }
        let pharm_r = choice_pill(row.ui, tokens, "Pharmacology & Kinetics", state.values.pharmacology_mode || cur_pharm.is_some(), true);
        row.record_modal(&pharm_r, "edit.transform.mode.pharmacology", "tab", "Pharmacology", None, true);
        if pharm_r.clicked() {
            state.values.pharmacology_mode = true;
            if cur_pharm.is_none() {
                if from_edit {
                    apply_math_patch(
                        draft_spec.as_mut(),
                        Some(Some(MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor: 1e-6 })),
                        None,
                        None,
                        intents,
                    );
                } else {
                    state.values.standalone_x_preset = Some(String::from("neg_log_m_um"));
                }
            }
        }
    });

    if state.values.pharmacology_mode || cur_pharm.is_some() {
        form.ui.add_space(4.0);
        form.ui.label(RichText::new(tr(tokens.locale, "transform.pharmacology.kinetics_heading")).strong().color(tokens.text_primary));
        form.horizontal_wrapped(|row| {
            let pharm_choices: [(&str, &str, Option<PharmacologyTransformPreset>); 5] = [
                ("none", "None (use X/Y above)", None),
                ("lineweaver_burk", tr(tokens.locale, "transform.pharmacology.lineweaver_burk"), Some(PharmacologyTransformPreset::LineweaverBurk)),
                ("eadie_hofstee", "Eadie-Hofstee (Y/X vs Y)", Some(PharmacologyTransformPreset::EadieHofstee)),
                ("hanes_woolf", "Hanes-Woolf (X vs X/Y)", Some(PharmacologyTransformPreset::HanesWoolf)),
                ("scatchard", "Scatchard (Y vs Y/X)", Some(PharmacologyTransformPreset::Scatchard)),
            ];
            for (slug, lbl, preset) in pharm_choices {
                if modal_radio_pill(row, &format!("edit.transform.pharmacology.{slug}"), lbl, cur_pharm == preset) {
                    apply_standalone_pharmacology_preset(state, preset, from_edit);
                    if from_edit {
                        apply_math_pharmacology_patch(draft_spec.as_mut(), preset, intents);
                    }
                }
            }
        });
        let warn_key = match cur_pharm {
            Some(PharmacologyTransformPreset::LineweaverBurk) => Some("transform.pharmacology.lineweaver_burk_warn"),
            Some(
                PharmacologyTransformPreset::EadieHofstee
                | PharmacologyTransformPreset::HanesWoolf
                | PharmacologyTransformPreset::Scatchard
                | PharmacologyTransformPreset::Hill { .. },
            ) => Some("transform.pharmacology.linearize_display_only_warn"),
            None => None,
        };
        if let Some(key) = warn_key {
            let warn_text = tr(tokens.locale, key);
            let r = form.ui.add(egui::Label::new(RichText::new(warn_text).small().color(tokens.warning)).wrap().selectable(true));
            form.record_modal(&r, "edit.transform.pharmacology.linearize_warn", "note", warn_text, None, true);
        }
    }

    form.ui.add_space(4.0);
    // Transform X choices (`edit.transform.x_transform`).
    form.ui.label(RichText::new("Transform X values:").strong().color(tokens.text_primary));
    form.horizontal_wrapped(|row| {
        const X_CHOICES: [(&str, &str, Option<MathTransformPreset>); 6] = [
            ("none", "None", None),
            ("log10", "log10(X)", Some(MathTransformPreset::Log10)),
            ("ln", "ln(X)", Some(MathTransformPreset::Ln)),
            ("exp10", "10^X", Some(MathTransformPreset::Exp10)),
            ("neg_log_m_um", "uM -> -log10[M]", Some(MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor: 1e-6 })),
            ("neg_log_m_nm", "nM -> -log10[M]", Some(MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor: 1e-9 })),
        ];
        for (slug, lbl, preset_opt) in X_CHOICES {
            if modal_radio_pill(row, &format!("edit.transform.x_transform.{slug}"), lbl, cur_x == preset_opt) {
                if from_edit {
                    apply_math_patch(draft_spec.as_mut(), Some(preset_opt), None, None, intents);
                } else {
                    state.values.standalone_x_preset = (slug != "none").then(|| slug.to_owned());
                }
            }
        }
        if modal_secondary_btn(row, "edit.transform.x_transform", "Cycle X Transform", "Transform X") {
            let next = match cur_x {
                None => Some(MathTransformPreset::Log10),
                Some(MathTransformPreset::Log10) => Some(MathTransformPreset::Ln),
                Some(MathTransformPreset::Ln) => Some(MathTransformPreset::Exp10),
                _ => None,
            };
            if from_edit {
                apply_math_patch(draft_spec.as_mut(), Some(next), None, None, intents);
            } else {
                state.values.standalone_x_preset = next.map(math_preset_to_slug);
            }
        }
    });

    form.ui.add_space(6.0);
    // Transform Y choices (`edit.transform.y_transform`).
    form.ui.label(RichText::new("Transform Y values:").strong().color(tokens.text_primary));
    form.horizontal_wrapped(|row| {
        const Y_CHOICES: [(&str, &str, Option<MathTransformPreset>); 11] = [
            ("none", "None", None),
            ("log10", "log10(Y)", Some(MathTransformPreset::Log10)),
            ("ln", "ln(Y)", Some(MathTransformPreset::Ln)),
            ("log2", "log2(Y)", Some(MathTransformPreset::Log2)),
            ("exp10", "10^Y", Some(MathTransformPreset::Exp10)),
            ("reciprocal", "1/Y", Some(MathTransformPreset::Reciprocal)),
            ("sqrt", "sqrt(Y)", Some(MathTransformPreset::Sqrt)),
            ("logit", "logit(Y)", Some(MathTransformPreset::Logit)),
            ("affine_k", "Y + K", None),
            ("multiply_k", "Y * K", None),
            ("divide_k", "Y / K", None),
        ];
        for (slug, lbl, preset_opt) in Y_CHOICES {
            let active = match ConstantKOp::from_slug(slug) {
                Some(k_op) => active_k_op == Some(k_op),
                None => active_k_op.is_none() && cur_y == preset_opt,
            };
            if modal_radio_pill(row, &format!("edit.transform.y_transform.{slug}"), lbl, active) {
                if let Some(k_op) = ConstantKOp::from_slug(slug) {
                    state.values.selected_k_op = Some(k_op);
                    if from_edit {
                        if let Ok(linear) = build_linear_scale_for_k(k_op, &state.values.constant_k_draft, &app.locale_preset) {
                            apply_math_patch(draft_spec.as_mut(), None, Some(Some(linear)), None, intents);
                        }
                    } else {
                        state.values.standalone_y_preset = Some(slug.to_owned());
                    }
                } else {
                    state.values.selected_k_op = None;
                    if from_edit {
                        apply_math_patch(draft_spec.as_mut(), None, Some(preset_opt), None, intents);
                    } else {
                        state.values.standalone_y_preset = (slug != "none").then(|| slug.to_owned());
                    }
                }
            }
        }
        if modal_secondary_btn(row, "edit.transform.y_transform", "Cycle Y Transform", "Transform Y") {
            let next = match cur_y {
                Some(MathTransformPreset::Log10) => Some(MathTransformPreset::Ln),
                Some(MathTransformPreset::Ln) => Some(MathTransformPreset::Sqrt),
                Some(MathTransformPreset::Sqrt) => None,
                _ => Some(MathTransformPreset::Log10),
            };
            state.values.selected_k_op = None;
            if from_edit {
                apply_math_patch(draft_spec.as_mut(), None, Some(next), None, intents);
            } else {
                state.values.standalone_y_preset = next.map(math_preset_to_slug);
            }
        }
    });

    form.ui.add_space(4.0);
    // Constant `K` & Hook Constant (`🔗`).
    form.horizontal(|row| {
        row.ui.label("Constant K:");
        let kr = modal_text_field(row, "edit.transform.constant_k", "Constant K", &mut state.values.constant_k_draft, Some("0.0"), 96.0);
        if kr.changed()
            && from_edit
            && let Some(k_op) = state.values.selected_k_op
            && let Ok(linear) = build_linear_scale_for_k(k_op, &state.values.constant_k_draft, &app.locale_preset)
        {
            apply_math_patch(draft_spec.as_mut(), None, Some(Some(linear)), None, intents);
        }
        if modal_secondary_btn(row, "edit.transform.hook_k", "Hook Constant", "Hook Constant") {
            state.values.hook_picker_open = !state.values.hook_picker_open;
        }
    });

    form.ui.add_space(4.0);
    form.horizontal_wrapped(|row| {
        row.ui.label("Error Propagation:");
        for (mode, slug, lbl) in [
            (ErrorPropagationMode::ReplicateEndpoints, "asymmetric", "Asymmetric Endpoints"),
            (ErrorPropagationMode::FirstOrderDeltaMethod, "delta", "Delta Method SE"),
        ] {
            if modal_radio_pill(row, &format!("edit.transform.error_propagation.{slug}"), lbl, cur_ep == mode) {
                if from_edit {
                    apply_math_patch(draft_spec.as_mut(), None, None, Some(mode), intents);
                } else {
                    state.values.standalone_error_propagation = mode;
                }
            }
        }
        if modal_secondary_btn(row, "edit.transform.error_propagation", "Toggle Error Prop", "Error Propagation") {
            let next = if cur_ep == ErrorPropagationMode::ReplicateEndpoints {
                ErrorPropagationMode::FirstOrderDeltaMethod
            } else {
                ErrorPropagationMode::ReplicateEndpoints
            };
            if from_edit {
                apply_math_patch(draft_spec.as_mut(), None, None, Some(next), intents);
            } else {
                state.values.standalone_error_propagation = next;
            }
        }
    });

    state.validation_error = validate_transform_k(state.values.selected_k_op, &state.values.constant_k_draft, &app.locale_preset);

    let y_preview = match (state.values.selected_k_op, cur_y) {
        (_, Some(p)) => format_math_transform_preset(p, &app.locale_preset),
        (Some(_), None) => String::from("Invalid Constant K"),
        (None, None) => String::from("Unchanged"),
    };
    let preview = format!(
        "Preview ({}): X \u{2192} {}, Y \u{2192} {} | Error: {}",
        ds.map_or("No sheet", |s| s.title.as_str()),
        cur_x.map_or_else(|| String::from("Unchanged"), |p| format_math_transform_preset(p, &app.locale_preset)),
        y_preview,
        format_error_propagation_mode(cur_ep),
    );
    form.ui.add_space(tokens.metrics.space_md);
    egui::Frame::new()
        .fill(tokens.surface_recessed)
        .stroke(Stroke::new(1.0, tokens.divider))
        .corner_radius(tokens.metrics.radius_md)
        .inner_margin(vec2(tokens.metrics.space_md, tokens.metrics.space_xs))
        .show(form.ui, |box_ui| {
            box_ui.add(egui::Label::new(RichText::new(preview).size(tokens.metrics.font_ui_small_pt).color(tokens.text_muted)).wrap());
        });
}

fn format_math_transform_preset(preset: MathTransformPreset, locale_preset: &crate::i18n::LocalePreset) -> String {
    match preset {
        MathTransformPreset::Ln => String::from("ln(u)"),
        MathTransformPreset::Log10 => String::from("log10(u)"),
        MathTransformPreset::Log2 => String::from("log2(u)"),
        MathTransformPreset::Exp10 => String::from("10^u"),
        MathTransformPreset::Exp => String::from("exp(u)"),
        MathTransformPreset::Reciprocal => String::from("1 / u"),
        MathTransformPreset::Sqrt => String::from("sqrt(u)"),
        MathTransformPreset::Square => String::from("u\u{00b2}"),
        MathTransformPreset::Logit => String::from("logit(u)"),
        MathTransformPreset::Probit => String::from("probit(u)"),
        MathTransformPreset::ArcsinSqrt => String::from("arcsin(sqrt(u))"),
        MathTransformPreset::LinearScale { slope, intercept } => {
            let s = format_localized_draft_f64(slope, locale_preset);
            let b = format_localized_draft_f64(intercept, locale_preset);
            if intercept.abs() < f64::EPSILON {
                format!("{s} \u{00d7} u")
            } else if (slope - 1.0).abs() < f64::EPSILON {
                format!("u + {b}")
            } else {
                format!("{s} \u{00d7} u + {b}")
            }
        }
        MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor } => {
            let unit = if (molar_unit_factor - 1.0).abs() < 1e-12 {
                "M"
            } else if (molar_unit_factor - 1e-3).abs() < 1e-12 {
                "mM"
            } else if (molar_unit_factor - 1e-6).abs() < 1e-15 {
                "\u{00b5}M"
            } else if (molar_unit_factor - 1e-9).abs() < 1e-18 {
                "nM"
            } else if (molar_unit_factor - 1e-12).abs() < 1e-21 {
                "pM"
            } else {
                return format!("\u{2212}log10(u \u{00d7} {})", format_localized_draft_f64(molar_unit_factor, locale_preset));
            };
            format!("{unit} \u{2192} \u{2212}log10[M]")
        }
    }
}

const fn format_error_propagation_mode(mode: ErrorPropagationMode) -> &'static str {
    match mode {
        ErrorPropagationMode::ReplicateEndpoints => "Asymmetric endpoints",
        ErrorPropagationMode::FirstOrderDeltaMethod => "Delta method SE",
    }
}

pub(super) fn render_inline_hook_picker(ui: &mut Ui, cx: &mut TransformModalCtx<'_>, tokens: &Tokens, meta: &mut FrameInspectMeta) {
    let app = cx.app;
    let from_edit = cx.from_edit;
    let state = &mut *cx.state;
    let intents = &mut *cx.intents;
    egui::Frame::new()
        .fill(tokens.surface_recessed)
        .stroke(Stroke::new(1.0, tokens.divider))
        .corner_radius(tokens.metrics.radius_md)
        .inner_margin(vec2(tokens.metrics.space_md, tokens.metrics.space_xs))
        .show(ui, |box_ui| {
            box_ui.label(RichText::new("Link Constant from Info Sheet:").strong().color(tokens.text_primary));
            let mut found = 0usize;
            for info in &app.document().info_sheets {
                for c in &info.constants {
                    if let Some(num) = c.value.as_finite_f64() {
                        let lbl = format!("{} -> {num}", c.name);
                        let r = choice_pill(box_ui, tokens, &lbl, false, true);
                        FormCtx::modal(box_ui, tokens, meta).record_modal(
                            &r,
                            &format!("edit.transform.hook_item.{found}"),
                            "menuitem",
                            &lbl,
                            None,
                            true,
                        );
                        found += 1;
                        if r.clicked() {
                            state.values.constant_k_draft = format_localized_draft_f64(num, &app.locale_preset);
                            state.values.hook_picker_open = false;
                            state.validation_error =
                                validate_transform_k(state.values.selected_k_op, &state.values.constant_k_draft, &app.locale_preset);
                            if from_edit
                                && let Some(k_op) = state.values.selected_k_op
                                && let Ok(linear) = build_linear_scale_for_k(k_op, &state.values.constant_k_draft, &app.locale_preset)
                            {
                                let mut draft_spec = app.canvas_dialogs.edit_params.draft.clone();
                                apply_math_patch(draft_spec.as_mut(), None, Some(Some(linear)), None, intents);
                            }
                        }
                    }
                }
            }
            if found == 0 {
                box_ui.label(
                    RichText::new("No numeric Info constants found in active document.")
                        .size(tokens.metrics.font_ui_small_pt)
                        .color(tokens.text_muted),
                );
            }
        });
}

pub(super) fn apply_math_patch(
    draft: Option<&mut AnalysisSpec>,
    new_x: Option<Option<MathTransformPreset>>,
    new_y: Option<Option<MathTransformPreset>>,
    new_ep: Option<ErrorPropagationMode>,
    intents: &mut PendingUiIntents,
) {
    let Some(spec) = draft else { return };
    if let AnalysisKind::Transform(TransformAnalysisSpec::Math { x_transform, y_transform, error_propagation, .. }) = &mut spec.kind {
        if let Some(x) = new_x {
            *x_transform = x;
        }
        if let Some(y) = new_y {
            *y_transform = y;
        }
        if let Some(ep) = new_ep {
            *error_propagation = ep;
        }
        intents.push(UiIntent::SetEditParamsDraft { spec: Box::new(spec.clone()) });
    }
}

pub(super) fn apply_standalone_pharmacology_preset(
    state: &mut TransformModalsEguiState,
    preset: Option<PharmacologyTransformPreset>,
    from_edit: bool,
) {
    state.values.standalone_pharmacology_preset = preset;
    // Kinetics presets (Lineweaver-Burk, Eadie-Hofstee, Hanes-Woolf, Scatchard) define both axes
    // directly; clear any prior X/Y presets (such as the tab-default `-log10[M]`) so they do not
    // silently stack on top of `1/S` or `V/S` (`N10-5`).
    if preset.is_some() {
        state.values.standalone_x_preset = None;
        state.values.standalone_y_preset = None;
    }
    if preset == Some(PharmacologyTransformPreset::LineweaverBurk) && !from_edit {
        state.create_new_graph = true;
    }
}

pub(super) fn apply_math_pharmacology_patch(
    draft: Option<&mut AnalysisSpec>,
    preset: Option<PharmacologyTransformPreset>,
    intents: &mut PendingUiIntents,
) {
    let Some(spec) = draft else { return };
    if let AnalysisKind::Transform(TransformAnalysisSpec::Math { x_transform, y_transform, pharmacology_preset, .. }) = &mut spec.kind {
        *pharmacology_preset = preset;
        if preset.is_some() {
            *x_transform = None;
            *y_transform = None;
        }
        intents.push(UiIntent::SetEditParamsDraft { spec: Box::new(spec.clone()) });
    }
}

pub(super) fn parse_math_slug(slug: &str) -> Option<MathTransformPreset> {
    match slug {
        "log10" => Some(MathTransformPreset::Log10),
        "ln" => Some(MathTransformPreset::Ln),
        "log2" => Some(MathTransformPreset::Log2),
        "exp10" => Some(MathTransformPreset::Exp10),
        "exp" => Some(MathTransformPreset::Exp),
        "reciprocal" => Some(MathTransformPreset::Reciprocal),
        "sqrt" => Some(MathTransformPreset::Sqrt),
        "square" => Some(MathTransformPreset::Square),
        "logit" => Some(MathTransformPreset::Logit),
        "probit" => Some(MathTransformPreset::Probit),
        "arcsin_sqrt" => Some(MathTransformPreset::ArcsinSqrt),
        "neg_log_m_mm" => Some(MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor: 1e-3 }),
        "neg_log_m_um" => Some(MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor: 1e-6 }),
        "neg_log_m_nm" => Some(MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor: 1e-9 }),
        "neg_log_m_pm" => Some(MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor: 1e-12 }),
        _ => None,
    }
}

pub(super) fn math_preset_to_slug(preset: MathTransformPreset) -> String {
    String::from(match preset {
        MathTransformPreset::Log10 => "log10",
        MathTransformPreset::Ln => "ln",
        MathTransformPreset::Log2 => "log2",
        MathTransformPreset::Exp10 => "exp10",
        MathTransformPreset::Exp => "exp",
        MathTransformPreset::Reciprocal => "reciprocal",
        MathTransformPreset::Sqrt => "sqrt",
        MathTransformPreset::Square => "square",
        MathTransformPreset::Logit => "logit",
        MathTransformPreset::Probit => "probit",
        MathTransformPreset::ArcsinSqrt => "arcsin_sqrt",
        MathTransformPreset::LinearScale { .. } => "affine_k",
        MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor } => {
            if (molar_unit_factor - 1e-3).abs() <= 1e-6 {
                "neg_log_m_mm"
            } else if (molar_unit_factor - 1e-9).abs() <= 1e-12 {
                "neg_log_m_nm"
            } else if (molar_unit_factor - 1e-12).abs() <= 1e-15 {
                "neg_log_m_pm"
            } else {
                "neg_log_m_um"
            }
        }
    })
}
