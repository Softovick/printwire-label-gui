use std::cmp::max;

use ab_glyph::{Font, FontRef, PxScale, ScaleFont, point};
use anyhow::{Context, Result, bail};
use image::{GrayImage, Luma};
use printwire::Paper;
use qrcode::{Color as QrColor, QrCode};

static FONT_BYTES: &[u8] = include_bytes!("../assets/Go-Regular.ttf");

#[derive(Clone, Debug)]
pub struct LabelData {
    pub name: String,
    pub specs: String,
    pub serial: String,
    pub qr: String,
}

pub fn render_label(data: &LabelData, paper: Paper) -> Result<GrayImage> {
    if !paper.is_label() || paper.label_height == 0 {
        bail!("{} is not a label paper", paper.name);
    }
    if data.name.trim().is_empty() {
        bail!("name is empty");
    }
    if data.serial.trim().is_empty() {
        bail!("serial is empty");
    }
    let width = paper.printable();
    let height = paper.label_height;
    let scale = (height as f32 / 240.0).max(0.6);

    let margin = max(8, (8.0 * scale).round() as usize);
    let gap = max(7, (8.0 * scale).round() as usize);
    let mut qr_box = (height as f32 * 0.55).round() as usize;
    let max_qr = (width / 2).saturating_sub(margin + gap);
    qr_box = qr_box.min(max_qr);
    let text_x = margin + qr_box + gap;
    let text_w = width.saturating_sub(text_x + margin);
    if qr_box < 48 || text_w < 80 {
        bail!("label too narrow: {width} dots");
    }

    let mut img = GrayImage::from_pixel(width as u32, height as u32, Luma([255]));

    let qr_text = if data.qr.trim().is_empty() {
        data.serial.as_str()
    } else {
        data.qr.as_str()
    };
    let code = QrCode::new(qr_text.as_bytes()).context("QR encode")?;
    let qr_width = code.width();
    let modules = qr_width + 8;
    let module = qr_box / modules;
    if module < 3 {
        bail!("QR too dense ({modules}x{modules} modules): shorten QR content");
    }
    let qr_size = modules * module;
    let qr_x = margin + (qr_box - qr_size) / 2;
    let qr_y = (height - qr_size) / 2;
    let colors = code.to_colors();
    for y in 0..qr_width {
        for x in 0..qr_width {
            if colors[y * qr_width + x] == QrColor::Dark {
                fill_rect(
                    &mut img,
                    qr_x + (x + 4) * module,
                    qr_y + (y + 4) * module,
                    module,
                    module,
                );
            }
        }
    }

    let font = FontRef::try_from_slice(FONT_BYTES).context("parse embedded font")?;
    let layout = fit_layout(&font, data, text_w, height - 2 * margin, scale)?;
    draw_layout(&mut img, &font, &layout, text_x, height);
    Ok(img)
}

struct Layout {
    name: Vec<String>,
    specs: Vec<String>,
    serial: Vec<String>,
    name_scale: PxScale,
    spec_scale: PxScale,
    serial_scale: PxScale,
    name_lh: usize,
    spec_lh: usize,
    serial_lh: usize,
    sep: usize,
    total: usize,
}

fn fit_layout(
    font: &FontRef,
    data: &LabelData,
    width: usize,
    available: usize,
    scale: f32,
) -> Result<Layout> {
    let base_name = 11.5 * scale;
    let base_spec = 7.6 * scale;
    let base_serial = 8.8 * scale;
    for factor in (50..=100).rev().map(|v| v as f32 / 100.0) {
        let name_scale = px_scale(base_name * factor);
        let name = wrap_text(font, name_scale, &data.name, width as f32);
        let serial_scale = px_scale(base_serial * factor);
        let serial = wrap_text(
            font,
            serial_scale,
            &format!("S/N {}", data.serial),
            width as f32,
        );
        if name.len() > 2 || serial.len() > 2 {
            continue;
        }

        let (spec, spec_scale) = if data.specs.trim().is_empty() {
            (Vec::new(), px_scale(base_spec * factor))
        } else {
            let spec_scale = px_scale(base_spec * factor);
            let text = data.specs.replace(';', "\n");
            (wrap_text(font, spec_scale, &text, width as f32), spec_scale)
        };
        if spec.len() > 8 {
            continue;
        }

        let name_lh = line_height(font, name_scale, 1.12);
        let spec_lh = line_height(font, spec_scale, 1.15);
        let serial_lh = line_height(font, serial_scale, 1.12);
        let sep = max(4, (6.0 * scale * factor).round() as usize);
        let mut total = name.len() * name_lh;
        if !spec.is_empty() {
            total += sep * 2 + 2 + spec.len() * spec_lh;
        }
        total += sep * 2 + serial.len() * serial_lh;
        if total <= available {
            return Ok(Layout {
                name,
                specs: spec,
                serial,
                name_scale,
                spec_scale,
                serial_scale,
                name_lh,
                spec_lh,
                serial_lh,
                sep,
                total,
            });
        }
    }
    bail!("text does not fit: shorten the name or specifications")
}

fn draw_layout(img: &mut GrayImage, font: &FontRef, layout: &Layout, x: usize, height: usize) {
    let mut y = (height.saturating_sub(layout.total)) / 2;
    draw_lines(
        img,
        font,
        layout.name_scale,
        &layout.name,
        x,
        y,
        layout.name_lh,
    );
    y += layout.name.len() * layout.name_lh;

    if !layout.specs.is_empty() {
        y += layout.sep;
        fill_rect(img, x, y, img.width() as usize - x - 8, 2);
        y += 2 + layout.sep;
        draw_lines(
            img,
            font,
            layout.spec_scale,
            &layout.specs,
            x,
            y,
            layout.spec_lh,
        );
        y += layout.specs.len() * layout.spec_lh;
    }

    y += layout.sep;
    draw_lines(
        img,
        font,
        layout.serial_scale,
        &layout.serial,
        x,
        y,
        layout.serial_lh,
    );
}

