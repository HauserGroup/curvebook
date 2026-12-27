//! Writes structured seed inputs for every fuzz target so libFuzzer starts inside each format
//! instead of rediscovering ZIP, XML, CSV and equation syntax from a 1-byte input.
//!
//! Usage: `cargo run --manifest-path fuzz/Cargo.toml --example make_seeds -- <out-dir> <project.curvebook>...`
//!
//! Every seed is derived at run time from the repository's tracked `.curvebook` fixtures through
//! CurveBook's own exporters, plus the hand-written edge cases below, so no seed files are
//! committed. Writes `<out-dir>/<target>/<name>` per target and `<out-dir>/<target>.dict` where a
//! libFuzzer dictionary helps.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use curvebook_doc::{SubcolumnMode, TableKind};
use curvebook_fit::dsl::CompiledDslModel;
use curvebook_format::{
    CsvOptions, ExportOptions, ExportSource, FormatKind, FormatRegistry, ImportOptions, ZipArchive, ZipWriter, decode_delimited_text_bytes,
    export_datasheet_to_csv, export_pzfx_bytes, import_csv_to_datasheet, import_pzfx_bytes, import_xlsx_bytes, open_archive_bytes,
    open_project_bytes, parse_delimited_records, parse_xml_bytes, save_project_bytes,
};
use curvebook_transform_formula::parse_formula;

type BoxError = Box<dyn std::error::Error>;

const ALL_TARGETS: &[&str] =
    &["open_archive", "import_pzfx", "import_foreign_archive", "import_xlsx", "import_csv", "parse_xml", "fit_dsl", "transform_formula"];
const XML_TARGETS: &[&str] = &["parse_xml", "import_pzfx"];

const CSV_EDGE_CASES: &[&str] = &[
    "X,Y\n1,2\n2,4\n3,9\n",
    "\u{feff}Dose;Response A;Response B\n0,1;1,5;2,25\n1,0;3,0;\n",
    "Time\tA\tA\tA\r\n0\t1.0\t1.1\t0.9\r\n1\t2.0\t*2.2\t1.8\r\n",
    "\"Label, with comma\",\"Quoted \"\"value\"\"\"\n\"a\nb\",1e-3\n,NaN\n",
    "X,Y\n1,2,3,4\n\n,,\n-inf,+Inf\n1.234.567,8\n",
];

const XML_EDGE_CASES: &[&str] = &[
    "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<root a=\"1\" b='2'><child/><!-- c --><![CDATA[x<y]]></root>",
    "<?xml version=\"1.0\" encoding=\"windows-1252\"?><r>&amp;&lt;&gt;&quot;&apos;&#65;&#x42;</r>",
    "<!DOCTYPE r [<!ENTITY e \"v\">]><r xmlns:n=\"urn:x\"><n:a n:b=\"c\">&e;</n:a><?pi data?></r>",
    "\u{feff}<r>\n  <a>  text  </a>\n  <b></b>\n</r>",
];

const DSL_SEEDS: &[&str] = &[
    "Y = Bottom + (Top - Bottom) / (1 + 10^((LogEC50 - X) * HillSlope))",
    "Y = A * exp(-K * X) + B",
    "Y = Span1 * exp(-K1 * X) + Span2 * exp(-K2 * X) + Plateau",
    "Y = Vmax * X / (Km + X)",
    "Y = IF(X < X0, Y0, Y0 + Slope * (X - X0))",
    "Y = IF(AND(X > 0, NOT(X > 5)), sqrt(X), OR(X < -1, X > 9))",
    "Z = log(X) + ln(X) + log2(X) + exp10(-X)\nY = Z * A",
    "Y = normcdf((X - Mu) / Sigma) + erf(X) + erfc(X) + gamma(X) + lngamma(X)",
    "Y = besselj(2, X) + bessely0(X) + besseli1(X) + besselk(1, X) + hyp1f1(A, B, X)",
    "Y = hyp2f1(A, B, C, X) + ibeta(A, B, X) + igamma(A, X) + tdist(X, 3) + fdist(X, 2, 5)",
    "Y = clamp(X, Lo, Hi) + atan2(X, A) + mod(X, 3) + hypot(X, A) + pow(X, A) + fact(3)",
    "<A>Y = TopA * X / (K + X)\n<B>Y = TopB * X / (K + X)\n<~A>Y = K",
    "Y = Bottom + (Top - Bottom) * X\n[Constraints]\nTop > Bottom\nBottom = 0",
    "Y = K * X\n[InitialValues]\nK = 1.5\n[Transforms]\nHalf = 0.5 / K",
    "Y + 0.1 * Y^3 - A * X = 0\n[Transforms]\nYAt1 = Y[1.0]\nXAtY1 = X[1.1]",
    "dY/dX = -k * Y\nY(0) = Y0",
    "D(Y, X) = r * Y * (1 - Y / Kc)\nY(0) = Y0",
    "Y = PI * E + 1e308 * 1e-308 - INF + NAN",
];

