//! Windows file-system conventions: verbatim/plain path folding, hidden
//! attributes, `Scripts/` venv layout, `.exe` names.

use std::path::{Component, Path, PathBuf};

/// Key for the registry's per-path maps.
///
/// `Path::canonicalize` (the last step of `resolve_safe_path`) returns a
/// *verbatim* path — `\\?\E:\ai-chat\...` — while the authoring gates build the
/// same file by plain `join` and look up `E:\ai-chat\...`. The two `PathBuf`s
/// compare unequal, so dropping the verbatim marker (and folding the
/// case-insensitive drive letter) lands both on the plain spelling.
pub(crate) fn lock_key(path: &Path) -> PathBuf {
    use std::path::Prefix;

    // Only a drive-rooted path is rewritten; UNC (`\\?\UNC\server\share`),
    // device and verbatim-without-drive prefixes keep their own key.
    let drive = match path.components().next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::VerbatimDisk(disk) | Prefix::Disk(disk) => Some(disk),
            _ => None,
        },
        _ => None,
    };
    match drive {
        Some(disk) => {
            let rest = path
                // `E:` / `\\?\E:` — the prefix is one component.
                .components()
                .skip_while(|c| matches!(c, Component::Prefix(_)))
                .collect::<PathBuf>();
            let plain =
                PathBuf::from(format!("{}:\\", disk.to_ascii_uppercase() as char)).join(rest);
            normalize_components(&plain)
        }
        None => normalize_components(path),
    }
}

fn normalize_components(path: &Path) -> PathBuf {
    path.components()
        .filter(|c| !matches!(c, Component::CurDir))
        .collect()
}

/// Set the hidden attribute. Best effort: hiding is cosmetic, a failure must
/// never abort startup.
pub(crate) fn mark_hidden(path: &Path) {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{SetFileAttributesW, FILE_ATTRIBUTE_HIDDEN};

    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    wide.push(0);
    unsafe {
        SetFileAttributesW(wide.as_ptr(), FILE_ATTRIBUTE_HIDDEN);
    }
}

/// Windows has no executable bit to restore.
pub(crate) fn restore_exec_mode(_target: &Path, _mode: Option<u32>) {}

/// Windows accepts both separators; the workspace-relative form this toolchain
/// stores and echoes uses `/` only. No Windows path is rooted at `/` alone
/// (`C:/…` carries a prefix), so a leading slash can only mean "relative to the
/// workspace root": models write `/src/App.tsx` when they mean `src/App.tsx`.
pub(crate) fn normalize_input_spelling(value: String) -> String {
    let mut value = value.replace('\\', "/");
    while value.starts_with('/') {
        value.remove(0);
    }
    value
}

/// Windows paths compare case- and separator-insensitively.
pub(crate) fn same_path(a: &Path, b: &Path) -> bool {
    let normalize = |path: &Path| {
        let text = path.to_string_lossy().replace('\\', "/");
        text.trim_end_matches('/').to_lowercase()
    };
    normalize(a) == normalize(b)
}

/// Windows venvs keep their executables in `Scripts/`.
pub(crate) fn venv_bin_dir_name() -> &'static str {
    "Scripts"
}

/// Windows executables carry an `.exe` extension.
pub(crate) fn exe_name(name: &str) -> String {
    format!("{name}.exe")
}

/// Separator between `PATH`-like entries.
pub(crate) fn path_list_separator() -> &'static str {
    ";"
}

/// Windows accepts `\` and `/`; the workspace-relative form the toolchain
/// stores and echoes uses `/` only.
pub(crate) fn forward_slashes(text: String) -> String {
    text.replace('\\', "/")
}
