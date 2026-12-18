#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

mod pzfx_builder;

use std::io::Cursor;

use curvebook_doc::{AnalysisKind, AnalysisSpec, ResultSheet};
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};

pub use curvebook_testkit::TempDirGuard;
pub use pzfx_builder::{PzfxTableBuilder, PzfxXmlBuilder};

pub fn pzfx_doc(inner: &str) -> String {
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<PrismFile>{inner}</PrismFile>")
}

pub fn pzfx_tables(tables: &str) -> String {
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<PrismFile><TableSequence>{tables}</TableSequence></PrismFile>")
}

pub fn encode_rgba_png(w: u32, h: u32) -> Vec<u8> {
    let mut out = Vec::new();
    let img = DynamicImage::ImageRgba8(RgbaImage::from_fn(w, h, |x, y| {
        Rgba([(x * 40) as u8, (y * 55) as u8, 200, if (x + y).is_multiple_of(2) { 255 } else { 128 }])
    }));
    img.write_to(&mut Cursor::new(&mut out), ImageFormat::Png).unwrap();
    out
}

pub fn result_sheet_with_kind(id: &str, src: &str, kind: AnalysisKind) -> ResultSheet {
    ResultSheet::new(AnalysisSpec::new(id, src, kind).unwrap()).unwrap()
}
