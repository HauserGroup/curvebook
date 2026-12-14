//! Live text-field buffer synchronization for `import_paste.input.*` controls.

use crate::UiApp;
use crate::i18n::LocalePreset;

/// Synchronize live `text_field_buffers` edits for `import_paste.input.*` into unified `app.grid.import`
/// and `app.grid.import_reshape`.
pub fn on_text_field_changed(app: &mut UiApp, field_id: &str, text: &str) {
    if !field_id.starts_with("import_paste.input.") {
        return;
    }
    apply_single_text_field(app, field_id, text);
    app.grid.import.touch();
}

pub(crate) fn sync_text_buffers_into_state(app: &mut UiApp) {
    let entries: Vec<(String, String)> = app
        .interaction
        .text_field_buffers
        .iter()
        .filter(|(k, _)| k.starts_with("import_paste.input."))
        .map(|(k, v)| (k.clone(), v.text.clone()))
        .collect();
    for (wid, text) in entries {
        apply_single_text_field(app, &wid, &text);
    }
}

fn apply_single_text_field(app: &mut UiApp, wid: &str, text: &str) {
    match wid {
        "import_paste.input.title" => app.grid.import_reshape.title = text.to_owned(),
        "import_paste.input.x_title" => app.grid.import_reshape.x_title = text.to_owned(),
        "import_paste.input.csv" => {
            app.grid.import.raw_text = text.to_owned();
            app.grid.import_reshape.tidy_csv = text.to_owned();
        }
        "import_paste.input.path" => {
            app.grid.import.file_path = text.to_owned();
        }
        "import_paste.input.plate_values" => {
            if text.trim().is_empty() {
                app.grid.import_reshape.plate_values.clear();
            } else {
                let mut preset = LocalePreset::period_comma("en-US");
                preset.decimal_separator = app.grid.import_reshape.decimal_separator;
                if let Ok(vals) = super::reshape::parse_plate_values_text_with_locale(text, &preset) {
                    app.grid.import_reshape.plate_values = vals;
                }
            }
        }
        "import_paste.input.group_col" => app.grid.import_reshape.group_col = text.to_owned(),
        "import_paste.input.value_col" => app.grid.import_reshape.value_col = text.to_owned(),
        "import_paste.input.x_col" => app.grid.import_reshape.x_col = (!text.trim().is_empty()).then(|| text.trim().to_owned()),
        "import_paste.input.replicate_col" => app.grid.import_reshape.replicate_col = (!text.trim().is_empty()).then(|| text.trim().to_owned()),
        "import_paste.input.excluded_col" => app.grid.import_reshape.excluded_col = (!text.trim().is_empty()).then(|| text.trim().to_owned()),
        "import_paste.input.filter_pattern" => app.grid.import.filter_pattern = text.to_owned(),
        "import_paste.input.exclude_predicate" => app.grid.import.exclude_predicate = text.to_owned(),
        "import_paste.input.link_id" => app.grid.import.link_id = text.to_owned(),
        "import_paste.input.notes" => app.grid.import.provenance_note = text.to_owned(),
        _ => {}
    }
}
