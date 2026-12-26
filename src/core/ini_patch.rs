use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Eol {
    Lf,
    Crlf,
}

impl Eol {
    pub fn as_str(self) -> &'static str {
        match self {
            Eol::Lf => "\n",
            Eol::Crlf => "\r\n",
        }
    }
}

/// Lossless INI patching strategy (#21.1):
/// - `FlatWithSectionHints`: matches `source/crates/hustler-pc/src/settings/file.rs:77-83`
///   for `settings.ini` — replaces the LAST matching key file-wide across all sections
///   first (preventing `[untested]` shadowing a new `[picture]` entry for keys like
///   `shadow_soft_shadows`), inserting under the hinted section only if absent file-wide.
/// - `SectionScoped`: replaces/inserts strictly within `[section]` (`vise.ini`, `ViceHook.ini`,
///   `WardrobeStudio.ini`).
/// - `Flat`: section-less key=value files (`bindings.ini`, `DrivingOverhaul.ini`,
///   `Kerosene/settings.ini`, `trunk_outfits.txt`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IniPatchMode {
    FlatWithSectionHints,
    SectionScoped,
    Flat,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IniOp {
    pub section: Option<String>,
    pub key: String,
    /// `Some(v)` sets/updates key to `v`; `None` removes matching line(s).
    pub value: Option<String>,
}

