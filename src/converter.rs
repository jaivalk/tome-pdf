use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use flate2::write::ZlibEncoder;
use flate2::Compression;

use crate::pdf_renderer::decode_image_bytes_to_pbgra;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PageSizePreset {
    FitToImage,
    A4,
    Letter,
}

impl PageSizePreset {
    fn points(self) -> (f32, f32) {
        match self {
            PageSizePreset::FitToImage | PageSizePreset::A4 => (595.28, 841.89),
            PageSizePreset::Letter => (612.0, 792.0),
        }
    }
}

/// Minimal, zero-bloat PDF 1.4 writer for offline conversion (Images, Text/MD, CSV -> PDF).
struct MinimalPdfWriter {
    objects: Vec<Vec<u8>>,
}

impl MinimalPdfWriter {
    fn new() -> Self {
        Self {
            objects: Vec::new(),
        }
    }

    fn add_object(&mut self, body: Vec<u8>) -> usize {
        self.objects.push(body);
        self.objects.len() // 1-based PDF object number
    }

    fn write_to_file(&self, path: &Path, root_id: usize) -> Result<(), String> {
        let mut out = File::create(path).map_err(|e| format!("Create PDF failed: {e}"))?;
        out.write_all(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n")
            .map_err(|e| e.to_string())?;

        let mut offsets = Vec::with_capacity(self.objects.len() + 1);
        offsets.push(0usize);

        let mut cursor = 15usize; // len("%PDF-1.4\n%....\n")
        for (i, body) in self.objects.iter().enumerate() {
            offsets.push(cursor);
            let header = format!("{} 0 obj\n", i + 1);
            out.write_all(header.as_bytes()).map_err(|e| e.to_string())?;
            out.write_all(body).map_err(|e| e.to_string())?;
            out.write_all(b"\nendobj\n").map_err(|e| e.to_string())?;
            cursor += header.len() + body.len() + 8;
        }

        let xref_offset = cursor;
        writeln!(out, "xref").map_err(|e| e.to_string())?;
        writeln!(out, "0 {}", self.objects.len() + 1).map_err(|e| e.to_string())?;
        writeln!(out, "0000000000 65535 f ").map_err(|e| e.to_string())?;
        for &off in &offsets[1..] {
            writeln!(out, "{off:010} 00000 n ").map_err(|e| e.to_string())?;
        }
        writeln!(
            out,
            "trailer\n<< /Size {} /Root {root_id} 0 R >>\nstartxref\n{xref_offset}\n%%EOF",
            self.objects.len() + 1
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }
}

fn zlib_compress(data: &[u8]) -> Result<Vec<u8>, String> {
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
    enc.write_all(data).map_err(|e| e.to_string())?;
    enc.finish().map_err(|e| e.to_string())
}

fn escape_pdf_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        let b = if ch.is_ascii() { ch as u8 } else { b'?' };
        match b {
            b'(' => out.push_str(r"\("),
            b')' => out.push_str(r"\)"),
            b'\\' => out.push_str(r"\\"),
            0x20..=0x7E => out.push(b as char),
            _ => out.push(' '),
        }
    }
    out
}

