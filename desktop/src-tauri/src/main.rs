#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    herd_lib::run_with(herd_lib::Extensions::none())
}
