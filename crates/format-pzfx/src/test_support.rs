//! Shared synthetic `.pzfx` XML test builders (`CB-1346`).
//!
//! Compiled only under `#[cfg(any(test, feature = "test-support"))]`.

use std::fmt::Write as _;

use crate::PZFX_ROOT_ELEMENT;

fn render_col(tag: &str, attrs: &[(&str, &str)], title: Option<&str>, subcols: &[&[&str]]) -> String {
    let mut out = format!("<{tag}");
    for &(k, v) in attrs {
        let _ = write!(out, " {k}=\"{v}\"");
    }
    out.push('>');
    if let Some(t) = title {
        let _ = write!(out, "<Title>{t}</Title>");
    }
    for sub in subcols {
        out.push_str("<Subcolumn>");
        for &d in *sub {
            let _ = write!(out, "<d>{d}</d>");
        }
        out.push_str("</Subcolumn>");
    }
    let _ = write!(out, "</{tag}>");
    out
}

/// Declarative builder for a `.pzfx` `<Table>`, `<HugeTable>`, or `<Table1024>` element.
pub struct PzfxTableBuilder {
    tag: &'static str,
    attrs: Vec<(String, String)>,
    children: Vec<String>,
}

impl PzfxTableBuilder {
    #[must_use]
    pub fn new(id: &str, table_type: &str) -> Self {
        Self::with_tag("Table", id, table_type)
    }
    #[must_use]
    pub fn huge(id: &str, table_type: &str) -> Self {
        Self::with_tag("HugeTable", id, table_type)
    }
    #[must_use]
    pub fn table1024(id: &str, table_type: &str) -> Self {
        Self::with_tag("Table1024", id, table_type)
    }
    fn with_tag(tag: &'static str, id: &str, tt: &str) -> Self {
        Self { tag, attrs: vec![("ID".into(), id.into()), ("TableType".into(), tt.into())], children: Vec::new() }
    }
    #[must_use]
    pub fn attr(mut self, k: &str, v: &str) -> Self {
        self.attrs.push((k.into(), v.into()));
        self
    }
    #[must_use]
    pub fn x_format(self, v: &str) -> Self {
        self.attr("XFormat", v)
    }
    #[must_use]
    pub fn y_format(self, v: &str) -> Self {
        self.attr("YFormat", v)
    }
    #[must_use]
    pub fn ev_format(self, v: &str) -> Self {
        self.attr("EVFormat", v)
    }
    #[must_use]
    pub fn replicates(self, n: usize) -> Self {
        self.attr("Replicates", &n.to_string())
    }
    #[must_use]
    pub fn ext_type(self, v: &str) -> Self {
        self.attr("ExtTableType", v)
    }
    #[must_use]
    pub fn title(mut self, t: &str) -> Self {
        self.children.push(format!("<Title>{t}</Title>"));
        self
    }
    #[must_use]
    pub fn raw_child(mut self, xml: impl Into<String>) -> Self {
        self.children.push(xml.into());
        self
    }
    #[must_use]
    pub fn x_col(mut self, attrs: &[(&str, &str)], title: Option<&str>, subcols: &[&[&str]]) -> Self {
        self.children.push(render_col("XColumn", attrs, title, subcols));
        self
    }
    #[must_use]
    pub fn x_single(self, title: Option<&str>, vals: &[&str]) -> Self {
        self.x_col(&[("Subcolumns", "1")], title, &[vals])
    }
    #[must_use]
    pub fn y_col(mut self, attrs: &[(&str, &str)], title: Option<&str>, subcols: &[&[&str]]) -> Self {
        self.children.push(render_col("YColumn", attrs, title, subcols));
        self
    }
    #[must_use]
    pub fn y_single(self, title: Option<&str>, vals: &[&str]) -> Self {
        self.y_col(&[("Subcolumns", "1")], title, &[vals])
    }

