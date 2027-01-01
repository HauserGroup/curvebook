//! Stable sheet/note identifiers, physical point geometry, collapsible `FloatingNote` callouts,
//! and `HookSource` constant-hooking descriptors (`docs/implementation/data-tables-and-transforms.md` §3).

use std::borrow::Borrow;
use std::fmt;
use std::sync::Arc;

use curvebook_palette::Rgba8;

use crate::error::{DocError, MAX_SHEET_ID_BYTES, MAX_TITLE_BYTES, ValidationMode, truncate_utf8_to_bytes, validate_title, validate_title_with_mode};

/// Stable project-unique identifier for a `DataSheet`, `InfoSheet`, `ResultSheet`, `GraphSheet`,
/// or `LayoutSheet`.
///
/// Backed by `Arc<str>` so cloning across DAG edges, reports, and UI caches is `O(1)` with zero
/// heap allocations.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SheetId(Arc<str>);

impl SheetId {
    /// Construct a `SheetId` from any string; callers parsing untrusted input should prefer [`Self::try_new`].
    #[must_use]
    pub fn new(id: impl AsRef<str>) -> Self {
        Self(Arc::from(id.as_ref()))
    }

    /// Construct a validated non-empty, hook-safe `SheetId`.
    pub fn try_new(id: impl AsRef<str>) -> Result<Self, DocError> {
        let id = Self(Arc::from(id.as_ref()));
        id.validate()?;
        Ok(id)
    }

    /// Validate that this identifier is non-empty, at most [`MAX_SHEET_ID_BYTES`] UTF-8 bytes,
    /// free of whitespace/control characters, and free of hook delimiters (`:`, `{{`, `}}`).
    pub fn validate(&self) -> Result<(), DocError> {
        let s = self.as_str();
        if s.trim().is_empty() {
            return Err(DocError::EmptyIdentifier);
        }
        if s.len() > MAX_SHEET_ID_BYTES {
            return Err(DocError::InvalidIdentifier { reason: "sheet_id must be at most 256 UTF-8 bytes" });
        }
        if s.chars().any(|ch| ch.is_whitespace() || ch.is_control()) {
            return Err(DocError::InvalidIdentifier { reason: "sheet_id must not contain whitespace or control characters" });
        }
        if s.contains(':') || s.contains("{{") || s.contains("}}") {
            return Err(DocError::InvalidIdentifier { reason: "sheet_id must not contain hook delimiter sequences (`:`, `{{`, `}}`)" });
        }
        Ok(())
    }

    /// Validate structural `SheetId` bounds during deserialization while permitting legacy `.prism`
    /// delimiter tokens (`:`, ` `, `\t`, `{{`, `}}`) and long IDs up to `MAX_TITLE_BYTES`
    /// awaiting format-level sanitization/hashing before strict [`Self::validate`].
    pub fn validate_non_empty_bounded(&self) -> Result<(), DocError> {
        let s = self.as_str();
        if s.trim().is_empty() {
            return Err(DocError::EmptyIdentifier);
        }
        if s.len() > crate::error::MAX_TITLE_BYTES {
            return Err(DocError::InvalidIdentifier { reason: "sheet_id must be at most MAX_TITLE_BYTES (4096) UTF-8 bytes" });
        }
        if s.contains('\0') {
            return Err(DocError::InvalidIdentifier { reason: "sheet_id must not contain NUL bytes" });
        }
        Ok(())
    }

    /// Validate insertion-time `SheetId` syntax (hook-safe, non-empty, no whitespace/control/`:`/`{{`/`}}`,
    /// up to `MAX_TITLE_BYTES` to preserve long-ID portable export compatibility).
    pub fn validate_hook_safe_bounded(&self) -> Result<(), DocError> {
        self.validate_non_empty_bounded()?;
        let s = self.as_str();
        if s.chars().any(|ch| ch.is_whitespace() || ch.is_control()) {
            return Err(DocError::InvalidIdentifier { reason: "sheet_id must not contain whitespace or control characters" });
        }
        if s.contains(':') || s.contains("{{") || s.contains("}}") {
            return Err(DocError::InvalidIdentifier { reason: "sheet_id must not contain hook delimiter sequences (`:`, `{{`, `}}`)" });
        }
        Ok(())
    }

