use std::path::Path;

use curvebook_format::{DESC_DOCX, DESC_PPTX, FormatRegistry};

#[test]
fn format_registry_resolves_pptx_and_docx_descriptors() {
    let reg = FormatRegistry::default_registry();
    assert_eq!(reg.exporter_by_format("pptx").unwrap().descriptor(), DESC_PPTX);
    assert_eq!(reg.exporter_by_format(".PPTX").unwrap().descriptor(), DESC_PPTX);
    assert_eq!(reg.exporter_for_path(Path::new("slides/talk.pptx")).unwrap().descriptor(), DESC_PPTX);

    assert_eq!(reg.exporter_by_format("docx").unwrap().descriptor(), DESC_DOCX);
    assert_eq!(reg.exporter_by_format(".DOCX").unwrap().descriptor(), DESC_DOCX);
    assert_eq!(reg.exporter_for_path(Path::new("manuscript/report.docx")).unwrap().descriptor(), DESC_DOCX);
}