impl IniOp {
    pub fn set(section: Option<&str>, key: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            section: section.map(|s| s.to_string()),
            key: key.into(),
            value: Some(value.into()),
        }
    }

    pub fn remove(section: Option<&str>, key: impl Into<String>) -> Self {
        Self {
            section: section.map(|s| s.to_string()),
            key: key.into(),
            value: None,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct IniReadResult {
    /// Flat last-occurrence-wins map: lowercase key -> value (inline comments stripped).
    pub flat: BTreeMap<String, String>,
    /// Sectioned last-occurrence-wins map: `(section_lower, key_lower) -> value`.
    /// Keys outside any section use `""` as section name.
    pub sectioned: BTreeMap<(String, String), String>,
    pub has_bom: bool,
    pub eol: Option<Eol>,
}

impl IniReadResult {
    pub fn get_flat(&self, key: &str) -> Option<&str> {
        self.flat.get(&key.to_ascii_lowercase()).map(|s| s.as_str())
    }

    pub fn get_sectioned(&self, section: &str, key: &str) -> Option<&str> {
        self.sectioned
            .get(&(section.to_ascii_lowercase(), key.to_ascii_lowercase()))
            .map(|s| s.as_str())
    }
}

pub fn detect_bom_and_eol(bytes: &[u8], default_eol: Eol) -> (bool, Eol) {
    let has_bom = bytes.len() >= 3 && bytes[0] == 0xEF && bytes[1] == 0xBB && bytes[2] == 0xBF;
    let body = if has_bom { &bytes[3..] } else { bytes };
    let mut crlf = 0usize;
    let mut lf = 0usize;
    for i in 0..body.len() {
        if body[i] == b'\n' {
            if i > 0 && body[i - 1] == b'\r' {
                crlf += 1;
            } else {
                lf += 1;
            }
        }
    }
    let eol = if crlf == 0 && lf == 0 {
        default_eol
    } else if crlf >= lf {
        Eol::Crlf
    } else {
        Eol::Lf
    };
    (has_bom, eol)
}

pub fn parse_ini(bytes: &[u8]) -> IniReadResult {
    let has_bom = bytes.len() >= 3 && bytes[0] == 0xEF && bytes[1] == 0xBB && bytes[2] == 0xBF;
    let body = if has_bom { &bytes[3..] } else { bytes };
    let eol = if body.contains(&b'\n') {
        Some(detect_bom_and_eol(bytes, Eol::Lf).1)
    } else {
        None
    };

    let text = String::from_utf8_lossy(body);
    let mut res = IniReadResult {
        flat: BTreeMap::new(),
        sectioned: BTreeMap::new(),
        has_bom,
        eol,
    };
    let mut current_section = String::new();

    for raw_line in text.lines() {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        if let Some(sec) = parse_section_header(trimmed) {
            current_section = sec.to_ascii_lowercase();
            continue;
        }
        if let Some(parsed) = parse_kv_line(line) {
            let k_low = parsed.key.to_ascii_lowercase();
            let v = parsed.value_trimmed.to_string();
            res.flat.insert(k_low.clone(), v.clone());
            res.sectioned
                .insert((current_section.clone(), k_low), v);
        }
    }

    res
}

/// Lossless line-preserving INI patcher.
/// Preserves UTF-8 BOM, CRLF/LF line endings, comments (`#` and `;` full-line & inline),
/// blank lines, section order, key spacing (` = ` vs `=`), and unknown/idle keys.
pub fn patch_ini_bytes(
    original: &[u8],
    mode: IniPatchMode,
    ops: &[IniOp],
    default_eol: Eol,
) -> Vec<u8> {
    let (has_bom, eol) = detect_bom_and_eol(original, default_eol);
    let body = if has_bom { &original[3..] } else { original };
    let text = String::from_utf8_lossy(body);

    let had_trailing_newline = body.ends_with(b"\n") || body.is_empty();
    let mut lines: Vec<String> = if body.is_empty() {
        Vec::new()
    } else {
        text.split('\n')
            .map(|l| l.strip_suffix('\r').unwrap_or(l).to_string())
            .collect()
    };
    if had_trailing_newline && lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }

    let default_sep = detect_preferred_separator(&lines);

    for op in ops {
        apply_single_op(&mut lines, mode, op, default_sep);
    }

    let mut out = Vec::with_capacity(original.len() + 128);
    if has_bom {
        out.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
    }
    let eol_bytes = eol.as_str().as_bytes();
    for (idx, line) in lines.iter().enumerate() {
        out.extend_from_slice(line.as_bytes());
        if idx + 1 < lines.len() || had_trailing_newline {
            out.extend_from_slice(eol_bytes);
        }
    }
    out
}

fn apply_single_op(
    lines: &mut Vec<String>,
    mode: IniPatchMode,
    op: &IniOp,
    default_sep: &'static str,
) {
    let target_key_low = op.key.to_ascii_lowercase();
    let target_sec_low = op.section.as_deref().map(|s| s.to_ascii_lowercase());

    // Build section ownership per line.
    let line_sections = compute_line_sections(lines);

    let matching_indices: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter_map(|(i, line)| {
            let parsed = parse_kv_line(line)?;
            if !parsed.key.eq_ignore_ascii_case(&target_key_low) {
                return None;
            }
            match mode {
                IniPatchMode::FlatWithSectionHints | IniPatchMode::Flat => Some(i),
                IniPatchMode::SectionScoped => {
                    let want = target_sec_low.as_deref().unwrap_or("");
                    if line_sections[i] == want {
                        Some(i)
                    } else {
                        None
                    }
                }
            }
        })
        .collect();

    match &op.value {
        None => {
            // Remove matching lines from bottom to top.
            for &idx in matching_indices.iter().rev() {
                lines.remove(idx);
            }
        }
        Some(new_val) => {
            if let Some(&last_idx) = matching_indices.last() {
                // Replace the last matching line in-place (preserving indent, key case, separator & inline comment).
                lines[last_idx] = rewrite_kv_line(&lines[last_idx], new_val);
                return;
            }

            // Key does not exist yet -> insert cleanly.
            let new_line = format!("{}{}{}", op.key, default_sep, new_val);
            match (mode, op.section.as_deref()) {
                (IniPatchMode::Flat, _) | (_, None) => {
                    lines.push(new_line);
                }
                (IniPatchMode::FlatWithSectionHints | IniPatchMode::SectionScoped, Some(sec_name)) => {
                    insert_into_section(lines, sec_name, new_line);
                }
            }
        }
    }
}

fn insert_into_section(lines: &mut Vec<String>, sec_name: &str, new_line: String) {
    let sec_low = sec_name.to_ascii_lowercase();
    let mut header_idx = None;
    for (i, line) in lines.iter().enumerate() {
        if let Some(sec) = parse_section_header(line.trim()) {
            if sec.eq_ignore_ascii_case(&sec_low) {
                header_idx = Some(i);
                break;
            }
        }
    }

    if let Some(start) = header_idx {
        // Find next section header (or EOF).
        let mut end = lines.len();
        for i in (start + 1)..lines.len() {
            if parse_section_header(lines[i].trim()).is_some() {
                end = i;
                break;
            }
        }
        // Step back over trailing blank lines inside the section so we insert right after the last entry.
        let mut insert_at = end;
        while insert_at > start + 1 && lines[insert_at - 1].trim().is_empty() {
            insert_at -= 1;
        }
        lines.insert(insert_at, new_line);
    } else {
        if !lines.is_empty() && !lines.last().unwrap().trim().is_empty() {
            lines.push(String::new());
        }
        lines.push(format!("[{sec_name}]"));
        lines.push(new_line);
    }
}

fn compute_line_sections(lines: &[String]) -> Vec<String> {
    let mut out = Vec::with_capacity(lines.len());
    let mut current = String::new();
    for line in lines {
        let trimmed = line.trim();
        if let Some(sec) = parse_section_header(trimmed) {
            current = sec.to_ascii_lowercase();
        }
        out.push(current.clone());
    }
    out
}

fn parse_section_header(trimmed: &str) -> Option<&str> {
    if !trimmed.starts_with('[') {
        return None;
    }
    let close = trimmed.find(']')?;
    let after = trimmed[close + 1..].trim();
    if !after.is_empty() && !after.starts_with('#') && !after.starts_with(';') {
        return None;
    }
    let name = trimmed[1..close].trim();
    if name.is_empty() {
        None
    } else {
        Some(name)
    }
}

struct ParsedKv<'a> {
    key: &'a str,
    value_trimmed: &'a str,
    eq_idx: usize,
    comment_start: Option<usize>,
}