    /// Borrow the underlying identifier text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl serde::Serialize for SheetId {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> serde::Deserialize<'de> for SheetId {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        let id = Self(Arc::from(raw));
        id.validate_non_empty_bounded().map_err(serde::de::Error::custom)?;
        Ok(id)
    }
}

impl fmt::Display for SheetId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for SheetId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl Borrow<str> for SheetId {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl From<&str> for SheetId {
    fn from(value: &str) -> Self {
        Self::new(value)
    }
}

impl From<String> for SheetId {
    fn from(value: String) -> Self {
        Self::new(value)
    }
}

impl From<&String> for SheetId {
    fn from(value: &String) -> Self {
        Self::new(value)
    }
}

impl From<Arc<str>> for SheetId {
    fn from(value: Arc<str>) -> Self {
        Self(value)
    }
}

/// Stable identifier for a [`FloatingNote`] callout attached to a sheet.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct NoteId(String);

impl NoteId {
    /// Construct a `NoteId` from an arbitrary identifier string.
    #[must_use]
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    /// Borrow the underlying note identifier string slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for NoteId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// 2D physical size in typographic points (`1 pt = 1/72 in`).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SizePt {
    /// Horizontal extent in typographic points (`>= 0.0` when constructed via [`Self::new`]).
    pub width: f64,
    /// Vertical extent in typographic points (`>= 0.0` when constructed via [`Self::new`]).
    pub height: f64,
}

impl SizePt {
    /// Construct a non-negative physical size in points, clamping negative or non-finite inputs to `0.0`.
    #[must_use]
    pub fn new(width: f64, height: f64) -> Self {
        Self { width: if width.is_finite() { width.max(0.0) } else { 0.0 }, height: if height.is_finite() { height.max(0.0) } else { 0.0 } }
    }
}

impl Default for SizePt {
    fn default() -> Self {
        Self { width: 360.0, height: 260.0 }
    }
}

/// Axis-aligned rectangle in typographic points (`1 pt = 1/72 in`).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RectPt {
    /// Left origin coordinate in typographic points (`0.0` at canvas left).
    pub x: f64,
    /// Top origin coordinate in typographic points (`0.0` at canvas top).
    pub y: f64,
    /// Horizontal width in typographic points (`>= 0.0` when constructed via [`Self::new`]).
    pub width: f64,
    /// Vertical height in typographic points (`>= 0.0` when constructed via [`Self::new`]).
    pub height: f64,
}

impl RectPt {
    /// Construct a finite rectangle in points, mapping non-finite origins to `0.0` and clamping negative/non-finite dimensions to `0.0`.
    #[must_use]
    pub fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x: if x.is_finite() { x } else { 0.0 },
            y: if y.is_finite() { y } else { 0.0 },
            width: if width.is_finite() { width.max(0.0) } else { 0.0 },
            height: if height.is_finite() { height.max(0.0) } else { 0.0 },
        }
    }

    /// Return `true` when all four coordinates (`x`, `y`, `width`, `height`) are finite.
    #[must_use]
    pub const fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.width.is_finite() && self.height.is_finite()
    }
}

/// Maximum number of [`FloatingNote`] callouts permitted on a single sheet.
pub const MAX_FLOATING_NOTES_PER_SHEET: usize = 64;

/// Maximum UTF-8 byte length of a [`FloatingNote::body_markdown`] payload (64 KiB).
pub const MAX_FLOATING_NOTE_BODY_BYTES: usize = 65_536;

/// Collapsible rich-text sticky note attachable to any sheet in a project
/// (`docs/implementation/data-tables-and-transforms.md` §3).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FloatingNote {
    /// Stable identifier unique within the owning sheet's `floating_notes` list.
    pub id: NoteId,
    /// Background sRGB color of the sticky note card (defaults to [`Self::DEFAULT_FILL`]).
    pub fill_color: Rgba8,
    /// Canvas position and dimensions of the expanded callout in typographic points.
    pub bounds_pt: RectPt,
    /// When `true`, renders as a compact collapsed badge rather than an expanded note card.
    pub minimized: bool,
    /// Markdown body text (supports inline `{{info:...}}` and `{{result:...}}` constant hooks).
    pub body_markdown: String,
}

