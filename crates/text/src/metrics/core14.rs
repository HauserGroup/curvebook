use crate::markup::{SpanSlope, SpanWeight};

use super::is_combining_mark;

/// Clean-room Adobe Core-14 Helvetica (Regular/Bold/Oblique/BoldOblique) and Symbol advance
/// width for Unicode codepoint `ch`, normalized in `em` units (`width_1000 / 1000.0`).
#[must_use]
pub fn core14_advance_em(ch: char, weight: SpanWeight, _slope: SpanSlope) -> f64 {
    if is_combining_mark(ch) {
        return 0.0;
    }
    if let Some(w) = core14_ascii_width_1000(ch, weight) {
        return f64::from(w) / 1000.0;
    }
    if let Some(w) = core14_accented_latin_width_1000(ch, weight) {
        return f64::from(w) / 1000.0;
    }
    if let Some(w) = core14_cyrillic_width_1000(ch, weight) {
        return f64::from(w) / 1000.0;
    }
    if let Some(w) = core14_symbol_width_1000(ch) {
        return f64::from(w) / 1000.0;
    }
    if is_wide_cjk(ch) {
        return 1.0;
    }
    match ch {
        '\n' | '\r' => 0.0,
        '\t' => 4.0 * 0.278,
        '\u{00A0}' => 0.278,
        _ => 0.556,
    }
}

pub(super) fn core14_ascii_width_1000(ch: char, weight: SpanWeight) -> Option<u16> {
    if !ch.is_ascii() || ch.is_ascii_control() {
        return None;
    }
    let idx = (ch as usize).checked_sub(0x20)?;
    let table = match weight {
        SpanWeight::Regular => &HELVETICA_REGULAR_ASCII_WIDTHS,
        SpanWeight::Bold => &HELVETICA_BOLD_ASCII_WIDTHS,
    };
    table.get(idx).copied()
}

/// Core-14 Helvetica Regular widths for ASCII `0x20..=0x7E` in 1/1000 em units.
/// (Helvetica Oblique shares identical advance widths.)
const HELVETICA_REGULAR_ASCII_WIDTHS: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, // 0x20..0x2F: ' '..'/'
    556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556, // 0x30..0x3F: '0'..'?'
    1015, 667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833, 722, 778, // 0x40..0x4F: '@'..'O'
    667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 278, 278, 278, 469, 556, // 0x50..0x5F: 'P'..'_'
    333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556, // 0x60..0x6F: '`'..'o'
    556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584, // 0x70..0x7E: 'p'..'~'
];

/// Core-14 Helvetica Bold widths for ASCII `0x20..=0x7E` in 1/1000 em units.
/// (Helvetica BoldOblique shares identical advance widths.)
const HELVETICA_BOLD_ASCII_WIDTHS: [u16; 95] = [
    278, 333, 474, 556, 556, 889, 722, 238, 333, 333, 389, 584, 278, 333, 278, 278, // 0x20..0x2F
    556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 333, 333, 584, 584, 584, 611, // 0x30..0x3F
    975, 722, 722, 722, 722, 667, 611, 778, 722, 278, 556, 722, 611, 833, 722, 778, // 0x40..0x4F
    667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 333, 278, 333, 584, 556, // 0x50..0x5F
    333, 556, 611, 556, 611, 556, 333, 611, 611, 278, 278, 556, 278, 889, 611, 611, // 0x60..0x6F
    611, 611, 389, 556, 333, 611, 556, 778, 556, 556, 500, 389, 280, 389, 584, // 0x70..0x7E
];

