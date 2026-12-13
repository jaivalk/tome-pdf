<div align="center">
  <img src="assets/logo.svg" alt="TomePDF Logo" width="112" height="112" />
  <h1>TomePDF</h1>
  <p><strong>Ultra-lightweight, 100% offline Rust PDF viewer &amp; converter suite for Windows.</strong></p>
  <p>
    <a href="https://www.rust-lang.org/"><img src="https://img.shields.io/badge/Rust-2021-orange.svg?logo=rust" alt="Rust 2021" /></a>
    <img src="https://img.shields.io/badge/Platform-Windows%2010%2F11-0078D4.svg?logo=windows" alt="Windows 10/11" />
    <a href="https://github.com/jaivalk/tome-pdf/actions/workflows/ci.yml"><img src="https://github.com/jaivalk/tome-pdf/actions/workflows/ci.yml/badge.svg" alt="CI Build" /></a>
    <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-green.svg" alt="MIT License" /></a>
  </p>
</div>

---

**TomePDF** is a fast, native Win32/Direct2D PDF reader and offline document toolkit built in Rust. With zero webviews, zero telemetry, and a size-optimized release profile (`opt-level = "z"`, fat LTO), it launches instantaneously and handles viewing, searching, printing, converting, merging, splitting, and exporting PDFs completely offline.

---

## Features

### Native PDF Viewer
- **Hardware-Accelerated Rendering**: Uses Windows Runtime (`Windows.Data.Pdf`) paired with Direct2D and DirectWrite for crisp, PerMonitorV2 DPI-aware rendering.
- **LRU Page Bitmap Cache**: Smooth scrolling and instant page switching with bounded memory usage.
- **Light & Dark Themes**: Automatically detects your Windows `AppsUseLightTheme` registry setting on startup and toggles anytime with `T`.
- **Inverted Reading Mode**: High-contrast night/inverted page rendering (`I`) for late-night reading.
- **Full-Text Search**: Fast offline text extraction and search across all pages (`Ctrl+F`) powered by `lopdf`.
- **Password-Protected PDFs**: Prompts securely when opening encrypted documents.
- **Native Windows Print Dialog**: Print full documents or specific page ranges at up to 300 DPI (`Ctrl+P`).
- **Drag & Drop + CLI Support**: Drop any `.pdf` onto the window or pass a file path as a command-line argument.
- **Compact Quick-Preview Mode (`--preview`)**: Launch `tome-pdf.exe --preview <file.pdf>` to open a centered `640×780` quick-preview window (`Enter` expands to full reader, `Esc` closes).
- **Portable Default PDF Association**: One-click per-user `.pdf` association under `HKCU\Software\Classes`—no administrator privileges or installer required. Also registers a **Quick Preview with TomePDF** Explorer context menu verb.

### Offline Converter & PDF Toolkit (`Ctrl+K`)
Open the built-in **Tools Hub** anytime with `Ctrl+K`:
- **Images → PDF**: Combine PNG, JPG, BMP, GIF, TIFF, or WebP images (decoded via Windows WIC) into a single PDF with **Fit-to-Image**, **A4**, or **Letter** page presets.
- **Text / Markdown → PDF**: Convert `.txt` or `.md` files into clean paginated PDFs.
- **CSV → PDF**: Render `.csv` spreadsheets into formatted PDF documents.
- **Merge PDFs**: Combine multiple PDF files into a single document.
- **Split / Extract Pages**: Extract custom page ranges (e.g., `1-3, 5, 8-10`) into a new PDF.
- **Rotate & Save**: Permanently rotate pages in 90° increments and save to a new file.
- **PDF → Images**: Export PDF pages to **PNG**, **JPG**, or **BMP**.
- **PDF → Plain Text**: Extract text from every page into a structured `.txt` file.

---

## Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `Ctrl + O` | Open PDF |
| `Ctrl + P` | Print PDF |
| `Ctrl + F` | Toggle Full-Text Search |
| `Ctrl + G` | Go to Page |
| `Ctrl + K` | Toggle Tools & Converter Hub |
| `Ctrl + +` / `Ctrl + -` | Zoom In / Zoom Out |
| `Ctrl + 0` | Fit to Width |
| `R` | Rotate View (90°) |
| `T` | Toggle Light / Dark Theme |
| `I` | Toggle Inverted Page Colors |
| `F11` | Toggle Fullscreen |
| `Left` / `PgUp` | Previous Page |
| `Right` / `PgDn` | Next Page |
| `Up` / `Down` | Scroll Up / Down |
| `Home` / `End` | Jump to First / Last Page |
| `Esc` | Close Tools Hub, Prompt, or Exit Fullscreen |

---

## Architecture

TomePDF is structured into focused, minimal modules with no bloated runtime dependencies:

| File | Responsibility |
| :--- | :--- |
| [`src/main.rs`](src/main.rs) | Application entry point and CLI file argument handling |
| [`src/ui.rs`](src/ui.rs) | Win32 window loop, Direct2D/DirectWrite UI, toolbar, sidebar, and Tools Hub |
| [`src/pdf_renderer.rs`](src/pdf_renderer.rs) | WinRT `Windows.Data.Pdf` rendering, WIC image decoding, and LRU bitmap cache |
| [`src/pdf_ops.rs`](src/pdf_ops.rs) | PDF text extraction/search, merge, split, rotate, and image/text export (`lopdf`) |
| [`src/converter.rs`](src/converter.rs) | Minimal PDF 1.4 writer for Images, Text/Markdown, and CSV to PDF conversion |
| [`src/print.rs`](src/print.rs) | Native Windows `PrintDlgW` and GDI `StretchDIBits` print pipeline |
| [`src/assoc.rs`](src/assoc.rs) | Portable per-user `HKCU` `.pdf` file association registration |
| [`src/theme.rs`](src/theme.rs) | Light/Dark `D2D1_COLOR_F` palettes and Windows registry theme detection |
| [`build.rs`](build.rs) | Procedural multi-resolution (`16`, `32`, `48`, `256`) `.ico` and DPI manifest embedding |

---

## Building from Source

### Prerequisites
- **OS**: Windows 10 or Windows 11 (uses native Win32, Direct2D, WIC, and `Windows.Data.Pdf` WinRT APIs)
- **Toolchain**: [Rust](https://www.rust-lang.org/tools/install) (MSVC target, Rust 2021 edition)

### Build & Run

```powershell
git clone https://github.com/jaivalk/tome-pdf.git
cd tome-pdf

# Run in release mode
cargo run --release

# Or build the standalone optimized executable
cargo build --release
```

The compiled binary will be at `target/release/tome-pdf.exe`, with the embedded multi-resolution application icon and PerMonitorV2 DPI manifest.

---

## License

Licensed under the [MIT License](LICENSE).