fn draw_lines(
    img: &mut GrayImage,
    font: &FontRef,
    scale: PxScale,
    lines: &[String],
    x: usize,
    mut y: usize,
    lh: usize,
) {
    let ascent = font.as_scaled(scale).ascent().ceil() as usize;
    for line in lines {
        draw_text(img, font, scale, line, x as f32, (y + ascent) as f32);
        y += lh;
    }
}

fn draw_text(
    img: &mut GrayImage,
    font: &FontRef,
    scale: PxScale,
    text: &str,
    x: f32,
    baseline: f32,
) {
    let scaled = font.as_scaled(scale);
    let mut cursor = x;
    for ch in text.chars() {
        let glyph = font
            .glyph_id(ch)
            .with_scale_and_position(scale, point(cursor, baseline));
        if let Some(outlined) = font.outline_glyph(glyph) {
            let bounds = outlined.px_bounds();
            outlined.draw(|gx, gy, coverage| {
                let px = bounds.min.x as i32 + gx as i32;
                let py = bounds.min.y as i32 + gy as i32;
                if px < 0 || py < 0 || px as u32 >= img.width() || py as u32 >= img.height() {
                    return;
                }
                let p = img.get_pixel_mut(px as u32, py as u32);
                p.0[0] = (p.0[0] as f32 * (1.0 - coverage)).round() as u8;
            });
        }
        cursor += scaled.h_advance(font.glyph_id(ch));
    }
}

fn wrap_text(font: &FontRef, scale: PxScale, text: &str, limit: f32) -> Vec<String> {
    let text = text.replace("\r\n", "\n");
    let mut out = Vec::new();
    for para in text.split('\n') {
        let words: Vec<&str> = para.split_whitespace().collect();
        if words.is_empty() {
            out.push(String::new());
            continue;
        }
        let mut line = String::new();
        for mut word in words {
            while measure(font, scale, word) > limit {
                if !line.is_empty() {
                    out.push(std::mem::take(&mut line));
                }
                let (head, tail) = split_word(font, scale, word, limit);
                out.push(head);
                word = tail;
            }
            if word.is_empty() {
                continue;
            }
            if line.is_empty() {
                line.push_str(word);
            } else if measure(font, scale, &format!("{line} {word}")) <= limit {
                line.push(' ');
                line.push_str(word);
            } else {
                out.push(std::mem::take(&mut line));
                line.push_str(word);
            }
        }
        if !line.is_empty() {
            out.push(line);
        }
    }
    out
}

fn split_word<'a>(font: &FontRef, scale: PxScale, word: &'a str, limit: f32) -> (String, &'a str) {
    let mut cut = 0;
    for (i, _) in word.char_indices().skip(1) {
        if measure(font, scale, &word[..i]) <= limit {
            cut = i;
        } else {
            break;
        }
    }
    if cut == 0 {
        cut = word.chars().next().map(char::len_utf8).unwrap_or(0);
    }
    (word[..cut].to_string(), &word[cut..])
}

fn measure(font: &FontRef, scale: PxScale, text: &str) -> f32 {
    let scaled = font.as_scaled(scale);
    text.chars()
        .map(|c| scaled.h_advance(font.glyph_id(c)))
        .sum()
}

fn line_height(font: &FontRef, scale: PxScale, spacing: f32) -> usize {
    let scaled = font.as_scaled(scale);
    ((scaled.ascent() - scaled.descent()) * spacing).ceil() as usize
}

fn px_scale(pt: f32) -> PxScale {
    PxScale::from(pt * 203.0 / 72.0)
}

fn fill_rect(img: &mut GrayImage, x: usize, y: usize, w: usize, h: usize) {
    let x2 = (x + w).min(img.width() as usize);
    let y2 = (y + h).min(img.height() as usize);
    for yy in y..y2 {
        for xx in x..x2 {
            img.put_pixel(xx as u32, yy as u32, Luma([0]));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use printwire::{LABEL_30X20, LABEL_40X30, LABEL_50X30};

    fn data() -> LabelData {
        LabelData {
            name: "Мини-принтер MXW01".into(),
            specs: "BLE 5.0 · 203 dpi\n48 мм · USB-C".into(),
            serial: "MXW01-2026-0001".into(),
            qr: String::new(),
        }
    }

    fn ink(img: &GrayImage) -> usize {
        img.pixels().filter(|p| p.0[0] < 128).count()
    }

    #[test]
    fn renders_all_label_sizes() {
        for paper in [LABEL_50X30, LABEL_40X30, LABEL_30X20] {
            let img = render_label(&data(), paper).unwrap();
            assert_eq!(img.width(), paper.printable() as u32, "{}", paper.name);
            assert_eq!(img.height(), paper.label_height as u32, "{}", paper.name);
            assert!(ink(&img) > 500, "{} looks empty", paper.name);
        }
    }

    #[test]
    fn rejects_overflow() {
        let mut d = data();
        d.specs = "very long specification line\n".repeat(40);
        assert!(render_label(&d, LABEL_50X30).is_err());
    }

    #[test]
    fn rejects_dense_qr() {
        let mut d = data();
        d.qr = "x".repeat(200);
        assert!(render_label(&d, LABEL_30X20).is_err());
    }

    #[test]
    fn rejects_empty_required_fields() {
        let mut d = data();
        d.name.clear();
        assert!(render_label(&d, LABEL_50X30).is_err());
        d = data();
        d.serial.clear();
        assert!(render_label(&d, LABEL_50X30).is_err());
    }
}
