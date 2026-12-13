use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use lopdf::{Document, Object, ObjectId};
use windows::core::{GUID, HSTRING};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatBmp, GUID_ContainerFormatJpeg,
    GUID_ContainerFormatPng, GUID_WICPixelFormat24bppBGR, GUID_WICPixelFormat32bppBGRA,
    IWICImagingFactory, WICBitmapEncoderNoCache,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Shell::SHCreateStreamOnFileEx;

use crate::pdf_renderer::PdfDocHandle;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ImageExportFormat {
    Png,
    Jpg,
    Bmp,
}

impl ImageExportFormat {
    pub fn ext(self) -> &'static str {
        match self {
            ImageExportFormat::Png => "png",
            ImageExportFormat::Jpg => "jpg",
            ImageExportFormat::Bmp => "bmp",
        }
    }

    fn container_guid(self) -> GUID {
        match self {
            ImageExportFormat::Png => GUID_ContainerFormatPng,
            ImageExportFormat::Jpg => GUID_ContainerFormatJpeg,
            ImageExportFormat::Bmp => GUID_ContainerFormatBmp,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SearchHit {
    pub page_index: u32,
    pub snippet: String,
}

/// Extracts plain text for each page (0-indexed) using lopdf.
pub fn extract_pages_text(path: &Path) -> Result<Vec<String>, String> {
    let doc = Document::load(path).map_err(|e| format!("lopdf load failed: {e}"))?;
    let pages = doc.get_pages();
    let mut out = Vec::with_capacity(pages.len());
    for (&page_num, _) in &pages {
        let text = doc.extract_text(&[page_num]).unwrap_or_default();
        out.push(text);
    }
    Ok(out)
}

pub fn search_pages_text(pages: &[String], query: &str) -> Vec<SearchHit> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Vec::new();
    }
    let mut hits = Vec::new();
    for (idx, text) in pages.iter().enumerate() {
        let lower = text.to_lowercase();
        if let Some(pos) = lower.find(&q) {
            let start = pos.saturating_sub(24);
            let end = (pos + q.len() + 36).min(text.len());
            // Ensure valid UTF-8 boundaries
            let start = floor_char_boundary(text, start);
            let end = ceil_char_boundary(text, end);
            let snippet = text[start..end].replace(['\r', '\n'], " ");
            hits.push(SearchHit {
                page_index: idx as u32,
                snippet,
            });
        }
    }
    hits
}

fn floor_char_boundary(s: &str, mut idx: usize) -> usize {
    idx = idx.min(s.len());
    while idx > 0 && !s.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

fn ceil_char_boundary(s: &str, mut idx: usize) -> usize {
    idx = idx.min(s.len());
    while idx < s.len() && !s.is_char_boundary(idx) {
        idx += 1;
    }
    idx
}

pub fn export_pdf_to_text(pdf_path: &Path, out_txt: &Path) -> Result<usize, String> {
    let pages = extract_pages_text(pdf_path)?;
    let mut file = File::create(out_txt).map_err(|e| format!("Create txt failed: {e}"))?;
    for (i, text) in pages.iter().enumerate() {
        writeln!(file, "=== Page {} ===", i + 1).map_err(|e| e.to_string())?;
        writeln!(file, "{text}\n").map_err(|e| e.to_string())?;
    }
    Ok(pages.len())
}

/// Parses a 1-based page range string like "1-3, 5, 8-10" into sorted, deduplicated 1-based page numbers.
pub fn parse_page_range(spec: &str, max_pages: u32) -> Result<Vec<u32>, String> {
    if max_pages == 0 {
        return Err("Document has 0 pages".into());
    }
    let trimmed = spec.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("all") {
        return Ok((1..=max_pages).collect());
    }
    let mut pages = Vec::new();
    for part in trimmed.split(',') {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        if let Some((a, b)) = p.split_once('-') {
            let start: u32 = a.trim().parse().map_err(|_| format!("Invalid page '{a}'"))?;
            let end: u32 = b.trim().parse().map_err(|_| format!("Invalid page '{b}'"))?;
            if start == 0 || end == 0 || start > end || end > max_pages {
                return Err(format!("Range '{p}' out of bounds (1..={max_pages})"));
            }
            pages.extend(start..=end);
        } else {
            let n: u32 = p.parse().map_err(|_| format!("Invalid page '{p}'"))?;
            if n == 0 || n > max_pages {
                return Err(format!("Page {n} out of bounds (1..={max_pages})"));
            }
            pages.push(n);
        }
    }
    if pages.is_empty() {
        return Err("No valid pages specified".into());
    }
    pages.sort_unstable();
    pages.dedup();
    Ok(pages)
}

pub fn export_pdf_to_images(
    pdf_path: &Path,
    out_dir: &Path,
    format: ImageExportFormat,
    dpi: f32,
    range_spec: &str,
) -> Result<usize, String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let res = (|| {
        let doc = PdfDocHandle::open(pdf_path, None).map_err(|e| format!("{e:?}"))?;
        let pages = parse_page_range(range_spec, doc.page_count)?;
        fs::create_dir_all(out_dir).map_err(|e| format!("Create dir failed: {e}"))?;

        let stem = pdf_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("page");
        let scale = (dpi / 72.0).clamp(0.5, 6.0);

        for &p1 in &pages {
            let idx = p1 - 1;
            let dims = doc.page_dims[idx as usize];
            let w = (dims.width * scale).round().max(1.0) as u32;
            let h = (dims.height * scale).round().max(1.0) as u32;
            let (rw, rh, pbgra) = doc.render_page_pbgra(idx, w, h, false)?;
            let out_file = out_dir.join(format!("{stem}_p{p1:03}.{}", format.ext()));
            save_pbgra_with_wic(&out_file, rw, rh, &pbgra, format)?;
        }
        Ok(pages.len())
    })();
    unsafe {
        CoUninitialize();
    }
    res
}