impl FloatingNote {
    /// Validate identifier bounds on this floating note without inspecting numeric geometry.
    pub fn validate_id(&self) -> Result<(), DocError> {
        let raw = self.id.as_str();
        if raw.trim().is_empty() {
            return Err(DocError::EmptyIdentifier);
        }
        if raw != raw.trim() {
            return Err(DocError::InvalidIdentifier { reason: "note_id must not contain leading or trailing whitespace" });
        }
        if raw.len() > MAX_SHEET_ID_BYTES {
            return Err(DocError::InvalidIdentifier { reason: "note_id must be at most 256 UTF-8 bytes" });
        }
        Ok(())
    }

    /// Validate identifier bounds, body size, and finite non-negative geometry on this floating note.
    pub fn validate(&self) -> Result<(), DocError> {
        self.validate_id()?;
        if self.body_markdown.len() > MAX_FLOATING_NOTE_BODY_BYTES {
            return Err(DocError::InvalidFloatingNote { reason: "floating note body_markdown must be at most 65536 UTF-8 bytes" });
        }
        if !self.bounds_pt.x.is_finite()
            || !self.bounds_pt.y.is_finite()
            || !self.bounds_pt.width.is_finite()
            || !self.bounds_pt.height.is_finite()
            || self.bounds_pt.width < 0.0
            || self.bounds_pt.height < 0.0
        {
            return Err(DocError::InvalidFloatingNote { reason: "floating note bounds_pt must be finite with width >= 0 and height >= 0" });
        }
        Ok(())
    }

    /// Normalize identifier, body length, and optional geometry when `mode == ValidationMode::Normalize`, then validate strictly.
    pub fn validate_with_mode(&mut self, check_geometry: bool, mode: ValidationMode, warnings: &mut Vec<String>) -> Result<(), DocError> {
        if mode == ValidationMode::Normalize {
            let trimmed = self.id.as_str().trim();
            if trimmed.is_empty() {
                self.id = NoteId::new("note-1");
                warnings.push(String::from("floating note had empty identifier; defaulted to `note-1`"));
            } else if trimmed != self.id.as_str() {
                let normalized = trimmed.to_owned();
                warnings.push(format!("normalized floating note identifier `{normalized}` by trimming surrounding whitespace"));
                self.id = NoteId::new(normalized);
            }
            if self.id.as_str().len() > MAX_SHEET_ID_BYTES {
                let capped = truncate_utf8_to_bytes(self.id.as_str(), MAX_SHEET_ID_BYTES).trim_end();
                let replacement = if capped.is_empty() { String::from("note-1") } else { capped.to_owned() };
                warnings.push(format!("truncated oversized floating note identifier `{replacement}` to {MAX_SHEET_ID_BYTES} UTF-8 bytes"));
                self.id = NoteId::new(replacement);
            }
            if self.body_markdown.len() > MAX_FLOATING_NOTE_BODY_BYTES {
                let len = truncate_utf8_to_bytes(&self.body_markdown, MAX_FLOATING_NOTE_BODY_BYTES).len();
                self.body_markdown.truncate(len);
                warnings.push(format!("truncated floating note `{}` body_markdown to {MAX_FLOATING_NOTE_BODY_BYTES} UTF-8 bytes", self.id.as_str()));
            }
            if check_geometry
                && (!self.bounds_pt.x.is_finite()
                    || !self.bounds_pt.y.is_finite()
                    || !self.bounds_pt.width.is_finite()
                    || !self.bounds_pt.height.is_finite()
                    || self.bounds_pt.width < 0.0
                    || self.bounds_pt.height < 0.0)
            {
                self.bounds_pt = RectPt::new(self.bounds_pt.x, self.bounds_pt.y, self.bounds_pt.width, self.bounds_pt.height);
                warnings.push(format!("normalized invalid geometry on floating note `{}`", self.id.as_str()));
            }
        }
        if check_geometry {
            self.validate()
        } else {
            self.validate_id()?;
            if self.body_markdown.len() > MAX_FLOATING_NOTE_BODY_BYTES {
                return Err(DocError::InvalidFloatingNote { reason: "floating note body_markdown must be at most 65536 UTF-8 bytes" });
            }
            Ok(())
        }
    }
    /// Default warm pastel yellow note fill (`#FFF7CC`) with high black-text contrast.
    pub const DEFAULT_FILL: Rgba8 = Rgba8::rgb(0xFF, 0xF7, 0xCC);
    /// Soft pastel blue note fill preset (`#DBEAFE`) with high black-text contrast.
    pub const BLUE_FILL: Rgba8 = Rgba8::rgb(0xDB, 0xEA, 0xFE);
    /// Soft pastel green note fill preset (`#DCFCE7`) with high black-text contrast.
    pub const GREEN_FILL: Rgba8 = Rgba8::rgb(0xDC, 0xFC, 0xE7);
    /// Soft pastel red note fill preset (`#FEE2E2`) with high black-text contrast.
    pub const RED_FILL: Rgba8 = Rgba8::rgb(0xFE, 0xE2, 0xE2);
    /// Soft neutral gray note fill preset (`#F1F5F9`) with high black-text contrast.
    pub const GRAY_FILL: Rgba8 = Rgba8::rgb(0xF1, 0xF5, 0xF9);

