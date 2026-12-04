//! HTML character-reference decoding: numeric references and the named references the site's
//! generator and hand-written pages use. Unknown or malformed references are kept as written.

const NAMED: &[(&str, &str)] = &[
    ("amp", "&"),
    ("lt", "<"),
    ("gt", ">"),
    ("quot", "\""),
    ("apos", "'"),
    ("nbsp", " "),
    ("ensp", " "),
    ("emsp", " "),
    ("thinsp", " "),
    ("hairsp", " "),
    ("ndash", "–"),
    ("mdash", "—"),
    ("hellip", "…"),
    ("lsquo", "‘"),
    ("rsquo", "’"),
    ("ldquo", "“"),
    ("rdquo", "”"),
    ("times", "×"),
    ("minus", "−"),
    ("le", "≤"),
    ("ge", "≥"),
    ("plusmn", "±"),
    ("middot", "·"),
    ("rarr", "→"),
    ("larr", "←"),
    ("harr", "↔"),
    ("copy", "©"),
    ("reg", "®"),
    ("trade", "™"),
    ("deg", "°"),
    ("micro", "µ"),
];

/// Longest reference body we look at (`&#x10FFFF;` and the named table fit easily).
const MAX_REF_LEN: usize = 10;

/// Decodes character references in `s`.
pub fn decode(s: &str) -> String {
    if !s.contains('&') {
        return s.to_owned();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(rest.get(..amp).unwrap_or(""));
        let after = rest.get(amp + 1..).unwrap_or("");
        match after.find(';').filter(|&semi| semi > 0 && semi <= MAX_REF_LEN).and_then(|semi| Some((semi, resolve(after.get(..semi)?)?))) {
            Some((semi, decoded)) => {
                out.push_str(&decoded);
                rest = after.get(semi + 1..).unwrap_or("");
            }
            None => {
                out.push('&');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

fn resolve(name: &str) -> Option<String> {
    if let Some(num) = name.strip_prefix('#') {
        let code = match num.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => num.parse::<u32>().ok()?,
        };
        // NUL and surrogates are not valid characters; keep the reference as written.
        return char::from_u32(code).filter(|&c| c != '\0').map(String::from);
    }
    NAMED.iter().find(|(n, _)| *n == name).map(|(_, v)| (*v).to_owned())
}
