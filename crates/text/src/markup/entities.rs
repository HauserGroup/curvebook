//! LaTeX Greek/math escape tables, roman operator names, and HTML entity decoding.

/// Look up a standard TeX roman-font mathematical operator name (e.g., `"log"`, `"sin"`, `"exp"`).
#[must_use]
pub fn lookup_roman_operator(name: &str) -> Option<&'static str> {
    match name {
        "log" => Some("log"),
        "ln" => Some("ln"),
        "exp" => Some("exp"),
        "sin" => Some("sin"),
        "cos" => Some("cos"),
        "tan" => Some("tan"),
        "sinh" => Some("sinh"),
        "cosh" => Some("cosh"),
        "tanh" => Some("tanh"),
        "arcsin" => Some("arcsin"),
        "arccos" => Some("arccos"),
        "arctan" => Some("arctan"),
        "sec" => Some("sec"),
        "csc" => Some("csc"),
        "cot" => Some("cot"),
        "max" => Some("max"),
        "min" => Some("min"),
        "lim" => Some("lim"),
        "sup" => Some("sup"),
        "inf" => Some("inf"),
        "arg" => Some("arg"),
        "det" => Some("det"),
        "dim" => Some("dim"),
        "gcd" => Some("gcd"),
        "lg" => Some("lg"),
        "erf" => Some("erf"),
        "erfc" => Some("erfc"),
        _ => None,
    }
}

/// Look up any supported LaTeX Greek or mathematical symbol escape name (e.g., `"alpha"`, `"pm"`).
#[must_use]
pub fn lookup_latex_escape(name: &str) -> Option<&'static str> {
    if let Some(greek) = lookup_greek_escape(name) {
        return Some(greek);
    }
    lookup_math_escape(name)
}

/// Look up a TeX Greek letter escape name (e.g., `"alpha"` -> `"α"`, `"Omega"` -> `"Ω"`).
#[must_use]
pub fn lookup_greek_escape(name: &str) -> Option<&'static str> {
    match name {
        "alpha" => Some("\u{03B1}"),
        "beta" => Some("\u{03B2}"),
        "gamma" => Some("\u{03B3}"),
        "delta" => Some("\u{03B4}"),
        "epsilon" => Some("\u{03F5}"),
        "varepsilon" => Some("\u{03B5}"),
        "zeta" => Some("\u{03B6}"),
        "eta" => Some("\u{03B7}"),
        "theta" => Some("\u{03B8}"),
        "vartheta" => Some("\u{03D1}"),
        "iota" => Some("\u{03B9}"),
        "kappa" => Some("\u{03BA}"),
        "varkappa" => Some("\u{03F0}"),
        "lambda" => Some("\u{03BB}"),
        "mu" | "micro" => Some("\u{03BC}"),
        "nu" => Some("\u{03BD}"),
        "xi" => Some("\u{03BE}"),
        "omicron" => Some("\u{03BF}"),
        "pi" => Some("\u{03C0}"),
        "varpi" => Some("\u{03D6}"),
        "rho" => Some("\u{03C1}"),
        "varrho" => Some("\u{03F1}"),
        "varsigma" => Some("\u{03C2}"),
        "sigma" => Some("\u{03C3}"),
        "tau" => Some("\u{03C4}"),
        "upsilon" => Some("\u{03C5}"),
        "phi" => Some("\u{03D5}"),
        "varphi" => Some("\u{03C6}"),
        "chi" => Some("\u{03C7}"),
        "psi" => Some("\u{03C8}"),
        "omega" => Some("\u{03C9}"),
        "Alpha" => Some("\u{0391}"),
        "Beta" => Some("\u{0392}"),
        "Gamma" => Some("\u{0393}"),
        "Delta" => Some("\u{0394}"),
        "Epsilon" => Some("\u{0395}"),
        "Zeta" => Some("\u{0396}"),
        "Eta" => Some("\u{0397}"),
        "Theta" => Some("\u{0398}"),
        "Iota" => Some("\u{0399}"),
        "Kappa" => Some("\u{039A}"),
        "Lambda" => Some("\u{039B}"),
        "Mu" => Some("\u{039C}"),
        "Nu" => Some("\u{039D}"),
        "Xi" => Some("\u{039E}"),
        "Omicron" => Some("\u{039F}"),
        "Pi" => Some("\u{03A0}"),
        "Rho" => Some("\u{03A1}"),
        "Sigma" => Some("\u{03A3}"),
        "Tau" => Some("\u{03A4}"),
        "Upsilon" => Some("\u{03A5}"),
        "Phi" => Some("\u{03A6}"),
        "Chi" => Some("\u{03A7}"),
        "Psi" => Some("\u{03A8}"),
        "Omega" | "ohm" => Some("\u{03A9}"),
        _ => None,
    }
}