    /// Construct an expanded `FloatingNote` with [`Self::DEFAULT_FILL`] background.
    #[must_use]
    pub fn new(id: impl Into<String>, bounds_pt: RectPt, body_markdown: impl Into<String>) -> Self {
        Self { id: NoteId::new(id), fill_color: Self::DEFAULT_FILL, bounds_pt, minimized: false, body_markdown: body_markdown.into() }
    }
}

/// Validate per-sheet [`FloatingNote`] count, unique IDs, and body byte limits without enforcing float finiteness.
pub fn validate_floating_notes_metadata(notes: &[FloatingNote]) -> Result<(), DocError> {
    if notes.len() > MAX_FLOATING_NOTES_PER_SHEET {
        return Err(DocError::InvalidFloatingNote { reason: "floating_notes count exceeds maximum 64 per sheet" });
    }
    let mut seen = std::collections::HashSet::with_capacity(notes.len());
    for note in notes {
        note.validate_id()?;
        if note.body_markdown.len() > MAX_FLOATING_NOTE_BODY_BYTES {
            return Err(DocError::InvalidFloatingNote { reason: "floating note body_markdown must be at most 65536 UTF-8 bytes" });
        }
        if !seen.insert(note.id.as_str()) {
            return Err(DocError::InvalidFloatingNote { reason: "duplicate floating note identifier on sheet" });
        }
    }
    Ok(())
}

/// Validate per-sheet [`FloatingNote`] count, unique IDs, body limits, and finite non-negative geometry.
pub fn validate_floating_notes(notes: &[FloatingNote]) -> Result<(), DocError> {
    validate_floating_notes_metadata(notes)?;
    for note in notes {
        note.validate()?;
    }
    Ok(())
}

/// Validate or normalize per-sheet [`FloatingNote`] metadata, body size, unique identifiers, and optional geometry.
pub fn validate_floating_notes_with_mode(
    notes: &mut Vec<FloatingNote>,
    check_geometry: bool,
    mode: ValidationMode,
    warnings: &mut Vec<String>,
) -> Result<(), DocError> {
    if mode == ValidationMode::Normalize {
        if notes.len() > MAX_FLOATING_NOTES_PER_SHEET {
            let dropped = notes.len() - MAX_FLOATING_NOTES_PER_SHEET;
            notes.truncate(MAX_FLOATING_NOTES_PER_SHEET);
            warnings.push(format!("truncated {dropped} excess floating notes beyond limit {MAX_FLOATING_NOTES_PER_SHEET}"));
        }
        let mut seen = std::collections::HashSet::with_capacity(notes.len());
        for (idx, note) in notes.iter_mut().enumerate() {
            if note.id.as_str().trim().is_empty() {
                note.id = NoteId::new(format!("note-{}", idx + 1));
                warnings.push(format!("floating note #{idx} had empty identifier; defaulted to `{}`", note.id.as_str()));
            }
            note.validate_with_mode(check_geometry, mode, warnings)?;
            if !seen.insert(note.id.0.clone()) {
                let original = note.id.0.clone();
                let mut suffix = 2_usize;
                let unique = loop {
                    let suf = format!("-{suffix}");
                    let max_base = MAX_SHEET_ID_BYTES.saturating_sub(suf.len());
                    let base = truncate_utf8_to_bytes(&original, max_base).trim_end();
                    let candidate = if base.is_empty() { format!("note{suf}") } else { format!("{base}{suf}") };
                    if seen.insert(candidate.clone()) {
                        break candidate;
                    }
                    suffix += 1;
                };
                warnings.push(format!("deduplicated duplicate floating note identifier `{original}` to `{unique}`"));
                note.id = NoteId::new(unique);
            }
        }
    }
    if check_geometry { validate_floating_notes(notes) } else { validate_floating_notes_metadata(notes) }
}