fn save_pbgra_with_wic(
    path: &Path,
    w: u32,
    h: u32,
    pbgra: &[u8],
    format: ImageExportFormat,
) -> Result<(), String> {
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| format!("WIC factory: {e}"))?;

        let hpath = HSTRING::from(path.to_string_lossy().as_ref());
        // STGM_CREATE (0x1000) | STGM_WRITE (0x1) | STGM_SHARE_EXCLUSIVE (0x10)
        let stream = SHCreateStreamOnFileEx(&hpath, 0x1000 | 0x1 | 0x10, 0x80, true, None)
            .map_err(|e| format!("SHCreateStreamOnFileEx: {e}"))?;

        let encoder = factory
            .CreateEncoder(&format.container_guid(), std::ptr::null())
            .map_err(|e| format!("CreateEncoder: {e}"))?;
        encoder
            .Initialize(&stream, WICBitmapEncoderNoCache)
            .map_err(|e| format!("Encoder::Initialize: {e}"))?;

        let mut frame = None;
        let mut props = None;
        encoder
            .CreateNewFrame(&mut frame, &mut props)
            .map_err(|e| format!("CreateNewFrame: {e}"))?;
        let frame = frame.ok_or("Missing WIC frame")?;
        frame
            .Initialize(props.as_ref())
            .map_err(|e| format!("Frame::Initialize: {e}"))?;
        frame
            .SetSize(w, h)
            .map_err(|e| format!("Frame::SetSize: {e}"))?;

        let mut pf = if format == ImageExportFormat::Jpg {
            GUID_WICPixelFormat24bppBGR
        } else {
            GUID_WICPixelFormat32bppBGRA
        };
        frame
            .SetPixelFormat(&mut pf)
            .map_err(|e| format!("Frame::SetPixelFormat: {e}"))?;

        if pf == GUID_WICPixelFormat24bppBGR {
            let mut bgr = Vec::with_capacity((w * h * 3) as usize);
            for px in pbgra.chunks_exact(4) {
                // Composite onto white background and convert PBGRA -> BGR24
                let inv_a = 255 - px[3] as u16;
                bgr.push((px[0] as u16 + inv_a).min(255) as u8);
                bgr.push((px[1] as u16 + inv_a).min(255) as u8);
                bgr.push((px[2] as u16 + inv_a).min(255) as u8);
            }
            frame
                .WritePixels(h, w * 3, &bgr)
                .map_err(|e| format!("Frame::WritePixels(24bpp): {e}"))?;
        } else {
            frame
                .WritePixels(h, w * 4, pbgra)
                .map_err(|e| format!("Frame::WritePixels: {e}"))?;
        }
        frame.Commit().map_err(|e| format!("Frame::Commit: {e}"))?;
        encoder
            .Commit()
            .map_err(|e| format!("Encoder::Commit: {e}"))?;
    }
    Ok(())
}

