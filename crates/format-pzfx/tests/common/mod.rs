#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use curvebook_doc::{AnalysisKind, AnalysisSpec, ResultSheet};

pub use curvebook_format_core::test_support::encode_rgba_png;
pub use curvebook_format_pzfx::test_support::{PzfxTableBuilder, PzfxXmlBuilder};
pub use curvebook_testkit::TempDirGuard;

pub fn pzfx_doc(inner: &str) -> String {
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<PrismFile>{inner}</PrismFile>")
}

pub fn pzfx_tables(tables: &str) -> String {
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<PrismFile><TableSequence>{tables}</TableSequence></PrismFile>")
}

pub fn result_sheet_with_kind(id: &str, src: &str, kind: AnalysisKind) -> ResultSheet {
    ResultSheet::new(AnalysisSpec::new(id, src, kind).unwrap()).unwrap()
}
