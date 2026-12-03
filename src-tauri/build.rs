fn main() {
    // The Windows bundle ships FFmpeg from `ffmpeg/` (CI downloads it). Make
    // sure the folder exists so local builds work without it; the app then
    // uses an FFmpeg found on PATH.
    let ffmpeg = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ffmpeg");
    if !ffmpeg.exists() {
        let _ = std::fs::create_dir_all(&ffmpeg);
        let _ = std::fs::write(ffmpeg.join("README.txt"), "Place ffmpeg and ffprobe here to bundle them with the app.\n");
    }
    // Declare the app's own commands so capabilities can grant them to the UI,
    // which is served from the local core (a "remote" origin to Tauri).
    tauri_build::try_build(
        tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(&["set_fullscreen", "open_external"])),
    )
    .expect("failed to run tauri-build");
}
