//! Pure-Rust Windows SID and SDDL parser/validator (compiled on all targets).

use super::WindowsPrivateObjectKind;

/// Structured error returned by [`parse_whoami_user_sid_csv`] and [`validate_windows_private_sddl`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WindowsAclError {
    /// Input string (`whoami` CSV or SDDL) was empty or syntactically malformed.
    InvalidSyntax { detail: String },
    /// User SID did not match the expected `S-1-...` format.
    InvalidSid { detail: String },
    /// SDDL security descriptor grants access to an untrusted owner or trustee or lacks protection.
    UntrustedAcl { detail: String },
}

impl std::fmt::Display for WindowsAclError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidSyntax { detail } | Self::InvalidSid { detail } | Self::UntrustedAcl { detail } => f.write_str(detail),
        }
    }
}

impl std::error::Error for WindowsAclError {}

/// Parse the current user's Windows SID from `whoami /user /fo csv /nh` stdout.
///
/// Compiled on all platforms so it can be unit-tested on non-Windows hosts.
///
/// # Errors
/// Returns [`WindowsAclError`] when `stdout` is empty, malformed CSV, or does not contain
/// a valid Windows SID (`S-1-...`).
pub fn parse_whoami_user_sid_csv(stdout: &str) -> Result<String, WindowsAclError> {
    let trimmed_bom = stdout.trim_prefix('\u{feff}');
    let Some(first_line) = trimmed_bom.lines().map(str::trim).find(|line| !line.is_empty()) else {
        return Err(WindowsAclError::InvalidSyntax { detail: String::from("whoami output was empty") });
    };
    let fields = parse_csv_row(first_line).map_err(|detail| WindowsAclError::InvalidSyntax { detail })?;
    let Some(raw_sid) = fields.get(1) else {
        return Err(WindowsAclError::InvalidSyntax { detail: format!("whoami CSV row expected 2 columns, found {}", fields.len()) });
    };
    let sid = raw_sid.trim();
    if !is_valid_windows_sid(sid) {
        return Err(WindowsAclError::InvalidSid { detail: format!("invalid Windows SID `{sid}` in whoami output") });
    }
    Ok(sid.to_ascii_uppercase())
}

/// Return `true` when `sid` is a syntactically valid Windows SID (`S-1-<authority>-<subauthority>...`).
#[cfg(any(windows, test))]
#[must_use]
pub(crate) fn is_valid_user_sid(sid: &str) -> bool {
    is_valid_windows_sid(sid)
}

/// Build a protected Windows DACL SDDL string granting full control exclusively to `sid`.
///
/// - Directories (`is_dir = true`): `D:P(A;OICI;FA;;;{sid})`
/// - Files (`is_dir = false`): `D:P(A;;FA;;;{sid})`
///
/// # Errors
/// Returns [`WindowsAclError::InvalidSid`] when `sid` is not a valid Windows SID (`S-1-...`).
#[cfg(any(windows, test))]
pub(crate) fn build_windows_private_dacl_sddl(sid: &str, is_dir: bool) -> Result<String, WindowsAclError> {
    if !is_valid_user_sid(sid) {
        return Err(WindowsAclError::InvalidSid { detail: format!("invalid Windows user SID `{sid}`") });
    }
    let sid_upper = sid.to_ascii_uppercase();
    if is_dir { Ok(format!("D:P(A;OICI;FA;;;{sid_upper})")) } else { Ok(format!("D:P(A;;FA;;;{sid_upper})")) }
}

