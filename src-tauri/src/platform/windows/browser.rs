//! Chromium engines on Windows: Edge / Chrome install directories, then `PATH`.

use std::path::PathBuf;

use crate::platform::path_named;

pub(crate) fn chromium_candidates() -> Vec<PathBuf> {
    const INSTALL_RELATIVE: &[&str] = &[
        "Microsoft\\Edge\\Application\\msedge.exe",
        "Google\\Chrome\\Application\\chrome.exe",
    ];
    const PATH_NAMES: &[&str] = &["msedge.exe", "chrome.exe"];

    let roots: Vec<PathBuf> = ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"]
        .iter()
        .filter_map(|key| std::env::var_os(key))
        .map(PathBuf::from)
        .collect();
    let mut out = Vec::new();
    for root in roots {
        for relative in INSTALL_RELATIVE {
            out.push(root.join(relative));
        }
    }
    out.extend(path_named(PATH_NAMES));
    out
}