/// Dynamic project/file metadata constant resolved at display or export time (`{{file:...}}`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileConstantKind {
    /// Active project file basename including extension (e.g. `"qpcr_run3.curvebook"`).
    FileName,
    /// Active project file stem without extension (e.g. `"qpcr_run3"`).
    FileStem,
    /// Running CurveBook version string (e.g. `"0.2.0"`).
    CurveBookVersion,
    /// Current number of data-table sheets in the project.
    DataSheetCount,
    /// Current number of graph sheets in the project.
    GraphSheetCount,
    /// ISO 8601 date supplied by `curvebook-platform` or the caller at save/export time (`{{file:save_date}}`).
    /// Remains literal when unsaved or when no save date is supplied.
    SaveDate,
    /// Title of the currently rendered graph, layout, or exported sheet (`{{file:sheet_name}}`).
    SheetName,
}

impl FileConstantKind {
    /// Parse a `{{file:<key>}}` token suffix into its typed [`FileConstantKind`].
    #[must_use]
    pub fn from_token(key: &str) -> Option<Self> {
        match key.trim() {
            "name" => Some(Self::FileName),
            "stem" => Some(Self::FileStem),
            "version" => Some(Self::CurveBookVersion),
            "data_sheets" => Some(Self::DataSheetCount),
            "graphs" => Some(Self::GraphSheetCount),
            "save_date" => Some(Self::SaveDate),
            "sheet_name" => Some(Self::SheetName),
            _ => None,
        }
    }

    /// Canonical `{{file:<key>}}` token suffix for this constant.
    #[must_use]
    pub const fn token_key(self) -> &'static str {
        match self {
            Self::FileName => "name",
            Self::FileStem => "stem",
            Self::CurveBookVersion => "version",
            Self::DataSheetCount => "data_sheets",
            Self::GraphSheetCount => "graphs",
            Self::SaveDate => "save_date",
            Self::SheetName => "sheet_name",
        }
    }
}

/// Upstream source for a hooked constant used in regression parameter constraints, normalization
/// anchors, or dynamic figure/layout text spans (`{{info:...}}`, `{{result:...}}`, `{{file:...}}`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum HookSource {
    /// Named constant on an `InfoSheet` (`info_sheet_id: None` resolves the paired or primary info sheet).
    InfoConstant {
        /// Explicit upstream [`InfoSheet`](crate::InfoSheet) identifier, or `None` to resolve the paired info sheet of the active source table (falling back to the project's primary info sheet).
        info_sheet_id: Option<SheetId>,
        /// Case-insensitive [`InfoConstant::name`](crate::InfoConstant::name) key on the resolved info sheet.
        constant_name: String,
    },
    /// Named scalar output on an upstream `ResultSheet` (e.g., fitted `EC50`, `Kd`, `r2`, or control mean).
    ResultScalar {
        /// Identifier of the upstream [`ResultSheet`](crate::ResultSheet) publishing the scalar.
        result_sheet_id: SheetId,
        /// Case-insensitive [`ResultScalarEntry::key`](crate::ResultScalarEntry::key) name (for example `"LogEC50"`, `"Km"`, or `"p"`).
        parameter_key: String,
        /// Optional zero-based data-set column index when a fit or analysis publishes per-series scalars; `None` matches global scalars or the first matching entry.
        data_set_index: Option<usize>,
    },
    /// Numeric value parsed from a data-set column title (e.g., inhibitor concentration `[I]` in enzyme kinetics).
    ColumnTitleValue {
        /// Identifier of the upstream [`DataSheet`](crate::DataSheet) owning the column header.
        data_sheet_id: SheetId,
        /// Zero-based data-set column index whose title is parsed as a finite `f64`.
        data_set_index: usize,
    },
    /// Dynamic project/file metadata constant (`{{file:name}}`, `{{file:stem}}`, `{{file:version}}`,
    /// `{{file:data_sheets}}`, `{{file:graphs}}`).
    FileConstant(FileConstantKind),
}

