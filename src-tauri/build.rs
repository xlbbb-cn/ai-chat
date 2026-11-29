fn main() {
    // rfd (pulled in by tauri-plugin-dialog) imports comctl32's TaskDialogIndirect.
    // tauri-build gives the app binary a manifest that activates Common-Controls 6.0,
    // but a cargo *test* harness links without one, so Windows binds the v5 comctl32
    // in System32 - which has no TaskDialogIndirect - and the harness dies at load
    // with 0xc0000139 STATUS_ENTRYPOINT_NOT_FOUND before a single test runs.
    //
    // `/MANIFESTDEPENDENCY` fixes it for every link step of this package. Do not add
    // `/MANIFEST:EMBED`: bins already carry tauri-build's MANIFEST resource, and a
    // second embedded one fails the link with CVTRES CVT1100 (duplicate resource).
    // Without EMBED link.exe writes the generated manifest as a sidecar
    // `<harness>.exe.manifest`, which the loader honours just the same.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let dep = concat!(
            "type='win32' name='Microsoft.Windows.Common-Controls' ",
            "version='6.0.0.0' processorArchitecture='*' ",
            "publicKeyToken='6595b64144ccf1df' language='*'"
        );
        println!("cargo:rustc-link-arg=/MANIFESTDEPENDENCY:{dep}");
    }
    tauri_build::build()
}