fn parse_kv_line(line: &str) -> Option<ParsedKv<'_>> {
    let trimmed = line.trim_start();
    if trimmed.is_empty()
        || trimmed.starts_with('#')
        || trimmed.starts_with(';')
        || trimmed.starts_with('[')
    {
        return None;
    }
    let eq_idx = line.find('=')?;
    let key = line[..eq_idx].trim();
    if key.is_empty() {
        return None;
    }
    let rhs = &line[eq_idx + 1..];
    let comment_rel = find_inline_comment(rhs);
    let value_part = match comment_rel {
        Some(c) => &rhs[..c],
        None => rhs,
    };
    Some(ParsedKv {
        key,
        value_trimmed: value_part.trim(),
        eq_idx,
        comment_start: comment_rel.map(|c| eq_idx + 1 + c),
    })
}

/// Find inline `#` or `;` comment outside quoted strings.
/// Requires preceding whitespace unless it's immediately after value? Actually in INI
/// files (`settings.ini`, `bindings.ini`, `truekeys.ini`), inline comments follow whitespace
/// (avoiding splitting `#RRGGBB` hex colors!).
fn find_inline_comment(rhs: &str) -> Option<usize> {
    let bytes = rhs.as_bytes();
    let mut in_quotes = false;
    let mut quote_char = b'"';
    for (i, &b) in bytes.iter().enumerate() {
        if in_quotes {
            if b == quote_char {
                in_quotes = false;
            }
            continue;
        }
        if b == b'"' || b == b'\'' {
            in_quotes = true;
            quote_char = b;
            continue;
        }
        if (b == b'#' || b == b';') && (i == 0 || bytes[i - 1].is_ascii_whitespace()) {
            return Some(i);
        }
    }
    None
}

fn rewrite_kv_line(line: &str, new_val: &str) -> String {
    let Some(parsed) = parse_kv_line(line) else {
        return line.to_string();
    };
    let lhs_and_eq = &line[..=parsed.eq_idx];
    let rhs_after_eq = &line[parsed.eq_idx + 1..];

    // Preserve whitespace immediately after `=` (e.g. `= ` vs `=`).
    let leading_ws_len = rhs_after_eq
        .bytes()
        .take_while(|b| *b == b' ' || *b == b'\t')
        .count();
    let leading_ws = &rhs_after_eq[..leading_ws_len];

    if let Some(comment_abs) = parsed.comment_start {
        // Preserve spacing between old value and inline comment (at least 2 spaces if non-empty).
        let before_comment = &line[parsed.eq_idx + 1 + leading_ws_len..comment_abs];
        let trimmed_end_len = before_comment.trim_end().len();
        let ws_before_comment = &before_comment[trimmed_end_len..];
        let gap = if ws_before_comment.is_empty() {
            "  "
        } else {
            ws_before_comment
        };
        let comment = &line[comment_abs..];
        format!("{lhs_and_eq}{leading_ws}{new_val}{gap}{comment}")
    } else {
        format!("{lhs_and_eq}{leading_ws}{new_val}")
    }
}

