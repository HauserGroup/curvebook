//! Shared Open Packaging Conventions (OPC, ECMA-376 Part 2) writer and XML helpers
//! for deterministic `.pptx` and `.docx` package generation.

use std::borrow::Cow;
use std::collections::BTreeMap;

use super::OoxmlFigureImage;
use curvebook_format_core::error::FormatError;
use curvebook_format_core::xml::{XmlWriter, is_valid_xml10_char};
use curvebook_format_core::zip::{ZipLimits, ZipWriter};

/// Fixed ISO-8601 timestamp used in `docProps/core.xml` for deterministic output.
pub(crate) const FIXED_OOXML_TIMESTAMP: &str = "2026-01-01T00:00:00Z";

/// Default maximum number of parts permitted in a generated OOXML package.
pub const MAX_OOXML_PARTS: usize = 2_048;

/// Default maximum cumulative uncompressed payload bytes in a generated OOXML package (64 MiB).
pub const MAX_OOXML_OUTPUT_BYTES: usize = 64 * 1024 * 1024;

/// Maximum byte size permitted for a single embedded figure media asset (32 MiB).
pub const MAX_OOXML_MEDIA_BYTES: usize = 32 * 1024 * 1024;

pub(crate) const CT_RELS: &str = "application/vnd.openxmlformats-package.relationships+xml";
pub(crate) const CT_XML: &str = "application/xml";
pub(crate) const CT_PNG: &str = "image/png";
pub(crate) const CT_SVG: &str = "image/svg+xml";
pub(crate) const CT_EMF: &str = "image/x-emf";
pub(crate) const CT_CORE_PROPS: &str = "application/vnd.openxmlformats-package.core-properties+xml";
pub(crate) const CT_EXTENDED_PROPS: &str = "application/vnd.openxmlformats-officedocument.extended-properties+xml";

pub(crate) const REL_OFFICE_DOC: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument";
pub(crate) const REL_CORE_PROPS: &str = "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties";
pub(crate) const REL_EXTENDED_PROPS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/extended-properties";
pub(crate) const REL_IMAGE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image";

/// Strip characters illegal in XML 1.0 §2.2 (`Char` production) while keeping valid Unicode and
/// XML whitespace (`\t`, `\n`, `\r`).
#[must_use]
pub(crate) fn sanitize_xml10_text(input: &str) -> Cow<'_, str> {
    if input.chars().all(is_valid_xml10_char) {
        Cow::Borrowed(input)
    } else {
        Cow::Owned(input.chars().filter(|&ch| is_valid_xml10_char(ch)).collect())
    }
}

/// Thin sanitizing OOXML XML 1.0 writer backed by [`XmlWriter`].
///
/// Strips illegal XML 1.0 §2.2 characters from attribute values and character data before
/// delegating strict element/attribute-name validation and open-tag matching to [`XmlWriter`].
pub(crate) struct OoxmlXmlWriter {
    inner: XmlWriter,
}

impl OoxmlXmlWriter {
    pub(crate) fn new() -> Result<Self, FormatError> {
        let mut inner = XmlWriter::new();
        inner.write_xml_declaration_with_standalone(true)?;
        Ok(Self { inner })
    }

