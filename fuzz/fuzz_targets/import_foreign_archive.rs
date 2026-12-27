#![no_main]

use std::sync::OnceLock;

use curvebook_format::{FormatKind, FormatRegistry, ImportOptions};
use libfuzzer_sys::fuzz_target;

static REGISTRY: OnceLock<FormatRegistry> = OnceLock::new();

fuzz_target!(|data: &[u8]| {
    let registry = REGISTRY.get_or_init(FormatRegistry::default_registry);
    let opts = ImportOptions::default();
    for desc in registry.supported_import_formats() {
        // `pzfx` and `xlsx` have dedicated fuzz targets (`import_pzfx`, `import_xlsx`).
        if desc.kind == FormatKind::ForeignProject
            && desc.id != "pzfx"
            && desc.id != "xlsx"
            && let Some(importer) = registry.importer_by_format(desc.id)
        {
            let _ = importer.import_bytes(data, &opts);
        }
    }
});
