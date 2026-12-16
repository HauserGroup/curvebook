//! Zero-dependency "did you mean?" suggestion helpers for unknown command IDs,
//! parameter keys, MCP tool names, and CLI subcommands.

const MAX_INPUT_CHARS: usize = 128;

/// Return the closest candidate from `candidates` for `input` using ASCII
/// case-insensitive Optimal String Alignment (restricted Damerau–Levenshtein)
/// distance, or `None` when no candidate is close enough.
#[must_use]
pub fn closest_match<'a>(input: &str, candidates: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    let query: Vec<char> = input.chars().map(|c| c.to_ascii_lowercase()).collect();
    let qlen = query.len();
    if qlen <= 2 || qlen > MAX_INPUT_CHARS {
        return None;
    }
    let max_dist = max_edit_distance(qlen);
    let q_first = query.first().copied();

    let mut best: Option<(&'a str, usize, bool)> = None;
    for candidate in candidates {
        let cand: Vec<char> = candidate.chars().map(|c| c.to_ascii_lowercase()).collect();
        let clen = cand.len();
        if clen == 0 || clen > MAX_INPUT_CHARS || qlen.abs_diff(clen) > max_dist {
            continue;
        }
        let dist = osa_distance(&query, &cand, max_dist);
        if candidate == input || dist > max_dist || dist.saturating_mul(2) > clen {
            continue;
        }
        let same_first = cand.first().copied() == q_first;
        let better = match best {
            None => true,
            Some((b_str, b_dist, b_first)) => {
                (dist < b_dist) || (dist == b_dist && same_first && !b_first) || (dist == b_dist && same_first == b_first && candidate < b_str)
            }
        };
        if better {
            best = Some((candidate, dist, same_first));
        }
    }
    best.map(|(s, _, _)| s)
}

/// Format an `"unknown {kind} `{unknown}`"` message, appending
/// `"; did you mean `{suggestion}`?"` when a close candidate exists.
#[must_use]
pub fn format_unknown<'a>(kind: &str, unknown: &str, candidates: impl IntoIterator<Item = &'a str>) -> String {
    match closest_match(unknown, candidates) {
        Some(suggestion) => format!("unknown {kind} `{unknown}`; did you mean `{suggestion}`?"),
        None => format!("unknown {kind} `{unknown}`"),
    }
}

const fn max_edit_distance(len: usize) -> usize {
    match len {
        0..=2 => 0,
        3..=4 => 1,
        5..=9 => 2,
        _ => 3,
    }
}

/// Restricted Damerau–Levenshtein (Optimal String Alignment) distance with early exit.
fn osa_distance(a: &[char], b: &[char], max_dist: usize) -> usize {
    let m = a.len();
    let n = b.len();
    let mut prev_prev = vec![0usize; n.saturating_add(1)];
    let mut prev: Vec<usize> = (0..=n).collect();
    let mut curr = vec![0usize; n.saturating_add(1)];

    for i in 1..=m {
        if let Some(slot) = curr.first_mut() {
            *slot = i;
        }
        let mut row_min = i;
        let ai = a.get(i.saturating_sub(1)).copied();
        let ai_prev = if i > 1 { a.get(i.saturating_sub(2)).copied() } else { None };

        for j in 1..=n {
            let bj = b.get(j.saturating_sub(1)).copied();
            let cost = usize::from(ai != bj);
            let del = prev.get(j).copied().unwrap_or(max_dist.saturating_add(1)).saturating_add(1);
            let ins = curr.get(j.saturating_sub(1)).copied().unwrap_or(max_dist.saturating_add(1)).saturating_add(1);
            let sub = prev.get(j.saturating_sub(1)).copied().unwrap_or(max_dist.saturating_add(1)).saturating_add(cost);
            let mut val = del.min(ins).min(sub);

            if i > 1 && j > 1 {
                let bj_prev = b.get(j.saturating_sub(2)).copied();
                if ai == bj_prev && ai_prev == bj {
                    let trans = prev_prev.get(j.saturating_sub(2)).copied().unwrap_or(max_dist.saturating_add(1)).saturating_add(1);
                    val = val.min(trans);
                }
            }
            if let Some(slot) = curr.get_mut(j) {
                *slot = val;
            }
            row_min = row_min.min(val);
        }

        if row_min > max_dist {
            return max_dist.saturating_add(1);
        }
        std::mem::swap(&mut prev_prev, &mut prev);
        std::mem::swap(&mut prev, &mut curr);
    }
    prev.get(n).copied().unwrap_or(max_dist.saturating_add(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_transpositions_insertions_deletions_and_case() {
        let fields = ["title", "width", "sheet_id", "cells", "row", "col"];
        assert_eq!(closest_match("titel", fields), Some("title"));
        assert_eq!(closest_match("widht", fields), Some("width"));
        assert_eq!(closest_match("sheet_idd", fields), Some("sheet_id"));
        assert_eq!(closest_match("sheetId", fields), Some("sheet_id"));
        assert_eq!(closest_match("rwo", fields), Some("row"));
    }

    #[test]
    fn matches_dotted_command_ids() {
        let cmds = ["sheet.createData", "sheet.delete", "table.setCells", "analysis.run"];
        assert_eq!(closest_match("sheet.creatData", cmds), Some("sheet.createData"));
        assert_eq!(closest_match("sheet.createdata", cmds), Some("sheet.createData"));
        assert_eq!(closest_match("SHEET.DELETE", cmds), Some("sheet.delete"));
        assert_eq!(closest_match("table.setCell", cmds), Some("table.setCells"));
    }

    #[test]
    fn rejects_distant_short_or_hostile_inputs() {
        let fields = ["title", "width", "sheet_id", "row"];
        assert_eq!(closest_match("", fields), None);
        assert_eq!(closest_match("a", fields), None);
        assert_eq!(closest_match("ab", fields), None);
        assert_eq!(closest_match("xyzzy", fields), None);
        assert_eq!(closest_match("bogus", fields), None);
        let huge = "a".repeat(10_000);
        assert_eq!(closest_match(&huge, fields), None);
    }

    #[test]
    fn formats_unknown_with_and_without_suggestion() {
        assert_eq!(format_unknown("field", "titel", ["title", "nested"]), "unknown field `titel`; did you mean `title`?");
        assert_eq!(format_unknown("field", "xyzzy", ["title", "nested"]), "unknown field `xyzzy`");
    }
}
