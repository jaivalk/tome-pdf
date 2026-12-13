use std::path::{Path, PathBuf};

use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_IGNORE, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Factory, ID2D1HwndRenderTarget, ID2D1RenderTarget,
    ID2D1SolidColorBrush, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_PRESENT_OPTIONS_NONE, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWINDOWATTRIBUTE, DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR,
    DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_UNKNOWN;
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows::Win32::System::Com::{
    CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, GetSaveFileNameW, OFN_ALLOWMULTISELECT, OFN_EXPLORER, OFN_FILEMUSTEXIST,
    OFN_OVERWRITEPROMPT, OPENFILENAMEW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_MENU, VK_SHIFT};
use windows::Win32::UI::Shell::{
    DragAcceptFiles, DragFinish, DragQueryFileW, SHBrowseForFolderW, SHGetPathFromIDListW,
    BIF_NEWDIALOGSTYLE, BIF_RETURNONLYFSDIRS, BROWSEINFOW, HDROP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetClientRect, GetMessageW,
    GetSystemMetrics, GetWindowLongPtrW, GetWindowPlacement, LoadCursorW, LoadIconW, MessageBoxW,
    PostQuitMessage, RegisterClassExW, SendMessageW, SetCursor, SetWindowLongPtrW,
    SetWindowPlacement, SetWindowPos, SetWindowTextW, ShowWindow, TranslateMessage, CREATESTRUCTW,
    CW_USEDEFAULT, GWLP_USERDATA, GWL_STYLE, HWND_TOP, ICON_BIG, ICON_SMALL, IDC_ARROW, IDC_HAND,
    IDC_SIZEALL, MB_ICONERROR, MB_OK, MSG, SM_CXSCREEN, SM_CYSCREEN, SWP_FRAMECHANGED,
    SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, SW_SHOWMAXIMIZED, SW_SHOWNORMAL,
    WINDOWPLACEMENT, WM_CHAR, WM_CREATE, WM_DESTROY, WM_DROPFILES, WM_ERASEBKGND, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT, WM_SETCURSOR, WM_SETICON,
    WM_SIZE, WNDCLASSEXW, WS_EX_ACCEPTFILES, WS_OVERLAPPEDWINDOW, WS_POPUP, WS_VISIBLE,
};

use crate::assoc;
use crate::converter::{self, PageSizePreset};
use crate::pdf_ops::{self, ImageExportFormat, SearchHit};
use crate::pdf_renderer::{
    create_d2d_bitmap, PageBitmapCache, PageCacheKey, PdfDocHandle, PdfOpenError,
};
use crate::print;
use crate::theme::{d2d_to_colorref, detect_windows_theme, ThemeMode, ThemePalette};

const TOOLBAR_H: f32 = 48.0;
const STATUS_H: f32 = 24.0;
const SIDEBAR_W: f32 = 184.0;
const PAGE_GAP: f32 = 22.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum BtnAction {
    ToggleSidebar,
    OpenPdf,
    PrintPdf,
    PrevPage,
    PageCounter,
    NextPage,
    ZoomOut,
    ZoomFitToggle,
    ZoomIn,
    RotateView,
    ToggleSearch,
    ToggleTheme,
    ToggleInvert,
    ToggleTools,
    ToggleFullscreen,
}

struct ToolbarBtn {
    action: BtnAction,
    rect: D2D_RECT_F,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ToolCardAction {
    ImagesToPdf,
    TextToPdf,
    CsvToPdf,
    MergePdfs,
    SplitCurrentPdf,
    RotateSavePdf,
    PdfToImages,
    PdfToText,
    TogglePagePreset,
    ToggleExportFmt,
    ToggleDefaultAssoc,
    CloseHub,
}

struct ToolCardHit {
    action: ToolCardAction,
    rect: D2D_RECT_F,
}

enum InputPrompt {
    None,
    Search,
    GotoPage,
    Password(PathBuf),
    SplitRange(PathBuf),
}

struct AppState {
    hwnd: HWND,
    d2d_factory: ID2D1Factory,
    rt: Option<ID2D1HwndRenderTarget>,
    font_ui: IDWriteTextFormat,
    font_bold: IDWriteTextFormat,
    font_small: IDWriteTextFormat,

    doc: Option<PdfDocHandle>,
    page_cache: PageBitmapCache,
    thumb_cache: PageBitmapCache,
    page_texts: Vec<String>,
    texts_loaded: bool,

    theme_mode: ThemeMode,
    invert_pages: bool,
    sidebar_open: bool,
    sidebar_scroll: f32,
    tools_open: bool,
    fullscreen: bool,
    preview_mode: bool,
    saved_placement: WINDOWPLACEMENT,
    saved_style: isize,

    fit_width: bool,
    zoom: f32,
    rotation_deg: u32,
    scroll_x: f32,
    scroll_y: f32,
    current_page: u32,

    prompt: InputPrompt,
    input_buf: String,
    search_hits: Vec<SearchHit>,
    search_hit_idx: usize,

    page_preset: PageSizePreset,
    export_fmt: ImageExportFormat,

    status_msg: String,
    toolbar_btns: Vec<ToolbarBtn>,
    sidebar_hits: Vec<(u32, D2D_RECT_F)>,
    tool_hits: Vec<ToolCardHit>,
    hover_btn: Option<usize>,
    hover_thumb: Option<u32>,
    hover_tool: Option<usize>,

    dragging: bool,
    drag_last: (i32, i32),
    client_w: f32,
    client_h: f32,
}

pub fn show_error_box(title: &str, msg: &str) {
    let t: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
    let m: Vec<u16> = msg.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        MessageBoxW(
            HWND::default(),
            PCWSTR(m.as_ptr()),
            PCWSTR(t.as_ptr()),
            MB_OK | MB_ICONERROR,
        );
    }
}

pub fn run_app(initial_file: Option<PathBuf>, preview_mode: bool) -> Result<(), String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }

    let res = (|| -> Result<(), String> {
        let d2d_factory: ID2D1Factory = unsafe {
            D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
                .map_err(|e| format!("D2D1CreateFactory: {e}"))?
        };
        let dwrite_factory: IDWriteFactory = unsafe {
            DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
                .map_err(|e| format!("DWriteCreateFactory: {e}"))?
        };

        let font_ui = create_text_format(&dwrite_factory, 13.0, false)?;
        let font_bold = create_text_format(&dwrite_factory, 13.5, true)?;
        let font_small = create_text_format(&dwrite_factory, 11.5, false)?;

        let hinstance: HINSTANCE = unsafe {
            GetModuleHandleW(None)
                .map_err(|e| format!("GetModuleHandleW: {e}"))?
                .into()
        };

        let class_name = w!("TomePDFWindowClass");
        let icon = unsafe { LoadIconW(hinstance, PCWSTR(1 as *const u16)).unwrap_or_default() };
        let cursor = unsafe { LoadCursorW(None, IDC_ARROW).unwrap_or_default() };

        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance,
            hIcon: icon,
            hIconSm: icon,
            hCursor: cursor,
            lpszClassName: class_name,
            ..Default::default()
        };

        if unsafe { RegisterClassExW(&wc) } == 0 {
            return Err("RegisterClassExW failed".into());
        }

        let initial_theme = detect_windows_theme();
        let mut state = Box::new(AppState {
            hwnd: HWND::default(),
            d2d_factory,
            rt: None,
            font_ui,
            font_bold,
            font_small,
            doc: None,
            page_cache: PageBitmapCache::new(6),
            thumb_cache: PageBitmapCache::new(24),
            page_texts: Vec::new(),
            texts_loaded: false,
            theme_mode: initial_theme,
            invert_pages: false,
            sidebar_open: false,
            sidebar_scroll: 0.0,
            tools_open: false,
            fullscreen: false,
            preview_mode,
            saved_placement: WINDOWPLACEMENT::default(),
            saved_style: 0,
            fit_width: true,
            zoom: 1.0,
            rotation_deg: 0,
            scroll_x: 0.0,
            scroll_y: 0.0,
            current_page: 0,
            prompt: InputPrompt::None,
            input_buf: String::new(),
            search_hits: Vec::new(),
            search_hit_idx: 0,
            page_preset: PageSizePreset::FitToImage,
            export_fmt: ImageExportFormat::Png,
            status_msg: "Ready · Drop a PDF or press Ctrl+O to open".into(),
            toolbar_btns: Vec::new(),
            sidebar_hits: Vec::new(),
            tool_hits: Vec::new(),
            hover_btn: None,
            hover_thumb: None,
            hover_tool: None,
            dragging: false,
            drag_last: (0, 0),
            client_w: if preview_mode { 640.0 } else { 1160.0 },
            client_h: if preview_mode { 780.0 } else { 780.0 },
        });

        let (win_x, win_y, win_w, win_h) = if preview_mode {
            let sw = unsafe { GetSystemMetrics(SM_CXSCREEN) }.max(800);
            let sh = unsafe { GetSystemMetrics(SM_CYSCREEN) }.max(600);
            let w = 640.min(sw - 40);
            let h = 780.min(sh - 60);
            ((sw - w) / 2, (sh - h) / 2, w, h)
        } else {
            (CW_USEDEFAULT, CW_USEDEFAULT, 1160, 780)
        };

        let state_ptr: *mut AppState = &mut *state;
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_ACCEPTFILES,
                class_name,
                if preview_mode { w!("TomePDF Preview") } else { w!("TomePDF") },
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                win_x,
                win_y,
                win_w,
                win_h,
                None,
                None,
                hinstance,
                Some(state_ptr as *const _),
            )
            .map_err(|e| format!("CreateWindowExW: {e}"))?
        };
        state.hwnd = hwnd;
        state.apply_dwm_titlebar_theme();

        unsafe {
            DragAcceptFiles(hwnd, true);
            if !icon.is_invalid() {
                SendMessageW(hwnd, WM_SETICON, WPARAM(ICON_BIG as usize), LPARAM(icon.0 as isize));
                SendMessageW(hwnd, WM_SETICON, WPARAM(ICON_SMALL as usize), LPARAM(icon.0 as isize));
            }
            let _ = ShowWindow(hwnd, if preview_mode { SW_SHOWNORMAL } else { SW_SHOWMAXIMIZED });
        }

        if let Some(path) = initial_file {
            state.open_pdf_path(&path, None);
        }

        let mut msg = MSG::default();
        unsafe {
            while GetMessageW(&mut msg, None, 0, 0).into() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        Ok(())
    })();

    unsafe {
        CoUninitialize();
    }
    res
}

