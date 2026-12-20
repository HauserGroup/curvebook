#![no_main]

use curvebook_doc::{SubcolumnMode, TableKind};
use curvebook_format::{CsvOptions, decode_delimited_text_bytes, import_csv_to_datasheet};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(text) = decode_delimited_text_bytes(data, "csv") {
        let _ = import_csv_to_datasheet("fuzz-csv", "Fuzz", &text, TableKind::Xy, SubcolumnMode::Single, &CsvOptions::default());

        let semi_eu = CsvOptions { delimiter: ';', decimal_separator: ',', ..CsvOptions::default() };
        let _ = import_csv_to_datasheet("fuzz-csv-eu", "Fuzz", &text, TableKind::Column, SubcolumnMode::Single, &semi_eu);

        let tsv = CsvOptions { delimiter: '\t', ..CsvOptions::default() };
        let _ = import_csv_to_datasheet("fuzz-tsv", "Fuzz", &text, TableKind::Grouped, SubcolumnMode::RawReplicates(3), &tsv);
    }
});