const FORMULA_SEEDS: &[&str] = &[
    "log10(X) + sqrt(abs(Y))",
    "IF(X > 0, Y / X, 0)",
    "mean(X) + stdev(Y) - median(A)",
    "round(exp(A * 0.5), 3) + clamp(X, 0, 10)",
    "coalesce(B, X, 1.0) + pow(2, 3)",
    "sum(Y) OVER (ORDER BY X ROWS BETWEEN 1 PRECEDING AND CURRENT ROW)",
];

fn main() -> Result<(), BoxError> {
    let mut args = std::env::args_os().skip(1);
    let out = PathBuf::from(args.next().ok_or("usage: make_seeds <out-dir> <project.curvebook>...")?);
    let inputs: Vec<PathBuf> = args.map(PathBuf::from).collect();
    if inputs.is_empty() {
        return Err("no .curvebook inputs given".into());
    }

    let mut seeds = Seeds::new(out);
    for (idx, path) in inputs.iter().enumerate() {
        let tag = format!("f{idx:02}");
        if let Err(err) = seed_from_project(&mut seeds, path, &tag) {
            eprintln!("warning: skipped {}: {err}", path.display());
        }
    }
    for (i, text) in CSV_EDGE_CASES.iter().enumerate() {
        seeds.put("import_csv", &format!("edge{i:02}.csv"), text.as_bytes())?;
    }
    for (i, text) in XML_EDGE_CASES.iter().enumerate() {
        seeds.put("parse_xml", &format!("edge{i:02}.xml"), text.as_bytes())?;
    }
    for (i, text) in DSL_SEEDS.iter().enumerate() {
        seeds.put("fit_dsl", &format!("eq{i:02}.txt"), text.as_bytes())?;
    }
    for (i, text) in FORMULA_SEEDS.iter().enumerate() {
        seeds.put("transform_formula", &format!("fm{i:02}.txt"), text.as_bytes())?;
    }
    seeds.write_xml_dicts()?;
    seeds.report()
}

/// Whether `bytes` gets past the same entry point the fuzz target calls; a seed the entry point
/// rejects outright only exercises its first validation step.
fn accepted(target: &str, bytes: &[u8], registry: &FormatRegistry) -> bool {
    match target {
        "open_archive" => open_archive_bytes(bytes).is_ok(),
        "import_pzfx" => import_pzfx_bytes(bytes).is_ok(),
        "import_xlsx" => import_xlsx_bytes(bytes).is_ok(),
        "parse_xml" => parse_xml_bytes(bytes).is_ok(),
        "import_csv" => decode_delimited_text_bytes(bytes, "csv")
            .is_ok_and(|text| import_csv_to_datasheet("seed", "Seed", &text, TableKind::Xy, SubcolumnMode::Single, &CsvOptions::default()).is_ok()),
        "fit_dsl" => std::str::from_utf8(bytes).is_ok_and(|src| CompiledDslModel::compile("seed", src).is_ok()),
        "transform_formula" => std::str::from_utf8(bytes).is_ok_and(|src| parse_formula(src).is_ok()),
        "import_foreign_archive" => registry.supported_import_formats().iter().any(|desc| {
            desc.kind == FormatKind::ForeignProject
                && desc.id != "pzfx"
                && desc.id != "xlsx"
                && registry.importer_by_format(desc.id).is_some_and(|imp| imp.import_bytes(bytes, &ImportOptions::default()).is_ok())
        }),
        _ => false,
    }
}