fn create_text_format(
    factory: &IDWriteFactory,
    size: f32,
    bold: bool,
) -> Result<IDWriteTextFormat, String> {
    unsafe {
        let fmt = factory
            .CreateTextFormat(
                w!("Segoe UI"),
                None,
                if bold {
                    DWRITE_FONT_WEIGHT_SEMI_BOLD
                } else {
                    DWRITE_FONT_WEIGHT_NORMAL
                },
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("en-us"),
            )
            .map_err(|e| format!("CreateTextFormat: {e}"))?;
        let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
        Ok(fmt)
    }
}

fn is_ctrl_down() -> bool {
    unsafe { (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0 }
}

fn is_shift_down() -> bool {
    unsafe { (GetKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0 }
}

fn is_alt_down() -> bool {
    unsafe { (GetKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0 }
}

impl AppState {
    fn apply_dwm_titlebar_theme(&self) {
        let pal = ThemePalette::for_mode(self.theme_mode);
        let dark_val: i32 = if self.theme_mode == ThemeMode::Dark { 1 } else { 0 };
        let caption_col = COLORREF(d2d_to_colorref(pal.toolbar_bg));
        let text_col = COLORREF(d2d_to_colorref(pal.text_primary));
        let border_col = COLORREF(d2d_to_colorref(pal.toolbar_border));

        unsafe {
            let _ = DwmSetWindowAttribute(
                self.hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                &dark_val as *const i32 as *const _,
                std::mem::size_of::<i32>() as u32,
            );
            let _ = DwmSetWindowAttribute(
                self.hwnd,
                DWMWA_CAPTION_COLOR,
                &caption_col as *const COLORREF as *const _,
                std::mem::size_of::<COLORREF>() as u32,
            );
            let _ = DwmSetWindowAttribute(
                self.hwnd,
                DWMWA_TEXT_COLOR,
                &text_col as *const COLORREF as *const _,
                std::mem::size_of::<COLORREF>() as u32,
            );
            let _ = DwmSetWindowAttribute(
                self.hwnd,
                DWMWINDOWATTRIBUTE(DWMWA_BORDER_COLOR.0),
                &border_col as *const COLORREF as *const _,
                std::mem::size_of::<COLORREF>() as u32,
            );
        }
    }

    fn invalidate(&self) {
        unsafe {
            let _ = InvalidateRect(self.hwnd, None, false);
        }
    }

    fn set_title(&self) {
        let title = if let Some(ref doc) = self.doc {
            let name = doc
                .path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("Document.pdf");
            format!("{name} — TomePDF")
        } else {
            "TomePDF".to_string()
        };
        let wide: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            let _ = SetWindowTextW(self.hwnd, PCWSTR(wide.as_ptr()));
        }
    }

    fn open_pdf_path(&mut self, path: &Path, password: Option<&str>) {
        match PdfDocHandle::open(path, password) {
            Ok(doc) => {
                let count = doc.page_count;
                self.doc = Some(doc);
                self.page_cache.clear();
                self.thumb_cache.clear();
                self.page_texts.clear();
                self.texts_loaded = false;
                self.search_hits.clear();
                self.search_hit_idx = 0;
                self.current_page = 0;
                self.scroll_x = 0.0;
                self.scroll_y = 0.0;
                self.sidebar_scroll = 0.0;
                self.rotation_deg = 0;
                self.tools_open = false;
                self.prompt = InputPrompt::None;
                let fname = path.file_name().and_then(|s| s.to_str()).unwrap_or("PDF");
                self.status_msg = format!("{fname} · {count} pages");
                self.set_title();
                self.invalidate();
            }
            Err(PdfOpenError::PasswordRequired) => {
                self.prompt = InputPrompt::Password(path.to_path_buf());
                self.input_buf.clear();
                self.status_msg = "PDF is password-protected. Enter password and press Enter.".into();
                self.invalidate();
            }
            Err(PdfOpenError::Failed(e)) => {
                self.status_msg = format!("Error: {e}");
                show_error_box("Cannot Open PDF", &e);
                self.invalidate();
            }
        }
    }

    fn viewport_rect(&self) -> D2D_RECT_F {
        let left = if self.sidebar_open { SIDEBAR_W } else { 0.0 };
        let top = if self.fullscreen { 0.0 } else { TOOLBAR_H };
        let bottom = if self.fullscreen {
            self.client_h
        } else {
            (self.client_h - STATUS_H).max(top + 1.0)
        };
        D2D_RECT_F {
            left,
            top,
            right: self.client_w.max(left + 1.0),
            bottom,
        }
    }

    fn sidebar_rect(&self) -> D2D_RECT_F {
        let top = if self.fullscreen { 0.0 } else { TOOLBAR_H };
        let bottom = if self.fullscreen {
            self.client_h
        } else {
            (self.client_h - STATUS_H).max(top + 1.0)
        };
        D2D_RECT_F {
            left: 0.0,
            top,
            right: SIDEBAR_W,
            bottom,
        }
    }

    fn page_scale_for(&self, page_idx: u32) -> f32 {
        let Some(ref doc) = self.doc else { return 1.0 };
        let d = doc.page_dims[page_idx as usize];
        let rw = if self.rotation_deg == 90 || self.rotation_deg == 270 {
            d.height
        } else {
            d.width
        };
        if self.fit_width {
            let vp = self.viewport_rect();
            // Apple Preview-style comfortable max page width (960px) when fitting
            let avail_w = (vp.right - vp.left - 64.0).clamp(180.0, 960.0);
            (avail_w / rw).clamp(0.25, 2.2)
        } else {
            self.zoom
        }
    }

    fn effective_page_size(&self, page_idx: u32) -> (f32, f32) {
        let Some(ref doc) = self.doc else {
            return (595.0, 842.0);
        };
        let d = doc.page_dims[page_idx as usize];
        let (rw, rh) = if self.rotation_deg == 90 || self.rotation_deg == 270 {
            (d.height, d.width)
        } else {
            (d.width, d.height)
        };
        let scale = self.page_scale_for(page_idx);
        (rw * scale, rh * scale)
    }

    fn total_doc_height(&self) -> f32 {
        let Some(ref doc) = self.doc else { return 0.0 };
        let mut y = PAGE_GAP;
        for i in 0..doc.page_count {
            let (_, h) = self.effective_page_size(i);
            y += h + PAGE_GAP;
        }
        y
    }

    fn page_y_offset(&self, target_page: u32) -> f32 {
        let Some(ref doc) = self.doc else { return 0.0 };
        let mut y = PAGE_GAP;
        for i in 0..target_page.min(doc.page_count) {
            let (_, h) = self.effective_page_size(i);
            y += h + PAGE_GAP;
        }
        y
    }

    fn clamp_scroll(&mut self) {
        let vp = self.viewport_rect();
        let vp_h = (vp.bottom - vp.top).max(1.0);
        let vp_w = (vp.right - vp.left).max(1.0);
        let max_y = (self.total_doc_height() - vp_h).max(0.0);
        self.scroll_y = self.scroll_y.clamp(0.0, max_y);

        let mut max_page_w = 0.0f32;
        if let Some(ref doc) = self.doc {
            for i in 0..doc.page_count {
                let (w, _) = self.effective_page_size(i);
                if w > max_page_w {
                    max_page_w = w;
                }
            }
        }
        let max_x = ((max_page_w + 48.0) - vp_w).max(0.0) * 0.5;
        self.scroll_x = self.scroll_x.clamp(-max_x, max_x);
        self.update_current_page_from_scroll();
        self.clamp_sidebar_scroll();
    }

    fn clamp_sidebar_scroll(&mut self) {
        let Some(ref doc) = self.doc else {
            self.sidebar_scroll = 0.0;
            return;
        };
        let sb = self.sidebar_rect();
        let sb_h = (sb.bottom - sb.top).max(1.0);
        let mut total_h = 14.0f32;
        for p in 0..doc.page_count {
            let d = doc.page_dims[p as usize];
            let th = (116.0 * (d.height / d.width)).clamp(48.0, 168.0);
            total_h += th + 32.0;
        }
        let max_s = (total_h - sb_h).max(0.0);
        self.sidebar_scroll = self.sidebar_scroll.clamp(0.0, max_s);
    }

    fn update_current_page_from_scroll(&mut self) {
        let Some(ref doc) = self.doc else {
            self.current_page = 0;
            return;
        };
        let vp = self.viewport_rect();
        let mid_y = self.scroll_y + (vp.bottom - vp.top) * 0.35;
        let mut y = PAGE_GAP;
        for i in 0..doc.page_count {
            let (_, h) = self.effective_page_size(i);
            if mid_y <= y + h + PAGE_GAP * 0.5 {
                self.current_page = i;
                return;
            }
            y += h + PAGE_GAP;
        }
        self.current_page = doc.page_count.saturating_sub(1);
    }

    fn jump_to_page(&mut self, page_0: u32) {
        let Some(ref doc) = self.doc else { return };
        if doc.page_count == 0 {
            return;
        }
        let p = page_0.min(doc.page_count - 1);
        self.current_page = p;
        self.scroll_y = (self.page_y_offset(p) - PAGE_GAP * 0.5).max(0.0);
        self.ensure_sidebar_page_visible(p);
        self.clamp_scroll();
        self.invalidate();
    }

    fn ensure_sidebar_page_visible(&mut self, page_0: u32) {
        let Some(ref doc) = self.doc else { return };
        let sb = self.sidebar_rect();
        let sb_h = (sb.bottom - sb.top).max(1.0);
        let mut y = 14.0f32;
        for p in 0..doc.page_count {
            let d = doc.page_dims[p as usize];
            let th = (116.0 * (d.height / d.width)).clamp(48.0, 168.0);
            let item_h = th + 32.0;
            if p == page_0 {
                if y < self.sidebar_scroll {
                    self.sidebar_scroll = (y - 14.0).max(0.0);
                } else if y + item_h > self.sidebar_scroll + sb_h {
                    self.sidebar_scroll = (y + item_h - sb_h + 14.0).max(0.0);
                }
                break;
            }
            y += item_h;
        }
    }

    fn set_zoom(&mut self, new_zoom: f32) {
        let prev_scale = self.current_scale_approx();
        self.fit_width = false;
        self.zoom = new_zoom.clamp(0.2, 5.0);
        if prev_scale > 0.0 {
            self.scroll_y *= self.zoom / prev_scale;
        }
        self.clamp_scroll();
        self.invalidate();
    }

    fn current_scale_approx(&self) -> f32 {
        if !self.fit_width {
            return self.zoom;
        }
        self.page_scale_for(self.current_page)
    }

    fn toggle_fullscreen(&mut self) {
        unsafe {
            if !self.fullscreen {
                self.saved_placement.length = std::mem::size_of::<WINDOWPLACEMENT>() as u32;
                let _ = GetWindowPlacement(self.hwnd, &mut self.saved_placement);
                self.saved_style = GetWindowLongPtrW(self.hwnd, GWL_STYLE);
                let new_style =
                    (self.saved_style as u32 & !WS_OVERLAPPEDWINDOW.0) | WS_POPUP.0 | WS_VISIBLE.0;
                SetWindowLongPtrW(self.hwnd, GWL_STYLE, new_style as isize);
                let _ = ShowWindow(self.hwnd, SW_SHOWMAXIMIZED);
                self.fullscreen = true;
            } else {
                SetWindowLongPtrW(self.hwnd, GWL_STYLE, self.saved_style);
                let _ = SetWindowPlacement(self.hwnd, &self.saved_placement);
                let _ = SetWindowPos(
                    self.hwnd,
                    HWND_TOP,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE,
                );
                self.fullscreen = false;
            }
        }
        self.clamp_scroll();
        self.invalidate();
    }

    fn run_search(&mut self) {
        let Some(ref doc) = self.doc else { return };
        if !self.texts_loaded {
            match pdf_ops::extract_pages_text(&doc.path) {
                Ok(t) => {
                    self.page_texts = t;
                    self.texts_loaded = true;
                }
                Err(e) => {
                    self.status_msg = format!("Text extract failed: {e}");
                    return;
                }
            }
        }
        self.search_hits = pdf_ops::search_pages_text(&self.page_texts, &self.input_buf);
        self.search_hit_idx = 0;
        if let Some(hit) = self.search_hits.first().cloned() {
            self.status_msg = format!(
                "Match 1/{} on page {}: \"{}\"",
                self.search_hits.len(),
                hit.page_index + 1,
                hit.snippet.trim()
            );
            self.jump_to_page(hit.page_index);
        } else if !self.input_buf.trim().is_empty() {
            self.status_msg = format!("No matches for \"{}\"", self.input_buf);
        }
        self.invalidate();
    }

    fn next_search_hit(&mut self, forward: bool) {
        if self.search_hits.is_empty() {
            return;
        }
        let n = self.search_hits.len();
        self.search_hit_idx = if forward {
            (self.search_hit_idx + 1) % n
        } else {
            (self.search_hit_idx + n - 1) % n
        };
        let hit = self.search_hits[self.search_hit_idx].clone();
        self.status_msg = format!(
            "Match {}/{} on page {}: \"{}\"",
            self.search_hit_idx + 1,
            n,
            hit.page_index + 1,
            hit.snippet.trim()
        );
        self.jump_to_page(hit.page_index);
    }

    fn trigger_action(&mut self, action: BtnAction) {
        match action {
            BtnAction::ToggleSidebar => {
                self.sidebar_open = !self.sidebar_open;
                self.clamp_scroll();
                self.invalidate();
            }
            BtnAction::OpenPdf => {
                if let Some(files) = open_file_dialog(
                    self.hwnd,
                    "PDF Files (*.pdf)\0*.pdf\0All Files (*.*)\0*.*\0\0",
                    false,
                ) {
                    if let Some(p) = files.first() {
                        self.open_pdf_path(p, None);
                    }
                }
            }
            BtnAction::PrintPdf => {
                if let Some(ref doc) = self.doc {
                    match print::print_pdf_dialog(self.hwnd, doc, self.current_page) {
                        Ok(true) => self.status_msg = "Sent document to printer.".into(),
                        Ok(false) => {}
                        Err(e) => {
                            self.status_msg = format!("Print failed: {e}");
                            show_error_box("Print Error", &e);
                        }
                    }
                    self.invalidate();
                }
            }
            BtnAction::PrevPage => {
                if self.current_page > 0 {
                    self.jump_to_page(self.current_page - 1);
                }
            }
            BtnAction::PageCounter => {
                if self.doc.is_some() {
                    self.prompt = InputPrompt::GotoPage;
                    self.input_buf.clear();
                    self.invalidate();
                }
            }
            BtnAction::NextPage => {
                if let Some(ref doc) = self.doc {
                    if self.current_page + 1 < doc.page_count {
                        self.jump_to_page(self.current_page + 1);
                    }
                }
            }
            BtnAction::ZoomOut => {
                let s = self.current_scale_approx() * 0.85;
                self.set_zoom(s);
            }
            BtnAction::ZoomFitToggle => {
                self.fit_width = !self.fit_width;
                if !self.fit_width {
                    self.zoom = 1.0;
                }
                self.clamp_scroll();
                self.invalidate();
            }
            BtnAction::ZoomIn => {
                let s = self.current_scale_approx() * 1.18;
                self.set_zoom(s);
            }
            BtnAction::RotateView => {
                self.rotation_deg = (self.rotation_deg + 90) % 360;
                self.page_cache.clear();
                self.clamp_scroll();
                self.invalidate();
            }
            BtnAction::ToggleSearch => {
                if matches!(self.prompt, InputPrompt::Search) {
                    self.prompt = InputPrompt::None;
                } else {
                    self.prompt = InputPrompt::Search;
                    self.input_buf.clear();
                    self.search_hits.clear();
                }
                self.invalidate();
            }
            BtnAction::ToggleTheme => {
                self.theme_mode = self.theme_mode.toggle();
                self.apply_dwm_titlebar_theme();
                self.invalidate();
            }
            BtnAction::ToggleInvert => {
                self.invert_pages = !self.invert_pages;
                self.page_cache.clear();
                self.thumb_cache.clear();
                self.invalidate();
            }
            BtnAction::ToggleTools => {
                self.tools_open = !self.tools_open;
                self.invalidate();
            }
            BtnAction::ToggleFullscreen => {
                self.toggle_fullscreen();
            }
        }
    }

    fn trigger_tool_action(&mut self, action: ToolCardAction) {
        match action {
            ToolCardAction::CloseHub => {
                self.tools_open = false;
                self.invalidate();
            }
            ToolCardAction::TogglePagePreset => {
                self.page_preset = match self.page_preset {
                    PageSizePreset::FitToImage => PageSizePreset::A4,
                    PageSizePreset::A4 => PageSizePreset::Letter,
                    PageSizePreset::Letter => PageSizePreset::FitToImage,
                };
                self.invalidate();
            }
            ToolCardAction::ToggleExportFmt => {
                self.export_fmt = match self.export_fmt {
                    ImageExportFormat::Png => ImageExportFormat::Jpg,
                    ImageExportFormat::Jpg => ImageExportFormat::Bmp,
                    ImageExportFormat::Bmp => ImageExportFormat::Png,
                };
                self.invalidate();
            }
            ToolCardAction::ToggleDefaultAssoc => {
                let res = if assoc::is_pdf_associated() {
                    assoc::unregister_pdf_association()
                        .map(|_| "Removed TomePDF as default .pdf viewer.")
                } else {
                    assoc::register_pdf_association()
                        .map(|_| "Set TomePDF as default .pdf viewer (HKCU)!")
                };
                match res {
                    Ok(msg) => self.status_msg = msg.into(),
                    Err(e) => show_error_box("Association Error", &e),
                }
                self.invalidate();
            }
            ToolCardAction::ImagesToPdf => {
                if let Some(imgs) = open_file_dialog(
                    self.hwnd,
                    "Images (*.png;*.jpg;*.jpeg;*.bmp;*.gif;*.tif;*.webp)\0*.png;*.jpg;*.jpeg;*.bmp;*.gif;*.tif;*.tiff;*.webp\0All Files\0*.*\0\0",
                    true,
                ) {
                    if let Some(out) = save_file_dialog(self.hwnd, "PDF (*.pdf)\0*.pdf\0\0", "pdf", "images.pdf") {
                        match converter::images_to_pdf(&imgs, &out, self.page_preset) {
                            Ok(n) => {
                                self.status_msg = format!("Converted {n} image(s) -> {}", out.display());
                                self.open_pdf_path(&out, None);
                            }
                            Err(e) => show_error_box("Images -> PDF Failed", &e),
                        }
                    }
                }
            }
            ToolCardAction::TextToPdf => {
                if let Some(files) = open_file_dialog(
                    self.hwnd,
                    "Text / Markdown / Code\0*.txt;*.md;*.rs;*.py;*.js;*.ts;*.json;*.log;*.toml;*.yaml\0All Files\0*.*\0\0",
                    false,
                ) {
                    if let Some(inp) = files.first() {
                        let def_name = format!(
                            "{}.pdf",
                            inp.file_stem().and_then(|s| s.to_str()).unwrap_or("document")
                        );
                        if let Some(out) = save_file_dialog(self.hwnd, "PDF (*.pdf)\0*.pdf\0\0", "pdf", &def_name) {
                            match converter::text_to_pdf(inp, &out) {
                                Ok(n) => {
                                    self.status_msg = format!("Converted text ({n} pages) -> {}", out.display());
                                    self.open_pdf_path(&out, None);
                                }
                                Err(e) => show_error_box("Text -> PDF Failed", &e),
                            }
                        }
                    }
                }
            }
            ToolCardAction::CsvToPdf => {
                if let Some(files) = open_file_dialog(
                    self.hwnd,
                    "CSV / TSV Files\0*.csv;*.tsv\0All Files\0*.*\0\0",
                    false,
                ) {
                    if let Some(inp) = files.first() {
                        let def_name = format!(
                            "{}.pdf",
                            inp.file_stem().and_then(|s| s.to_str()).unwrap_or("table")
                        );
                        if let Some(out) = save_file_dialog(self.hwnd, "PDF (*.pdf)\0*.pdf\0\0", "pdf", &def_name) {
                            match converter::csv_to_pdf(inp, &out) {
                                Ok(n) => {
                                    self.status_msg = format!("Converted CSV ({n} pages) -> {}", out.display());
                                    self.open_pdf_path(&out, None);
                                }
                                Err(e) => show_error_box("CSV -> PDF Failed", &e),
                            }
                        }
                    }
                }
            }
            ToolCardAction::MergePdfs => {
                if let Some(pdfs) = open_file_dialog(self.hwnd, "PDF Files (*.pdf)\0*.pdf\0\0", true) {
                    if pdfs.len() < 2 {
                        show_error_box("Merge PDFs", "Please select at least 2 PDF files.");
                        return;
                    }
                    if let Some(out) = save_file_dialog(self.hwnd, "PDF (*.pdf)\0*.pdf\0\0", "pdf", "merged.pdf") {
                        match pdf_ops::merge_pdfs(&pdfs, &out) {
                            Ok(n) => {
                                self.status_msg = format!("Merged {n} pages -> {}", out.display());
                                self.open_pdf_path(&out, None);
                            }
                            Err(e) => show_error_box("Merge PDFs Failed", &e),
                        }
                    }
                }
            }
            ToolCardAction::SplitCurrentPdf => {
                let target = self.doc.as_ref().map(|d| d.path.clone()).or_else(|| {
                    open_file_dialog(self.hwnd, "PDF Files (*.pdf)\0*.pdf\0\0", false)
                        .and_then(|v| v.into_iter().next())
                });
                if let Some(path) = target {
                    let default_range = if let Some(ref d) = self.doc {
                        if d.page_count <= 1 {
                            "1".to_string()
                        } else {
                            format!("1-{}", d.page_count.min(3))
                        }
                    } else {
                        "1-3".to_string()
                    };
                    self.tools_open = false;
                    self.prompt = InputPrompt::SplitRange(path);
                    self.input_buf = default_range;
                    self.status_msg = "Enter page range (e.g. 1-3, 5) and press Enter.".into();
                    self.invalidate();
                }
            }
            ToolCardAction::RotateSavePdf => {
                let target = self.doc.as_ref().map(|d| d.path.clone()).or_else(|| {
                    open_file_dialog(self.hwnd, "PDF Files (*.pdf)\0*.pdf\0\0", false)
                        .and_then(|v| v.into_iter().next())
                });
                if let Some(path) = target {
                    let deg = if self.rotation_deg == 0 { 90 } else { self.rotation_deg as i64 };
                    if let Some(out) = save_file_dialog(self.hwnd, "PDF (*.pdf)\0*.pdf\0\0", "pdf", "rotated.pdf") {
                        match pdf_ops::rotate_pdf(&path, deg, &out) {
                            Ok(()) => {
                                self.status_msg = format!("Saved rotated PDF ({deg} deg) -> {}", out.display());
                                self.open_pdf_path(&out, None);
                            }
                            Err(e) => show_error_box("Rotate PDF Failed", &e),
                        }
                    }
                }
            }
            ToolCardAction::PdfToImages => {
                let target = self.doc.as_ref().map(|d| d.path.clone()).or_else(|| {
                    open_file_dialog(self.hwnd, "PDF Files (*.pdf)\0*.pdf\0\0", false)
                        .and_then(|v| v.into_iter().next())
                });
                if let Some(path) = target {
                    if let Some(dir) = browse_folder_dialog(self.hwnd, "Select Output Folder for Images") {
                        match pdf_ops::export_pdf_to_images(&path, &dir, self.export_fmt, 150.0, "all") {
                            Ok(n) => {
                                self.status_msg = format!(
                                    "Exported {n} {} image(s) to {}",
                                    self.export_fmt.ext(),
                                    dir.display()
                                );
                            }
                            Err(e) => show_error_box("PDF -> Images Failed", &e),
                        }
                        self.invalidate();
                    }
                }
            }
            ToolCardAction::PdfToText => {
                let target = self.doc.as_ref().map(|d| d.path.clone()).or_else(|| {
                    open_file_dialog(self.hwnd, "PDF Files (*.pdf)\0*.pdf\0\0", false)
                        .and_then(|v| v.into_iter().next())
                });
                if let Some(path) = target {
                    let def_name = format!(
                        "{}.txt",
                        path.file_stem().and_then(|s| s.to_str()).unwrap_or("extracted")
                    );
                    if let Some(out) = save_file_dialog(self.hwnd, "Text (*.txt)\0*.txt\0\0", "txt", &def_name) {
                        match pdf_ops::export_pdf_to_text(&path, &out) {
                            Ok(n) => {
                                self.status_msg = format!("Extracted {n} pages of text -> {}", out.display());
                            }
                            Err(e) => show_error_box("PDF -> Text Failed", &e),
                        }
                        self.invalidate();
                    }
                }
            }
        }
    }

    fn ensure_render_target(&mut self) -> Result<(), String> {
        if self.rt.is_some() {
            return Ok(());
        }
        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut rc);
        }
        let w = (rc.right - rc.left).max(1) as u32;
        let h = (rc.bottom - rc.top).max(1) as u32;
        self.client_w = w as f32;
        self.client_h = h as f32;

        // Explicitly lock render target DPI to 96.0 so DIPs match physical client pixels 1:1 on PerMonitorV2.
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_UNKNOWN,
                alphaMode: D2D1_ALPHA_MODE_IGNORE,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
            hwnd: self.hwnd,
            pixelSize: D2D_SIZE_U { width: w, height: h },
            presentOptions: D2D1_PRESENT_OPTIONS_NONE,
        };
        let rt = unsafe {
            self.d2d_factory
                .CreateHwndRenderTarget(&props, &hwnd_props)
                .map_err(|e| format!("CreateHwndRenderTarget: {e}"))?
        };
        self.rt = Some(rt);
        Ok(())
    }

    fn paint(&mut self) {
        if self.ensure_render_target().is_err() {
            return;
        }
        let rt = self.rt.as_ref().unwrap().clone();
        let d2d_rt: ID2D1RenderTarget = rt.clone().into();
        let pal = ThemePalette::for_mode(self.theme_mode);

        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&pal.canvas_bg));
        }

        self.draw_document(&d2d_rt, &pal);
        if self.sidebar_open {
            self.draw_sidebar(&d2d_rt, &pal);
        }
        if !self.fullscreen {
            self.draw_toolbar(&d2d_rt, &pal);
            self.draw_status_bar(&d2d_rt, &pal);
        }
        if !matches!(self.prompt, InputPrompt::None) {
            self.draw_input_overlay(&d2d_rt, &pal);
        }
        if self.tools_open {
            self.draw_tools_hub(&d2d_rt, &pal);
        }

        let end_res = unsafe { rt.EndDraw(None, None) };
        if end_res.is_err() {
            self.rt = None;
            self.page_cache.clear();
            self.thumb_cache.clear();
            self.invalidate();
        }
    }

    fn draw_document(&mut self, rt: &ID2D1RenderTarget, pal: &ThemePalette) {
        let vp = self.viewport_rect();
        if self.doc.is_none() {
            let card_w = 460.0f32.min((vp.right - vp.left - 40.0).max(200.0));
            let card_h = 170.0f32;
            let cx = (vp.left + vp.right) * 0.5;
            let cy = (vp.top + vp.bottom) * 0.5;
            let card = D2D_RECT_F {
                left: cx - card_w * 0.5,
                top: cy - card_h * 0.5,
                right: cx + card_w * 0.5,
                bottom: cy + card_h * 0.5,
            };
            if let Some(ref b) = solid_brush(rt, pal.surface_bg) {
                let rr = D2D1_ROUNDED_RECT { rect: card, radiusX: 14.0, radiusY: 14.0 };
                unsafe { rt.FillRoundedRectangle(&rr, b); }
            }
            if let Some(ref b) = solid_brush(rt, pal.toolbar_border) {
                let rr = D2D1_ROUNDED_RECT { rect: card, radiusX: 14.0, radiusY: 14.0 };
                unsafe { rt.DrawRoundedRectangle(&rr, b, 1.0, None); }
            }
            let title_r = D2D_RECT_F {
                left: card.left + 20.0,
                top: card.top + 28.0,
                right: card.right - 20.0,
                bottom: card.top + 64.0,
            };
            draw_text(rt, &self.font_bold, "TomePDF", title_r, &pal.text_primary, TextAlign::Center);
            let sub_r = D2D_RECT_F {
                left: card.left + 24.0,
                top: card.top + 68.0,
                right: card.right - 24.0,
                bottom: card.bottom - 24.0,
            };
            draw_text(
                rt,
                &self.font_ui,
                "Drop any PDF here, press Ctrl+O to open,\nor click Tools (Ctrl+K) for offline converters.",
                sub_r,
                &pal.text_muted,
                TextAlign::Center,
            );
            return;
        }

        unsafe {
            rt.PushAxisAlignedClip(&vp, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }

        let page_count = self.doc.as_ref().unwrap().page_count;
        let vp_w = vp.right - vp.left;
        let mut y = vp.top + PAGE_GAP - self.scroll_y;

        let shadow_soft = solid_brush(
            rt,
            D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: pal.page_shadow.a * 0.45,
            },
        );
        let shadow_core = solid_brush(rt, pal.page_shadow);
        let border_brush = solid_brush(rt, pal.toolbar_border);
        let page_bg_color = if self.invert_pages {
            D2D1_COLOR_F { r: 0.11, g: 0.11, b: 0.13, a: 1.0 }
        } else {
            D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 1.0 }
        };
        let page_bg_brush = solid_brush(rt, page_bg_color);

        for i in 0..page_count {
            let (pw, ph) = self.effective_page_size(i);
            let page_top = y;
            let page_bottom = y + ph;
            y += ph + PAGE_GAP;

            if page_bottom < vp.top - 120.0 || page_top > vp.bottom + 120.0 {
                continue;
            }

            let left = vp.left + ((vp_w - pw) * 0.5) - self.scroll_x;
            let rect = D2D_RECT_F {
                left,
                top: page_top,
                right: left + pw,
                bottom: page_bottom,
            };

            // Soft layered macOS-style drop shadow
            if let Some(ref b) = shadow_soft {
                let s1 = D2D_RECT_F {
                    left: rect.left - 2.0,
                    top: rect.top + 3.0,
                    right: rect.right + 4.0,
                    bottom: rect.bottom + 8.0,
                };
                unsafe { rt.FillRectangle(&s1, b); }
            }
            if let Some(ref b) = shadow_core {
                let s2 = D2D_RECT_F {
                    left: rect.left + 1.0,
                    top: rect.top + 2.0,
                    right: rect.right + 2.0,
                    bottom: rect.bottom + 4.0,
                };
                unsafe { rt.FillRectangle(&s2, b); }
            }
            if let Some(ref b) = page_bg_brush {
                unsafe { rt.FillRectangle(&rect, b); }
            }

            let (render_w, render_h) = if self.rotation_deg == 90 || self.rotation_deg == 270 {
                (ph.round().max(1.0) as u32, pw.round().max(1.0) as u32)
            } else {
                (pw.round().max(1.0) as u32, ph.round().max(1.0) as u32)
            };

            let key = PageCacheKey {
                page_index: i,
                target_w: render_w.min(3072),
                target_h: render_h.min(3072),
                invert: self.invert_pages,
            };

            let bmp_opt = if let Some(bmp) = self.page_cache.get(key) {
                Some(bmp)
            } else if let Some(ref doc) = self.doc {
                if let Ok((bw, bh, pbgra)) =
                    doc.render_page_pbgra(i, key.target_w, key.target_h, self.invert_pages)
                {
                    if let Ok(bmp) = create_d2d_bitmap(rt, bw, bh, &pbgra) {
                        self.page_cache.insert(key, bmp.clone());
                        Some(bmp)
                    } else {
                        None
                    }
                } else {
                    None
                }
            } else {
                None
            };

            if let Some(bmp) = bmp_opt {
                unsafe {
                    if self.rotation_deg != 0 {
                        let cx = (rect.left + rect.right) * 0.5;
                        let cy = (rect.top + rect.bottom) * 0.5;
                        let mat = rotation_matrix(self.rotation_deg as f32, cx, cy);
                        rt.SetTransform(&mat);
                        let unrot = D2D_RECT_F {
                            left: cx - ph * 0.5,
                            top: cy - pw * 0.5,
                            right: cx + ph * 0.5,
                            bottom: cy + pw * 0.5,
                        };
                        let draw_rect = if self.rotation_deg == 180 { rect } else { unrot };
                        rt.DrawBitmap(&bmp, Some(&draw_rect), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
                        rt.SetTransform(&identity_matrix());
                    } else {
                        rt.DrawBitmap(&bmp, Some(&rect), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
                    }
                }
            }

            if let Some(ref b) = border_brush {
                unsafe { rt.DrawRectangle(&rect, b, 1.0, None); }
            }
        }

        // Apple Preview-style floating bottom-center page/zoom pill HUD
        if page_count > 0 {
            let zoom_pct = (self.current_scale_approx() * 100.0).round() as i32;
            let hud_text = format!("Page {} of {}  ·  {}%", self.current_page + 1, page_count, zoom_pct);
            let hud_w = 190.0f32;
            let hud_h = 28.0f32;
            let cx = (vp.left + vp.right) * 0.5;
            let hud_r = D2D_RECT_F {
                left: cx - hud_w * 0.5,
                top: vp.bottom - hud_h - 14.0,
                right: cx + hud_w * 0.5,
                bottom: vp.bottom - 14.0,
            };
            let hud_bg = if self.theme_mode == ThemeMode::Dark {
                D2D1_COLOR_F { r: 0.16, g: 0.16, b: 0.18, a: 0.88 }
            } else {
                D2D1_COLOR_F { r: 0.98, g: 0.98, b: 0.99, a: 0.90 }
            };
            if let Some(ref b) = solid_brush(rt, hud_bg) {
                let rr = D2D1_ROUNDED_RECT { rect: hud_r, radiusX: 14.0, radiusY: 14.0 };
                unsafe { rt.FillRoundedRectangle(&rr, b); }
            }
            if let Some(ref b) = border_brush {
                let rr = D2D1_ROUNDED_RECT { rect: hud_r, radiusX: 14.0, radiusY: 14.0 };
                unsafe { rt.DrawRoundedRectangle(&rr, b, 1.0, None); }
            }
            draw_text(rt, &self.font_small, &hud_text, hud_r, &pal.text_primary, TextAlign::Center);
        }

        unsafe {
            rt.PopAxisAlignedClip();
        }
    }

    fn draw_sidebar(&mut self, rt: &ID2D1RenderTarget, pal: &ThemePalette) {
        let sb_rect = self.sidebar_rect();
        if let Some(ref b) = solid_brush(rt, pal.sidebar_bg) {
            unsafe { rt.FillRectangle(&sb_rect, b); }
        }
        if let Some(ref b) = solid_brush(rt, pal.toolbar_border) {
            unsafe {
                rt.DrawLine(
                    D2D_POINT_2F { x: SIDEBAR_W, y: sb_rect.top },
                    D2D_POINT_2F { x: SIDEBAR_W, y: sb_rect.bottom },
                    b,
                    1.0,
                    None,
                );
            }
        }

        self.sidebar_hits.clear();
        let Some(ref doc) = self.doc else {
            draw_text(rt, &self.font_small, "No document", sb_rect, &pal.text_muted, TextAlign::Center);
            return;
        };

        unsafe {
            rt.PushAxisAlignedClip(&sb_rect, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }

        let mut y = sb_rect.top + 14.0 - self.sidebar_scroll;
        for p in 0..doc.page_count {
            let d = doc.page_dims[p as usize];
            let tw = 116.0f32;
            let th = (tw * (d.height / d.width)).clamp(48.0, 168.0);
            let item_h = th + 32.0;

            let rect = D2D_RECT_F {
                left: (SIDEBAR_W - tw) * 0.5,
                top: y,
                right: (SIDEBAR_W + tw) * 0.5,
                bottom: y + th,
            };
            let hit_rect = D2D_RECT_F {
                left: 8.0,
                top: y - 4.0,
                right: SIDEBAR_W - 8.0,
                bottom: y + th + 24.0,
            };
            self.sidebar_hits.push((p, hit_rect));
            y += item_h;

            if rect.bottom < sb_rect.top - 40.0 || rect.top > sb_rect.bottom + 40.0 {
                continue;
            }

            if self.hover_thumb == Some(p) && p != self.current_page {
                if let Some(ref b) = solid_brush(rt, pal.button_hover) {
                    let rr = D2D1_ROUNDED_RECT { rect: hit_rect, radiusX: 8.0, radiusY: 8.0 };
                    unsafe { rt.FillRoundedRectangle(&rr, b); }
                }
            }

            // Thumbnail card shadow
            if let Some(ref b) = solid_brush(rt, pal.page_shadow) {
                let sr = D2D_RECT_F {
                    left: rect.left + 1.0,
                    top: rect.top + 2.0,
                    right: rect.right + 2.0,
                    bottom: rect.bottom + 3.0,
                };
                unsafe { rt.FillRectangle(&sr, b); }
            }
            if let Some(ref b) = solid_brush(rt, D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 1.0 }) {
                unsafe { rt.FillRectangle(&rect, b); }
            }

            let key = PageCacheKey {
                page_index: p,
                target_w: tw as u32,
                target_h: th as u32,
                invert: self.invert_pages,
            };
            let bmp_opt = if let Some(b) = self.thumb_cache.get(key) {
                Some(b)
            } else if let Ok((bw, bh, pbgra)) =
                doc.render_page_pbgra(p, key.target_w, key.target_h, self.invert_pages)
            {
                create_d2d_bitmap(rt, bw, bh, &pbgra).ok().map(|b| {
                    self.thumb_cache.insert(key, b.clone());
                    b
                })
            } else {
                None
            };

            if let Some(bmp) = bmp_opt {
                unsafe {
                    rt.DrawBitmap(&bmp, Some(&rect), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
                }
            }

            if p == self.current_page {
                let ring = D2D_RECT_F {
                    left: rect.left - 2.0,
                    top: rect.top - 2.0,
                    right: rect.right + 2.0,
                    bottom: rect.bottom + 2.0,
                };
                if let Some(ref b) = solid_brush(rt, pal.accent) {
                    let rr = D2D1_ROUNDED_RECT { rect: ring, radiusX: 4.0, radiusY: 4.0 };
                    unsafe { rt.DrawRoundedRectangle(&rr, b, 2.5, None); }
                }
                let pill_r = D2D_RECT_F {
                    left: SIDEBAR_W * 0.5 - 18.0,
                    top: rect.bottom + 4.0,
                    right: SIDEBAR_W * 0.5 + 18.0,
                    bottom: rect.bottom + 22.0,
                };
                if let Some(ref b) = solid_brush(rt, pal.accent) {
                    let rr = D2D1_ROUNDED_RECT { rect: pill_r, radiusX: 9.0, radiusY: 9.0 };
                    unsafe { rt.FillRoundedRectangle(&rr, b); }
                }
                draw_text(rt, &self.font_small, &format!("{}", p + 1), pill_r, &pal.accent_text, TextAlign::Center);
            } else {
                if let Some(ref b) = solid_brush(rt, pal.toolbar_border) {
                    unsafe { rt.DrawRectangle(&rect, b, 1.0, None); }
                }
                let lrect = D2D_RECT_F {
                    left: 0.0,
                    top: rect.bottom + 4.0,
                    right: SIDEBAR_W,
                    bottom: rect.bottom + 22.0,
                };
                draw_text(rt, &self.font_small, &format!("{}", p + 1), lrect, &pal.text_muted, TextAlign::Center);
            }
        }
        unsafe { rt.PopAxisAlignedClip(); }
    }

    fn draw_toolbar(&mut self, rt: &ID2D1RenderTarget, pal: &ThemePalette) {
        let tb_rect = D2D_RECT_F {
            left: 0.0,
            top: 0.0,
            right: self.client_w,
            bottom: TOOLBAR_H,
        };
        if let Some(ref b) = solid_brush(rt, pal.toolbar_bg) {
            unsafe { rt.FillRectangle(&tb_rect, b); }
        }
        if let Some(ref b) = solid_brush(rt, pal.toolbar_border) {
            unsafe {
                rt.DrawLine(
                    D2D_POINT_2F { x: 0.0, y: TOOLBAR_H },
                    D2D_POINT_2F { x: self.client_w, y: TOOLBAR_H },
                    b,
                    1.0,
                    None,
                );
            }
        }

        let page_str = if let Some(ref doc) = self.doc {
            format!("{} / {}", self.current_page + 1, doc.page_count)
        } else {
            "— / —".into()
        };
        let zoom_str = if self.fit_width {
            "Fit".into()
        } else {
            format!("{}%", (self.zoom * 100.0).round() as i32)
        };
        let theme_lbl = if self.theme_mode == ThemeMode::Dark { "Light" } else { "Dark" };

        // Left group: Sidebar + Page segmented group
        let left_specs: Vec<(BtnAction, String, f32, bool, bool)> = vec![
            (BtnAction::ToggleSidebar, "Thumbnails".into(), 88.0, self.sidebar_open, false),
            (BtnAction::PrevPage, "‹".into(), 28.0, false, false),
            (BtnAction::PageCounter, page_str, 68.0, false, false),
            (BtnAction::NextPage, "›".into(), 28.0, false, false),
        ];

        // Center group: Zoom + Rotate + Reading modes
        let center_specs: Vec<(BtnAction, String, f32, bool, bool)> = vec![
            (BtnAction::ZoomOut, "−".into(), 30.0, false, false),
            (BtnAction::ZoomFitToggle, zoom_str, 54.0, self.fit_width, false),
            (BtnAction::ZoomIn, "+".into(), 30.0, false, false),
            (BtnAction::RotateView, "Rotate".into(), 58.0, self.rotation_deg != 0, false),
            (BtnAction::ToggleInvert, "Night".into(), 52.0, self.invert_pages, false),
            (BtnAction::ToggleTheme, theme_lbl.into(), 52.0, false, false),
        ];

        // Right group: Search + Print + Open + Tools + Fullscreen
        let right_specs: Vec<(BtnAction, String, f32, bool, bool)> = vec![
            (BtnAction::ToggleSearch, "Find".into(), 50.0, matches!(self.prompt, InputPrompt::Search), false),
            (BtnAction::PrintPdf, "Print".into(), 50.0, false, false),
            (BtnAction::OpenPdf, "Open".into(), 54.0, false, false),
            (BtnAction::ToggleTools, "Tools".into(), 58.0, self.tools_open, true),
            (BtnAction::ToggleFullscreen, "Full".into(), 44.0, self.fullscreen, false),
        ];

        let _left_w: f32 = left_specs.iter().map(|s| s.2 + 4.0).sum();
        let center_w: f32 = center_specs.iter().map(|s| s.2 + 4.0).sum();
        let right_w: f32 = right_specs.iter().map(|s| s.2 + 4.0).sum();

        self.toolbar_btns.clear();

        // Draw Left Group
        let mut x = 14.0f32;
        self.draw_btn_group(rt, pal, left_specs, &mut x);

        // Draw Center Group (centered if space permits, otherwise right after left group)
        let ideal_cx = (self.client_w - center_w) * 0.5;
        let max_cx = (self.client_w - right_w - 14.0 - center_w - 12.0).max(x + 12.0);
        let mut cx = ideal_cx.max(x + 12.0).min(max_cx);
        self.draw_btn_group(rt, pal, center_specs, &mut cx);

        // Draw Right Group
        let mut rx = (self.client_w - right_w - 10.0).max(cx + 8.0);
        self.draw_btn_group(rt, pal, right_specs, &mut rx);
    }

    fn draw_btn_group(
        &mut self,
        rt: &ID2D1RenderTarget,
        pal: &ThemePalette,
        specs: Vec<(BtnAction, String, f32, bool, bool)>,
        x: &mut f32,
    ) {
        for (action, label, w, active, is_accent) in specs {
            let idx = self.toolbar_btns.len();
            let r = D2D_RECT_F {
                left: *x,
                top: 8.0,
                right: *x + w,
                bottom: TOOLBAR_H - 8.0,
            };
            let hovered = self.hover_btn == Some(idx);
            let bg_opt = if is_accent && !active {
                Some(pal.accent)
            } else if active {
                Some(pal.button_active)
            } else if hovered {
                Some(pal.button_hover)
            } else {
                None
            };
            if let Some(col) = bg_opt {
                if let Some(ref b) = solid_brush(rt, col) {
                    let rr = D2D1_ROUNDED_RECT { rect: r, radiusX: 7.0, radiusY: 7.0 };
                    unsafe { rt.FillRoundedRectangle(&rr, b); }
                }
            }
            let text_col = if is_accent && !active {
                &pal.accent_text
            } else if active {
                &pal.accent
            } else {
                &pal.text_primary
            };
            draw_text(rt, &self.font_ui, &label, r, text_col, TextAlign::Center);
            self.toolbar_btns.push(ToolbarBtn { action, rect: r });
            *x += w + 4.0;
        }
    }

    fn draw_status_bar(&self, rt: &ID2D1RenderTarget, pal: &ThemePalette) {
        let top = (self.client_h - STATUS_H).max(TOOLBAR_H);
        let sb = D2D_RECT_F {
            left: 0.0,
            top,
            right: self.client_w,
            bottom: self.client_h,
        };
        if let Some(ref b) = solid_brush(rt, pal.toolbar_bg) {
            unsafe { rt.FillRectangle(&sb, b); }
        }
        if let Some(ref b) = solid_brush(rt, pal.toolbar_border) {
            unsafe {
                rt.DrawLine(
                    D2D_POINT_2F { x: 0.0, y: top },
                    D2D_POINT_2F { x: self.client_w, y: top },
                    b,
                    1.0,
                    None,
                );
            }
        }
        let left_r = D2D_RECT_F {
            left: 14.0,
            top,
            right: self.client_w - 220.0,
            bottom: self.client_h,
        };
        draw_text(rt, &self.font_small, &self.status_msg, left_r, &pal.text_muted, TextAlign::Leading);

        let right_r = D2D_RECT_F {
            left: (self.client_w - 220.0).max(14.0),
            top,
            right: self.client_w - 14.0,
            bottom: self.client_h,
        };
        draw_text(
            rt,
            &self.font_small,
            "Ctrl+O Open · Ctrl+F Find · Ctrl+K Tools",
            right_r,
            &pal.text_muted,
            TextAlign::Trailing,
        );
    }

    fn draw_input_overlay(&self, rt: &ID2D1RenderTarget, pal: &ThemePalette) {
        let label = match self.prompt {
            InputPrompt::Search => "Find in document (Enter = next, Shift+Enter = prev, Esc = close):",
            InputPrompt::GotoPage => "Jump to page # (Enter):",
            InputPrompt::Password(_) => "Enter PDF password (Enter):",
            InputPrompt::SplitRange(_) => "Extract pages (e.g. 1-3, 5) (Enter):",
            InputPrompt::None => return,
        };
        let display_val = if matches!(self.prompt, InputPrompt::Password(_)) {
            "•".repeat(self.input_buf.chars().count())
        } else {
            self.input_buf.clone()
        };
        let w = 440.0f32.min(self.client_w - 40.0);
        let left = (self.client_w - w - 18.0).max(12.0);
        let top = TOOLBAR_H + 12.0;
        let box_r = D2D_RECT_F {
            left,
            top,
            right: left + w,
            bottom: top + 66.0,
        };
        if let Some(ref b) = solid_brush(rt, pal.page_shadow) {
            let sr = D2D_RECT_F {
                left: box_r.left + 2.0,
                top: box_r.top + 4.0,
                right: box_r.right + 2.0,
                bottom: box_r.bottom + 6.0,
            };
            let rr = D2D1_ROUNDED_RECT { rect: sr, radiusX: 10.0, radiusY: 10.0 };
            unsafe { rt.FillRoundedRectangle(&rr, b); }
        }
        if let Some(ref b) = solid_brush(rt, pal.surface_bg) {
            let rr = D2D1_ROUNDED_RECT { rect: box_r, radiusX: 10.0, radiusY: 10.0 };
            unsafe { rt.FillRoundedRectangle(&rr, b); }
        }
        if let Some(ref b) = solid_brush(rt, pal.accent) {
            let rr = D2D1_ROUNDED_RECT { rect: box_r, radiusX: 10.0, radiusY: 10.0 };
            unsafe { rt.DrawRoundedRectangle(&rr, b, 1.5, None); }
        }
        let l_rect = D2D_RECT_F {
            left: box_r.left + 14.0,
            top: box_r.top + 7.0,
            right: box_r.right - 14.0,
            bottom: box_r.top + 27.0,
        };
        draw_text(rt, &self.font_small, label, l_rect, &pal.text_muted, TextAlign::Leading);
        let v_rect = D2D_RECT_F {
            left: box_r.left + 14.0,
            top: box_r.top + 29.0,
            right: box_r.right - 14.0,
            bottom: box_r.bottom - 8.0,
        };
        draw_text(rt, &self.font_bold, &format!("{display_val}|"), v_rect, &pal.text_primary, TextAlign::Leading);
    }

    fn draw_tools_hub(&mut self, rt: &ID2D1RenderTarget, pal: &ThemePalette) {
        // Soft backdrop dim
        let full = D2D_RECT_F {
            left: 0.0,
            top: 0.0,
            right: self.client_w,
            bottom: self.client_h,
        };
        if let Some(ref b) = solid_brush(rt, D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.38 }) {
            unsafe { rt.FillRectangle(&full, b); }
        }

        let w = 640.0f32.min(self.client_w - 32.0);
        let h = 456.0f32.min(self.client_h - 60.0);
        let left = (self.client_w - w) * 0.5;
        let top = (self.client_h - h) * 0.5;
        let card = D2D_RECT_F {
            left,
            top,
            right: left + w,
            bottom: top + h,
        };
        if let Some(ref b) = solid_brush(rt, pal.surface_bg) {
            let rr = D2D1_ROUNDED_RECT { rect: card, radiusX: 14.0, radiusY: 14.0 };
            unsafe { rt.FillRoundedRectangle(&rr, b); }
        }
        if let Some(ref b) = solid_brush(rt, pal.toolbar_border) {
            let rr = D2D1_ROUNDED_RECT { rect: card, radiusX: 14.0, radiusY: 14.0 };
            unsafe { rt.DrawRoundedRectangle(&rr, b, 1.0, None); }
        }

        let header_r = D2D_RECT_F {
            left: left + 22.0,
            top: top + 14.0,
            right: left + w - 22.0,
            bottom: top + 42.0,
        };
        draw_text(
            rt,
            &self.font_bold,
            "Offline Converter & PDF Toolkit (100% Local)",
            header_r,
            &pal.text_primary,
            TextAlign::Leading,
        );

        let preset_lbl = match self.page_preset {
            PageSizePreset::FitToImage => "Image Page Size: Fit",
            PageSizePreset::A4 => "Image Page Size: A4",
            PageSizePreset::Letter => "Image Page Size: Letter",
        };
        let fmt_lbl = match self.export_fmt {
            ImageExportFormat::Png => "Image Export Format: PNG",
            ImageExportFormat::Jpg => "Image Export Format: JPG",
            ImageExportFormat::Bmp => "Image Export Format: BMP",
        };
        let assoc_lbl = if assoc::is_pdf_associated() {
            "Default .pdf Viewer: ON (Click to Remove)"
        } else {
            "Set as Default .pdf Viewer (No Admin)"
        };

        let items: Vec<(ToolCardAction, &str)> = vec![
            (ToolCardAction::ImagesToPdf, "Images -> PDF\nPNG, JPG, BMP, WebP, GIF"),
            (ToolCardAction::TextToPdf, "Text / MD / Code -> PDF\n.txt, .md, .rs, .py, .json"),
            (ToolCardAction::CsvToPdf, "CSV / TSV -> PDF\nPaginated Table"),
            (ToolCardAction::MergePdfs, "Merge PDFs\nCombine 2+ files"),
            (ToolCardAction::SplitCurrentPdf, "Split / Extract Pages\ne.g. 1-3, 5"),
            (ToolCardAction::RotateSavePdf, "Rotate & Save PDF\nPermanent 90/180/270"),
            (ToolCardAction::PdfToImages, "PDF -> Images\nExport pages to folder"),
            (ToolCardAction::PdfToText, "PDF -> Plain Text\nSave .txt"),
            (ToolCardAction::TogglePagePreset, preset_lbl),
            (ToolCardAction::ToggleExportFmt, fmt_lbl),
            (ToolCardAction::ToggleDefaultAssoc, assoc_lbl),
            (ToolCardAction::CloseHub, "Close (Esc)"),
        ];

        self.tool_hits.clear();
        let cols = 2usize;
        let pad_x = 22.0f32;
        let gap = 10.0f32;
        let col_w = (w - pad_x * 2.0 - gap) / cols as f32;
        let row_h = 54.0f32;
        let start_y = top + 52.0;

        for (idx, (action, title)) in items.into_iter().enumerate() {
            let col = idx % cols;
            let row = idx / cols;
            let bx = left + pad_x + (col as f32) * (col_w + gap);
            let by = start_y + (row as f32) * (row_h + 8.0);
            let r = D2D_RECT_F {
                left: bx,
                top: by,
                right: bx + col_w,
                bottom: by + row_h,
            };
            let bg = if self.hover_tool == Some(idx) {
                pal.button_active
            } else {
                pal.button_hover
            };
            if let Some(ref b) = solid_brush(rt, bg) {
                let rr = D2D1_ROUNDED_RECT { rect: r, radiusX: 8.0, radiusY: 8.0 };
                unsafe { rt.FillRoundedRectangle(&rr, b); }
            }
            draw_text(rt, &self.font_ui, title, r, &pal.text_primary, TextAlign::Center);
            self.tool_hits.push(ToolCardHit { action, rect: r });
        }
    }
}