/// Converts one or more images (PNG, JPG, BMP, GIF, TIFF, WebP via Windows WIC) into a single PDF.
pub fn images_to_pdf(
    images: &[PathBuf],
    output: &Path,
    preset: PageSizePreset,
) -> Result<usize, String> {
    if images.is_empty() {
        return Err("No images selected".into());
    }
    let mut writer = MinimalPdfWriter::new();
    let pages_id = writer.add_object(Vec::new()); // placeholder
    let mut page_ids = Vec::with_capacity(images.len());

    for img_path in images {
        let bytes = fs::read(img_path)
            .map_err(|e| format!("Read '{}' failed: {e}", img_path.display()))?;
        let (w, h, pbgra) = decode_image_bytes_to_pbgra(&bytes)?;

        // Composite onto white background and convert PBGRA -> RGB24
        let mut rgb = Vec::with_capacity((w * h * 3) as usize);
        for px in pbgra.chunks_exact(4) {
            let a = px[3] as u16;
            let inv_a = 255 - a;
            let r = (px[2] as u16 + inv_a).min(255) as u8;
            let g = (px[1] as u16 + inv_a).min(255) as u8;
            let b = (px[0] as u16 + inv_a).min(255) as u8;
            rgb.push(r);
            rgb.push(g);
            rgb.push(b);
        }

        let compressed = zlib_compress(&rgb)?;
        let mut img_obj = format!(
            "<< /Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode /Length {} >>\nstream\n",
            compressed.len()
        )
        .into_bytes();
        img_obj.extend_from_slice(&compressed);
        img_obj.extend_from_slice(b"\nendstream");
        let img_id = writer.add_object(img_obj);

        let (pw, ph, draw_x, draw_y, draw_w, draw_h) = match preset {
            PageSizePreset::FitToImage => {
                let iw = w as f32 * 0.75;
                let ih = h as f32 * 0.75;
                (iw, ih, 0.0, 0.0, iw, ih)
            }
            PageSizePreset::A4 | PageSizePreset::Letter => {
                let (pw, ph) = preset.points();
                let margin = 24.0;
                let avail_w = pw - margin * 2.0;
                let avail_h = ph - margin * 2.0;
                let scale = (avail_w / w as f32).min(avail_h / h as f32);
                let dw = w as f32 * scale;
                let dh = h as f32 * scale;
                let dx = (pw - dw) * 0.5;
                let dy = (ph - dh) * 0.5;
                (pw, ph, dx, dy, dw, dh)
            }
        };

        let content = format!("q {draw_w:.2} 0 0 {draw_h:.2} {draw_x:.2} {draw_y:.2} cm /Im0 Do Q");
        let content_bytes = zlib_compress(content.as_bytes())?;
        let mut content_obj = format!(
            "<< /Filter /FlateDecode /Length {} >>\nstream\n",
            content_bytes.len()
        )
        .into_bytes();
        content_obj.extend_from_slice(&content_bytes);
        content_obj.extend_from_slice(b"\nendstream");
        let content_id = writer.add_object(content_obj);

        let page_obj = format!(
            "<< /Type /Page /Parent {pages_id} 0 R /MediaBox [0 0 {pw:.2} {ph:.2}] /Resources << /XObject << /Im0 {img_id} 0 R >> >> /Contents {content_id} 0 R >>"
        )
        .into_bytes();
        let page_id = writer.add_object(page_obj);
        page_ids.push(page_id);
    }

    let kids: String = page_ids
        .iter()
        .map(|id| format!("{id} 0 R"))
        .collect::<Vec<_>>()
        .join(" ");
    writer.objects[pages_id - 1] = format!(
        "<< /Type /Pages /Kids [{kids}] /Count {} >>",
        page_ids.len()
    )
    .into_bytes();

    let catalog_id =
        writer.add_object(format!("<< /Type /Catalog /Pages {pages_id} 0 R >>").into_bytes());
    writer.write_to_file(output, catalog_id)?;
    Ok(page_ids.len())
}

#[derive(Clone)]
struct StyledLine {
    text: String,
    font_size: f32,
    is_mono: bool,
    is_rule: bool,
}

fn wrap_text_line(line: &str, max_chars: usize) -> Vec<String> {
    if line.len() <= max_chars {
        return vec![line.to_string()];
    }
    let mut out = Vec::new();
    let mut current = String::new();
    for word in line.split_inclusive(' ') {
        if current.len() + word.len() > max_chars && !current.is_empty() {
            out.push(current.trim_end().to_string());
            current.clear();
        }
        if word.len() > max_chars {
            for chunk in word.as_bytes().chunks(max_chars) {
                out.push(String::from_utf8_lossy(chunk).to_string());
            }
        } else {
            current.push_str(word);
        }
    }
    if !current.is_empty() {
        out.push(current.trim_end().to_string());
    }
    out
}