/// Look up a TeX mathematical/scientific symbol escape name (e.g., `"pm"` -> `"±"`, `"leq"` -> `"≤"`).
#[must_use]
pub fn lookup_math_escape(name: &str) -> Option<&'static str> {
    match name {
        "pm" => Some("\u{00B1}"),
        "mp" => Some("\u{2213}"),
        "times" => Some("\u{00D7}"),
        "div" => Some("\u{00F7}"),
        "cdot" => Some("\u{00B7}"),
        "bullet" => Some("\u{2022}"),
        "le" | "leq" => Some("\u{2264}"),
        "ge" | "geq" => Some("\u{2265}"),
        "ne" | "neq" => Some("\u{2260}"),
        "approx" => Some("\u{2248}"),
        "equiv" => Some("\u{2261}"),
        "sim" => Some("\u{223C}"),
        "propto" => Some("\u{221D}"),
        "ll" => Some("\u{226A}"),
        "gg" => Some("\u{226B}"),
        "infty" => Some("\u{221E}"),
        "minus" => Some("\u{2212}"),
        "degree" | "deg" | "textdegree" => Some("\u{00B0}"),
        "circ" => Some("\u{2218}"),
        "prime" => Some("\u{2032}"),
        "dprime" => Some("\u{2033}"),
        "perthousand" | "permil" => Some("\u{2030}"),
        "angstrom" | "AA" => Some("\u{00C5}"),
        "partial" => Some("\u{2202}"),
        "nabla" => Some("\u{2207}"),
        "sum" => Some("\u{2211}"),
        "prod" => Some("\u{220F}"),
        "int" => Some("\u{222B}"),
        "sqrt" => Some("\u{221A}"),
        "to" | "rightarrow" => Some("\u{2192}"),
        "leftarrow" => Some("\u{2190}"),
        "leftrightarrow" => Some("\u{2194}"),
        "uparrow" => Some("\u{2191}"),
        "downarrow" => Some("\u{2193}"),
        "therefore" => Some("\u{2234}"),
        "forall" => Some("\u{2200}"),
        "exists" => Some("\u{2203}"),
        "in" => Some("\u{2208}"),
        "notin" => Some("\u{2209}"),
        "subset" => Some("\u{2282}"),
        "subseteq" => Some("\u{2286}"),
        "cup" => Some("\u{222A}"),
        "cap" => Some("\u{2229}"),
        "emptyset" => Some("\u{2205}"),
        "dag" | "dagger" => Some("\u{2020}"),
        "ddag" | "ddagger" => Some("\u{2021}"),
        "sect" | "S" => Some("\u{00A7}"),
        "copyright" => Some("\u{00A9}"),
        "registered" => Some("\u{00AE}"),
        "trademark" => Some("\u{2122}"),
        "ldots" | "dots" => Some("\u{2026}"),
        "ndash" => Some("\u{2013}"),
        "mdash" => Some("\u{2014}"),
        "percent" => Some("%"),
        "textbackslash" => Some("\\"),
        "textless" => Some("<"),
        "textgreater" => Some(">"),
        "space" => Some(" "),
        "quad" => Some("  "),
        "qquad" => Some("    "),
        _ => None,
    }
}