pub(super) fn core14_symbol_width_1000(ch: char) -> Option<u16> {
    match ch {
        // Greek Uppercase (Adobe Symbol)
        '\u{0391}' => Some(722), // Alpha
        '\u{0392}' => Some(667), // Beta
        '\u{0393}' => Some(603), // Gamma
        '\u{0394}' => Some(612), // Delta
        '\u{0395}' => Some(611), // Epsilon
        '\u{0396}' => Some(611), // Zeta
        '\u{0397}' => Some(722), // Eta
        '\u{0398}' => Some(741), // Theta
        '\u{0399}' => Some(333), // Iota
        '\u{039A}' => Some(722), // Kappa
        '\u{039B}' => Some(686), // Lambda
        '\u{039C}' => Some(889), // Mu
        '\u{039D}' => Some(722), // Nu
        '\u{039E}' => Some(645), // Xi
        '\u{039F}' => Some(722), // Omicron
        '\u{03A0}' => Some(768), // Pi
        '\u{03A1}' => Some(556), // Rho
        '\u{03A3}' => Some(592), // Sigma
        '\u{03A4}' => Some(611), // Tau
        '\u{03A5}' => Some(690), // Upsilon
        '\u{03A6}' => Some(763), // Phi
        '\u{03A7}' => Some(722), // Chi
        '\u{03A8}' => Some(795), // Psi
        '\u{03A9}' => Some(768), // Omega

        // Greek Lowercase + variants (Adobe Symbol)
        '\u{03B1}' => Some(631),              // alpha
        '\u{03B2}' => Some(549),              // beta
        '\u{03B3}' => Some(411),              // gamma
        '\u{03B4}' => Some(494),              // delta
        '\u{03B5}' | '\u{03F5}' => Some(439), // epsilon / varepsilon
        '\u{03B6}' => Some(494),              // zeta
        '\u{03B7}' => Some(603),              // eta
        '\u{03B8}' => Some(521),              // theta
        '\u{03D1}' => Some(603),              // vartheta
        '\u{03B9}' => Some(329),              // iota
        '\u{03BA}' | '\u{03F0}' => Some(549), // kappa / varkappa
        '\u{03BB}' => Some(549),              // lambda
        '\u{03BC}' | '\u{00B5}' => Some(576), // mu / micro
        '\u{03BD}' => Some(521),              // nu
        '\u{03BE}' => Some(493),              // xi
        '\u{03BF}' => Some(549),              // omicron
        '\u{03C0}' => Some(549),              // pi
        '\u{03D6}' => Some(713),              // varpi
        '\u{03C1}' | '\u{03F1}' => Some(549), // rho / varrho
        '\u{03C2}' => Some(439),              // final sigma
        '\u{03C3}' => Some(603),              // sigma
        '\u{03C4}' => Some(439),              // tau
        '\u{03C5}' => Some(576),              // upsilon
        '\u{03C6}' => Some(521),              // phi
        '\u{03D5}' => Some(603),              // varphi
        '\u{03C7}' => Some(549),              // chi
        '\u{03C8}' => Some(686),              // psi
        '\u{03C9}' => Some(686),              // omega

        // Scientific, typographic & mathematical operators
        '\u{00B0}' | '\u{2218}' => Some(400), // degree / ring
        '\u{00B1}' | '\u{2213}' => Some(549), // plus-minus / minus-plus
        '\u{00B2}'
        | '\u{00B3}'
        | '\u{00B9}'
        | '\u{2070}'
        | '\u{2074}'..='\u{2079}'
        | '\u{207F}'
        | '\u{2080}'..='\u{2089}'
        | '\u{1D63}'..='\u{1D65}'
        | '\u{2090}'..='\u{209C}' => Some(333),
        '\u{207A}' | '\u{207B}' | '\u{207C}' | '\u{208A}' | '\u{208B}' | '\u{208C}' => Some(350),
        '\u{1D62}' | '\u{2071}' | '\u{207D}' | '\u{207E}' | '\u{208D}' | '\u{208E}' => Some(240),
        '\u{00B7}' => Some(250),                                         // middle dot
        '\u{00C5}' => Some(667),                                         // Angstrom A-ring
        '\u{00D7}' | '\u{00F7}' => Some(549),                            // times / divide
        '\u{2013}' | '\u{2500}' => Some(556),                            // en-dash / box horizontal
        '\u{2014}' | '\u{2026}' | '\u{2030}' | '\u{2122}' => Some(1000), // em-dash / ellipsis / permil / TM
        '\u{2018}' | '\u{2019}' => Some(222),                            // single quotes
        '\u{201C}' | '\u{201D}' | '\u{2039}' | '\u{203A}' => Some(333),  // double quotes / single guillemets
        '\u{00AB}' | '\u{00BB}' => Some(556),                            // double guillemets
        '\u{2020}' | '\u{2021}' | '\u{00A7}' => Some(556),               // dagger / double dagger / section
        '\u{2022}' => Some(350),                                         // bullet
        '\u{2032}' => Some(247),                                         // prime
        '\u{2033}' => Some(411),                                         // double prime
        '\u{00A9}' | '\u{00AE}' => Some(737),                            // copyright / registered
        '\u{2190}' | '\u{2192}' => Some(987),                            // left/right arrow
        '\u{2191}' | '\u{2193}' => Some(603),                            // up/down arrow
        '\u{2194}' => Some(1042),                                        // left-right arrow
        '\u{2200}' | '\u{2207}' | '\u{2208}' | '\u{2209}' | '\u{2211}' | '\u{221D}' | '\u{221E}' | '\u{226A}' | '\u{226B}' | '\u{2282}'
        | '\u{2286}' => Some(713),
        '\u{2202}' => Some(494), // partial
        '\u{2203}' | '\u{2212}' | '\u{221A}' | '\u{223C}' | '\u{2248}' | '\u{2260}' | '\u{2261}' | '\u{2264}' | '\u{2265}' => Some(549),
        '\u{2205}' | '\u{220F}' => Some(823), // empty set / product
        '\u{2229}' | '\u{222A}' => Some(768), // intersection / union
        '\u{222B}' => Some(274),              // integral
        '\u{2234}' => Some(863),              // therefore
        '\u{25B6}' | '\u{25B8}' | '\u{25BC}' | '\u{25BE}' => Some(556),
        _ => None,
    }
}

