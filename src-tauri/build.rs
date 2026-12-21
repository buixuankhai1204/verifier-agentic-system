fn main() {
    std::fs::create_dir_all("../ui/dist").expect("create the ui output directory");
    tauri_build::build()
}
