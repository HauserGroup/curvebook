#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

mod external_archive_builder;

use std::io::{Cursor, Write};

use curvebook_format_core::ZipWriter;
use flate2::Compression;
use flate2::write::DeflateEncoder;
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};

pub use external_archive_builder::{ExternalArchiveZipBuilder, prism_fdr_mc, prism_mc, prism_pairwise_result, prism_post_test_params, prism_stat_mc};

pub fn build_zip_entries(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = ZipWriter::new();
    for (name, bytes) in entries {
        writer.add_file(name, bytes.to_vec()).unwrap();
    }
    writer.finish().unwrap()
}

pub struct RawZipEntry<'a> {
    pub cd_name: &'a [u8],
    pub local_name: Option<&'a [u8]>,
    pub flags: u16,
    pub method: u16,
    pub crc: Option<u32>,
    pub declared_compressed: Option<u32>,
    pub declared_uncompressed: Option<u32>,
    pub payload: &'a [u8],
    pub compressed_override: Option<Vec<u8>>,
}

impl<'a> RawZipEntry<'a> {
    pub fn stored(name: &'a [u8], payload: &'a [u8]) -> Self {
        Self {
            cd_name: name,
            local_name: None,
            flags: 0x0800,
            method: 0,
            crc: None,
            declared_compressed: None,
            declared_uncompressed: None,
            payload,
            compressed_override: None,
        }
    }

    pub fn deflated(name: &'a [u8], payload: &'a [u8]) -> Self {
        Self { method: 8, ..Self::stored(name, payload) }
    }
}

fn deflate_raw(data: &[u8]) -> Vec<u8> {
    let mut encoder = DeflateEncoder::new(Vec::new(), Compression::best());
    encoder.write_all(data).unwrap();
    encoder.finish().unwrap()
}

fn push_u16s(out: &mut Vec<u8>, vals: &[u16]) {
    for v in vals {
        out.extend_from_slice(&v.to_le_bytes());
    }
}

fn push_u32s(out: &mut Vec<u8>, vals: &[u32]) {
    for v in vals {
        out.extend_from_slice(&v.to_le_bytes());
    }
}

pub fn build_raw_zip(entries: &[RawZipEntry<'_>], eocd_comment: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut cd = Vec::with_capacity(entries.len());

    for e in entries {
        let local_off = u32::try_from(out.len()).unwrap();
        let comp = match &e.compressed_override {
            Some(buf) => buf.clone(),
            None if e.method == 8 => deflate_raw(e.payload),
            None => e.payload.to_vec(),
        };
        let crc = e.crc.unwrap_or_else(|| crc32fast::hash(e.payload));
        let comp_len = e.declared_compressed.unwrap_or_else(|| u32::try_from(comp.len()).unwrap());
        let uncomp_len = e.declared_uncompressed.unwrap_or_else(|| u32::try_from(e.payload.len()).unwrap());
        let local_name = e.local_name.unwrap_or(e.cd_name);

        push_u32s(&mut out, &[0x0403_4b50]);
        push_u16s(&mut out, &[20, e.flags, e.method, 0, 0x0021]);
        push_u32s(&mut out, &[crc, comp_len, uncomp_len]);
        push_u16s(&mut out, &[u16::try_from(local_name.len()).unwrap(), 0]);
        out.extend_from_slice(local_name);
        out.extend_from_slice(&comp);
        cd.push((e.cd_name, e.flags, e.method, crc, comp_len, uncomp_len, local_off));
    }

    let cd_offset = u32::try_from(out.len()).unwrap();
    for &(name, flags, method, crc, comp_len, uncomp_len, local_off) in &cd {
        push_u32s(&mut out, &[0x0201_4b50]);
        push_u16s(&mut out, &[0x0314, 20, flags, method, 0, 0x0021]);
        push_u32s(&mut out, &[crc, comp_len, uncomp_len]);
        push_u16s(&mut out, &[u16::try_from(name.len()).unwrap()]);
        out.extend_from_slice(&[0_u8; 12]);
        push_u32s(&mut out, &[local_off]);
        out.extend_from_slice(name);
    }
    let cd_size = u32::try_from(out.len()).unwrap() - cd_offset;
    let count = u16::try_from(cd.len()).unwrap();
    push_u32s(&mut out, &[0x0605_4b50, 0]);
    push_u16s(&mut out, &[count, count]);
    push_u32s(&mut out, &[cd_size, cd_offset]);
    push_u16s(&mut out, &[u16::try_from(eocd_comment.len()).unwrap()]);
    out.extend_from_slice(eocd_comment);
    out
}

pub fn encode_rgba_png(w: u32, h: u32) -> Vec<u8> {
    let mut out = Vec::new();
    let img = DynamicImage::ImageRgba8(RgbaImage::from_fn(w, h, |x, y| {
        Rgba([(x * 40) as u8, (y * 55) as u8, 200, if (x + y).is_multiple_of(2) { 255 } else { 128 }])
    }));
    img.write_to(&mut Cursor::new(&mut out), ImageFormat::Png).unwrap();
    out
}