pub(super) fn core14_accented_latin_width_1000(ch: char, weight: SpanWeight) -> Option<u16> {
    let base = match ch {
        'À'..='Å' | 'Ā' | 'Ă' | 'Ą' => 'A',
        'Ç' | 'Ć' | 'Ĉ' | 'Ċ' | 'Č' => 'C',
        'Ď' | 'Đ' | 'Ð' => 'D',
        'È'..='Ë' | 'Ē' | 'Ĕ' | 'Ė' | 'Ę' | 'Ě' => 'E',
        'Ĝ' | 'Ğ' | 'Ġ' | 'Ģ' => 'G',
        'Ĥ' | 'Ħ' => 'H',
        'Ì'..='Ï' | 'Ĩ' | 'Ī' | 'Ĭ' | 'Į' | 'İ' => 'I',
        'Ĵ' => 'J',
        'Ķ' => 'K',
        'Ĺ' | 'Ļ' | 'Ľ' | 'Ŀ' | 'Ł' => 'L',
        'Ñ' | 'Ń' | 'Ņ' | 'Ň' | 'Ŋ' => 'N',
        'Ò'..='Ö' | 'Ø' | 'Ō' | 'Ŏ' | 'Ő' => 'O',
        'Ŕ' | 'Ŗ' | 'Ř' => 'R',
        'Ś' | 'Ŝ' | 'Ş' | 'Š' => 'S',
        'Ţ' | 'Ť' | 'Ŧ' => 'T',
        'Ù'..='Ü' | 'Ũ' | 'Ū' | 'Ŭ' | 'Ů' | 'Ű' | 'Ų' => 'U',
        'Ŵ' => 'W',
        'Ý' | 'Ŷ' | 'Ÿ' => 'Y',
        'Ź' | 'Ż' | 'Ž' => 'Z',
        'à'..='å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => 'c',
        'ď' | 'đ' | 'ð' => 'd',
        'è'..='ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => 'e',
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => 'g',
        'ĥ' | 'ħ' => 'h',
        'ì'..='ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => 'i',
        'ĵ' | '\u{0237}' => 'j',
        'ķ' | 'ĸ' => 'k',
        'ĺ' | 'ļ' | 'ľ' | 'ŀ' | 'ł' | 'ſ' => 'l',
        'ñ' | 'ń' | 'ņ' | 'ň' | 'ŋ' => 'n',
        'ò'..='ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => 'o',
        'ŕ' | 'ŗ' | 'ř' => 'r',
        'ś' | 'ŝ' | 'ş' | 'š' => 's',
        'ţ' | 'ť' | 'ŧ' => 't',
        'ù'..='ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => 'u',
        'ŵ' => 'w',
        'ý' | 'ÿ' | 'ŷ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        'Æ' | 'Œ' | 'Ĳ' => return Some(if ch == 'Ĳ' { 722 } else { 1000 }),
        'æ' | 'œ' | 'ß' => return Some(if ch == 'ß' { 611 } else { 889 }),
        _ => return None,
    };
    core14_ascii_width_1000(base, weight)
}

pub(super) fn core14_cyrillic_width_1000(ch: char, weight: SpanWeight) -> Option<u16> {
    let base = match ch {
        'А' => 'A',
        'Б' | 'В' | 'Г' | 'Е' | 'Ё' | 'З' | 'Р' | 'С' | 'Т' | 'У' | 'Ь' | 'Э' => 'E',
        'Д' | 'Ж' | 'М' | 'Ф' | 'Ы' | 'Ю' => return Some(if matches!(ch, 'Ж' | 'М' | 'Ю') { 889 } else { 778 }),
        'Ш' | 'Щ' => return Some(944),
        'И' | 'Й' | 'К' | 'Л' | 'Н' | 'О' | 'П' | 'Х' | 'Ц' | 'Ч' | 'Ъ' | 'Я' => 'H',
        'а' | 'б' | 'в' | 'г' | 'д' | 'е' | 'ё' | 'з' | 'и' | 'й' | 'к' | 'л' | 'н' | 'о' | 'п' | 'р' | 'с' | 'т' | 'у' | 'х' | 'ц' | 'ч' | 'ъ'
        | 'ь' | 'э' | 'я' => 'a',
        'ж' | 'м' | 'ф' | 'ш' | 'щ' | 'ы' | 'ю' => return Some(if matches!(ch, 'ш' | 'щ') { 833 } else { 778 }),
        _ => return None,
    };
    core14_ascii_width_1000(base, weight)
}

pub(crate) const fn is_wide_cjk(ch: char) -> bool {
    matches!(
        ch as u32,
        0x3000..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF01..=0xFF60
    )
}
