fn main() {
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "linux" {
        build_gtk_layer_shell();
    }
    tauri_build::build();
}

/// Compile the vendored gtk-layer-shell C sources into a static archive.
///
/// We vendor the library instead of linking the system package because the
/// crates.io `gtk-layer-shell` crate is unmaintained and bound to GTK 0.18,
/// while tao/Tauri use GTK 0.19. The C ABI is stable, so a small FFI shim in
/// `src/linux/layer_shell.rs` calls the static archive directly.
fn build_gtk_layer_shell() {
    use std::path::PathBuf;

    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let vendor = manifest.join("vendor").join("gtk-layer-shell");
    let gen_dir = vendor.join("gen");

    println!("cargo:rerun-if-changed={}", vendor.display());

    // The generated client protocol headers ship pre-generated in `vendor/gen`
    // so the build does not need `wayland-protocols` installed.
    let sources = [
        vendor.join("src/api.c"),
        vendor.join("src/gtk-wayland.c"),
        vendor.join("src/layer-surface.c"),
        vendor.join("src/custom-shell-surface.c"),
        vendor.join("src/xdg-popup-surface.c"),
        vendor.join("src/xdg-toplevel-surface.c"),
        vendor.join("src/gtk-priv-access.c"),
        vendor.join("src/simple-conversions.c"),
        gen_dir.join("wlr-layer-shell-unstable-v1.c"),
        gen_dir.join("xdg-shell.c"),
    ];

    let mut build = cc::Build::new();
    build
        .files(&sources)
        .include(vendor.join("include"))
        .include(vendor.join("src"))
        .include(vendor.join("gtk-priv/h"))
        .include(&gen_dir)
        .define("GTK_LAYER_SHELL_MAJOR", "0")
        .define("GTK_LAYER_SHELL_MINOR", "10")
        .define("GTK_LAYER_SHELL_MICRO", "1")
        .warnings(false)
        .flag_if_supported("-Wno-pedantic")
        .flag_if_supported("-Wno-unused-function")
        .flag_if_supported("-Wno-deprecated-declarations");

    // GTK3 + wayland-client headers are provided by pkg-config on the host.
    match pkg_config::Config::new().probe("gtk+-3.0") {
        Ok(lib) => {
            for path in lib.include_paths {
                build.include(path);
            }
            for path in lib.link_paths {
                println!("cargo:rustc-link-search=native={}", path.display());
            }
        }
        Err(e) => panic!("gtk+-3.0 development package is required: {e}"),
    }
    match pkg_config::Config::new().probe("wayland-client") {
        Ok(lib) => {
            for path in lib.include_paths {
                build.include(path);
            }
        }
        Err(e) => panic!("wayland-client development package is required: {e}"),
    }

    build.compile("gtk_layer_shell_static");
}
