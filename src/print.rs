use std::ffi::c_void;
use windows::core::PCWSTR;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{
    DeleteDC, GetDeviceCaps, StretchDIBits, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
    HORZRES, LOGPIXELSX, LOGPIXELSY, SRCCOPY, VERTRES,
};
use windows::Win32::Storage::Xps::{EndDoc, EndPage, StartDocW, StartPage, DOCINFOW};
use windows::Win32::UI::Controls::Dialogs::{
    PrintDlgW, PD_NOSELECTION, PD_PAGENUMS, PD_RETURNDC, PD_USEDEVMODECOPIESANDCOLLATE, PRINTDLGW,
};

use crate::pdf_renderer::PdfDocHandle;

/// Opens the native Windows Print dialog and prints the selected page range to the chosen printer.
pub fn print_pdf_dialog(hwnd: HWND, doc: &PdfDocHandle, current_page_0: u32) -> Result<bool, String> {
    if doc.page_count == 0 {
        return Err("Document has 0 pages".into());
    }

    let max_p = doc.page_count.min(u16::MAX as u32) as u16;
    let cur_p = (current_page_0 + 1).clamp(1, doc.page_count).min(u16::MAX as u32) as u16;

    let mut pd = PRINTDLGW {
        lStructSize: std::mem::size_of::<PRINTDLGW>() as u32,
        hwndOwner: hwnd,
        Flags: PD_RETURNDC | PD_USEDEVMODECOPIESANDCOLLATE | PD_NOSELECTION,
        nFromPage: cur_p,
        nToPage: cur_p,
        nMinPage: 1,
        nMaxPage: max_p,
        nCopies: 1,
        ..Default::default()
    };

    let accepted = unsafe { PrintDlgW(&mut pd).as_bool() };
    if !accepted {
        return Ok(false);
    }

    let hdc = pd.hDC;
    if hdc.is_invalid() {
        return Err("Printer did not return a valid device context".into());
    }

    let result = (|| -> Result<(), String> {
        let (start_p, end_p) = if (pd.Flags & PD_PAGENUMS).0 != 0 {
            let a = (pd.nFromPage as u32).clamp(1, doc.page_count);
            let b = (pd.nToPage as u32).clamp(a, doc.page_count);
            (a, b)
        } else {
            (1, doc.page_count)
        };

        let page_w_px = unsafe { GetDeviceCaps(hdc, HORZRES) }.max(1);
        let page_h_px = unsafe { GetDeviceCaps(hdc, VERTRES) }.max(1);
        let dpi_x = unsafe { GetDeviceCaps(hdc, LOGPIXELSX) }.max(72) as f32;
        let dpi_y = unsafe { GetDeviceCaps(hdc, LOGPIXELSY) }.max(72) as f32;

        let doc_name_str = doc
            .path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("TomePDF Document");
        let doc_name: Vec<u16> = doc_name_str
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();

        let di = DOCINFOW {
            cbSize: std::mem::size_of::<DOCINFOW>() as i32,
            lpszDocName: PCWSTR(doc_name.as_ptr()),
            ..Default::default()
        };

        let job_id = unsafe { StartDocW(hdc, &di) };
        if job_id <= 0 {
            return Err("StartDocW failed".into());
        }

        for p1 in start_p..=end_p {
            let idx = p1 - 1;
            let dims = doc.page_dims[idx as usize];

            // Render at up to 300 DPI (capped at 2400px on the longest side to keep RAM low)
            let target_dpi = dpi_x.min(dpi_y).clamp(150.0, 300.0);
            let scale = target_dpi / 72.0;
            let mut rw = (dims.width * scale).round().max(1.0) as u32;
            let mut rh = (dims.height * scale).round().max(1.0) as u32;
            let max_dim = rw.max(rh);
            if max_dim > 2400 {
                let f = 2400.0 / max_dim as f32;
                rw = ((rw as f32) * f).round().max(1.0) as u32;
                rh = ((rh as f32) * f).round().max(1.0) as u32;
            }

            let (bw, bh, pixels) = doc.render_page_pbgra(idx, rw, rh, false)?;

            if unsafe { StartPage(hdc) } <= 0 {
                let _ = unsafe { EndDoc(hdc) };
                return Err(format!("StartPage failed on page {p1}"));
            }

            // Fit rendered page proportionally into printable area
            let fit = (page_w_px as f32 / bw as f32).min(page_h_px as f32 / bh as f32);
            let dst_w = ((bw as f32) * fit).round() as i32;
            let dst_h = ((bh as f32) * fit).round() as i32;
            let dst_x = (page_w_px - dst_w) / 2;
            let dst_y = (page_h_px - dst_h) / 2;

            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: bw as i32,
                    biHeight: -(bh as i32), // top-down DIB
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    biSizeImage: pixels.len() as u32,
                    ..Default::default()
                },
                ..Default::default()
            };

            let copied = unsafe {
                StretchDIBits(
                    hdc,
                    dst_x,
                    dst_y,
                    dst_w,
                    dst_h,
                    0,
                    0,
                    bw as i32,
                    bh as i32,
                    Some(pixels.as_ptr() as *const c_void),
                    &bmi,
                    DIB_RGB_COLORS,
                    SRCCOPY,
                )
            };

            if copied == 0 {
                let _ = unsafe { EndPage(hdc) };
                let _ = unsafe { EndDoc(hdc) };
                return Err(format!("StretchDIBits failed on page {p1}"));
            }

            if unsafe { EndPage(hdc) } <= 0 {
                let _ = unsafe { EndDoc(hdc) };
                return Err(format!("EndPage failed on page {p1}"));
            }
        }

        unsafe {
            EndDoc(hdc);
        }
        Ok(())
    })();

    unsafe {
        let _ = DeleteDC(hdc);
    }

    result.map(|()| true)
}
