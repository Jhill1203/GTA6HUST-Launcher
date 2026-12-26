use crate::native_ui::theme;
use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, FontId};

/// Safely convert a raw log line (potentially containing ANSI SGR escapes and stray NULs)
/// into a styled `egui::text::LayoutJob` with GTA VI Vice-Noir legible colors.
pub fn ansi_line_to_layout_job(
    line: &str,
    font_size: f32,
    default_color: Color32,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    let font_id: FontId = theme::font_mono(font_size);

    let mut color = default_color;
    let mut bold = false;
    let mut dim = false;

    let bytes = line.as_bytes();
    let mut seg_start = 0usize;
    let mut i = 0usize;

    let push_seg = |job: &mut LayoutJob, text: &str, col: Color32, is_dim: bool| {
        if text.is_empty() {
            return;
        }
        let cleaned: String = text
            .chars()
            .filter(|&c| c != '\0' && (c == '\t' || !c.is_control()))
            .collect();
        if cleaned.is_empty() {
            return;
        }
        let final_col = if is_dim {
            theme::with_alpha(col, 155)
        } else {
            col
        };
        job.append(
            &cleaned,
            0.0,
            TextFormat {
                font_id: font_id.clone(),
                color: final_col,
                ..Default::default()
            },
        );
    };

    while i < bytes.len() {
        if bytes[i] == 0x1B && i + 1 < bytes.len() && bytes[i + 1] == b'[' {
            push_seg(&mut job, &line[seg_start..i], color, dim);
            let mut j = i + 2;
            while j < bytes.len() && !(bytes[j] >= 0x40 && bytes[j] <= 0x7E) {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'm' {
                let params = &line[i + 2..j];
                apply_sgr_params(params, default_color, &mut color, &mut bold, &mut dim);
                i = j + 1;
                seg_start = i;
                continue;
            } else if j < bytes.len() {
                // Non-SGR CSI sequence -> strip cleanly
                i = j + 1;
                seg_start = i;
                continue;
            }
        }
        i += 1;
    }

    if seg_start < line.len() {
        push_seg(&mut job, &line[seg_start..], color, dim);
    }

    if job.sections.is_empty() {
        job.append(
            " ",
            0.0,
            TextFormat {
                font_id,
                color: default_color,
                ..Default::default()
            },
        );
    }

    let _ = bold;
    job
}

fn apply_sgr_params(
    params: &str,
    default_color: Color32,
    color: &mut Color32,
    bold: &mut bool,
    dim: &mut bool,
) {
    if params.is_empty() {
        *color = default_color;
        *bold = false;
        *dim = false;
        return;
    }
    let parts: Vec<u16> = params
        .split(';')
        .filter_map(|p| {
            if p.is_empty() {
                Some(0)
            } else {
                p.parse::<u16>().ok()
            }
        })
        .collect();

    let mut idx = 0usize;
    while idx < parts.len() {
        match parts[idx] {
            0 => {
                *color = default_color;
                *bold = false;
                *dim = false;
            }
            1 => *bold = true,
            2 => *dim = true,
            22 => {
                *bold = false;
                *dim = false;
            }
            39 => *color = default_color,
            30 => *color = Color32::from_rgb(0x88, 0x7B, 0x9E),
            31 | 91 => *color = theme::accent_crimson(),
            32 | 92 => *color = theme::accent_mint(),
            33 | 93 => *color = theme::accent_gold(),
            34 | 94 => *color = Color32::from_rgb(0x74, 0xB9, 0xFF),
            35 | 95 => *color = theme::accent_pink(),
            36 | 96 => *color = theme::accent_teal(),
            37 | 97 => *color = theme::text_primary(),
            90 => *color = theme::text_muted(),
            38 if idx + 2 < parts.len() && parts[idx + 1] == 5 => {
                *color = xterm_256_color(parts[idx + 2] as u8);
                idx += 2;
            }
            38 if idx + 4 < parts.len() && parts[idx + 1] == 2 => {
                *color = Color32::from_rgb(
                    parts[idx + 2].min(255) as u8,
                    parts[idx + 3].min(255) as u8,
                    parts[idx + 4].min(255) as u8,
                );
                idx += 4;
            }
            _ => {}
        }
        idx += 1;
    }
}

fn xterm_256_color(code: u8) -> Color32 {
    match code {
        0..=15 => match code % 8 {
            0 => theme::text_muted(),
            1 => theme::accent_crimson(),
            2 => theme::accent_mint(),
            3 => theme::accent_gold(),
            4 => Color32::from_rgb(0x74, 0xB9, 0xFF),
            5 => theme::accent_pink(),
            6 => theme::accent_teal(),
            _ => theme::text_primary(),
        },
        16..=231 => {
            let n = code - 16;
            let r = (n / 36) * 51;
            let g = ((n / 6) % 6) * 51;
            let b = (n % 6) * 51;
            Color32::from_rgb(r, g, b)
        }
        232..=255 => {
            let v = 8u8.saturating_add((code - 232).saturating_mul(10));
            Color32::from_rgb(v, v, v)
        }
    }
}

pub fn strip_ansi_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == 0x1B && i + 1 < bytes.len() && bytes[i + 1] == b'[' {
            let mut j = i + 2;
            while j < bytes.len() && !(bytes[j] >= 0x40 && bytes[j] <= 0x7E) {
                j += 1;
            }
            if j < bytes.len() {
                i = j + 1;
                continue;
            }
        }
        if bytes[i] != 0 {
            if let Some(ch) = s[i..].chars().next() {
                out.push(ch);
                i += ch.len_utf8();
                continue;
            }
        }
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ansi_strips_escape_codes_and_nuls() {
        let raw = "\x1b[32mINFO\x1b[0m hello\x00 world";
        assert_eq!(strip_ansi_str(raw), "INFO hello world");
        let job = ansi_line_to_layout_job(raw, 12.0, theme::text_primary());
        assert!(job.text.contains("INFO"));
        assert!(job.text.contains("hello world"));
        assert!(!job.text.contains('\0'));
    }
}