    pub(crate) fn start(&mut self, tag: &str, attrs: &[(&str, &str)]) -> Result<(), FormatError> {
        if attrs.iter().all(|&(_, val)| val.chars().all(is_valid_xml10_char)) {
            self.inner.start_element(tag, attrs)
        } else {
            let owned: Vec<(&str, Cow<'_, str>)> = attrs.iter().map(|&(k, v)| (k, sanitize_xml10_text(v))).collect();
            let refs: Vec<(&str, &str)> = owned.iter().map(|(k, v)| (*k, v.as_ref())).collect();
            self.inner.start_element(tag, &refs)
        }
    }

    pub(crate) fn empty(&mut self, tag: &str, attrs: &[(&str, &str)]) -> Result<(), FormatError> {
        if attrs.iter().all(|&(_, val)| val.chars().all(is_valid_xml10_char)) {
            self.inner.empty_element(tag, attrs)
        } else {
            let owned: Vec<(&str, Cow<'_, str>)> = attrs.iter().map(|&(k, v)| (k, sanitize_xml10_text(v))).collect();
            let refs: Vec<(&str, &str)> = owned.iter().map(|(k, v)| (*k, v.as_ref())).collect();
            self.inner.empty_element(tag, &refs)
        }
    }

    pub(crate) fn text_elem(&mut self, tag: &str, attrs: &[(&str, &str)], content: &str) -> Result<(), FormatError> {
        let clean = sanitize_xml10_text(content);
        if attrs.iter().all(|&(_, val)| val.chars().all(is_valid_xml10_char)) {
            self.inner.text_element(tag, attrs, clean.as_ref())
        } else {
            let owned: Vec<(&str, Cow<'_, str>)> = attrs.iter().map(|&(k, v)| (k, sanitize_xml10_text(v))).collect();
            let refs: Vec<(&str, &str)> = owned.iter().map(|(k, v)| (*k, v.as_ref())).collect();
            self.inner.text_element(tag, &refs, clean.as_ref())
        }
    }

    pub(crate) fn end(&mut self, tag: &str) -> Result<(), FormatError> {
        self.inner.end_element_named(tag)
    }

    pub(crate) fn into_bytes(self) -> Result<Vec<u8>, FormatError> {
        self.inner.finish_bytes()
    }
}

/// One relationship entry inside an OPC `.rels` part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OpcRelationship {
    pub(crate) id: String,
    pub(crate) rel_type: String,
    pub(crate) target: String,
}

impl OpcRelationship {
    pub(crate) fn new(id: impl Into<String>, rel_type: impl Into<String>, target: impl Into<String>) -> Self {
        Self { id: id.into(), rel_type: rel_type.into(), target: target.into() }
    }
}

/// Serialize a list of relationships into an ECMA-376 `.rels` XML part.
pub(crate) fn build_rels_xml(rels: &[OpcRelationship]) -> Result<Vec<u8>, FormatError> {
    let mut w = OoxmlXmlWriter::new()?;
    w.start("Relationships", &[("xmlns", "http://schemas.openxmlformats.org/package/2006/relationships")])?;
    for rel in rels {
        w.empty("Relationship", &[("Id", &rel.id), ("Type", &rel.rel_type), ("Target", &rel.target)])?;
    }
    w.end("Relationships")?;
    w.into_bytes()
}

/// Deterministic OPC package builder with strict part-count and byte-size bounds.
pub(crate) struct OpcPackage {
    parts: BTreeMap<String, Vec<u8>>,
    default_types: BTreeMap<String, String>,
    override_types: BTreeMap<String, String>,
    root_rels: Vec<OpcRelationship>,
    total_bytes: usize,
    max_parts: usize,
    max_total_bytes: usize,
}

struct MediaTarget<'a> {
    media_dir: &'a str,
    rel_prefix: &'a str,
    media_counter: &'a mut usize,
    next_rel_num: &'a mut usize,
    rels: &'a mut Vec<OpcRelationship>,
}

impl OpcPackage {
    pub(crate) fn new(max_parts: usize, max_total_bytes: usize) -> Result<Self, FormatError> {
        if max_parts == 0 || max_parts > MAX_OOXML_PARTS {
            return Err(FormatError::ExportRefused { reason: format!("OOXML max_parts {max_parts} is outside allowed range 1..={MAX_OOXML_PARTS}") });
        }
        if max_total_bytes == 0 || max_total_bytes > MAX_OOXML_OUTPUT_BYTES {
            return Err(FormatError::ExportRefused {
                reason: format!("OOXML max_total_bytes {max_total_bytes} is outside allowed range 1..={MAX_OOXML_OUTPUT_BYTES}"),
            });
        }
        let mut default_types = BTreeMap::new();
        default_types.insert(String::from("rels"), String::from(CT_RELS));
        default_types.insert(String::from("xml"), String::from(CT_XML));
        Ok(Self {
            parts: BTreeMap::new(),
            default_types,
            override_types: BTreeMap::new(),
            root_rels: Vec::new(),
            total_bytes: 0,
            max_parts,
            max_total_bytes,
        })
    }

    pub(crate) fn register_default_type(&mut self, ext: &str, content_type: &str) {
        self.default_types.insert(ext.to_ascii_lowercase(), content_type.to_owned());
    }

    pub(crate) fn add_root_rel(&mut self, rel: OpcRelationship) {
        self.root_rels.push(rel);
    }