/// Validate a Windows SDDL security descriptor string for a private directory or token file.
///
/// Enforces:
/// - Trusted owner (`O:`) in `{current_user_sid, BA, LA, S-1-5-32-544, SY, S-1-5-18}` (case-insensitive).
/// - Explicit DACL (`D:`) section present and not `D:NO_ACCESS_CONTROL`.
/// - Every Allow ACE (`A`, `OA`, `XA`, `ZA`) grants access only to trustees in
///   `{current_user_sid, SY, S-1-5-18, BA, LA, S-1-5-32-544, OW, S-1-3-4}` (plus `CO` / `S-1-3-0` on
///   [`WindowsPrivateObjectKind::Directory`] only when the `IO` inherit-only flag is present).
/// - For [`WindowsPrivateObjectKind::TokenFileCreated`], additionally requires a protected DACL
///   (`P` flag), zero inherited (`ID`) Allow ACEs, and at least one Allow ACE.
///
/// Compiled on all platforms so it can be unit-tested on non-Windows hosts.
///
/// # Errors
/// Returns [`WindowsAclError`] if the SDDL is malformed or grants access to an untrusted
/// owner or trustee.
pub fn validate_windows_private_sddl(sddl: &str, current_user_sid: &str, kind: WindowsPrivateObjectKind) -> Result<(), WindowsAclError> {
    let sid = current_user_sid.trim();
    if !is_valid_windows_sid(sid) {
        return Err(WindowsAclError::InvalidSid { detail: format!("invalid current user SID `{current_user_sid}`") });
    }
    let trimmed = sddl.trim();
    if trimmed.is_empty() {
        return Err(WindowsAclError::InvalidSyntax { detail: String::from("SDDL string is empty") });
    }

    let sections = parse_sddl_sections(trimmed).map_err(|detail| WindowsAclError::InvalidSyntax { detail })?;
    let owner =
        sections.owner.ok_or_else(|| WindowsAclError::InvalidSyntax { detail: String::from("SDDL is missing required owner `O:` section") })?.trim();
    if owner.is_empty() {
        return Err(WindowsAclError::InvalidSyntax { detail: String::from("SDDL owner `O:` section is empty") });
    }
    if !is_allowed_sddl_owner(owner, sid) {
        return Err(WindowsAclError::UntrustedAcl { detail: format!("SDDL owner `{owner}` is not trusted for current user `{sid}`") });
    }

    let dacl =
        sections.dacl.ok_or_else(|| WindowsAclError::InvalidSyntax { detail: String::from("SDDL is missing required DACL `D:` section") })?.trim();
    if dacl.is_empty() {
        return Err(WindowsAclError::InvalidSyntax { detail: String::from("SDDL DACL `D:` section is empty") });
    }
    if dacl.eq_ignore_ascii_case("NO_ACCESS_CONTROL") {
        return Err(WindowsAclError::UntrustedAcl { detail: String::from("SDDL DACL is `D:NO_ACCESS_CONTROL` (unrestricted access)") });
    }

    let (flags_str, aces_str) = match dacl.find('(') {
        Some(idx) => {
            let flags = dacl.get(..idx).unwrap_or("");
            let aces = dacl.get(idx..).unwrap_or("");
            (flags.trim(), aces.trim())
        }
        None => (dacl, ""),
    };

    if flags_str.eq_ignore_ascii_case("NO_ACCESS_CONTROL") {
        return Err(WindowsAclError::UntrustedAcl { detail: String::from("SDDL DACL is `D:NO_ACCESS_CONTROL` (unrestricted access)") });
    }
    let has_protected = parse_dacl_flags_is_protected(flags_str).map_err(|detail| WindowsAclError::InvalidSyntax { detail })?;
    if kind == WindowsPrivateObjectKind::TokenFileCreated && !has_protected {
        return Err(WindowsAclError::UntrustedAcl { detail: String::from("created token file DACL must be protected (missing `P` flag)") });
    }

    let aces = parse_sddl_aces(aces_str).map_err(|detail| WindowsAclError::InvalidSyntax { detail })?;
    let mut allow_ace_count = 0usize;
    for ace in aces {
        if !is_allow_ace_type(ace.ace_type) {
            continue;
        }
        allow_ace_count = allow_ace_count.saturating_add(1);
        let (has_io, has_id) = parse_ace_flags(ace.ace_flags).map_err(|detail| WindowsAclError::InvalidSyntax { detail })?;
        if kind == WindowsPrivateObjectKind::TokenFileCreated && has_id {
            return Err(WindowsAclError::UntrustedAcl {
                detail: format!("created token file has inherited (`ID`) Allow ACE for trustee `{}`", ace.trustee),
            });
        }
        let allowed = is_allowed_sddl_trustee(ace.trustee, sid)
            || (kind == WindowsPrivateObjectKind::Directory && has_io && is_creator_owner_trustee(ace.trustee));
        if !allowed {
            return Err(WindowsAclError::UntrustedAcl { detail: format!("SDDL Allow ACE grants access to untrusted trustee `{}`", ace.trustee) });
        }
    }

    if kind == WindowsPrivateObjectKind::TokenFileCreated && allow_ace_count == 0 {
        return Err(WindowsAclError::UntrustedAcl { detail: String::from("created token file DACL contains no Allow ACEs") });
    }
    Ok(())
}