impl HookSource {
    /// Direct upstream `SheetId` referenced by this hook, when explicit.
    #[must_use]
    pub fn upstream_sheet_id(&self) -> Option<&SheetId> {
        match self {
            Self::InfoConstant { info_sheet_id, .. } => info_sheet_id.as_ref(),
            Self::ResultScalar { result_sheet_id, .. } => Some(result_sheet_id),
            Self::ColumnTitleValue { data_sheet_id, .. } => Some(data_sheet_id),
            Self::FileConstant(_) => None,
        }
    }
}

/// Extract inline template hooks (`{{info:Name}}`, `{{info:sheet-id:Name}}`,
/// `{{result:fit-1:EC50}}`, `{{result:fit-1:0:EC50}}`, `{{file:name}}`) from rich text or titles without panicking.
#[must_use]
pub fn extract_template_hooks(text: &str) -> Vec<HookSource> {
    let mut hooks = Vec::new();
    let mut rest = text;
    while let Some((_, after_open)) = rest.split_once("{{") {
        let Some((token, after_close)) = after_open.split_once("}}") else {
            break;
        };
        if let Some(hook) = parse_single_hook_token(token.trim()) {
            hooks.push(hook);
        }
        rest = after_close;
    }
    hooks
}

/// Zero-allocation parsed representation of a single `{{...}}` template hook token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ParsedHookToken<'a> {
    InfoUnscoped { name: &'a str },
    InfoScoped { sheet: &'a str, name: &'a str },
    ResultScalar { sheet: &'a str, data_set_index: Option<usize>, param: &'a str },
    FileConstant(FileConstantKind),
}

pub(crate) fn parse_hook_token_borrowed(token: &str) -> Option<ParsedHookToken<'_>> {
    let mut parts = token.trim().split(':').map(str::trim);
    let kind = parts.next()?;
    match kind {
        "info" => {
            let p1 = parts.next()?;
            let p2 = parts.next();
            if parts.next().is_some() {
                return None;
            }
            match p2 {
                None if !p1.is_empty() => Some(ParsedHookToken::InfoUnscoped { name: p1 }),
                Some(name) if !p1.is_empty() && !name.is_empty() => Some(ParsedHookToken::InfoScoped { sheet: p1, name }),
                _ => None,
            }
        }
        "result" => {
            let sheet = parts.next()?;
            let p2 = parts.next()?;
            let p3 = parts.next();
            if parts.next().is_some() || sheet.is_empty() {
                return None;
            }
            match p3 {
                None if !p2.is_empty() => Some(ParsedHookToken::ResultScalar { sheet, data_set_index: None, param: p2 }),
                Some(param) if !param.is_empty() => {
                    let ds = p2.parse::<usize>().ok()?;
                    Some(ParsedHookToken::ResultScalar { sheet, data_set_index: Some(ds), param })
                }
                _ => None,
            }
        }
        "file" => {
            let key = parts.next()?;
            if parts.next().is_some() {
                return None;
            }
            FileConstantKind::from_token(key).map(ParsedHookToken::FileConstant)
        }
        _ => None,
    }
}

fn parse_single_hook_token(token: &str) -> Option<HookSource> {
    match parse_hook_token_borrowed(token)? {
        ParsedHookToken::InfoUnscoped { name } => Some(HookSource::InfoConstant { info_sheet_id: None, constant_name: name.to_owned() }),
        ParsedHookToken::InfoScoped { sheet, name } => {
            Some(HookSource::InfoConstant { info_sheet_id: Some(SheetId::new(sheet)), constant_name: name.to_owned() })
        }
        ParsedHookToken::ResultScalar { sheet, data_set_index, param } => {
            Some(HookSource::ResultScalar { result_sheet_id: SheetId::new(sheet), parameter_key: param.to_owned(), data_set_index })
        }
        ParsedHookToken::FileConstant(kind) => Some(HookSource::FileConstant(kind)),
    }
}

