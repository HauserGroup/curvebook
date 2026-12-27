use std::borrow::Cow;
use std::collections::BTreeMap;
use std::io::Write as IoWrite;

use curvebook_chart::SceneRasterImage;
use curvebook_doc::{MAX_IMAGE_DIM_PX, MAX_IMAGE_PIXELS};
use curvebook_math::SafeClamp;
use curvebook_palette::Rgba8;
use flate2::Compression;
use flate2::write::ZlibEncoder;

use super::{PdfColorSpace, PdfError, PdfExportOptions, write_pdf_stream_obj};

pub(super) struct PdfImageEntry<'a> {
    pub(super) asset_id: Cow<'a, str>,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) rgba: Option<&'a [u8]>,
    pub(super) rgba_hash2: u64,
    pub(super) rgba_len: usize,
    pub(super) color_space: PdfColorSpace,
    pub(super) color_stream: Vec<u8>,
    pub(super) smask_stream: Option<Vec<u8>>,
}

#[derive(Default)]
pub(super) struct PdfImageRegistry<'a> {
    pub(super) buckets: BTreeMap<(u32, u32, u64), Vec<usize>>,
    pub(super) entries: Vec<PdfImageEntry<'a>>,
}

fn fnv1a_64_salted(bytes: &[u8]) -> u64 {
    curvebook_chart::scene::fnv1a_64_step(0x9e37_79b9_7f4a_7c15, bytes)
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn convert_raster_chunk(pixels: &[[u8; 4]], color_space: PdfColorSpace, color_out: &mut Vec<u8>, mut alpha_out: Option<&mut Vec<u8>>) {
    for &[r, g, b, a] in pixels {
        match color_space {
            PdfColorSpace::Srgb => {
                color_out.extend_from_slice(&[r, g, b]);
            }
            PdfColorSpace::Grayscale => {
                let luma = 0.2126 * f64::from(r) + 0.7152 * f64::from(g) + 0.0722 * f64::from(b);
                color_out.push(luma.round().clamp_or_lo(0.0, 255.0) as u8);
            }
            PdfColorSpace::Cmyk => {
                let cmyk = Rgba8::rgb(r, g, b).to_cmyk();
                color_out.push((cmyk.c * 255.0).round().clamp_or_lo(0.0, 255.0) as u8);
                color_out.push((cmyk.m * 255.0).round().clamp_or_lo(0.0, 255.0) as u8);
                color_out.push((cmyk.y * 255.0).round().clamp_or_lo(0.0, 255.0) as u8);
                color_out.push((cmyk.k * 255.0).round().clamp_or_lo(0.0, 255.0) as u8);
            }
        }
        if let Some(alpha) = alpha_out.as_deref_mut() {
            alpha.push(a);
        }
    }
}

#[derive(Clone, Copy)]
struct RasterStreamEncodeSpec {
    color_space: PdfColorSpace,
    compress: bool,
    raw_color_bytes: usize,
    raw_alpha_bytes: usize,
    has_alpha: bool,
    cumulative_stream_bytes: usize,
    max_output_bytes: usize,
}

fn encode_raster_streams(rgba: &[u8], spec: RasterStreamEncodeSpec) -> Result<(Vec<u8>, Option<Vec<u8>>), PdfError> {
    let RasterStreamEncodeSpec { color_space, compress, raw_color_bytes, raw_alpha_bytes, has_alpha, cumulative_stream_bytes, max_output_bytes } =
        spec;
    let pixels = rgba.as_chunks::<4>().0;
    if !compress {
        let mut color_raw = Vec::with_capacity(raw_color_bytes);
        let mut alpha_raw = if has_alpha { Vec::with_capacity(raw_alpha_bytes) } else { Vec::new() };
        convert_raster_chunk(pixels, color_space, &mut color_raw, has_alpha.then_some(&mut alpha_raw));
        return Ok((color_raw, has_alpha.then_some(alpha_raw)));
    }

    const CHUNK_PIXELS: usize = 65_536;
    let color_channels = match color_space {
        PdfColorSpace::Srgb => 3_usize,
        PdfColorSpace::Grayscale => 1_usize,
        PdfColorSpace::Cmyk => 4_usize,
    };
    let mut color_encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    let mut alpha_encoder = has_alpha.then(|| ZlibEncoder::new(Vec::new(), Compression::default()));
    let mut color_chunk = Vec::with_capacity(CHUNK_PIXELS * color_channels);
    let mut alpha_chunk = if has_alpha { Vec::with_capacity(CHUNK_PIXELS) } else { Vec::new() };

    for batch in pixels.chunks(CHUNK_PIXELS) {
        color_chunk.clear();
        alpha_chunk.clear();
        convert_raster_chunk(batch, color_space, &mut color_chunk, has_alpha.then_some(&mut alpha_chunk));
        color_encoder.write_all(&color_chunk).map_err(|err| PdfError::CompressionFailed { message: err.to_string() })?;
        if let Some(enc) = alpha_encoder.as_mut() {
            enc.write_all(&alpha_chunk).map_err(|err| PdfError::CompressionFailed { message: err.to_string() })?;
        }
        let partial = color_encoder.get_ref().len().saturating_add(alpha_encoder.as_ref().map_or(0, |e| e.get_ref().len()));
        if cumulative_stream_bytes.saturating_add(partial) > max_output_bytes {
            return Err(PdfError::ResourceLimit { message: format!("PDF embedded image size exceeds maximum {max_output_bytes} bytes") });
        }
    }

    let color_stream = color_encoder.finish().map_err(|err| PdfError::CompressionFailed { message: err.to_string() })?;
    let smask_stream = alpha_encoder.map(|enc| enc.finish().map_err(|err| PdfError::CompressionFailed { message: err.to_string() })).transpose()?;
    Ok((color_stream, smask_stream))
}

impl<'a> PdfImageRegistry<'a> {
    pub(super) fn register(
        &mut self,
        raster: &'a SceneRasterImage,
        options: &PdfExportOptions,
        cumulative_stream_bytes: &mut usize,
        max_output_bytes: usize,
    ) -> Result<usize, PdfError> {
        self.register_inner(
            raster,
            Some(raster.rgba.as_slice()),
            Cow::Borrowed(raster.asset_id.as_str()),
            options,
            cumulative_stream_bytes,
            max_output_bytes,
        )
    }

    pub(super) fn register_ephemeral(
        &mut self,
        raster: &SceneRasterImage,
        options: &PdfExportOptions,
        cumulative_stream_bytes: &mut usize,
        max_output_bytes: usize,
    ) -> Result<usize, PdfError> {
        self.register_inner(raster, None, Cow::Owned(raster.asset_id.clone()), options, cumulative_stream_bytes, max_output_bytes)
    }

    fn register_inner(
        &mut self,
        raster: &SceneRasterImage,
        borrowed_rgba: Option<&'a [u8]>,
        asset_id: Cow<'a, str>,
        options: &PdfExportOptions,
        cumulative_stream_bytes: &mut usize,
        max_output_bytes: usize,
    ) -> Result<usize, PdfError> {
        let (w, h) = raster.pixel_size;
        if w == 0 || h == 0 {
            return Err(PdfError::InvalidScene { message: String::from("invalid raster image buffer for PDF XObject") });
        }
        if w > MAX_IMAGE_DIM_PX || h > MAX_IMAGE_DIM_PX {
            return Err(PdfError::ResourceLimit { message: format!("PDF raster image dimension {w}x{h} exceeds maximum {MAX_IMAGE_DIM_PX}px") });
        }
        let px_count_u64 = u64::from(w) * u64::from(h);
        if px_count_u64 > MAX_IMAGE_PIXELS {
            return Err(PdfError::ResourceLimit {
                message: format!("PDF raster image pixel count {px_count_u64} exceeds maximum {MAX_IMAGE_PIXELS}"),
            });
        }
        let px_count = (w as usize)
            .checked_mul(h as usize)
            .ok_or_else(|| PdfError::InvalidScene { message: String::from("PDF image dimensions overflow byte length") })?;
        let expected_len =
            px_count.checked_mul(4).ok_or_else(|| PdfError::InvalidScene { message: String::from("PDF image dimensions overflow byte length") })?;
        if raster.rgba.len() != expected_len {
            return Err(PdfError::InvalidScene { message: String::from("invalid raster image buffer for PDF XObject") });
        }
        let rgba_hash1 = raster.content_hash();
        let rgba_hash2 = if borrowed_rgba.is_none() { fnv1a_64_salted(&raster.rgba) } else { 0 };
        let bucket_key = (w, h, rgba_hash1);
        if let Some(candidates) = self.buckets.get(&bucket_key) {
            for &idx in candidates {
                if let Some(existing) = self.entries.get(idx)
                    && existing.asset_id.as_ref() == asset_id.as_ref()
                    && existing.width == w
                    && existing.height == h
                    && match (existing.rgba, borrowed_rgba) {
                        (Some(a), Some(b)) => a == b,
                        _ => {
                            existing.rgba.is_none()
                                && borrowed_rgba.is_none()
                                && existing.rgba_hash2 == rgba_hash2
                                && existing.rgba_len == raster.rgba.len()
                        }
                    }
                {
                    return Ok(idx);
                }
            }
        }

        let has_alpha = raster.rgba.as_chunks::<4>().0.iter().any(|&[_, _, _, a]| a < 255);
        let color_channels = match options.color_space {
            PdfColorSpace::Srgb => 3_usize,
            PdfColorSpace::Grayscale => 1_usize,
            PdfColorSpace::Cmyk => 4_usize,
        };
        let raw_color_bytes = px_count
            .checked_mul(color_channels)
            .ok_or_else(|| PdfError::ResourceLimit { message: format!("PDF image color buffer overflows limit {max_output_bytes}") })?;
        let raw_alpha_bytes = if has_alpha { px_count } else { 0_usize };
        let raw_total_bytes = raw_color_bytes
            .checked_add(raw_alpha_bytes)
            .ok_or_else(|| PdfError::ResourceLimit { message: format!("PDF image byte count overflows limit {max_output_bytes}") })?;
        if !options.compress_streams {
            let projected = cumulative_stream_bytes
                .checked_add(raw_total_bytes)
                .ok_or_else(|| PdfError::ResourceLimit { message: format!("PDF image stream byte count overflows limit {max_output_bytes}") })?;
            if projected > max_output_bytes {
                return Err(PdfError::ResourceLimit {
                    message: format!("PDF uncompressed image stream size exceeds maximum {max_output_bytes} bytes"),
                });
            }
        }

        let (color_stream, smask_stream) = encode_raster_streams(
            &raster.rgba,
            RasterStreamEncodeSpec {
                color_space: options.color_space,
                compress: options.compress_streams,
                raw_color_bytes,
                raw_alpha_bytes,
                has_alpha,
                cumulative_stream_bytes: *cumulative_stream_bytes,
                max_output_bytes,
            },
        )?;
        let added = color_stream.len().saturating_add(smask_stream.as_ref().map_or(0, Vec::len));
        *cumulative_stream_bytes = cumulative_stream_bytes
            .checked_add(added)
            .ok_or_else(|| PdfError::ResourceLimit { message: format!("PDF image stream byte count overflows limit {max_output_bytes}") })?;
        if *cumulative_stream_bytes > max_output_bytes {
            return Err(PdfError::ResourceLimit { message: format!("PDF embedded image size exceeds maximum {max_output_bytes} bytes") });
        }

        let idx = self.entries.len();
        self.entries.push(PdfImageEntry {
            asset_id,
            width: w,
            height: h,
            rgba: borrowed_rgba,
            rgba_hash2,
            rgba_len: raster.rgba.len(),
            color_space: options.color_space,
            color_stream,
            smask_stream,
        });
        self.buckets.entry(bucket_key).or_default().push(idx);
        Ok(idx)
    }
}

pub(super) fn write_pdf_image_objects(
    pdf: &mut Vec<u8>,
    offsets: &mut [usize],
    entry: &PdfImageEntry<'_>,
    im_id: usize,
    smask_id: Option<usize>,
    filter_tag: &str,
) {
    let cs_name = match entry.color_space {
        PdfColorSpace::Srgb => "DeviceRGB",
        PdfColorSpace::Grayscale => "DeviceGray",
        PdfColorSpace::Cmyk => "DeviceCMYK",
    };
    let smask_tag = match smask_id {
        Some(sid) => format!(" /SMask {sid} 0 R"),
        None => String::new(),
    };
    let header = format!(
        "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /{cs_name} /BitsPerComponent 8{filter_tag}{smask_tag} /Length {} >>\nstream\n",
        entry.width,
        entry.height,
        entry.color_stream.len()
    );
    write_pdf_stream_obj(pdf, offsets, im_id, &header, &entry.color_stream);

    if let (Some(sid), Some(smask_bytes)) = (smask_id, entry.smask_stream.as_ref()) {
        let sheader = format!(
            "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceGray /BitsPerComponent 8{filter_tag} /Length {} >>\nstream\n",
            entry.width,
            entry.height,
            smask_bytes.len()
        );
        write_pdf_stream_obj(pdf, offsets, sid, &sheader, smask_bytes);
    }
}