pub(super) fn parse_html_entity(rest: &str) -> Option<(String, usize)> {
    let after = rest.strip_prefix('&')?;
    let semi_idx = after.as_bytes().iter().take(17).position(|&b| b == b';')?;
    if semi_idx == 0 || semi_idx > 16 {
        return None;
    }
    let name = after.get(..semi_idx)?;
    let consumed = 1 + name.len() + 1;
    if let Some(hex) = name.strip_prefix("#x").or_else(|| name.strip_prefix("#X")) {
        let code = u32::from_str_radix(hex, 16).ok()?;
        let ch = valid_entity_char(code)?;
        return Some((ch.to_string(), consumed));
    }
    if let Some(dec) = name.strip_prefix('#') {
        let code = dec.parse::<u32>().ok()?;
        let ch = valid_entity_char(code)?;
        return Some((ch.to_string(), consumed));
    }
    let mapped = lookup_html_entity(name)?;
    Some((mapped.to_owned(), consumed))
}

fn valid_entity_char(code: u32) -> Option<char> {
    if code == 0 {
        return None;
    }
    char::from_u32(code)
}

fn lookup_html_entity(name: &str) -> Option<&'static str> {
    // Preserve HTML5 named entity forms for epsilon and phi (distinct from TeX backslash escapes; `CB-1795`).
    match name {
        "epsilon" => return Some("\u{03B5}"),
        "varepsilon" => return Some("\u{03F5}"),
        "phi" => return Some("\u{03C6}"),
        "varphi" => return Some("\u{03D5}"),
        _ => {}
    }
    if let Some(greek) = lookup_greek_escape(name) {
        return Some(greek);
    }
    match name {
        "pm" | "plusmn" => Some("\u{00B1}"),
        "times" => Some("\u{00D7}"),
        "divide" => Some("\u{00F7}"),
        "middot" => Some("\u{00B7}"),
        "bull" => Some("\u{2022}"),
        "le" => Some("\u{2264}"),
        "ge" => Some("\u{2265}"),
        "ne" => Some("\u{2260}"),
        "asymp" | "approx" => Some("\u{2248}"),
        "equiv" => Some("\u{2261}"),
        "sim" => Some("\u{223C}"),
        "prop" => Some("\u{221D}"),
        "infin" => Some("\u{221E}"),
        "minus" => Some("\u{2212}"),
        "deg" => Some("\u{00B0}"),
        "prime" => Some("\u{2032}"),
        "Prime" => Some("\u{2033}"),
        "permil" => Some("\u{2030}"),
        "angst" => Some("\u{00C5}"),
        "part" => Some("\u{2202}"),
        "nabla" => Some("\u{2207}"),
        "sum" => Some("\u{2211}"),
        "prod" => Some("\u{220F}"),
        "int" => Some("\u{222B}"),
        "radic" => Some("\u{221A}"),
        "rarr" => Some("\u{2192}"),
        "larr" => Some("\u{2190}"),
        "harr" => Some("\u{2194}"),
        "uarr" => Some("\u{2191}"),
        "darr" => Some("\u{2193}"),
        "forall" => Some("\u{2200}"),
        "exist" => Some("\u{2203}"),
        "isin" => Some("\u{2208}"),
        "notin" => Some("\u{2209}"),
        "sub" => Some("\u{2282}"),
        "sube" => Some("\u{2286}"),
        "cup" => Some("\u{222A}"),
        "cap" => Some("\u{2229}"),
        "empty" => Some("\u{2205}"),
        "dagger" => Some("\u{2020}"),
        "Dagger" => Some("\u{2021}"),
        "sect" => Some("\u{00A7}"),
        "copy" => Some("\u{00A9}"),
        "reg" => Some("\u{00AE}"),
        "trade" => Some("\u{2122}"),
        "hellip" => Some("\u{2026}"),
        "ndash" => Some("\u{2013}"),
        "mdash" => Some("\u{2014}"),
        "lt" => Some("<"),
        "gt" => Some(">"),
        "amp" => Some("&"),
        "quot" => Some("\""),
        "apos" => Some("'"),
        "nbsp" => Some("\u{00A0}"),
        _ => None,
    }
}