    #[must_use]
    pub fn row_titles(mut self, title: Option<&str>, vals: &[&str]) -> Self {
        let mut s = String::from("<RowTitlesColumn>");
        if let Some(t) = title {
            let _ = write!(s, "<Title>{t}</Title>");
        }
        for &v in vals {
            let _ = write!(s, "<d>{v}</d>");
        }
        s.push_str("</RowTitlesColumn>");
        self.children.push(s);
        self
    }

    #[must_use]
    pub fn build(self) -> String {
        let mut out = format!("<{}", self.tag);
        for (k, v) in &self.attrs {
            let _ = write!(out, " {k}=\"{v}\"");
        }
        out.push('>');
        for c in &self.children {
            out.push_str(c);
        }
        let _ = write!(out, "</{}>", self.tag);
        out
    }
}

/// Declarative builder for synthetic `.pzfx` XML documents.
pub struct PzfxXmlBuilder {
    root_tag: String,
    encoding: String,
    with_bom: bool,
    root_attrs: Vec<(String, String)>,
    wrap_tables_in_sequence: bool,
    children: Vec<String>,
    tables: Vec<String>,
}

impl Default for PzfxXmlBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl PzfxXmlBuilder {
    #[must_use]
    pub fn new() -> Self {
        Self {
            root_tag: "PrismFile".into(),
            encoding: "UTF-8".into(),
            with_bom: false,
            root_attrs: Vec::new(),
            wrap_tables_in_sequence: true,
            children: Vec::new(),
            tables: Vec::new(),
        }
    }

    #[must_use]
    pub fn vendor_root() -> Self {
        Self {
            root_tag: PZFX_ROOT_ELEMENT.into(),
            root_attrs: vec![("PrismXMLVersion".into(), "5.00".into())],
            wrap_tables_in_sequence: false,
            ..Self::new()
        }
    }

    #[must_use]
    pub fn with_bom(mut self) -> Self {
        self.with_bom = true;
        self
    }
    #[must_use]
    pub fn encoding(mut self, enc: &str) -> Self {
        self.encoding = enc.into();
        self
    }
    #[must_use]
    pub fn root_attr(mut self, k: &str, v: &str) -> Self {
        self.root_attrs.push((k.into(), v.into()));
        self
    }
    #[must_use]
    pub fn raw_child(mut self, xml: impl Into<String>) -> Self {
        self.children.push(xml.into());
        self
    }
    #[must_use]
    pub fn table(mut self, t: PzfxTableBuilder) -> Self {
        self.tables.push(t.build());
        self
    }
    #[must_use]
    pub fn info_sequence(mut self, sel: bool, refs: &[(&str, bool)]) -> Self {
        self.children.push(render_refs("InfoSequence", sel, refs));
        self
    }
    #[must_use]
    pub fn table_sequence(mut self, sel: bool, refs: &[(&str, bool)]) -> Self {
        self.children.push(render_refs("TableSequence", sel, refs));
        self
    }

    #[must_use]
    pub fn build(self) -> String {
        let mut out = if self.with_bom { String::from("\u{FEFF}") } else { String::new() };
        let _ = write!(out, "<?xml version=\"1.0\" encoding=\"{}\"?>\n<{}", self.encoding, self.root_tag);
        for (k, v) in &self.root_attrs {
            let _ = write!(out, " {k}=\"{v}\"");
        }
        out.push('>');
        for c in &self.children {
            out.push_str(c);
        }
        if !self.tables.is_empty() {
            if self.wrap_tables_in_sequence {
                out.push_str("<TableSequence>");
            }
            for t in &self.tables {
                out.push_str(t);
            }
            if self.wrap_tables_in_sequence {
                out.push_str("</TableSequence>");
            }
        }
        let _ = write!(out, "</{}>", self.root_tag);
        out
    }
}

fn render_refs(tag: &str, selected: bool, refs: &[(&str, bool)]) -> String {
    let mut out = format!("<{tag}{}>", if selected { " Selected=\"1\"" } else { "" });
    for &(id, s) in refs {
        let _ = write!(out, "<Ref ID=\"{id}\"{}/>", if s { " Selected=\"1\"" } else { "" });
    }
    let _ = write!(out, "</{tag}>");
    out
}