#[derive(Clone, Copy)]
enum TextAlign {
    Leading,
    Center,
    Trailing,
}

fn solid_brush(rt: &ID2D1RenderTarget, color: D2D1_COLOR_F) -> Option<ID2D1SolidColorBrush> {
    unsafe { rt.CreateSolidColorBrush(&color, None).ok() }
}

fn draw_text(
    rt: &ID2D1RenderTarget,
    fmt: &IDWriteTextFormat,
    text: &str,
    rect: D2D_RECT_F,
    color: &D2D1_COLOR_F,
    align: TextAlign,
) {
    let wide: Vec<u16> = text.encode_utf16().collect();
    if let Some(ref b) = solid_brush(rt, *color) {
        unsafe {
            let _ = fmt.SetTextAlignment(match align {
                TextAlign::Leading => DWRITE_TEXT_ALIGNMENT_LEADING,
                TextAlign::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                TextAlign::Trailing => DWRITE_TEXT_ALIGNMENT_TRAILING,
            });
            rt.DrawText(
                &wide,
                fmt,
                &rect,
                b,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }
}

fn identity_matrix() -> windows::Foundation::Numerics::Matrix3x2 {
    windows::Foundation::Numerics::Matrix3x2 {
        M11: 1.0,
        M12: 0.0,
        M21: 0.0,
        M22: 1.0,
        M31: 0.0,
        M32: 0.0,
    }
}

fn rotation_matrix(deg: f32, cx: f32, cy: f32) -> windows::Foundation::Numerics::Matrix3x2 {
    let rad = deg.to_radians();
    let c = rad.cos();
    let s = rad.sin();
    windows::Foundation::Numerics::Matrix3x2 {
        M11: c,
        M12: s,
        M21: -s,
        M22: c,
        M31: cx - c * cx + s * cy,
        M32: cy - s * cx - c * cy,
    }
}

fn point_in_rect(x: f32, y: f32, r: D2D_RECT_F) -> bool {
    x >= r.left && x <= r.right && y >= r.top && y <= r.bottom
}

fn open_file_dialog(hwnd: HWND, filter: &str, multi: bool) -> Option<Vec<PathBuf>> {
    let filter_w: Vec<u16> = filter.encode_utf16().collect();
    let mut buf = vec![0u16; if multi { 32768 } else { 1024 }];
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd,
        lpstrFilter: PCWSTR(filter_w.as_ptr()),
        lpstrFile: PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        Flags: OFN_EXPLORER | OFN_FILEMUSTEXIST | if multi { OFN_ALLOWMULTISELECT } else { Default::default() },
        ..Default::default()
    };
    let ok = unsafe { GetOpenFileNameW(&mut ofn).as_bool() };
    if !ok {
        return None;
    }
    if !multi {
        let len = buf.iter().position(|&c| c == 0).unwrap_or(0);
        return Some(vec![PathBuf::from(String::from_utf16_lossy(&buf[..len]))]);
    }
    let mut parts = Vec::new();
    let mut i = 0usize;
    while i < buf.len() && buf[i] != 0 {
        let end = i + buf[i..].iter().position(|&c| c == 0).unwrap_or(0);
        parts.push(String::from_utf16_lossy(&buf[i..end]));
        i = end + 1;
    }
    if parts.is_empty() {
        None
    } else if parts.len() == 1 {
        Some(vec![PathBuf::from(&parts[0])])
    } else {
        let dir = PathBuf::from(&parts[0]);
        Some(parts[1..].iter().map(|f| dir.join(f)).collect())
    }
}

fn save_file_dialog(
    hwnd: HWND,
    filter: &str,
    default_ext: &str,
    default_name: &str,
) -> Option<PathBuf> {
    let filter_w: Vec<u16> = filter.encode_utf16().collect();
    let ext_w: Vec<u16> = default_ext.encode_utf16().chain(std::iter::once(0)).collect();
    let mut buf = vec![0u16; 1024];
    for (i, ch) in default_name.encode_utf16().enumerate() {
        if i + 1 < buf.len() {
            buf[i] = ch;
        }
    }
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd,
        lpstrFilter: PCWSTR(filter_w.as_ptr()),
        lpstrFile: PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        lpstrDefExt: PCWSTR(ext_w.as_ptr()),
        Flags: OFN_EXPLORER | OFN_OVERWRITEPROMPT,
        ..Default::default()
    };
    let ok = unsafe { GetSaveFileNameW(&mut ofn).as_bool() };
    if !ok {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(0);
    Some(PathBuf::from(String::from_utf16_lossy(&buf[..len])))
}

fn browse_folder_dialog(hwnd: HWND, title: &str) -> Option<PathBuf> {
    let title_w: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
    let bi = BROWSEINFOW {
        hwndOwner: hwnd,
        lpszTitle: PCWSTR(title_w.as_ptr()),
        ulFlags: BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE,
        ..Default::default()
    };
    unsafe {
        let pidl = SHBrowseForFolderW(&bi);
        if pidl.is_null() {
            return None;
        }
        let mut path_buf = [0u16; 260];
        let ok = SHGetPathFromIDListW(pidl, &mut path_buf).as_bool();
        CoTaskMemFree(Some(pidl as *const _));
        if ok {
            let len = path_buf.iter().position(|&c| c == 0).unwrap_or(0);
            Some(PathBuf::from(String::from_utf16_lossy(&path_buf[..len])))
        } else {
            None
        }
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_CREATE {
        let cs = &*(lparam.0 as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
        return LRESULT(0);
    }

    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let state = &mut *ptr;

    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_SIZE => {
            let w = (lparam.0 & 0xFFFF) as u16 as f32;
            let h = ((lparam.0 >> 16) & 0xFFFF) as u16 as f32;
            if w > 0.0 && h > 0.0 {
                state.client_w = w;
                state.client_h = h;
                if let Some(ref rt) = state.rt {
                    let _ = rt.Resize(&D2D_SIZE_U {
                        width: w as u32,
                        height: h as u32,
                    });
                }
                state.clamp_scroll();
                state.invalidate();
            }
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            BeginPaint(hwnd, &mut ps);
            state.paint();
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_SETCURSOR => {
            let cur_id = if state.dragging {
                IDC_SIZEALL
            } else if state.hover_btn.is_some() || state.hover_thumb.is_some() || state.hover_tool.is_some() {
                IDC_HAND
            } else {
                IDC_ARROW
            };
            if let Ok(c) = LoadCursorW(None, cur_id) {
                SetCursor(c);
            }
            LRESULT(1)
        }
        WM_MOUSEMOVE => {
            let x = (lparam.0 as i16) as f32;
            let y = ((lparam.0 >> 16) as i16) as f32;
            if state.dragging {
                let dx = (x as i32) - state.drag_last.0;
                let dy = (y as i32) - state.drag_last.1;
                state.drag_last = (x as i32, y as i32);
                state.scroll_x -= dx as f32;
                state.scroll_y -= dy as f32;
                state.clamp_scroll();
                state.invalidate();
                return LRESULT(0);
            }
            let prev_btn = state.hover_btn;
            let prev_thumb = state.hover_thumb;
            let prev_tool = state.hover_tool;
            state.hover_btn = if !state.fullscreen && y <= TOOLBAR_H {
                state.toolbar_btns.iter().position(|b| point_in_rect(x, y, b.rect))
            } else {
                None
            };
            state.hover_thumb = if state.sidebar_open && x <= SIDEBAR_W && !state.tools_open {
                state
                    .sidebar_hits
                    .iter()
                    .find(|(_, r)| point_in_rect(x, y, *r))
                    .map(|(p, _)| *p)
            } else {
                None
            };
            state.hover_tool = if state.tools_open {
                state.tool_hits.iter().position(|t| point_in_rect(x, y, t.rect))
            } else {
                None
            };
            if prev_btn != state.hover_btn || prev_thumb != state.hover_thumb || prev_tool != state.hover_tool {
                state.invalidate();
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let x = (lparam.0 as i16) as f32;
            let y = ((lparam.0 >> 16) as i16) as f32;
            if state.tools_open {
                if let Some(idx) = state.tool_hits.iter().position(|t| point_in_rect(x, y, t.rect)) {
                    let act = state.tool_hits[idx].action;
                    state.trigger_tool_action(act);
                    return LRESULT(0);
                }
            }
            if !state.fullscreen && y <= TOOLBAR_H {
                if let Some(idx) = state.toolbar_btns.iter().position(|b| point_in_rect(x, y, b.rect)) {
                    let act = state.toolbar_btns[idx].action;
                    state.trigger_action(act);
                    return LRESULT(0);
                }
            }
            if state.sidebar_open && point_in_rect(x, y, state.sidebar_rect()) {
                if let Some((p, _)) = state.sidebar_hits.iter().find(|(_, r)| point_in_rect(x, y, *r)) {
                    let target_p = *p;
                    state.jump_to_page(target_p);
                    return LRESULT(0);
                }
            }
            if point_in_rect(x, y, state.viewport_rect()) && state.doc.is_some() {
                state.dragging = true;
                state.drag_last = (x as i32, y as i32);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            state.dragging = false;
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) as i16) as f32 / 120.0;
            let mut pt = windows::Win32::Foundation::POINT {
                x: (lparam.0 as i16) as i32,
                y: ((lparam.0 >> 16) as i16) as i32,
            };
            let _ = windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut pt);
            if state.sidebar_open && point_in_rect(pt.x as f32, pt.y as f32, state.sidebar_rect()) {
                state.sidebar_scroll -= delta * 75.0;
                state.clamp_sidebar_scroll();
                state.invalidate();
            } else if is_ctrl_down() {
                let factor = if delta > 0.0 { 1.12 } else { 0.89 };
                let s = state.current_scale_approx() * factor;
                state.set_zoom(s);
            } else if is_shift_down() {
                state.scroll_x -= delta * 80.0;
                state.clamp_scroll();
                state.invalidate();
            } else {
                state.scroll_y -= delta * 95.0;
                state.clamp_scroll();
                state.invalidate();
            }
            LRESULT(0)
        }
        WM_DROPFILES => {
            let hdrop = HDROP(wparam.0 as *mut _);
            let count = DragQueryFileW(hdrop, 0xFFFFFFFF, None);
            let mut paths = Vec::new();
            for i in 0..count {
                let len = DragQueryFileW(hdrop, i, None);
                let mut buf = vec![0u16; (len + 1) as usize];
                DragQueryFileW(hdrop, i, Some(&mut buf));
                paths.push(PathBuf::from(String::from_utf16_lossy(&buf[..len as usize])));
            }
            DragFinish(hdrop);
            if let Some(first) = paths.first() {
                let ext = first
                    .extension()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if ext == "pdf" {
                    state.open_pdf_path(first, None);
                } else if matches!(
                    ext.as_str(),
                    "png" | "jpg" | "jpeg" | "bmp" | "gif" | "webp" | "tif" | "tiff"
                ) {
                    if let Some(out) = save_file_dialog(hwnd, "PDF (*.pdf)\0*.pdf\0\0", "pdf", "dropped_images.pdf") {
                        match converter::images_to_pdf(&paths, &out, state.page_preset) {
                            Ok(_) => state.open_pdf_path(&out, None),
                            Err(e) => show_error_box("Image Convert Failed", &e),
                        }
                    }
                } else if matches!(ext.as_str(), "csv" | "tsv") {
                    if let Some(out) = save_file_dialog(hwnd, "PDF (*.pdf)\0*.pdf\0\0", "pdf", "table.pdf") {
                        match converter::csv_to_pdf(first, &out) {
                            Ok(_) => state.open_pdf_path(&out, None),
                            Err(e) => show_error_box("CSV Convert Failed", &e),
                        }
                    }
                } else if let Some(out) = save_file_dialog(hwnd, "PDF (*.pdf)\0*.pdf\0\0", "pdf", "document.pdf") {
                    match converter::text_to_pdf(first, &out) {
                        Ok(_) => state.open_pdf_path(&out, None),
                        Err(e) => show_error_box("Text Convert Failed", &e),
                    }
                }
            }
            LRESULT(0)
        }
        WM_CHAR => {
            if !matches!(state.prompt, InputPrompt::None) && !is_ctrl_down() && !is_alt_down() {
                let code = wparam.0 as u32;
                if code == 8 {
                    state.input_buf.pop();
                    if matches!(state.prompt, InputPrompt::Search) {
                        state.search_hits.clear();
                    }
                    state.invalidate();
                } else if code >= 32 {
                    if let Some(ch) = char::from_u32(code) {
                        state.input_buf.push(ch);
                        if matches!(state.prompt, InputPrompt::Search) {
                            state.search_hits.clear();
                        }
                        state.invalidate();
                    }
                }
                return LRESULT(0);
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let vk = wparam.0 as u32;
            if !matches!(state.prompt, InputPrompt::None) {
                if vk == 27 {
                    state.prompt = InputPrompt::None;
                    state.invalidate();
                    return LRESULT(0);
                }
                if vk == 13 {
                    let val = state.input_buf.clone();
                    match std::mem::replace(&mut state.prompt, InputPrompt::None) {
                        InputPrompt::Search => {
                            state.prompt = InputPrompt::Search;
                            if state.search_hits.is_empty() && !val.is_empty() {
                                state.run_search();
                            } else {
                                state.next_search_hit(!is_shift_down());
                            }
                        }
                        InputPrompt::GotoPage => {
                            if let Ok(p) = val.trim().parse::<u32>() {
                                if p >= 1 {
                                    state.jump_to_page(p - 1);
                                }
                            }
                        }
                        InputPrompt::Password(path) => {
                            state.open_pdf_path(&path, Some(&val));
                        }
                        InputPrompt::SplitRange(path) => {
                            if let Some(out) = save_file_dialog(hwnd, "PDF (*.pdf)\0*.pdf\0\0", "pdf", "extracted.pdf") {
                                match pdf_ops::split_pdf(&path, &val, &out) {
                                    Ok(n) => {
                                        state.status_msg = format!("Extracted {n} pages -> {}", out.display());
                                        state.open_pdf_path(&out, None);
                                    }
                                    Err(e) => show_error_box("Split PDF Failed", &e),
                                }
                            }
                        }
                        InputPrompt::None => {}
                    }
                    state.invalidate();
                    return LRESULT(0);
                }
            }

            let ctrl = is_ctrl_down();
            match vk {
                0x4F if ctrl => state.trigger_action(BtnAction::OpenPdf),
                0x50 if ctrl => state.trigger_action(BtnAction::PrintPdf),
                0x46 if ctrl => state.trigger_action(BtnAction::ToggleSearch),
                0x47 if ctrl => state.trigger_action(BtnAction::PageCounter),
                0x4B if ctrl => state.trigger_action(BtnAction::ToggleTools),
                0xBB | 0x6B if ctrl => state.trigger_action(BtnAction::ZoomIn),
                0xBD | 0x6D if ctrl => state.trigger_action(BtnAction::ZoomOut),
                0x30 | 0x60 if ctrl => {
                    state.fit_width = true;
                    state.clamp_scroll();
                    state.invalidate();
                }
                0x52 if !ctrl => state.trigger_action(BtnAction::RotateView),
                0x54 if !ctrl => state.trigger_action(BtnAction::ToggleTheme),
                0x49 if !ctrl => state.trigger_action(BtnAction::ToggleInvert),
                0x7A => state.trigger_action(BtnAction::ToggleFullscreen), // F11
                0x25 | 0x21 => state.trigger_action(BtnAction::PrevPage),   // Left / PgUp
                0x27 | 0x22 => state.trigger_action(BtnAction::NextPage),   // Right / PgDn
                0x26 => {
                    state.scroll_y -= 60.0;
                    state.clamp_scroll();
                    state.invalidate();
                }
                0x28 => {
                    state.scroll_y += 60.0;
                    state.clamp_scroll();
                    state.invalidate();
                }
                0x24 => state.jump_to_page(0), // Home
                0x23 => {
                    if let Some(ref doc) = state.doc {
                        let last = doc.page_count.saturating_sub(1);
                        state.jump_to_page(last);
                    }
                }
                0x0D if state.preview_mode => {
                    state.preview_mode = false;
                    unsafe {
                        let _ = ShowWindow(hwnd, SW_SHOWMAXIMIZED);
                    }
                    state.invalidate();
                }
                0x1B => {
                    if state.tools_open {
                        state.tools_open = false;
                        state.invalidate();
                    } else if state.fullscreen {
                        state.toggle_fullscreen();
                    } else if state.preview_mode {
                        unsafe {
                            PostQuitMessage(0);
                        }
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            let boxed = Box::from_raw(ptr);
            drop(boxed);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
