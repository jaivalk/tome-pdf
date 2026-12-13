use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use windows::core::HSTRING;
use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
use windows::Foundation::Size;
use windows::Storage::Streams::{DataReader, InMemoryRandomAccessStream};
use windows::Storage::StorageFile;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Bitmap, ID2D1RenderTarget, D2D1_BITMAP_PROPERTIES,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
use windows::UI::Color;

#[derive(Clone, Copy, Debug)]
pub struct PageDimensions {
    pub width: f32,
    pub height: f32,
}

pub struct PdfDocHandle {
    doc: PdfDocument,
    pub path: PathBuf,
    pub page_count: u32,
    pub page_dims: Vec<PageDimensions>,
}

#[derive(Debug)]
pub enum PdfOpenError {
    PasswordRequired,
    Failed(String),
}

fn normalize_win_path(path: &Path) -> String {
    let abs = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let s = abs.to_string_lossy().to_string();
    s.strip_prefix(r"\\?\").unwrap_or(&s).to_string()
}

impl PdfDocHandle {
    pub fn open(path: &Path, password: Option<&str>) -> Result<Self, PdfOpenError> {
        let norm = normalize_win_path(path);
        let hpath = HSTRING::from(&norm);
        let file = StorageFile::GetFileFromPathAsync(&hpath)
            .map_err(|e| PdfOpenError::Failed(format!("GetFileFromPathAsync: {e}")))?
            .get()
            .map_err(|e| PdfOpenError::Failed(format!("Cannot open file '{norm}': {e}")))?;

        let doc = if let Some(pw) = password {
            let hpw = HSTRING::from(pw);
            PdfDocument::LoadFromFileWithPasswordAsync(&file, &hpw)
                .map_err(|e| PdfOpenError::Failed(format!("LoadFromFileWithPasswordAsync: {e}")))?
                .get()
        } else {
            PdfDocument::LoadFromFileAsync(&file)
                .map_err(|e| PdfOpenError::Failed(format!("LoadFromFileAsync: {e}")))?
                .get()
        };

        let doc = match doc {
            Ok(d) => d,
            Err(e) => {
                // E_ACCESSDENIED / password protected PDF HRESULT (0x80070056 / 0x8007052B or similar)
                let code = e.code().0 as u32;
                if password.is_none() && (code == 0x80070056 || code == 0x8007052B || code == 0x80004005) {
                    return Err(PdfOpenError::PasswordRequired);
                }
                return Err(PdfOpenError::Failed(format!("Failed to load PDF: {e}")));
            }
        };

        let page_count = doc.PageCount().unwrap_or(0);
        let mut page_dims = Vec::with_capacity(page_count as usize);
        for i in 0..page_count {
            if let Ok(page) = doc.GetPage(i) {
                let sz: Size = page.Size().unwrap_or(Size {
                    Width: 595.0,
                    Height: 842.0,
                });
                page_dims.push(PageDimensions {
                    width: sz.Width.max(1.0),
                    height: sz.Height.max(1.0),
                });
            } else {
                page_dims.push(PageDimensions {
                    width: 595.0,
                    height: 842.0,
                });
            }
        }

        Ok(Self {
            doc,
            path: path.to_path_buf(),
            page_count,
            page_dims,
        })
    }

    /// Renders a single PDF page to a premultiplied BGRA pixel buffer at the requested pixel size.
    pub fn render_page_pbgra(
        &self,
        page_index: u32,
        target_width: u32,
        target_height: u32,
        invert_colors: bool,
    ) -> Result<(u32, u32, Vec<u8>), String> {
        let w = target_width.clamp(1, 4096);
        let h = target_height.clamp(1, 4096);

        let page = self
            .doc
            .GetPage(page_index)
            .map_err(|e| format!("GetPage({page_index}): {e}"))?;

        let stream = InMemoryRandomAccessStream::new()
            .map_err(|e| format!("InMemoryRandomAccessStream: {e}"))?;

        let options = PdfPageRenderOptions::new()
            .map_err(|e| format!("PdfPageRenderOptions: {e}"))?;
        options
            .SetDestinationWidth(w)
            .map_err(|e| format!("SetDestinationWidth: {e}"))?;
        options
            .SetDestinationHeight(h)
            .map_err(|e| format!("SetDestinationHeight: {e}"))?;
        options
            .SetBackgroundColor(Color {
                A: 255,
                R: 255,
                G: 255,
                B: 255,
            })
            .map_err(|e| format!("SetBackgroundColor: {e}"))?;
        let _ = options.SetIsIgnoringHighContrast(true);

        page.RenderWithOptionsToStreamAsync(&stream, &options)
            .map_err(|e| format!("RenderWithOptionsToStreamAsync: {e}"))?
            .get()
            .map_err(|e| format!("Render get(): {e}"))?;

        let size_bytes = stream.Size().map_err(|e| format!("stream.Size: {e}"))? as u32;
        if size_bytes == 0 {
            return Err("Rendered stream is empty".into());
        }

        let input = stream
            .GetInputStreamAt(0)
            .map_err(|e| format!("GetInputStreamAt: {e}"))?;
        let reader =
            DataReader::CreateDataReader(&input).map_err(|e| format!("CreateDataReader: {e}"))?;
        reader
            .LoadAsync(size_bytes)
            .map_err(|e| format!("LoadAsync: {e}"))?
            .get()
            .map_err(|e| format!("LoadAsync get(): {e}"))?;

        let mut encoded = vec![0u8; size_bytes as usize];
        reader
            .ReadBytes(&mut encoded)
            .map_err(|e| format!("ReadBytes: {e}"))?;

        let (out_w, out_h, mut pixels) = decode_image_bytes_to_pbgra(&encoded)?;

        if invert_colors {
            for px in pixels.chunks_exact_mut(4) {
                px[0] = 255 - px[0];
                px[1] = 255 - px[1];
                px[2] = 255 - px[2];
            }
        }

        Ok((out_w, out_h, pixels))
    }
}

/// Decodes any WIC-supported image bytes (PNG/BMP/JPG/TIFF/GIF/WebP) into 32bpp PBGRA.
pub fn decode_image_bytes_to_pbgra(encoded: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| format!("WIC factory: {e}"))?;

        let istream = CreateStreamOnHGlobal(windows::Win32::Foundation::HGLOBAL::default(), true)
            .map_err(|e| format!("CreateStreamOnHGlobal: {e}"))?;
        let mut written = 0u32;
        istream
            .Write(
                encoded.as_ptr() as *const _,
                encoded.len() as u32,
                Some(&mut written),
            )
            .ok()
            .map_err(|e| format!("IStream::Write: {e}"))?;
        istream
            .Seek(0, windows::Win32::System::Com::STREAM_SEEK_SET, None)
            .map_err(|e| format!("IStream::Seek: {e}"))?;

        let decoder = factory
            .CreateDecoderFromStream(&istream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
            .map_err(|e| format!("CreateDecoderFromStream: {e}"))?;
        let frame = decoder
            .GetFrame(0)
            .map_err(|e| format!("GetFrame(0): {e}"))?;

        let mut w = 0u32;
        let mut h = 0u32;
        frame
            .GetSize(&mut w, &mut h)
            .map_err(|e| format!("GetSize: {e}"))?;

        let converter = factory
            .CreateFormatConverter()
            .map_err(|e| format!("CreateFormatConverter: {e}"))?;
        converter
            .Initialize(
                &frame,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .map_err(|e| format!("FormatConverter::Initialize: {e}"))?;

        let stride = w * 4;
        let mut pixels = vec![0u8; (stride * h) as usize];
        converter
            .CopyPixels(std::ptr::null(), stride, &mut pixels)
            .map_err(|e| format!("CopyPixels: {e}"))?;

        Ok((w, h, pixels))
    }
}

// Helper removed (not needed)

/// Creates an ID2D1Bitmap from a 32bpp PBGRA buffer.
pub fn create_d2d_bitmap(
    rt: &ID2D1RenderTarget,
    w: u32,
    h: u32,
    pbgra: &[u8],
) -> Result<ID2D1Bitmap, String> {
    let props = D2D1_BITMAP_PROPERTIES {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
    };
    let size = windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U {
        width: w,
        height: h,
    };
    unsafe {
        rt.CreateBitmap(size, Some(pbgra.as_ptr() as *const _), w * 4, &props)
            .map_err(|e| format!("CreateBitmap: {e}"))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PageCacheKey {
    pub page_index: u32,
    pub target_w: u32,
    pub target_h: u32,
    pub invert: bool,
}

struct CachedPage {
    key: PageCacheKey,
    bitmap: ID2D1Bitmap,
}

/// Strictly bounded LRU cache so memory stays minimal (~12-25 MB) even on 1,000-page PDFs.
pub struct PageBitmapCache {
    max_entries: usize,
    entries: VecDeque<CachedPage>,
}

impl PageBitmapCache {
    pub fn new(max_entries: usize) -> Self {
        Self {
            max_entries: max_entries.max(1),
            entries: VecDeque::with_capacity(max_entries.max(1)),
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn get(&mut self, key: PageCacheKey) -> Option<ID2D1Bitmap> {
        if let Some(pos) = self.entries.iter().position(|e| e.key == key) {
            let item = self.entries.remove(pos)?;
            let bmp = item.bitmap.clone();
            self.entries.push_back(item);
            Some(bmp)
        } else {
            None
        }
    }

    pub fn insert(&mut self, key: PageCacheKey, bitmap: ID2D1Bitmap) {
        if let Some(pos) = self.entries.iter().position(|e| e.key == key) {
            self.entries.remove(pos);
        }
        while self.entries.len() >= self.max_entries {
            self.entries.pop_front();
        }
        self.entries.push_back(CachedPage { key, bitmap });
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }
}