/// Coordinate provenance pointing back to the originating data sheet cell.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct SourceCellId {
    /// Originating table.
    pub sheet_id: SheetId,
    /// Zero-based row.
    pub row: usize,
    /// Zero-based dataset or table column.
    pub col: usize,
    /// Zero-based replicate subcolumn within that column.
    pub subcol: usize,
}

/// Origin provenance recording the external file or project from which a sheet was imported or merged.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct SheetOrigin {
    /// Neutral filename or basename label of the originating file (must not contain `/` or `\`).
    pub source_label: String,
    /// Lowercase source format identifier (for example `"pzfx"`, `"curvebook"`, `"xlsx"`, or `"csv"`).
    pub source_format: String,
    /// Caller-supplied deterministic UTC timestamp when the sheet was imported or merged (may be empty if unspecified).
    #[serde(default)]
    pub merged_at: String,
}

impl SheetOrigin {
    /// Construct and validate a [`SheetOrigin`] record.
    pub fn new(source_label: impl Into<String>, source_format: impl Into<String>, merged_at: impl Into<String>) -> Result<Self, DocError> {
        let origin = Self { source_label: source_label.into(), source_format: source_format.into(), merged_at: merged_at.into() };
        origin.validate()?;
        Ok(origin)
    }

    /// Validate that `source_label` is a non-empty basename free of path separators and that all fields stay within [`crate::MAX_TITLE_BYTES`].
    pub fn validate(&self) -> Result<(), DocError> {
        if self.source_label.trim().is_empty() || self.source_format.trim().is_empty() {
            return Err(DocError::EmptyIdentifier);
        }
        validate_title(&self.source_label)?;
        validate_title(&self.source_format)?;
        validate_title(&self.merged_at)?;
        if self.source_label.contains('/') || self.source_label.contains('\\') || self.source_label.contains('\0') {
            return Err(DocError::InvalidIdentifier { reason: "sheet origin source_label must not contain path separators or NUL bytes" });
        }
        Ok(())
    }

    /// Validate or normalize [`SheetOrigin`] field bounds under `mode`, truncating oversized metadata in [`ValidationMode::Normalize`].
    pub fn validate_with_mode(&mut self, mode: ValidationMode, warnings: &mut Vec<String>) -> Result<(), DocError> {
        if mode == ValidationMode::Normalize
            && (self.source_label.len() > MAX_TITLE_BYTES || self.source_format.len() > MAX_TITLE_BYTES || self.merged_at.len() > MAX_TITLE_BYTES)
        {
            validate_title_with_mode(&mut self.source_label, "sheet origin source_label", mode, warnings)?;
            validate_title_with_mode(&mut self.source_format, "sheet origin source_format", mode, warnings)?;
            validate_title_with_mode(&mut self.merged_at, "sheet origin merged_at", mode, warnings)?;
        }
        self.validate()
    }
}

#[cfg(test)]
mod sheet_id_tests {
    use std::collections::{BTreeSet, HashMap};
    use std::sync::Arc;

    use super::SheetId;

    #[test]
    fn sheet_id_arc_str_clones_zero_copy_borrows_and_roundtrips_json() {
        let shared: Arc<str> = Arc::from("data-1");
        let id = SheetId::from(Arc::clone(&shared));
        let cloned = id.clone();
        assert_eq!(id, cloned);
        assert_eq!(id.as_str(), "data-1");
        assert_eq!(id.as_ref(), "data-1");
        assert!(Arc::ptr_eq(&id.0, &cloned.0));

        let mut map: HashMap<SheetId, usize> = HashMap::new();
        map.insert(id.clone(), 42);
        assert_eq!(map.get("data-1"), Some(&42));

        let mut set: BTreeSet<SheetId> = BTreeSet::new();
        set.insert(id.clone());
        assert!(set.contains("data-1"));

        let json = serde_json::to_string(&id).expect("serialize SheetId");
        assert_eq!(json, "\"data-1\"");
        let decoded: SheetId = serde_json::from_str(&json).expect("deserialize SheetId");
        assert_eq!(decoded, id);
    }
}