    /// Add a part to the package, optionally registering an `<Override>` content type.
    pub(crate) fn add_part(&mut self, path: impl Into<String>, content_type: Option<&str>, data: Vec<u8>) -> Result<(), FormatError> {
        let path = path.into();
        if self.parts.contains_key(&path) {
            return Err(FormatError::DuplicateEntry { path });
        }
        // Reserve 2 slots for `[Content_Types].xml` and `_rels/.rels`.
        if self.parts.len().saturating_add(2) >= self.max_parts {
            return Err(FormatError::ExportRefused { reason: format!("OOXML package part count exceeds limit of {}", self.max_parts) });
        }
        let next_total = self
            .total_bytes
            .checked_add(data.len())
            .ok_or_else(|| FormatError::ExportRefused { reason: String::from("OOXML package byte size overflow") })?;
        if next_total > self.max_total_bytes {
            return Err(FormatError::ExportRefused {
                reason: format!("OOXML package uncompressed size {next_total} bytes exceeds limit of {} bytes", self.max_total_bytes),
            });
        }
        if let Some(ct) = content_type {
            let part_name = if path.starts_with('/') { path.clone() } else { format!("/{path}") };
            self.override_types.insert(part_name, ct.to_owned());
        }
        self.total_bytes = next_total;
        self.parts.insert(path, data);
        Ok(())
    }

    /// Add `docProps/core.xml` and `docProps/app.xml` plus their root relationships.
    pub(crate) fn add_doc_props(&mut self, title: &str, creator: &str, app_name: &str) -> Result<(), FormatError> {
        let core_xml = build_core_props_xml(title, creator)?;
        let app_xml = build_app_props_xml(app_name)?;
        self.add_part("docProps/core.xml", Some(CT_CORE_PROPS), core_xml)?;
        self.add_part("docProps/app.xml", Some(CT_EXTENDED_PROPS), app_xml)?;
        self.add_root_rel(OpcRelationship::new("rId2", REL_CORE_PROPS, "docProps/core.xml"));
        self.add_root_rel(OpcRelationship::new("rId3", REL_EXTENDED_PROPS, "docProps/app.xml"));
        Ok(())
    }

    fn add_media_asset(&mut self, ext: &str, content_type: &str, bytes: &[u8], target: &mut MediaTarget<'_>) -> Result<String, FormatError> {
        self.register_default_type(ext, content_type);
        *target.media_counter = target.media_counter.saturating_add(1);
        let file_name = format!("image{}.{ext}", *target.media_counter);
        self.add_part(format!("{}/{file_name}", target.media_dir), None, bytes.to_vec())?;
        let rid = format!("rId{}", *target.next_rel_num);
        *target.next_rel_num = target.next_rel_num.saturating_add(1);
        target.rels.push(OpcRelationship::new(&rid, REL_IMAGE, format!("{}/{file_name}", target.rel_prefix)));
        Ok(rid)
    }

    /// Register embedded figure media bytes (`PNG+SVG`, `EMF`, or `PNG`) under `media_dir`
    /// (for example `"word/media"` or `"ppt/media"`), append corresponding `REL_IMAGE`
    /// relationships referencing `rel_prefix` (`"media"` or `"../media"`), and return
    /// `(primary_rid, optional_svg_rid)`.
    pub(crate) fn register_figure_media(
        &mut self,
        image: &OoxmlFigureImage,
        media_dir: &str,
        rel_prefix: &str,
        media_counter: &mut usize,
        next_rel_num: &mut usize,
        rels: &mut Vec<OpcRelationship>,
    ) -> Result<(String, Option<String>), FormatError> {
        let mut target = MediaTarget { media_dir, rel_prefix, media_counter, next_rel_num, rels };
        match image {
            OoxmlFigureImage::PngWithSvg { png_bytes, svg_bytes } => {
                let png_rid = self.add_media_asset("png", CT_PNG, png_bytes, &mut target)?;
                let svg_rid = self.add_media_asset("svg", CT_SVG, svg_bytes, &mut target)?;
                Ok((png_rid, Some(svg_rid)))
            }
            OoxmlFigureImage::Emf { emf_bytes } => {
                let emf_rid = self.add_media_asset("emf", CT_EMF, emf_bytes, &mut target)?;
                Ok((emf_rid, None))
            }
            OoxmlFigureImage::PngOnly { png_bytes } => {
                let png_rid = self.add_media_asset("png", CT_PNG, png_bytes, &mut target)?;
                Ok((png_rid, None))
            }
        }
    }