fn parse_csv_row(line: &str) -> Result<Vec<String>, String> {
    let mut fields = Vec::new();
    let mut current = String::new();
    let mut chars = line.chars().peekable();
    let mut in_quotes = false;
    let mut field_started = false;

    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    let _ = chars.next();
                    current.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                current.push(ch);
            }
        } else if ch == '"' && !field_started {
            in_quotes = true;
            field_started = true;
        } else if ch == ',' {
            fields.push(std::mem::take(&mut current));
            field_started = false;
        } else {
            current.push(ch);
            field_started = true;
        }
    }

    if in_quotes {
        return Err(String::from("unterminated quoted field in CSV row"));
    }
    fields.push(current);
    Ok(fields)
}

fn is_valid_windows_sid(sid: &str) -> bool {
    let mut parts = sid.split('-');
    let Some(prefix) = parts.next() else {
        return false;
    };
    if !prefix.eq_ignore_ascii_case("S") {
        return false;
    }
    let Some(revision) = parts.next() else {
        return false;
    };
    if revision != "1" {
        return false;
    }
    let Some(authority) = parts.next() else {
        return false;
    };
    if authority.is_empty() || !authority.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let mut sub_count = 0usize;
    for sub in parts {
        if sub.is_empty() || !sub.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        sub_count = sub_count.saturating_add(1);
    }
    sub_count >= 1
}

struct SddlSections<'a> {
    owner: Option<&'a str>,
    dacl: Option<&'a str>,
}

fn parse_sddl_sections(sddl: &str) -> Result<SddlSections<'_>, String> {
    let bytes = sddl.as_bytes();
    let mut markers: Vec<(u8, usize, usize)> = Vec::new();
    let mut paren_depth = 0usize;
    let mut i = 0usize;

    while i < bytes.len() {
        let Some(&b) = bytes.get(i) else {
            break;
        };
        if b == b'(' {
            paren_depth = paren_depth.saturating_add(1);
            i = i.saturating_add(1);
            continue;
        }
        if b == b')' {
            if paren_depth == 0 {
                return Err(String::from("unmatched closing `)` in SDDL"));
            }
            paren_depth -= 1;
            i = i.saturating_add(1);
            continue;
        }
        if paren_depth == 0 && matches!(b.to_ascii_uppercase(), b'O' | b'G' | b'D' | b'S') && bytes.get(i.saturating_add(1)) == Some(&b':') {
            markers.push((b.to_ascii_uppercase(), i, i.saturating_add(2)));
            i = i.saturating_add(2);
            continue;
        }
        i = i.saturating_add(1);
    }

    if paren_depth != 0 {
        return Err(String::from("unclosed `(` in SDDL"));
    }
    let Some(&(_, first_start, _)) = markers.first() else {
        return Err(String::from("SDDL contains no recognized sections"));
    };
    if let Some(leading) = sddl.get(..first_start)
        && !leading.trim().is_empty()
    {
        return Err(format!("unexpected leading text `{}` before first SDDL section", leading.trim()));
    }

    let mut owner: Option<&str> = None;
    let mut dacl: Option<&str> = None;

    for (idx, &(tag, _sec_start, val_start)) in markers.iter().enumerate() {
        let val_end = markers.get(idx.saturating_add(1)).map_or(sddl.len(), |&(_, next_start, _)| next_start);
        let value = sddl.get(val_start..val_end).unwrap_or("");
        match tag {
            b'O' => {
                if owner.is_some() {
                    return Err(String::from("duplicate `O:` section in SDDL"));
                }
                owner = Some(value);
            }
            b'D' => {
                if dacl.is_some() {
                    return Err(String::from("duplicate `D:` section in SDDL"));
                }
                dacl = Some(value);
            }
            _ => {}
        }
    }

    Ok(SddlSections { owner, dacl })
}

fn parse_dacl_flags_is_protected(flags: &str) -> Result<bool, String> {
    let mut rest = flags.trim();
    let mut has_protected = false;
    while !rest.is_empty() {
        if let Some(next) = strip_ascii_prefix_ignore_case(rest, "AR") {
            rest = next;
        } else if let Some(next) = strip_ascii_prefix_ignore_case(rest, "AI") {
            rest = next;
        } else if let Some(next) = strip_ascii_prefix_ignore_case(rest, "P") {
            has_protected = true;
            rest = next;
        } else {
            return Err(format!("unrecognized SDDL DACL flags `{flags}`"));
        }
    }
    Ok(has_protected)
}

fn strip_ascii_prefix_ignore_case<'a>(input: &'a str, prefix: &str) -> Option<&'a str> {
    let head = input.get(..prefix.len())?;
    if head.eq_ignore_ascii_case(prefix) { input.get(prefix.len()..) } else { None }
}

struct SddlAce<'a> {
    ace_type: &'a str,
    ace_flags: &'a str,
    trustee: &'a str,
}

