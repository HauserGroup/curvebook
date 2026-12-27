//! OOXML workbook (`.xlsx`) importer and clean-room ECMA-376 `.pptx`/`.docx` package writers.
//!
//! Layer L3 format crate. Governing spec: `docs/file-formats.md`.
#![forbid(unsafe_code)]
#![doc(test(attr(forbid(unsafe_code))))]
#![deny(clippy::indexing_slicing)]

pub mod ooxml;
pub mod xlsx;

pub use ooxml::{
    DocxDocumentInput, DocxExportOptions, DocxItem, DocxTable, DocxTextRun, EMU_PER_INCH, EMU_PER_POINT, MAX_OOXML_MEDIA_BYTES,
    MAX_OOXML_OUTPUT_BYTES, MAX_OOXML_PARTS, OoxmlFigure, OoxmlFigureImage, OoxmlVectorFormat, PptxExportOptions, PptxSlide, PptxSlideSize,
    export_docx_bytes, export_pptx_bytes,
};
pub use xlsx::{
    XlsxDefinedNameInfo, XlsxExtractOptions, XlsxExtractedGrid, XlsxImportOptions, XlsxSheetInfo, XlsxTableInfo, XlsxWorkbookTargets,
    extract_xlsx_typed_grid, import_xlsx_bytes, import_xlsx_bytes_preview_with_options, import_xlsx_bytes_with_options, inspect_xlsx_targets,
    list_xlsx_sheets,
};