    /// Finalize `[Content_Types].xml` and `_rels/.rels` and pack all entries deterministically.
    pub(crate) fn finish(mut self) -> Result<Vec<u8>, FormatError> {
        let content_types = self.build_content_types_xml()?;
        let root_rels = build_rels_xml(&self.root_rels)?;

        let final_total = self
            .total_bytes
            .checked_add(content_types.len())
            .and_then(|n| n.checked_add(root_rels.len()))
            .ok_or_else(|| FormatError::ExportRefused { reason: String::from("OOXML package byte size overflow") })?;
        if final_total > self.max_total_bytes {
            return Err(FormatError::ExportRefused {
                reason: format!("OOXML package uncompressed size {final_total} bytes exceeds limit of {} bytes", self.max_total_bytes),
            });
        }
        let final_parts = self.parts.len().saturating_add(2);
        if final_parts > self.max_parts {
            return Err(FormatError::ExportRefused { reason: format!("OOXML package part count {final_parts} exceeds limit of {}", self.max_parts) });
        }

        self.parts.insert(String::from("[Content_Types].xml"), content_types);
        self.parts.insert(String::from("_rels/.rels"), root_rels);

        let limits = ZipLimits {
            max_entries: self.max_parts,
            max_total_uncompressed_bytes: self.max_total_bytes as u64,
            max_entry_uncompressed_bytes: self.max_total_bytes as u64,
        };
        let mut zip = ZipWriter::with_limits(limits).with_always_deflate();
        for (path, data) in self.parts {
            zip.add_file(&path, data)?;
        }
        zip.finish()
    }

    fn build_content_types_xml(&self) -> Result<Vec<u8>, FormatError> {
        let mut w = OoxmlXmlWriter::new()?;
        w.start("Types", &[("xmlns", "http://schemas.openxmlformats.org/package/2006/content-types")])?;
        for (ext, ct) in &self.default_types {
            w.empty("Default", &[("Extension", ext), ("ContentType", ct)])?;
        }
        for (part, ct) in &self.override_types {
            w.empty("Override", &[("PartName", part), ("ContentType", ct)])?;
        }
        w.end("Types")?;
        w.into_bytes()
    }
}

fn build_core_props_xml(title: &str, creator: &str) -> Result<Vec<u8>, FormatError> {
    let mut w = OoxmlXmlWriter::new()?;
    w.start(
        "cp:coreProperties",
        &[
            ("xmlns:cp", "http://schemas.openxmlformats.org/package/2006/metadata/core-properties"),
            ("xmlns:dc", "http://purl.org/dc/elements/1.1/"),
            ("xmlns:dcterms", "http://purl.org/dc/terms/"),
            ("xmlns:dcmitype", "http://purl.org/dc/dcmitype/"),
            ("xmlns:xsi", "http://www.w3.org/2001/XMLSchema-instance"),
        ],
    )?;
    w.text_elem("dc:title", &[], title)?;
    w.text_elem("dc:creator", &[], creator)?;
    w.text_elem("cp:lastModifiedBy", &[], creator)?;
    w.text_elem("dcterms:created", &[("xsi:type", "dcterms:W3CDTF")], FIXED_OOXML_TIMESTAMP)?;
    w.text_elem("dcterms:modified", &[("xsi:type", "dcterms:W3CDTF")], FIXED_OOXML_TIMESTAMP)?;
    w.end("cp:coreProperties")?;
    w.into_bytes()
}

fn build_app_props_xml(app_name: &str) -> Result<Vec<u8>, FormatError> {
    let mut w = OoxmlXmlWriter::new()?;
    w.start("Properties", &[("xmlns", "http://schemas.openxmlformats.org/officeDocument/2006/extended-properties")])?;
    w.text_elem("Application", &[], app_name)?;
    w.end("Properties")?;
    w.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::OoxmlXmlWriter;
    use curvebook_format_core::error::FormatError;

    #[test]
    fn ooxml_xml_writer_sanitizes_invalid_chars_and_enforces_tag_matching() {
        let mut w = OoxmlXmlWriter::new().expect("writer init");
        w.start("root", &[("attr", "a\u{0000}b")]).expect("start root");
        w.text_elem("child", &[], "hi\u{0007}!").expect("text elem");
        assert!(matches!(w.end("wrong"), Err(FormatError::XmlParse { .. })));
        w.end("root").expect("end root");
        let xml = String::from_utf8(w.into_bytes().expect("finish")).expect("utf8");
        assert_eq!(xml, "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><root attr=\"ab\"><child>hi!</child></root>");
    }
}