fn parse_sddl_aces(aces_str: &str) -> Result<Vec<SddlAce<'_>>, String> {
    let bytes = aces_str.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;

    while i < bytes.len() {
        while let Some(&b) = bytes.get(i) {
            if b.is_ascii_whitespace() {
                i = i.saturating_add(1);
            } else {
                break;
            }
        }
        if i >= bytes.len() {
            break;
        }
        if bytes.get(i) != Some(&b'(') {
            return Err(format!("unexpected character outside ACE in SDDL DACL `{aces_str}`"));
        }
        let start = i.saturating_add(1);
        let mut depth = 1usize;
        i = start;
        while i < bytes.len() && depth > 0 {
            match bytes.get(i) {
                Some(b'(') => depth = depth.saturating_add(1),
                Some(b')') => depth -= 1,
                _ => {}
            }
            if depth > 0 {
                i = i.saturating_add(1);
            }
        }
        if depth != 0 {
            return Err(String::from("unclosed ACE parenthesis in SDDL DACL"));
        }
        let body = aces_str.get(start..i).unwrap_or("");
        i = i.saturating_add(1);

        let mut parts = body.splitn(7, ';');
        let ace_type = parts.next().ok_or_else(|| String::from("malformed SDDL ACE: missing type"))?.trim();
        let ace_flags = parts.next().ok_or_else(|| String::from("malformed SDDL ACE: missing flags"))?.trim();
        let _rights = parts.next().ok_or_else(|| String::from("malformed SDDL ACE: missing rights"))?;
        let _obj_guid = parts.next().ok_or_else(|| String::from("malformed SDDL ACE: missing object GUID"))?;
        let _inherit_guid = parts.next().ok_or_else(|| String::from("malformed SDDL ACE: missing inherit GUID"))?;
        let trustee = parts.next().ok_or_else(|| String::from("malformed SDDL ACE: missing trustee"))?.trim();
        if ace_type.is_empty() || trustee.is_empty() {
            return Err(format!("malformed SDDL ACE `({body})`: empty type or trustee"));
        }
        out.push(SddlAce { ace_type, ace_flags, trustee });
    }

    Ok(out)
}

fn parse_ace_flags(ace_flags: &str) -> Result<(bool, bool), String> {
    if ace_flags.is_empty() {
        return Ok((false, false));
    }
    if !ace_flags.is_ascii() || !ace_flags.len().is_multiple_of(2) {
        return Err(format!("malformed SDDL ACE flags `{ace_flags}`"));
    }
    let mut has_io = false;
    let mut has_id = false;
    let mut offset = 0usize;
    while offset < ace_flags.len() {
        let Some(code) = ace_flags.get(offset..offset.saturating_add(2)) else {
            return Err(format!("malformed SDDL ACE flags `{ace_flags}`"));
        };
        if code.eq_ignore_ascii_case("IO") {
            has_io = true;
        } else if code.eq_ignore_ascii_case("ID") {
            has_id = true;
        }
        offset = offset.saturating_add(2);
    }
    Ok((has_io, has_id))
}

fn is_allow_ace_type(ace_type: &str) -> bool {
    ace_type.eq_ignore_ascii_case("A")
        || ace_type.eq_ignore_ascii_case("OA")
        || ace_type.eq_ignore_ascii_case("XA")
        || ace_type.eq_ignore_ascii_case("ZA")
}

fn is_allowed_sddl_owner(owner: &str, current_user_sid: &str) -> bool {
    owner.eq_ignore_ascii_case(current_user_sid)
        || owner.eq_ignore_ascii_case("BA")
        || owner.eq_ignore_ascii_case("LA")
        || owner.eq_ignore_ascii_case("S-1-5-32-544")
        || owner.eq_ignore_ascii_case("SY")
        || owner.eq_ignore_ascii_case("S-1-5-18")
}

fn is_allowed_sddl_trustee(trustee: &str, current_user_sid: &str) -> bool {
    trustee.eq_ignore_ascii_case(current_user_sid)
        || trustee.eq_ignore_ascii_case("SY")
        || trustee.eq_ignore_ascii_case("S-1-5-18")
        || trustee.eq_ignore_ascii_case("BA")
        || trustee.eq_ignore_ascii_case("LA")
        || trustee.eq_ignore_ascii_case("S-1-5-32-544")
        || trustee.eq_ignore_ascii_case("OW")
        || trustee.eq_ignore_ascii_case("S-1-3-4")
}

fn is_creator_owner_trustee(trustee: &str) -> bool {
    trustee.eq_ignore_ascii_case("CO") || trustee.eq_ignore_ascii_case("S-1-3-0")
}