fn detect_preferred_separator(lines: &[String]) -> &'static str {
    let mut spaced = 0usize;
    let mut compact = 0usize;
    for line in lines {
        if let Some(p) = parse_kv_line(line) {
            let before = line[..p.eq_idx].ends_with(' ');
            let after = line[p.eq_idx + 1..].starts_with(' ');
            if before && after {
                spaced += 1;
            } else if !before && !after {
                compact += 1;
            }
        }
    }
    if compact > spaced {
        "="
    } else {
        " = "
    }
}

/// Surgically patch key assignments inside `local SETTINGS = { ... }` in `bin/scripts/nofilter.luau`.
/// Preserves indentation, Lua quotes/types, trailing comma, inline `--` comment, and EOL.
pub fn patch_luau_settings_table(
    original: &[u8],
    updates: &[(String, String)],
) -> Result<Vec<u8>, String> {
    let (has_bom, eol) = detect_bom_and_eol(original, Eol::Lf);
    let body = if has_bom { &original[3..] } else { original };
    let text = String::from_utf8_lossy(body);
    let had_trailing_newline = body.ends_with(b"\n") || body.is_empty();

    let mut lines: Vec<String> = text
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l).to_string())
        .collect();
    if had_trailing_newline && lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }

    // Locate `local SETTINGS = {` ... matching `}`
    let mut start_idx = None;
    let mut end_idx = None;
    let mut depth = 0i32;
    for (i, line) in lines.iter().enumerate() {
        let code_part = line.split("--").next().unwrap_or(line);
        if start_idx.is_none() {
            if code_part.contains("local SETTINGS") && code_part.contains('{') {
                start_idx = Some(i);
                depth += code_part.matches('{').count() as i32;
                depth -= code_part.matches('}').count() as i32;
                if depth <= 0 {
                    end_idx = Some(i);
                    break;
                }
            }
        } else {
            depth += code_part.matches('{').count() as i32;
            depth -= code_part.matches('}').count() as i32;
            if depth <= 0 {
                end_idx = Some(i);
                break;
            }
        }
    }

    let (start, end) = match (start_idx, end_idx) {
        (Some(s), Some(e)) => (s, e),
        _ => return Err("Could not locate `local SETTINGS = { ... }` table in Luau file".into()),
    };

    for (key, new_lua_literal) in updates {
        let mut patched = false;
        for line in &mut lines[start..=end] {
            let Some(eq) = line.find('=') else { continue };
            let lhs = line[..eq].trim();
            if lhs != key {
                continue;
            }
            let rhs = &line[eq + 1..];
            let comment_pos = find_luau_comment(rhs);
            let (val_segment, comment_segment) = match comment_pos {
                Some(pos) => (&rhs[..pos], &rhs[pos..]),
                None => (rhs, ""),
            };
            let trimmed_val = val_segment.trim_end();
            let has_comma = trimmed_val.ends_with(',');
            let trailing_ws = &val_segment[trimmed_val.len()..];
            let leading_ws_len = rhs
                .bytes()
                .take_while(|b| *b == b' ' || *b == b'\t')
                .count();
            let leading_ws = &rhs[..leading_ws_len];
            let comma = if has_comma { "," } else { "" };
            *line = format!(
                "{}{}{}{}{}{}",
                &line[..=eq],
                leading_ws,
                new_lua_literal,
                comma,
                trailing_ws,
                comment_segment
            );
            patched = true;
            break;
        }
        if !patched {
            return Err(format!(
                "Key `{key}` not found inside `local SETTINGS = {{ ... }}`"
            ));
        }
    }

    let mut out = Vec::with_capacity(original.len() + 64);
    if has_bom {
        out.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
    }
    let eol_bytes = eol.as_str().as_bytes();
    for (idx, line) in lines.iter().enumerate() {
        out.extend_from_slice(line.as_bytes());
        if idx + 1 < lines.len() || had_trailing_newline {
            out.extend_from_slice(eol_bytes);
        }
    }
    Ok(out)
}