/// Merges multiple PDFs in order into a single output PDF.
pub fn merge_pdfs(inputs: &[PathBuf], output: &Path) -> Result<usize, String> {
    if inputs.is_empty() {
        return Err("No input PDFs provided".into());
    }
    let mut max_id = 1u32;
    let mut documents_pages: BTreeMap<ObjectId, Object> = BTreeMap::new();
    let mut documents_objects: BTreeMap<ObjectId, Object> = BTreeMap::new();
    let mut merged = Document::with_version("1.5");

    for path in inputs {
        let mut doc = Document::load(path)
            .map_err(|e| format!("Failed to load '{}': {e}", path.display()))?;
        doc.renumber_objects_with(max_id);
        max_id = doc.max_id + 1;

        for (_, object_id) in doc.get_pages() {
            if let Ok(obj) = doc.get_object(object_id) {
                documents_pages.insert(object_id, obj.clone());
            }
        }
        documents_objects.extend(doc.objects);
    }

    let mut catalog_object: Option<(ObjectId, Object)> = None;
    let mut pages_object: Option<(ObjectId, Object)> = None;

    for (object_id, object) in documents_objects {
        match object.type_name().unwrap_or("") {
            "Catalog" => {
                if catalog_object.is_none() {
                    catalog_object = Some((object_id, object));
                }
            }
            "Pages" => {
                if let Ok(dict) = object.as_dict() {
                    let mut dict = dict.clone();
                    if let Some((_, Object::Dictionary(ref prev))) = pages_object {
                        dict.extend(prev);
                    }
                    pages_object = Some((object_id, Object::Dictionary(dict)));
                }
            }
            "Page" | "Outlines" | "Outline" => {}
            _ => {
                merged.objects.insert(object_id, object);
            }
        }
    }

    let (pages_id, pages_obj) = pages_object.ok_or("No Pages root found")?;
    let (catalog_id, catalog_obj) = catalog_object.ok_or("No Catalog root found")?;

    let total_pages = documents_pages.len();
    for (object_id, object) in &documents_pages {
        if let Ok(dict) = object.as_dict() {
            let mut dict = dict.clone();
            dict.set("Parent", pages_id);
            merged.objects.insert(*object_id, Object::Dictionary(dict));
        }
    }

    if let Ok(dict) = pages_obj.as_dict() {
        let mut dict = dict.clone();
        dict.set("Count", total_pages as u32);
        dict.set(
            "Kids",
            documents_pages
                .keys()
                .map(|&id| Object::Reference(id))
                .collect::<Vec<_>>(),
        );
        merged.objects.insert(pages_id, Object::Dictionary(dict));
    }

    if let Ok(dict) = catalog_obj.as_dict() {
        let mut dict = dict.clone();
        dict.set("Pages", pages_id);
        dict.remove(b"Outlines");
        merged.objects.insert(catalog_id, Object::Dictionary(dict));
    }

    merged.trailer.set("Root", catalog_id);
    merged.max_id = merged.objects.keys().map(|id| id.0).max().unwrap_or(1);
    merged.renumber_objects();
    merged.adjust_zero_pages();
    merged
        .save(output)
        .map_err(|e| format!("Save merged PDF failed: {e}"))?;
    Ok(total_pages)
}

/// Extracts a 1-based page range (e.g. "1-3, 5") from `input` into `output`.
pub fn split_pdf(input: &Path, range_spec: &str, output: &Path) -> Result<usize, String> {
    let mut doc = Document::load(input).map_err(|e| format!("Load PDF failed: {e}"))?;
    let total = doc.get_pages().len() as u32;
    let keep = parse_page_range(range_spec, total)?;
    let delete: Vec<u32> = (1..=total).filter(|p| !keep.contains(p)).collect();
    if !delete.is_empty() {
        doc.delete_pages(&delete);
    }
    doc.prune_objects();
    doc.save(output)
        .map_err(|e| format!("Save split PDF failed: {e}"))?;
    Ok(keep.len())
}

/// Permanently rotates all pages by `delta_degrees` (multiple of 90) and saves to `output`.
pub fn rotate_pdf(input: &Path, delta_degrees: i64, output: &Path) -> Result<(), String> {
    let mut doc = Document::load(input).map_err(|e| format!("Load PDF failed: {e}"))?;
    let page_ids: Vec<ObjectId> = doc.get_pages().into_values().collect();
    for id in page_ids {
        if let Ok(dict) = doc.get_dictionary_mut(id) {
            let current = dict
                .get(b"Rotate")
                .ok()
                .and_then(|o| o.as_i64().ok())
                .unwrap_or(0);
            let next = (current + delta_degrees).rem_euclid(360);
            dict.set("Rotate", next);
        }
    }
    doc.save(output)
        .map_err(|e| format!("Save rotated PDF failed: {e}"))?;
    Ok(())
}
