#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    ion_llm_lib::run_with(ion_llm_lib::Extensions::none())
}
