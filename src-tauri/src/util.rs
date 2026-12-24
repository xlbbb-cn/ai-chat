//! Small helpers shared by more than one module.
//!
//! Each of these used to exist as a private copy in two or more modules, and
//! the copies had drifted apart — three truncation policies under one name,
//! five copies of the same clock read, three slugifiers with different caps.
//! The shared version puts the policy in the name so a caller picks one on
//! purpose instead of inheriting whichever copy its module happened to hold.

#[cfg(test)]
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

/// Milliseconds since the Unix epoch (0 if the clock predates it).
pub(crate) fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0)
}

/// Every regular file under `root`, depth-first, sorted by path.
///
/// `max_depth` is the number of directory levels to descend below `root`
/// (0 = only `root`'s direct children). `skip` sees each entry's file name
/// before it is visited, so a caller keeps its own policy — hidden files,
/// backups, vendor directories — without another copy of the recursion. An
/// unreadable directory contributes nothing instead of failing the walk.
#[cfg(test)]
pub(crate) fn walk_files(
    root: &Path,
    max_depth: usize,
    skip: impl Fn(&str) -> bool,
) -> Vec<PathBuf> {
    fn walk(
        dir: &Path,
        depth: usize,
        max_depth: usize,
        skip: &impl Fn(&str) -> bool,
        out: &mut Vec<PathBuf>,
    ) {
        if depth > max_depth {
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if skip(&name) {
                continue;
            }
            let path = entry.path();
            if path.is_dir() {
                walk(&path, depth + 1, max_depth, skip, out);
            } else if path.is_file() {
                out.push(path);
            }
        }
    }
    let mut out = Vec::new();
    walk(root, 0, max_depth, &skip, &mut out);
    out.sort();
    out
}

/// Milliseconds since the Unix epoch as `u64` (log timestamps, ring buffers).
pub(crate) fn now_ms_u64() -> u64 {
    now_ms().max(0) as u64
}

/// Cut `text` to at most `max` characters, on a char boundary. No marker: the
/// caller decides how to signal the cut (see the two `…` variants below).
pub(crate) fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    text.chars().take(max).collect()
}

/// Cut `text` so the result — including its trailing `…` — is at most `max`
/// characters. Used for titles that must stay inside a fixed budget.
pub(crate) fn truncate_with_ellipsis(text: &str, max: usize) -> String {
    if max == 0 {
        return String::new();
    }
    let total = text.chars().count();
    if total <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Cut `text` to `max` characters and append a separated ` …` when anything was
/// dropped, so the marker sits *on top of* the budget. Used where the preview
/// has no hard ceiling (tool output snippets).
pub(crate) fn truncate_with_trailing_ellipsis(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max).collect();
    out.push_str(" …");
    out
}

/// Lowercase slug: alphanumeric runs joined by single dashes, trimmed at both
/// ends. Unicode letters/digits survive, so a Chinese name keeps a readable
/// file name. `max` caps the length while building (0 = uncapped); the result
/// may be empty — the caller owns the fallback.
pub(crate) fn slugify(text: &str, max: usize) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in text.trim().chars() {
        if ch.is_alphanumeric() {
            for lower in ch.to_lowercase() {
                out.push(lower);
            }
            last_dash = false;
        } else if !out.is_empty() && !last_dash {
            out.push('-');
            last_dash = true;
        }
        if max > 0 && out.chars().count() >= max {
            break;
        }
    }
    out.trim_matches('-').to_string()
}

/// Take a `std::sync::Mutex` lock, recovering from poisoning.
///
/// Poisoning is permanent: once any thread panics while holding a lock, *every*
/// later `.lock().unwrap()` on it panics too, for the life of the process. That
/// is how one `expect` or one failed allocation inside a locked block becomes
/// "this panel crashes the app until restart", with no hint about where the
/// original panic was.
///
/// The data behind the lock is still perfectly readable, so take it and carry
/// on. Five modules (`agents::mbus`, `tools::{todos,memory,search}`, `notify`)
/// had already worked this out and written `unwrap_or_else(|p| p.into_inner())`
/// by hand; this is the same policy in one place so the other two hundred call
/// sites stop inheriting the panic.
///
/// The warning prints once per poisoning, not once per lock: `clear_poison`
/// below makes the next caller take the fast path again, so a recovered mutex
/// does not turn into a stderr flood.
pub(crate) fn lock_recover<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => {
            // The panic itself was already reported by the thread that hit it.
            // This line exists so the *consequence* is not silent.
            eprintln!(
                "warning: recovered a poisoned mutex — a thread panicked while holding it, \
                 the data behind it is being reused"
            );
            mutex.clear_poison();
            poisoned.into_inner()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncation_policies_stay_distinct() {
        let text = "上海市浦东新区";
        assert_eq!(truncate_chars(text, 3), "上海市");
        assert_eq!(truncate_with_ellipsis(text, 3), "上海…");
        assert_eq!(truncate_with_trailing_ellipsis(text, 3), "上海市 …");
        assert_eq!(truncate_with_ellipsis(text, 0), "");
        assert_eq!(truncate_chars(text, 99), text);
    }

    #[test]
    fn walk_files_honours_depth_skip_and_sorts() {
        let dir = std::env::temp_dir().join(format!("rabbit-walk-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("b/nested")).unwrap();
        std::fs::create_dir_all(dir.join("a")).unwrap();
        std::fs::write(dir.join("z.txt"), "").unwrap();
        std::fs::write(dir.join("a/1.txt"), "").unwrap();
        std::fs::write(dir.join("b/.hidden"), "").unwrap();
        std::fs::write(dir.join("b/nested/deep.txt"), "").unwrap();

        let all = walk_files(&dir, 4, |name| name.starts_with('.'));
        let names: Vec<String> = all
            .iter()
            // walk_files hands back platform paths; compare with the separator it used
            .map(|p| {
                let rel = p.strip_prefix(&dir).unwrap().to_string_lossy().to_string();
                rel.replace(std::path::MAIN_SEPARATOR, "/")
            })
            .collect();
        assert_eq!(names, ["a/1.txt", "b/nested/deep.txt", "z.txt"]);

        let shallow = walk_files(&dir, 0, |_| false);
        assert_eq!(shallow.len(), 1);
        assert!(shallow[0].ends_with("z.txt"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn slugify_keeps_unicode_and_caps() {
        assert_eq!(slugify("Weather Tools!", 0), "weather-tools");
        assert_eq!(slugify("天气 工具", 0), "天气-工具");
        assert_eq!(slugify("  --  ", 0), "");
        assert_eq!(slugify("abcdefghij", 4), "abcd");
    }

    #[test]
    fn a_poisoned_lock_is_recovered_and_cleared() {
        use std::sync::Arc;

        let mutex = Arc::new(Mutex::new(7usize));
        let held = Arc::clone(&mutex);
        // A thread that panics while holding the lock is the only way to poison
        // one; silence the hook so the expected panic does not look like a
        // failing test in the output.
        let hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(|_| {}));
        let _ = std::thread::spawn(move || {
            let _guard = held.lock().unwrap();
            panic!("poison it");
        })
        .join();
        std::panic::set_hook(hook);

        assert!(
            mutex.is_poisoned(),
            "the mutex must be poisoned for this test"
        );
        // Readable, writable, and no longer poisoned: the next caller takes the
        // ordinary path instead of recovering again.
        assert_eq!(*lock_recover(&mutex), 7);
        assert!(!mutex.is_poisoned());
        *lock_recover(&mutex) = 9;
        assert_eq!(*lock_recover(&mutex), 9);
    }
}
