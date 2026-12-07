fn main() {
    // A tray app should not open a console window. Keep the console in debug
    // builds so `cargo test` output stays visible; release builds are GUI-only.
    if std::env::var("PROFILE").as_deref() == Ok("release") {
        println!("cargo:rustc-link-arg=/SUBSYSTEM:WINDOWS");
    }
}