fn seed_from_project(seeds: &mut Seeds, path: &Path, tag: &str) -> Result<(), BoxError> {
    let original = fs::read(path)?;
    seeds.put("open_archive", &format!("{tag}-original.curvebook"), &original)?;
    let doc = open_project_bytes(&original)?;
    seeds.put("open_archive", &format!("{tag}-current.curvebook"), &save_project_bytes(&doc)?)?;

    match export_pzfx_bytes(&doc) {
        Ok(report) => {
            seeds.put("import_pzfx", &format!("{tag}.pzfx"), &report.bytes)?;
            seeds.put("parse_xml", &format!("{tag}-pzfx.xml"), &report.bytes)?;
        }
        Err(err) => eprintln!("warning: {tag} .pzfx export failed: {err}"),
    }
    // Export the foreign project archive through the format registry (looked up by extension).
    let registry = FormatRegistry::default_registry();
    let foreign = registry
        .exporter_for_path(Path::new("seed.prism"))
        .ok_or("no exporter registered for .prism files")?
        .export_bytes(ExportSource::Document(&doc), &ExportOptions::default());
    match foreign {
        Ok(bytes) => {
            seeds.put("import_foreign_archive", &format!("{tag}.prism"), &bytes)?;
            seeds.put_xml_entries(&format!("{tag}-foreign"), &bytes)?;
        }
        Err(err) => eprintln!("warning: {tag} .prism export failed: {err}"),
    }

    let csv_opts = CsvOptions::default();
    for (i, sheet) in doc.data_sheets.iter().enumerate() {
        let Ok(csv) = export_datasheet_to_csv(sheet, &csv_opts) else { continue };
        seeds.put("import_csv", &format!("{tag}-s{i:02}.csv"), csv.as_bytes())?;
        let Ok(rows) = parse_delimited_records(&csv, &csv_opts) else { continue };
        for (variant, shared) in [("inline", false), ("shared", true)] {
            let xlsx = xlsx_from_rows(&sheet.title, &rows, shared)?;
            let name = format!("{tag}-s{i:02}-{variant}.xlsx");
            seeds.put("import_xlsx", &name, &xlsx)?;
            if i == 0 {
                seeds.put_xml_entries(&format!("{tag}-xlsx-{variant}"), &xlsx)?;
            }
        }
    }
    Ok(())
}

/// Minimal SpreadsheetML workbook (ECMA-376 Part 1, §18) holding `rows` on one worksheet:
/// numeric cells as `<v>`, text either as inline strings or through a shared-string table.
fn xlsx_from_rows(title: &str, rows: &[Vec<String>], shared: bool) -> Result<Vec<u8>, BoxError> {
    const MAIN_NS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    const REL_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    const PKG_REL_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

    let mut strings: Vec<String> = Vec::new();
    let mut sheet_rows = String::new();
    for (r, row) in rows.iter().enumerate() {
        sheet_rows.push_str(&format!("<row r=\"{}\">", r + 1));
        for (c, value) in row.iter().enumerate() {
            let cell_ref = format!("{}{}", column_letters(c), r + 1);
            if value.is_empty() {
                continue;
            } else if value.parse::<f64>().is_ok_and(f64::is_finite) {
                sheet_rows.push_str(&format!("<c r=\"{cell_ref}\"><v>{value}</v></c>"));
            } else if shared {
                sheet_rows.push_str(&format!("<c r=\"{cell_ref}\" t=\"s\"><v>{}</v></c>", strings.len()));
                strings.push(xml_escape(value));
            } else {
                sheet_rows.push_str(&format!("<c r=\"{cell_ref}\" t=\"inlineStr\"><is><t>{}</t></is></c>", xml_escape(value)));
            }
        }
        sheet_rows.push_str("</row>");
    }

    let sheet_name = xml_escape(title.chars().take(31).collect::<String>().as_str());
    let decl = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>";
    let mut content_types = format!(
        "{decl}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
         <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
         <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
         <Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/>\
         <Override PartName=\"/xl/worksheets/sheet1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>"
    );
    let mut wb_rels = format!(
        "{decl}<Relationships xmlns=\"{PKG_REL_NS}\"><Relationship Id=\"rId1\" Type=\"{REL_NS}/worksheet\" Target=\"worksheets/sheet1.xml\"/>"
    );
    if shared {
        content_types.push_str(
            "<Override PartName=\"/xl/sharedStrings.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml\"/>",
        );
        wb_rels.push_str(&format!("<Relationship Id=\"rId2\" Type=\"{REL_NS}/sharedStrings\" Target=\"sharedStrings.xml\"/>"));
    }
    content_types.push_str("</Types>");
    wb_rels.push_str("</Relationships>");

    let mut zip = ZipWriter::new();
    zip.add_file("[Content_Types].xml", content_types.into_bytes())?;
    zip.add_file(
        "_rels/.rels",
        format!("{decl}<Relationships xmlns=\"{PKG_REL_NS}\"><Relationship Id=\"rId1\" Type=\"{REL_NS}/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>")
            .into_bytes(),
    )?;
    zip.add_file(
        "xl/workbook.xml",
        format!("{decl}<workbook xmlns=\"{MAIN_NS}\" xmlns:r=\"{REL_NS}\"><sheets><sheet name=\"{sheet_name}\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>")
            .into_bytes(),
    )?;
    zip.add_file("xl/_rels/workbook.xml.rels", wb_rels.into_bytes())?;
    zip.add_file(
        "xl/worksheets/sheet1.xml",
        format!("{decl}<worksheet xmlns=\"{MAIN_NS}\"><sheetData>{sheet_rows}</sheetData></worksheet>").into_bytes(),
    )?;
    if shared {
        let items: String = strings.iter().map(|s| format!("<si><t>{s}</t></si>")).collect();
        zip.add_file(
            "xl/sharedStrings.xml",
            format!("{decl}<sst xmlns=\"{MAIN_NS}\" count=\"{n}\" uniqueCount=\"{n}\">{items}</sst>", n = strings.len()).into_bytes(),
        )?;
    }
    Ok(zip.finish()?)
}

