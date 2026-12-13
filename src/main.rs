#![windows_subsystem = "windows"]

mod assoc;
mod converter;
mod pdf_ops;
mod pdf_renderer;
mod print;
mod theme;
mod ui;

use std::env;
use std::path::PathBuf;

fn main() {
    let mut initial_file: Option<PathBuf> = None;
    let mut preview_mode = false;
    for arg in env::args_os().skip(1) {
        if arg == "--preview" {
            preview_mode = true;
        } else if initial_file.is_none() {
            initial_file = Some(PathBuf::from(arg));
        }
    }
    if let Err(e) = ui::run_app(initial_file, preview_mode) {
        ui::show_error_box("TomePDF Error", &e);
    }
}
