//! Deterministic seeded `SplitMix64` PRNG and row-range encoder shared by `import_fidelity_guard`.

use std::collections::BTreeSet;

pub(super) const DEFAULT_SEED: u64 = 0x2026_1228_A4C7_1F0D;

#[derive(Clone)]
pub(super) struct Rng(u64);

impl Rng {
    pub(super) fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub(super) fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub(super) fn range(&mut self, upper: usize) -> usize {
        assert!(upper > 0);
        (self.next_u64() as usize) % upper
    }

    pub(super) fn bool(&mut self, numerator: usize, denominator: usize) -> bool {
        self.range(denominator) < numerator
    }

    pub(super) fn choose<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.range(items.len())]
    }

    /// Generate a finite non-trivial numeric value alongside its canonical CSV token.
    pub(super) fn number_and_token(&mut self) -> (f64, String) {
        match self.range(6) {
            0 => {
                let v = (self.range(19_999) as i64 - 9_999) as f64;
                (v, format!("{v:.0}"))
            }
            1 => {
                let whole = self.range(500) as i64 - 250;
                let frac = self.range(9_999) + 1;
                let s = format!("{whole}.{frac:04}");
                let v: f64 = s.parse().unwrap();
                (v, s)
            }
            2 => {
                let mant = ((self.range(900) + 100) as f64) / 100.0;
                let exp = self.range(17) as i32 - 8;
                let sign = if self.bool(1, 2) { "-" } else { "" };
                let s = format!("{sign}{mant:.2}e{exp}");
                let v: f64 = s.parse().unwrap();
                (v, s)
            }
            3 => {
                let v = 10.0_f64.powi(-(self.range(4) as i32 + 1)) * ((self.range(99) + 1) as f64);
                let s = format!("{v:.6}");
                let parsed: f64 = s.parse().unwrap();
                (parsed, s)
            }
            4 => {
                const EXTREMES: &[(f64, &str)] =
                    &[(5e-324, "5e-324"), (2.225_073_858_507_201_4e-308, "2.2250738585072014e-308"), (1e150, "1e150"), (-1e150, "-1e150")];
                let (v, s) = *self.choose(EXTREMES);
                (v, s.to_owned())
            }
            _ => {
                let base = (self.range(9_000) + 1_000) as f64 / 100.0;
                let tweak = (self.range(999) + 1) as f64 * 0.0001;
                let s = format!("{:.4}", base + tweak);
                let v: f64 = s.parse().unwrap();
                (v, s)
            }
        }
    }

    pub(super) fn distinct_positive_numbers(&mut self, count: usize) -> Vec<(f64, String)> {
        let mut out = Vec::with_capacity(count);
        for i in 0..count {
            let v = (i as f64) * 3.25 + ((self.range(200) + 1) as f64) / 100.0 + 1.0;
            let s = format!("{v:.2}");
            let parsed: f64 = s.parse().unwrap();
            out.push((parsed, s));
        }
        out
    }

    pub(super) fn iso_date(&mut self) -> String {
        let year = 2018 + self.range(10);
        let month = 1 + self.range(12);
        let max_day = match month {
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            _ => 31,
        };
        let day = 1 + self.range(max_day);
        format!("{year:04}-{month:02}-{day:02}")
    }

    pub(super) fn hms(&mut self) -> (String, f64) {
        let h = self.range(48);
        let m = self.range(60);
        let s = self.range(60);
        let total_secs = (h as f64) * 3_600.0 + (m as f64) * 60.0 + (s as f64);
        (format!("{h:02}:{m:02}:{s:02}"), total_secs)
    }

    pub(super) fn row_exclusions(&mut self, rows: usize) -> (BTreeSet<usize>, String) {
        let mut set = BTreeSet::new();
        for r in 0..rows {
            if self.bool(1, 3) {
                set.insert(r);
            }
        }
        (set.clone(), encode_row_ranges(&set))
    }
}

pub(super) fn encode_row_ranges(rows: &BTreeSet<usize>) -> String {
    let mut parts = Vec::new();
    let mut iter = rows.iter().copied();
    let Some(mut start) = iter.next() else {
        return String::new();
    };
    let mut end = start;
    for r in iter {
        if r == end + 1 {
            end = r;
        } else {
            parts.push(if start == end { format!("{start}") } else { format!("{start}~{end}") });
            start = r;
            end = r;
        }
    }
    parts.push(if start == end { format!("{start}") } else { format!("{start}~{end}") });
    parts.join(",")
}