/// Converts Plain Text, Markdown, or Source Code (.txt, .md, .rs, .py, etc.) into a paginated PDF.
pub fn text_to_pdf(input: &Path, output: &Path) -> Result<usize, String> {
    let raw = fs::read_to_string(input)
        .map_err(|e| format!("Read '{}' failed: {e}", input.display()))?;
    let ext = input
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let is_md = ext == "md" || ext == "markdown";
    let is_code = matches!(
        ext.as_str(),
        "rs" | "py" | "js" | "ts" | "json" | "toml" | "yaml" | "yml" | "c" | "cpp" | "h" | "log"
    );

    let mut styled_lines = Vec::new();
    let mut in_code_block = false;
    for raw_line in raw.lines() {
        let line = raw_line.trim_end_matches('\r');
        if is_md && line.trim_start().starts_with("```") {
            in_code_block = !in_code_block;
            continue;
        }
        if is_md && !in_code_block {
            if line.trim() == "---" || line.trim() == "***" {
                styled_lines.push(StyledLine {
                    text: String::new(),
                    font_size: 10.5,
                    is_mono: false,
                    is_rule: true,
                });
                continue;
            }
            if let Some(h1) = line.strip_prefix("# ") {
                for w in wrap_text_line(h1, 52) {
                    styled_lines.push(StyledLine {
                        text: w,
                        font_size: 18.0,
                        is_mono: false,
                        is_rule: false,
                    });
                }
                continue;
            }
            if let Some(h2) = line.strip_prefix("## ") {
                for w in wrap_text_line(h2, 62) {
                    styled_lines.push(StyledLine {
                        text: w,
                        font_size: 14.5,
                        is_mono: false,
                        is_rule: false,
                    });
                }
                continue;
            }
            if let Some(h3) = line.strip_prefix("### ") {
                for w in wrap_text_line(h3, 72) {
                    styled_lines.push(StyledLine {
                        text: w,
                        font_size: 12.5,
                        is_mono: false,
                        is_rule: false,
                    });
                }
                continue;
            }
        }
        let mono = is_code || in_code_block;
        let max_chars = if mono { 82 } else { 88 };
        for w in wrap_text_line(line, max_chars) {
            styled_lines.push(StyledLine {
                text: w,
                font_size: if mono { 9.5 } else { 10.5 },
                is_mono: mono,
                is_rule: false,
            });
        }
    }

    if styled_lines.is_empty() {
        styled_lines.push(StyledLine {
            text: String::new(),
            font_size: 10.5,
            is_mono: false,
            is_rule: false,
        });
    }

    let (pw, ph) = (595.28f32, 841.89f32); // A4
    let margin = 48.0f32;
    let mut pages_streams: Vec<String> = Vec::new();
    let mut current_stream = String::new();
    let mut y = ph - margin;

    for sl in &styled_lines {
        let line_h = sl.font_size * 1.42;
        if y - line_h < margin + 16.0 {
            pages_streams.push(std::mem::take(&mut current_stream));
            y = ph - margin;
        }
        if sl.is_rule {
            current_stream.push_str(&format!(
                "0.75 w 0.78 0.80 0.84 RG {margin:.2} {:.2} m {:.2} {:.2} l S\n",
                y - 4.0,
                pw - margin,
                y - 4.0
            ));
        } else {
            let font_ref = if sl.is_mono { "/F2" } else { "/F1" };
            let esc = escape_pdf_str(&sl.text);
            current_stream.push_str(&format!(
                "BT {font_ref} {:.1} Tf 0.1 0.1 0.12 rg {margin:.2} {y:.2} Td ({esc}) Tj ET\n",
                sl.font_size
            ));
        }
        y -= line_h;
    }
    pages_streams.push(current_stream);

    write_text_pages_pdf(output, pw, ph, pages_streams)
}

