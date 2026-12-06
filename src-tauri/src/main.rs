// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(pos) = args.iter().position(|a| a == "--launch") {
        if let Some(game_id) = args.get(pos + 1) {
            let exit_code = exeforge_lib::run_headless_launch(game_id);
            std::process::exit(exit_code);
        } else {
            eprintln!("Usage: exeforge --launch <game-id>");
            std::process::exit(2);
        }
    }

    exeforge_lib::run();
}
