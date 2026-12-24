//! Transform Values (math / pharmacology presets, constant K, error propagation, hook picker) modal body.

use curvebook_doc::{AnalysisKind, AnalysisSpec, ErrorPropagationMode, MathTransformPreset, PharmacologyTransformPreset, TransformAnalysisSpec};
use egui::{RichText, Stroke, Ui, vec2};

use crate::grid_view::{format_localized_draft_f64, parse_localized_number_input};
use crate::i18n::tr;

use super::super::form_ctx::{FormCtx, RadioItem};
use super::super::ui_kit::{ButtonSpec, ModalUnderlineTabSpec, ghost_button, modal_underline_tab_bar};
use super::super::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use super::helpers::{TransformModalCtx, modal_secondary_btn, modal_text_field};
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

    let current_mode_tab = usize::from(state.values.pharmacology_mode || cur_pharm.is_some());
    let mode_tabs = [
        ModalUnderlineTabSpec::new("edit.transform.mode.standard", "Standard Functions"),
        ModalUnderlineTabSpec::new("edit.transform.mode.pharmacology", "Pharmacology & Kinetics"),
    ];
    if let Some(tab_idx) = modal_underline_tab_bar(form.ui, tokens, form.meta, &mode_tabs, current_mode_tab, form.z_layer) {
        if tab_idx == 0 {
            state.values.pharmacology_mode = false;
            state.values.standalone_pharmacology_preset = None;
            if !from_edit && state.values.pharmacology_seeded_x && state.values.standalone_x_preset.as_deref() == Some("neg_log_m_um") {
                state.values.standalone_x_preset = None;
            }
            state.values.pharmacology_seeded_x = false;
            if from_edit {
                apply_math_pharmacology_patch(draft_spec.as_mut(), None, intents);
            }
        } else {
            state.values.pharmacology_mode = true;
            // Never overwrite an existing X transform when opening the Pharmacology tab (`CB-1914`);
            // only seed the default `-log10[M]` preset in fresh standalone mode when X is unset, and
            // undo that seed if the user switches back to Standard Functions.
            if !from_edit && cur_pharm.is_none() && cur_x.is_none() && state.values.standalone_x_preset.is_none() {
                state.values.standalone_x_preset = Some(String::from("neg_log_m_um"));
                state.values.pharmacology_seeded_x = true;
            }
        }
    }

    if state.values.pharmacology_mode || cur_pharm.is_some() {
        render_pharmacology_section(form, cur_pharm, from_edit, state, draft_spec.as_mut(), intents);
    }

    form.ui.add_space(tokens.metrics.space_xs);
    // Transform X choices (`edit.transform.x_transform`).
    form.section_title("Transform X values");
    let x_items = [
        RadioItem::new("edit.transform.x_transform.none", "None", ("none", None)),
        RadioItem::new("edit.transform.x_transform.log10", "log10(X)", ("log10", Some(MathTransformPreset::Log10))),
        RadioItem::new("edit.transform.x_transform.ln", "ln(X)", ("ln", Some(MathTransformPreset::Ln))),
        RadioItem::new("edit.transform.x_transform.exp10", "10^X", ("exp10", Some(MathTransformPreset::Exp10))),
        RadioItem::new(
            "edit.transform.x_transform.neg_log_m_um",
            "uM -> -log10[M]",
            ("neg_log_m_um", Some(MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor: 1e-6 })),
        ),
        RadioItem::new(
            "edit.transform.x_transform.neg_log_m_nm",
            "nM -> -log10[M]",
            ("neg_log_m_nm", Some(MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor: 1e-9 })),
        ),
    ];
    if let Some((slug, preset_opt)) = form.radio_grid(x_items, |(_, p)| cur_x == *p) {
        state.values.pharmacology_seeded_x = false;
        if from_edit {
            apply_math_patch(draft_spec.as_mut(), Some(preset_opt), None, None, intents);
        } else {
            state.values.standalone_x_preset = (slug != "none").then(|| slug.to_owned());
        }
    }
    if modal_secondary_btn(form, "edit.transform.x_transform", "Cycle X Transform", "Transform X") {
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

    form.ui.add_space(tokens.metrics.space_md);
    // Transform Y choices (`edit.transform.y_transform`).
    form.section_title("Transform Y values");
    let y_items = [
        RadioItem::new("edit.transform.y_transform.none", "None", ("none", None)),
        RadioItem::new("edit.transform.y_transform.log10", "log10(Y)", ("log10", Some(MathTransformPreset::Log10))),
        RadioItem::new("edit.transform.y_transform.ln", "ln(Y)", ("ln", Some(MathTransformPreset::Ln))),
        RadioItem::new("edit.transform.y_transform.log2", "log2(Y)", ("log2", Some(MathTransformPreset::Log2))),
        RadioItem::new("edit.transform.y_transform.exp10", "10^Y", ("exp10", Some(MathTransformPreset::Exp10))),
        RadioItem::new("edit.transform.y_transform.reciprocal", "1/Y", ("reciprocal", Some(MathTransformPreset::Reciprocal))),
        RadioItem::new("edit.transform.y_transform.sqrt", "sqrt(Y)", ("sqrt", Some(MathTransformPreset::Sqrt))),
        RadioItem::new("edit.transform.y_transform.logit", "logit(Y)", ("logit", Some(MathTransformPreset::Logit))),
        RadioItem::new("edit.transform.y_transform.affine_k", "Y + K", ("affine_k", None)),
        RadioItem::new("edit.transform.y_transform.multiply_k", "Y * K", ("multiply_k", None)),
        RadioItem::new("edit.transform.y_transform.divide_k", "Y / K", ("divide_k", None)),
    ];
    if let Some((slug, preset_opt)) = form.radio_grid(y_items, |&(slug, preset_opt)| match ConstantKOp::from_slug(slug) {
        Some(k_op) => active_k_op == Some(k_op),
        None => active_k_op.is_none() && cur_y == preset_opt,
    }) {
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
    if modal_secondary_btn(form, "edit.transform.y_transform", "Cycle Y Transform", "Transform Y") {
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

    form.ui.add_space(tokens.metrics.space_xs);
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
        if modal_secondary_btn(row, "edit.transform.hook_k", "Insert Constant", "Insert Constant Value") {
            state.values.hook_picker_open = !state.values.hook_picker_open;
        }
    });
    if state.values.hook_picker_open {
        form.ui.add_space(tokens.metrics.space_xs);
        render_inline_hook_picker(form.ui, cx, form.tokens, form.meta);
        // Reborrow `state` / `intents` after passing `cx` to `render_inline_hook_picker`.
    }
    render_error_prop_and_preview(form, cx, (cur_x, cur_y, cur_ep), draft_spec.as_mut());
}