/// Converts a CSV or TSV file into a paginated, bordered PDF table.
pub fn csv_to_pdf(input: &Path, output: &Path) -> Result<usize, String> {
    let raw = fs::read_to_string(input)
        .map_err(|e| format!("Read '{}' failed: {e}", input.display()))?;
    let delim = if input
        .extension()
        .and_then(|s| s.to_str())
        .map(|e| e.eq_ignore_ascii_case("tsv"))
        .unwrap_or(false)
    {
        '\t'
    } else {
        ','
    };

    let rows: Vec<Vec<String>> = raw
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| parse_delimited_row(l, delim))
        .collect();
    if rows.is_empty() {
        return Err("CSV file is empty".into());
    }

    let num_cols = rows.iter().map(|r| r.len()).max().unwrap_or(1).max(1);
    let (pw, ph) = (841.89f32, 595.28f32); // Landscape A4 for tables
    let margin = 32.0f32;
    let table_w = pw - margin * 2.0;
    let col_w = table_w / num_cols as f32;
    let row_h = 18.0f32;

    let mut pages_streams = Vec::new();
    let mut stream = String::new();
    let mut y = ph - margin;

    for (r_idx, row) in rows.iter().enumerate() {
        if y - row_h < margin + 16.0 {
            pages_streams.push(std::mem::take(&mut stream));
            y = ph - margin;
        }
        if r_idx == 0 {
            stream.push_str(&format!(
                "0.92 0.94 0.97 rg {margin:.2} {:.2} {table_w:.2} {row_h:.2} re f\n",
                y - row_h
            ));
        }
        stream.push_str(&format!(
            "0.5 w 0.78 0.80 0.84 RG {margin:.2} {:.2} {table_w:.2} {row_h:.2} re S\n",
            y - row_h
        ));
        let max_chars = ((col_w - 8.0) / 5.2).max(4.0) as usize;
        for c in 0..num_cols {
            let x = margin + c as f32 * col_w;
            if c > 0 {
                stream.push_str(&format!(
                    "{x:.2} {y:.2} m {x:.2} {:.2} l S\n",
                    y - row_h
                ));
            }
            let cell = row.get(c).map(|s| s.as_str()).unwrap_or("");
            let truncated: String = cell.chars().take(max_chars).collect();
            let esc = escape_pdf_str(&truncated);
            let font = if r_idx == 0 { "/F3" } else { "/F1" };
            stream.push_str(&format!(
                "BT {font} 8.5 Tf 0.1 0.1 0.12 rg {:.2} {:.2} Td ({esc}) Tj ET\n",
                x + 4.0,
                y - 12.5
            ));
        }
        y -= row_h;
    }
    pages_streams.push(stream);
    write_text_pages_pdf(output, pw, ph, pages_streams)
}

fn parse_delimited_row(line: &str, delim: char) -> Vec<String> {
    let mut fields = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '"' {
            if in_quotes && chars.peek() == Some(&'"') {
                cur.push('"');
                chars.next();
            } else {
                in_quotes = !in_quotes;
            }
        } else if c == delim && !in_quotes {
            fields.push(cur.trim().to_string());
            cur.clear();
        } else {
            cur.push(c);
        }
    }
    fields.push(cur.trim().to_string());
    fields
}

