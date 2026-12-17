//! Linux file-system conventions: POSIX paths, `bin/` venv layout, the
//! executable bit.

use std::path::{Component, Path, PathBuf};

/// POSIX paths: components instead of the raw spelling, so `a/b`, `a//b` and
/// `./a/b` share one entry.
pub(crate) fn lock_key(path: &Path) -> PathBuf {
    path.components()
        .filter(|c| !matches!(c, Component::CurDir))
        .collect()
}

/// A dot-prefixed name is already hidden on Unix-like systems.
pub(crate) fn mark_hidden(_path: &Path) {}

/// A shell or `exec` entry keeps the bit it was packed with.
pub(crate) fn restore_exec_mode(target: &Path, mode: Option<u32>) {
    use std::os::unix::fs::PermissionsExt;
    if let Some(mode) = mode {
        if mode & 0o111 != 0 {
            let _ = std::fs::set_permissions(
                target,
                std::fs::Permissions::from_mode(mode & 0o777),
            );
        }
    }
}

/// POSIX paths take the model's spelling as written.
pub(crate) fn normalize_input_spelling(value: String) -> String {
    value
}

/// Whether two paths name the same place (trailing `/` and `\` folded).
pub(crate) fn same_path(a: &Path, b: &Path) -> bool {
    let normalize = |path: &Path| {
        let text = path.to_string_lossy().replace('\\', "/");
        text.trim_end_matches('/').to_string()
    };
    normalize(a) == normalize(b)
}

/// Linux venvs keep their executables in `bin/`.
pub(crate) fn venv_bin_dir_name() -> &'static str {
    "bin"
}

/// No executable extension on Linux.
pub(crate) fn exe_name(name: &str) -> String {
    name.to_string()
}

/// Separator between `PATH`-like entries.
pub(crate) fn path_list_separator() -> &'static str {
    ":"
}

/// Unix names already use `/`; identity.
pub(crate) fn forward_slashes(text: String) -> String {
    text
}
