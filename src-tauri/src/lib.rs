mod commands;

pub fn run() {
    tauri::Builder::default()
        .run(tauri::generate_context!())
        .expect("run the desktop shell");
}
