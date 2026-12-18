//! Facade re-exporting [`curvebook_i18n`] plus command-catalog verification against
//! `curvebook-engine` and `UI_COMMANDS`.

pub use curvebook_i18n::*;

/// Verify the complete localization catalog, engine & UI command translations, regional presets,
/// placeholder tokens, and RTL/non-Latin scripts.
pub fn verify_untranslated_report() -> Result<String, String> {
    let engine_specs: Vec<_> = curvebook_engine::cmd::registry().specs().collect();
    if engine_specs.is_empty() {
        return Err(String::from("expected non-empty engine CommandSpec registry"));
    }
    if crate::menus::UI_COMMANDS.is_empty() {
        return Err(String::from("expected non-empty UiCommandSpec registry"));
    }
    let mut commands: Vec<(&str, &str)> = Vec::with_capacity(engine_specs.len() + crate::menus::UI_COMMANDS.len());
    commands.extend(engine_specs.iter().map(|spec| (spec.id, spec.label)));
    commands.extend(crate::menus::UI_COMMANDS.iter().map(|spec| (spec.id, spec.label)));
    curvebook_i18n::verify_untranslated_report_for_commands(&commands)
}

#[cfg(test)]
mod tests;