fn find_luau_comment(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut in_quotes = false;
    let mut q = b'"';
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if in_quotes {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == q {
                in_quotes = false;
            }
            i += 1;
            continue;
        }
        if b == b'"' || b == b'\'' {
            in_quotes = true;
            q = b;
            i += 1;
            continue;
        }
        if b == b'-' && i + 1 < bytes.len() && bytes[i + 1] == b'-' {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// Format root `.txt` config files (`game-dir.txt`, `console.txt`, `rays.txt`,
/// `dlss-preset.txt`, `rr-preset.txt`) with strict CRLF (`\r\n`) matching `PLAY.cmd`.
pub fn format_root_txt(value: &str) -> Vec<u8> {
    let cleaned = value.trim_matches(['\r', '\n']);
    format!("{cleaned}\r\n").into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flat_with_section_hints_avoids_shadow_soft_shadows_bug() {
        let input = b"; settings\n[picture]\nupscaler = dlss\n\n[untested]\nshadow_soft_shadows = ultra ; legacy\nbvh_quality = ultra+\n";
        let ops = vec![
            IniOp::set(Some("picture"), "shadow_soft_shadows", "75%"),
            IniOp::set(Some("picture"), "hdr_max_nits", "1000"),
        ];
        let out = patch_ini_bytes(input, IniPatchMode::FlatWithSectionHints, &ops, Eol::Lf);
        let text = String::from_utf8(out.clone()).unwrap();

        // Must update the existing line under [untested] (no shadowed duplicate in [picture]!)
        assert_eq!(text.matches("shadow_soft_shadows").count(), 1);
        assert!(text.contains("shadow_soft_shadows = 75% ; legacy"));
        // Must insert missing key under [picture]
        assert!(text.contains("[picture]\nupscaler = dlss\nhdr_max_nits = 1000\n\n[untested]"));
        // Preserves LF
        assert!(!text.contains("\r\n"));

        let parsed = parse_ini(&out);
        assert_eq!(parsed.get_flat("shadow_soft_shadows"), Some("75%"));
        assert_eq!(parsed.get_flat("hdr_max_nits"), Some("1000"));
    }

    #[test]
    fn section_scoped_preserves_crlf_bom_and_inline_comments() {
        let mut input = vec![0xEF, 0xBB, 0xBF];
        input.extend_from_slice(b"[keys]\r\nreload_key=145 ; scroll lock\r\n");
        let ops = vec![
            IniOp::set(Some("keys"), "reload_key", "45"),
            IniOp::set(Some("keys"), "console_key", "115"),
        ];
        let out = patch_ini_bytes(&input, IniPatchMode::SectionScoped, &ops, Eol::Crlf);
        assert_eq!(&out[..3], &[0xEF, 0xBB, 0xBF]);
        let text = String::from_utf8(out[3..].to_vec()).unwrap();
        assert_eq!(
            text,
            "[keys]\r\nreload_key=45 ; scroll lock\r\nconsole_key=115\r\n"
        );
    }

    #[test]
    fn flat_mode_preserves_bindings_inline_comment_and_spacing() {
        let input = b"Enabled = 0  # truekeys\r\n";
        let ops = vec![IniOp::set(None, "Enabled", "1")];
        let out = patch_ini_bytes(input, IniPatchMode::Flat, &ops, Eol::Crlf);
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "Enabled = 1  # truekeys\r\n"
        );
    }

    #[test]
    fn luau_settings_table_surgical_patch() {
        let input = b"-- header\nlocal SETTINGS = {\n    enabled = true,\n    compare_key = \"F12\", -- hold to compare\n    strength = 1.0,\n}\nprint('ok')\n";
        let out = patch_luau_settings_table(
            input,
            &[("compare_key".into(), "\"F6\"".into())],
        )
        .unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("    compare_key = \"F6\", -- hold to compare\n"));
        assert!(text.contains("    strength = 1.0,\n"));
        assert!(text.contains("print('ok')\n"));
    }

    #[test]
    fn root_txt_is_strict_crlf() {
        assert_eq!(format_root_txt("x"), b"x\r\n");
        assert_eq!(
            format_root_txt("H:\\Grand Theft Auto VI\\game"),
            b"H:\\Grand Theft Auto VI\\game\r\n"
        );
    }
}