fn render_error_prop_and_preview(
    form: &mut FormCtx<'_>,
    cx: &mut TransformModalCtx<'_>,
    (cur_x, cur_y, cur_ep): (Option<MathTransformPreset>, Option<MathTransformPreset>, ErrorPropagationMode),
    mut draft_spec: Option<&mut AnalysisSpec>,
) {
    let tokens = form.tokens;
    let from_edit = cx.from_edit;
    let ds = cx.ds;
    let locale_preset = &cx.app.locale_preset;
    let state = &mut *cx.state;
    let intents = &mut *cx.intents;
    form.ui.add_space(tokens.metrics.space_xs);
    form.ui.label("Error Propagation:");
    let ep_items = [
        RadioItem::new("edit.transform.error_propagation.asymmetric", "Asymmetric Endpoints", ErrorPropagationMode::ReplicateEndpoints),
        RadioItem::new("edit.transform.error_propagation.delta", "Delta Method SE", ErrorPropagationMode::FirstOrderDeltaMethod),
    ];
    if let Some(mode) = form.radio_grid(ep_items, |&m| cur_ep == m) {
        if from_edit {
            apply_math_patch(draft_spec.as_deref_mut(), None, None, Some(mode), intents);
        } else {
            state.values.standalone_error_propagation = mode;
        }
    }
    if modal_secondary_btn(form, "edit.transform.error_propagation", "Toggle Error Prop", "Error Propagation") {
        let next = if cur_ep == ErrorPropagationMode::ReplicateEndpoints {
            ErrorPropagationMode::FirstOrderDeltaMethod
        } else {
            ErrorPropagationMode::ReplicateEndpoints
        };
        if from_edit {
            apply_math_patch(draft_spec, None, None, Some(next), intents);
        } else {
            state.values.standalone_error_propagation = next;
        }
    }

    state.validation_error = validate_transform_k(state.values.selected_k_op, &state.values.constant_k_draft, locale_preset);

    let y_preview = match (state.values.selected_k_op, cur_y) {
        (_, Some(p)) => format_math_transform_preset(p, locale_preset),
        (Some(_), None) => String::from("Invalid Constant K"),
        (None, None) => String::from("Unchanged"),
    };
    let preview = format!(
        "Preview ({}): X \u{2192} {}, Y \u{2192} {} | Error: {}",
        ds.map_or("No sheet", |s| s.title.as_str()),
        cur_x.map_or_else(|| String::from("Unchanged"), |p| format_math_transform_preset(p, locale_preset)),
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

fn render_pharmacology_section(
    form: &mut FormCtx<'_>,
    cur_pharm: Option<PharmacologyTransformPreset>,
    from_edit: bool,
    state: &mut TransformModalsEguiState,
    draft_spec: Option<&mut AnalysisSpec>,
    intents: &mut PendingUiIntents,
) {
    let tokens = form.tokens;
    form.ui.add_space(tokens.metrics.space_xs);
    form.section_title(tr(tokens.locale, "transform.pharmacology.kinetics_heading"));
    let pharm_items = [
        RadioItem::new("edit.transform.pharmacology.none", "None (use X/Y above)", None),
        RadioItem::new(
            "edit.transform.pharmacology.lineweaver_burk",
            tr(tokens.locale, "transform.pharmacology.lineweaver_burk"),
            Some(PharmacologyTransformPreset::LineweaverBurk),
        ),
        RadioItem::new("edit.transform.pharmacology.eadie_hofstee", "Eadie-Hofstee (Y/X vs Y)", Some(PharmacologyTransformPreset::EadieHofstee)),
        RadioItem::new("edit.transform.pharmacology.hanes_woolf", "Hanes-Woolf (X vs X/Y)", Some(PharmacologyTransformPreset::HanesWoolf)),
        RadioItem::new("edit.transform.pharmacology.scatchard", "Scatchard (Y vs Y/X)", Some(PharmacologyTransformPreset::Scatchard)),
    ];
    if let Some(preset) = form.radio_grid(pharm_items, |p| cur_pharm == *p) {
        apply_standalone_pharmacology_preset(state, preset, from_edit);
        if from_edit {
            apply_math_pharmacology_patch(draft_spec, preset, intents);
        }
    }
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
            box_ui.label(RichText::new("Insert Constant Value from Info Sheet (snapshot):").strong().color(tokens.text_primary));
            let mut found = 0usize;
            for info in &app.document().info_sheets {
                for c in &info.constants {
                    if let Some(num) = c.value.as_finite_f64() {
                        let lbl = format!("{} -> {num}", c.name);
                        let (r_opt, clicked) =
                            ghost_button(box_ui, tokens, None, ButtonSpec { height: tokens.metrics.min_hit_target_pt, ..ButtonSpec::new(&lbl) });
                        if let Some(r) = r_opt.as_ref() {
                            FormCtx::modal(box_ui, tokens, meta).record_modal(
                                r,
                                &format!("edit.transform.hook_item.{found}"),
                                "menuitem",
                                &lbl,
                                None,
                                true,
                            );
                        }
                        found += 1;
                        if clicked {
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
        state.values.selected_k_op = None;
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