fn write_text_pages_pdf(
    output: &Path,
    pw: f32,
    ph: f32,
    mut pages_streams: Vec<String>,
) -> Result<usize, String> {
    let total = pages_streams.len();
    let mut writer = MinimalPdfWriter::new();
    let pages_id = writer.add_object(Vec::new());
    let f1_id = writer.add_object(
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
    );
    let f2_id = writer.add_object(
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Courier >>".to_vec(),
    );
    let f3_id = writer.add_object(
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >>".to_vec(),
    );

    let mut page_ids = Vec::with_capacity(total);
    for (idx, stream) in pages_streams.iter_mut().enumerate() {
        // Footer page number
        stream.push_str(&format!(
            "BT /F1 8.5 Tf 0.45 0.45 0.5 rg {:.2} 20.0 Td (Page {} of {total}) Tj ET\n",
            pw * 0.5 - 24.0,
            idx + 1
        ));
        let compressed = zlib_compress(stream.as_bytes())?;
        let mut cobj = format!(
            "<< /Filter /FlateDecode /Length {} >>\nstream\n",
            compressed.len()
        )
        .into_bytes();
        cobj.extend_from_slice(&compressed);
        cobj.extend_from_slice(b"\nendstream");
        let cid = writer.add_object(cobj);

        let pobj = format!(
            "<< /Type /Page /Parent {pages_id} 0 R /MediaBox [0 0 {pw:.2} {ph:.2}] /Resources << /Font << /F1 {f1_id} 0 R /F2 {f2_id} 0 R /F3 {f3_id} 0 R >> >> /Contents {cid} 0 R >>"
        )
        .into_bytes();
        page_ids.push(writer.add_object(pobj));
    }

    let kids: String = page_ids
        .iter()
        .map(|id| format!("{id} 0 R"))
        .collect::<Vec<_>>()
        .join(" ");
    writer.objects[pages_id - 1] =
        format!("<< /Type /Pages /Kids [{kids}] /Count {total} >>").into_bytes();
    let catalog_id =
        writer.add_object(format!("<< /Type /Catalog /Pages {pages_id} 0 R >>").into_bytes());
    writer.write_to_file(output, catalog_id)?;
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pdf_ops::{merge_pdfs, parse_page_range, rotate_pdf, split_pdf};

    #[test]
    fn test_parse_page_range() {
        assert_eq!(parse_page_range("1-3, 5", 10).unwrap(), vec![1, 2, 3, 5]);
        assert_eq!(parse_page_range("all", 3).unwrap(), vec![1, 2, 3]);
        assert!(parse_page_range("5-2", 10).is_err());
        assert!(parse_page_range("11", 10).is_err());
    }

    #[test]
    fn test_text_csv_merge_split_rotate_roundtrip() {
        let dir = std::env::temp_dir().join("tome_pdf_unit_tests");
        let _ = fs::create_dir_all(&dir);

        let md_in = dir.join("sample.md");
        let md_pdf = dir.join("sample_md.pdf");
        fs::write(&md_in, "# Hello TomePDF\n\nThis is a **test**.\n---\nLine 2").unwrap();
        let p_md = text_to_pdf(&md_in, &md_pdf).unwrap();
        assert_eq!(p_md, 1);

        let csv_in = dir.join("data.csv");
        let csv_pdf = dir.join("data_csv.pdf");
        fs::write(&csv_in, "Name,Role,Score\nSteve,Builder,100\nAlex,Miner,98\n").unwrap();
        let p_csv = csv_to_pdf(&csv_in, &csv_pdf).unwrap();
        assert_eq!(p_csv, 1);

        let merged_pdf = dir.join("merged.pdf");
        let total = merge_pdfs(&[md_pdf.clone(), csv_pdf.clone()], &merged_pdf).unwrap();
        assert_eq!(total, 2);

        let split_out = dir.join("split.pdf");
        let kept = split_pdf(&merged_pdf, "2", &split_out).unwrap();
        assert_eq!(kept, 1);

        let rot_out = dir.join("rotated.pdf");
        rotate_pdf(&split_out, 90, &rot_out).unwrap();
        let loaded = lopdf::Document::load(&rot_out).unwrap();
        assert_eq!(loaded.get_pages().len(), 1);

        let _ = fs::remove_dir_all(&dir);
    }

    fn make_test_bmp_4x4() -> Vec<u8> {
        let mut bmp = Vec::new();
        // BITMAPFILEHEADER (14 bytes)
        bmp.extend_from_slice(b"BM");
        let pixel_bytes = 4u32 * 4 * 3; // 4x4 24bpp (each row 12 bytes, already 4-byte aligned)
        let file_size = 14 + 40 + pixel_bytes;
        bmp.extend_from_slice(&file_size.to_le_bytes());
        bmp.extend_from_slice(&0u32.to_le_bytes());
        bmp.extend_from_slice(&54u32.to_le_bytes());
        // BITMAPINFOHEADER (40 bytes)
        bmp.extend_from_slice(&40u32.to_le_bytes());
        bmp.extend_from_slice(&4i32.to_le_bytes());
        bmp.extend_from_slice(&4i32.to_le_bytes());
        bmp.extend_from_slice(&1u16.to_le_bytes());
        bmp.extend_from_slice(&24u16.to_le_bytes());
        bmp.extend_from_slice(&0u32.to_le_bytes());
        bmp.extend_from_slice(&pixel_bytes.to_le_bytes());
        bmp.extend_from_slice(&0i32.to_le_bytes());
        bmp.extend_from_slice(&0i32.to_le_bytes());
        bmp.extend_from_slice(&0u32.to_le_bytes());
        bmp.extend_from_slice(&0u32.to_le_bytes());
        // 16 pixels (BGR)
        for i in 0..16u8 {
            bmp.extend_from_slice(&[i * 15, 120, 255 - i * 10]);
        }
        bmp
    }

    #[test]
    fn test_all_image_and_export_tools() {
        use crate::pdf_ops::{
            export_pdf_to_images, export_pdf_to_text, extract_pages_text, search_pages_text,
            ImageExportFormat,
        };
        use windows::Win32::System::Com::{
            CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED,
        };

        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }

        let dir = std::env::temp_dir().join("tome_pdf_all_tools_test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let bmp_path = dir.join("tiny.bmp");
        fs::write(&bmp_path, make_test_bmp_4x4()).unwrap();

        for (name, preset) in [
            ("fit.pdf", PageSizePreset::FitToImage),
            ("a4.pdf", PageSizePreset::A4),
            ("letter.pdf", PageSizePreset::Letter),
        ] {
            let out_pdf = dir.join(name);
            let count = images_to_pdf(&[bmp_path.clone()], &out_pdf, preset).unwrap();
            assert_eq!(count, 1);
            let loaded = lopdf::Document::load(&out_pdf).unwrap();
            assert_eq!(loaded.get_pages().len(), 1);
        }

        // Create a text PDF and test text extraction, search, and PDF -> PNG/JPG/BMP
        let txt_in = dir.join("notes.txt");
        let txt_pdf = dir.join("notes.pdf");
        fs::write(&txt_in, "TomePDF Tool Verification\nSearchableNeedle123\n").unwrap();
        text_to_pdf(&txt_in, &txt_pdf).unwrap();

        let pages_txt = extract_pages_text(&txt_pdf).unwrap();
        assert_eq!(pages_txt.len(), 1);
        let hits = search_pages_text(&pages_txt, "SearchableNeedle123");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].page_index, 0);

        let exported_txt = dir.join("exported.txt");
        let exported_pages = export_pdf_to_text(&txt_pdf, &exported_txt).unwrap();
        assert_eq!(exported_pages, 1);
        assert!(fs::read_to_string(&exported_txt)
            .unwrap()
            .contains("SearchableNeedle123"));

        for fmt in [
            ImageExportFormat::Png,
            ImageExportFormat::Jpg,
            ImageExportFormat::Bmp,
        ] {
            let img_dir = dir.join(format!("out_{}", fmt.ext()));
            let n = export_pdf_to_images(&txt_pdf, &img_dir, fmt, 96.0, "all").unwrap();
            assert_eq!(n, 1);
            let out_file = img_dir.join(format!("notes_p001.{}", fmt.ext()));
            let bytes = fs::read(&out_file).unwrap();
            assert!(!bytes.is_empty());
            let (w, h, pbgra) = decode_image_bytes_to_pbgra(&bytes).unwrap();
            assert!(w > 0 && h > 0 && pbgra.len() == (w * h * 4) as usize);
        }

        let _ = fs::remove_dir_all(&dir);
        unsafe {
            CoUninitialize();
        }
    }
}
