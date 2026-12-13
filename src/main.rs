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
    let initial_file = env::args_os().nth(1).map(PathBuf::from);
    if let Err(e) = ui::run_app(initial_file) {
        ui::show_error_box("TomePDF Error", &e);
    }
}