fn column_letters(mut index: usize) -> String {
    let mut out = Vec::new();
    loop {
        out.push(b'A' + (index % 26) as u8);
        if index < 26 {
            break;
        }
        index = index / 26 - 1;
    }
    out.iter().rev().map(|&b| char::from(b)).collect()
}

fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

struct Seeds {
    out: PathBuf,
    xml_names: BTreeSet<String>,
}

impl Seeds {
    fn new(out: PathBuf) -> Self {
        Self { out, xml_names: BTreeSet::new() }
    }

    fn put(&mut self, target: &'static str, name: &str, bytes: &[u8]) -> Result<(), BoxError> {
        let dir = self.out.join(target);
        fs::create_dir_all(&dir)?;
        fs::write(dir.join(name), bytes)?;
        if XML_TARGETS.contains(&target) {
            collect_xml_names(bytes, &mut self.xml_names);
        }
        Ok(())
    }

    /// Adds every `.xml` / `.rels` part of a ZIP container as a standalone `parse_xml` seed.
    fn put_xml_entries(&mut self, prefix: &str, zip_bytes: &[u8]) -> Result<(), BoxError> {
        let archive = ZipArchive::from_bytes(zip_bytes)?;
        for (i, (name, data)) in archive.iter().enumerate() {
            if name.ends_with(".xml") || name.ends_with(".rels") {
                self.put("parse_xml", &format!("{prefix}-{i:02}.xml"), data)?;
            }
        }
        Ok(())
    }

    /// Element and attribute names seen in the XML seeds, as a libFuzzer dictionary for each
    /// XML-consuming target (the archive targets reach the same names through their ZIP layer).
    fn write_xml_dicts(&self) -> Result<(), BoxError> {
        let mut dict = String::new();
        for token in ["<?xml version=\"1.0\"?>", "<!DOCTYPE", "<![CDATA[", "]]>", "<!--", "-->", "&amp;", "&#x", "/>", "</", "=\""] {
            dict.push_str(&format!("{token:?}\n"));
        }
        for name in &self.xml_names {
            dict.push_str(&format!("\"<{name}\"\n\"</{name}>\"\n\" {name}=\\\"\"\n"));
        }
        for target in XML_TARGETS {
            fs::write(self.out.join(format!("{target}.dict")), &dict)?;
        }
        Ok(())
    }

    /// Prints how many seeds each target's entry point accepts and fails when a target has
    /// none, so an exporter or importer change that silently invalidates the seeds is noticed.
    fn report(&self) -> Result<(), BoxError> {
        let registry = FormatRegistry::default_registry();
        let mut starved = Vec::new();
        for target in ALL_TARGETS {
            let mut total = 0;
            let mut ok = 0;
            if let Ok(dir) = fs::read_dir(self.out.join(target)) {
                for entry in dir.flatten() {
                    total += 1;
                    ok += usize::from(accepted(target, &fs::read(entry.path())?, &registry));
                }
            }
            println!("{target}: {ok}/{total} seeds accepted");
            if ok == 0 {
                starved.push(*target);
            }
        }
        if starved.is_empty() { Ok(()) } else { Err(format!("no accepted seeds for: {}", starved.join(", ")).into()) }
    }
}

/// Collects `<Name` element names and `name=` attribute names (ASCII identifiers only, so every
/// token is a valid dictionary entry without escaping).
fn collect_xml_names(bytes: &[u8], names: &mut BTreeSet<String>) {
    let is_name = |b: &u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b':' | b'-');
    for (i, pair) in bytes.windows(2).enumerate() {
        let &[lead, first] = pair else { continue };
        if !matches!(lead, b'<' | b' ') || !first.is_ascii_alphabetic() {
            continue;
        }
        let rest = bytes.get(i + 1..).unwrap_or_default();
        let len = rest.iter().take_while(|b| is_name(b)).count();
        let followed_by_eq = rest.get(len) == Some(&b'=');
        if (lead == b'<' || followed_by_eq) && len <= 64 {
            names.insert(String::from_utf8_lossy(rest.get(..len).unwrap_or_default()).into_owned());
        }
    }
}
