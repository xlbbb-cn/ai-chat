//! Multiple simultaneously running instances ("shadow" windows).
//!
//! `single_instance` decides whether a second launch focuses the running
//! window (the plugin does that) or starts a second real process. In the second
//! case two processes would otherwise share one `config.json`, and whichever
//! saved last would move the other window's workspace. The two roles below fix
//! that without touching the single-instance path:
//!
//! * the **primary** is the first process: it owns `shadow/primary.lock`,
//!   keeps using `<app_data>/config.json` and behaves exactly like a single
//!   instance;
//! * every later process is a **shadow**: it copies the current config into
//!   `<app_data>/shadow/config-<timestamp>-<id>/config.json`, points its own
//!   workspace at the copy's `workspace/`, and deletes that directory when it
//!   exits. Its settings never reach the main config, so no window can move
//!   another window's workspace.
//!
//! The only write a shadow makes to the main config is merging its
//! `workspace_history` back on exit — so the "recent workspaces" dropdown stays
//! useful in every window. That merge is serialised by
//! `shadow/main-config.lock` and leaves every other field untouched.
//!
//! Liveness is judged by an open handle, not by a pid: the primary holds an
//! exclusive `flock` on `shadow/primary.guard` for its whole lifetime, and the
//! kernel drops that lock however the process dies — a clean quit, a crash, a
//! `taskkill /F`. `primary.lock` still records the owner's pid, but only as a
//! record. A pid can be recycled by an unrelated program after a reboot, and a
//! role decided by "the pid in the file is alive" then invents a live sibling
//! that does not exist: every launch comes up as a shadow, on a throwaway
//! workspace whose database is deleted on exit, with the user's history nowhere
//! in sight.

use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use crate::util::now_ms;
use crate::AppConfig;

/// Directory below the app data root holding the primary lock and every shadow
/// copy.
pub const SHADOW_DIR: &str = "shadow";
/// Lock file marking the process that owns the main config.
const PRIMARY_LOCK_FILE: &str = "primary.lock";
/// The file whose exclusive `flock` decides the primary role.
///
/// Never unlinked, and that is the point: a lock taken on a file that another
/// process is about to delete is a lock two processes can hold at once, each on
/// its own inode — the double-primary this module exists to prevent.
const PRIMARY_GUARD_FILE: &str = "primary.guard";
/// Short-lived lock serialising writes to the main config.
const MAIN_CONFIG_LOCK_FILE: &str = "main-config.lock";
/// Prefix of one shadow's directory (`config-<timestamp>-<random>`).
const SHADOW_PREFIX: &str = "config-";
/// Bookkeeping file inside a shadow directory.
const OWNER_FILE: &str = ".owner";
/// A shadow directory without `.owner` is treated as leftover only after this
/// grace period, so a sibling that is creating its copy right now survives.
const ORPHAN_GRACE: Duration = Duration::from_secs(60);
/// Claim attempts (and their delay): a lock file that exists but cannot be read
/// yet means another process is between `create_new` and writing its pid.
const CLAIM_ATTEMPTS: u32 = 3;
const CLAIM_RETRY_DELAY: Duration = Duration::from_millis(30);
/// Main-config write lock: wait a little longer, the holder only ever writes.
const WRITE_LOCK_ATTEMPTS: u32 = 20;
const WRITE_LOCK_RETRY_DELAY: Duration = Duration::from_millis(50);

/// Which role this process plays among the running windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// Owns the shared `config.json` (there is at most one).
    Primary,
    /// Runs on a private copy of the config for its whole lifetime.
    Shadow,
}

impl Role {
    /// Lowercase name used in the `app.log` process tag (`[primary-<pid>]`).
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Primary => "primary",
            Role::Shadow => "shadow",
        }
    }
}

/// What the UI needs to know about the running process (`get_instance_info`).
#[derive(Debug, Clone, Serialize)]
pub struct InstanceInfo {
    /// `primary` or `shadow`.
    pub role: Role,
    /// Shadow id (`20260101T101530-a1b2c3d4`), empty for the primary.
    pub shadow_id: String,
    /// Config file this process actually reads and writes.
    pub config_path: String,
    /// Shared config file, the same no matter how many windows are open.
    pub main_config_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Owner {
    pid: u32,
    started_at_ms: i64,
}

/// One process's claim on the persisted configuration.
pub struct Instance {
    data_dir: PathBuf,
    role: Role,
    /// Created by [`Instance::prepare`]; `None` for the primary.
    shadow_dir: Option<PathBuf>,
    /// Set by [`Instance::shutdown`], so the two exit hooks clean up once.
    finished: AtomicBool,
    /// The primary role's kernel lock, held until this process ends. `None` for
    /// a shadow, and for the pid-protocol fallback on a platform or file system
    /// without `flock`. Never read: dropping it is the whole point.
    _guard: Option<PrimaryGuard>,
}

/// The exclusive claim on the primary role, for as long as the handle lives.
///
/// Dropping it is this process exiting, which is exactly the semantics the role
/// needs; no cleanup hook has to run for the claim to end (`taskkill /F` runs
/// none). See the module docs for why the pid in `primary.lock` cannot do this.
#[derive(Debug)]
struct PrimaryGuard {
    /// Held open for the process lifetime; the kernel releases the lock when the
    /// last descriptor of this open file description closes.
    _file: fs::File,
}

impl PrimaryGuard {
    /// `Ok(Some(_))` — the role is ours. `Ok(None)` — a live process holds it.
    /// `Err` — this file system cannot lock (the caller falls back to the pid
    /// protocol rather than mistaking "cannot tell" for "free").
    fn acquire(root: &Path) -> io::Result<Option<Self>> {
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join(PRIMARY_GUARD_FILE))?;
        match try_lock_exclusive(&file) {
            Ok(true) => Ok(Some(Self { _file: file })),
            Ok(false) => Ok(None),
            Err(err) => Err(err),
        }
    }
}

/// `flock(LOCK_EX | LOCK_NB)`: `Ok(true)` taken, `Ok(false)` held elsewhere.
#[cfg(unix)]
fn try_lock_exclusive(file: &fs::File) -> io::Result<bool> {
    use std::os::unix::io::AsRawFd;
    let acquired = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if acquired == 0 {
        return Ok(true);
    }
    let err = io::Error::last_os_error();
    // EWOULDBLOCK and EAGAIN are the same number on Linux and on macOS.
    if err.raw_os_error() == Some(libc::EWOULDBLOCK) {
        return Ok(false);
    }
    Err(err)
}

/// `LockFileEx(LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY)` on the
/// first byte: `Ok(true)` taken, `Ok(false)` held elsewhere.
///
/// The Windows counterpart of `flock(LOCK_EX | LOCK_NB)`. A byte-range lock
/// belongs to the open handle, conflicts are reported between handles (also
/// within one process), and the kernel drops it when the handle closes or the
/// process dies — the same "dropping the guard is this process exiting"
/// semantics, so `taskkill /F` still needs no cleanup hook. `std` opens files
/// with `FILE_SHARE_DELETE`, so `shutdown` can still unlink the record while
/// the guard is held.
#[cfg(windows)]
fn try_lock_exclusive(file: &fs::File) -> io::Result<bool> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        LockFileEx, LOCKFILE_EXCLUSIVE_LOCK, LOCKFILE_FAIL_IMMEDIATELY,
    };
    use windows_sys::Win32::System::IO::OVERLAPPED;

    // All-zero is the documented "one byte at offset 0, no event" request.
    let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
    let acquired = unsafe {
        LockFileEx(
            file.as_raw_handle() as _,
            LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
            0,
            1,
            0,
            &mut overlapped,
        )
    };
    if acquired != 0 {
        return Ok(true);
    }
    let err = io::Error::last_os_error();
    // ERROR_LOCK_VIOLATION: another handle holds the byte range. Every other
    // failure (a file system that cannot lock) stays an error, because the
    // caller must not read "cannot tell" as "the role is free".
    const ERROR_LOCK_VIOLATION: i32 = 33;
    if err.raw_os_error() == Some(ERROR_LOCK_VIOLATION) {
        return Ok(false);
    }
    Err(err)
}

/// Outside unix and Windows there is no handle this build can take, so the pid
/// protocol in [`claim_file`] stays the decision there.
#[cfg(not(any(unix, windows)))]
fn try_lock_exclusive(_file: &fs::File) -> io::Result<bool> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "no file lock on this platform",
    ))
}

impl Instance {
    /// Take the primary role when it is free, otherwise mark this process as a
    /// shadow. The shadow's copy is created later, in [`Instance::prepare`]:
    /// a process that is aborted by the single-instance plugin must not leave a
    /// directory behind.
    pub fn claim(data_dir: PathBuf) -> Self {
        Self::claim_with(data_dir.clone(), &pid_is_alive)
    }

    /// [`Instance::claim`] with the liveness probe injected, so tests can
    /// simulate a live sibling instead of spawning one.
    fn claim_with(data_dir: PathBuf, is_alive: &dyn Fn(u32) -> bool) -> Self {
        let root = shadow_root(&data_dir);
        let _ = fs::create_dir_all(&root);
        let lock = root.join(PRIMARY_LOCK_FILE);
        // The guard decides, the lock file records. Rewriting the record only
        // once the role is ours keeps a shadow from ever touching it.
        let (primary, guard) = match PrimaryGuard::acquire(&root) {
            Ok(Some(guard)) => {
                // Names this process, whatever a killed run left behind. The
                // liveness probe always answers "dead" here: the guard already
                // proved there is no live sibling, and the file is ours to
                // rewrite.
                let _ = claim_file(&lock, CLAIM_ATTEMPTS, CLAIM_RETRY_DELAY, &|_| false);
                (true, Some(guard))
            }
            // A live sibling holds the role, whatever the pid file says.
            Ok(None) => (false, None),
            // No `flock` here (an exotic file system, a directory that refuses
            // the open): fall back to the pid protocol exactly as before. Cannot
            // tell means "assume a sibling": two primaries writing one config is
            // the failure this module exists to prevent.
            Err(_) => (
                claim_file(&lock, CLAIM_ATTEMPTS, CLAIM_RETRY_DELAY, is_alive).unwrap_or(false),
                None,
            ),
        };
        Self {
            data_dir,
            role: if primary { Role::Primary } else { Role::Shadow },
            shadow_dir: None,
            finished: AtomicBool::new(false),
            _guard: guard,
        }
    }

    pub fn role(&self) -> Role {
        self.role
    }

    /// App-data directory this claim belongs to.
    ///
    /// `setup` compares it with Tauri's `app_data_dir()`: the pre-Tauri claim
    /// uses the same resolution, but a divergence must re-claim instead of
    /// running on a config the app never reads.
    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn is_primary(&self) -> bool {
        self.role == Role::Primary
    }

    /// The shared config file every window would use.
    pub fn main_config_path(&self) -> PathBuf {
        self.data_dir.join("config.json")
    }

    /// The config this process actually reads and writes.
    pub fn config_path(&self) -> PathBuf {
        match &self.shadow_dir {
            Some(dir) => dir.join("config.json"),
            None => self.main_config_path(),
        }
    }

    /// Shadow id (`20260101T101530-a1b2c3d4`); `None` for the primary.
    pub fn shadow_id(&self) -> Option<String> {
        let name = self.shadow_dir.as_ref()?.file_name()?.to_string_lossy().to_string();
        Some(name.strip_prefix(SHADOW_PREFIX).unwrap_or(&name).to_string())
    }

    /// Materialise this process's config file and return its path.
    ///
    /// The primary keeps using the shared file and nothing is created. A shadow
    /// gets `shadow/config-<ts>-<id>/config.json`: a snapshot of the shared
    /// config whose `workspace_dir` points at that directory's own
    /// `workspace/`, so two windows never open the same database by accident.
    pub fn prepare(&mut self) -> Result<PathBuf, String> {
        let main = self.main_config_path();
        if self.role == Role::Primary {
            return Ok(main);
        }
        if let Some(dir) = &self.shadow_dir {
            return Ok(dir.join("config.json"));
        }

        let dir = shadow_root(&self.data_dir).join(new_shadow_name());
        fs::create_dir_all(&dir).map_err(|e| format!("failed to create '{}': {e}", dir.display()))?;
        // The owner file comes first: the startup GC only removes a directory
        // it can attribute to a dead process (or one old enough that the
        // creation was interrupted).
        write_owner(&dir, std::process::id())?;

        let workspace = dir.join("workspace");
        fs::create_dir_all(&workspace)
            .map_err(|e| format!("failed to create '{}': {e}", workspace.display()))?;

        // Snapshot the shared config. A missing or corrupt file falls back to
        // the defaults, exactly like the primary's own startup does.
        let mut config: AppConfig = fs::read_to_string(&main)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        // The fork that keeps two windows off one SQLite file. The history is
        // copied as-is, so the Settings dropdown can still jump to a workspace
        // another window used.
        config.workspace_dir = Some(workspace.to_string_lossy().into_owned());
        let json = serde_json::to_string_pretty(&config)
            .map_err(|e| format!("failed to serialize the shadow config: {e}"))?;
        let config_path = dir.join("config.json");
        fs::write(&config_path, json)
            .map_err(|e| format!("failed to write '{}': {e}", config_path.display()))?;

        self.shadow_dir = Some(dir);
        Ok(config_path)
    }

    /// Persist `json` to `path`, serialising writers of the shared main config.
    ///
    /// Only writes to the main config need the lock (a shadow's copy has a
    /// single writer); the lock is best effort, a save is never dropped because
    /// a sibling held it for a moment.
    pub fn write_config(&self, path: &Path, json: &str) -> io::Result<()> {
        if path == self.main_config_path() {
            if let Some(_guard) = MainConfigLock::acquire(&self.data_dir) {
                return fs::write(path, json);
            }
        }
        fs::write(path, json)
    }

    /// Window title for `workspace`, tagged on a shadow window so two of them
    /// are distinguishable in the task bar.
    pub fn window_title(&self, workspace: &Path) -> String {
        match self.shadow_id() {
            Some(id) => {
                let label = id.rsplit('-').next().unwrap_or(id.as_str());
                format!("Rabbit Chat Studio — {} [shadow {label}]", workspace.display())
            }
            None => format!("Rabbit Chat Studio — {}", workspace.display()),
        }
    }

    /// Workspace a window opens when `workspace_dir` is cleared.
    ///
    /// The primary falls back to the app-data `workspace/`; a shadow must stay
    /// in its own fork — otherwise "reset to default" would silently put two
    /// windows on one SQLite database, which is exactly what the fork prevents.
    pub fn default_workspace(&self, app_data_workspace: PathBuf) -> PathBuf {
        match &self.shadow_dir {
            Some(dir) => dir.join("workspace"),
            None => app_data_workspace,
        }
    }

    /// What the Settings panel shows about this window.
    pub fn info(&self) -> InstanceInfo {
        InstanceInfo {
            role: self.role,
            shadow_id: self.shadow_id().unwrap_or_default(),
            config_path: self.config_path().to_string_lossy().into_owned(),
            main_config_path: self.main_config_path().to_string_lossy().into_owned(),
        }
    }

    /// Whether `path` lies inside the app's shadow root. Those workspaces belong
    /// to one temporary window and must never enter the shared history.
    fn is_shadow_path(&self, path: &str) -> bool {
        let normalize = |value: &str| value.replace('\\', "/").to_lowercase();
        let root = normalize(&shadow_root(&self.data_dir).to_string_lossy());
        let path = normalize(path.trim());
        !root.is_empty() && (path == root || path.starts_with(&format!("{root}/")))
    }

    /// Undo what this process owns. Idempotent — both exit hooks call it.
    ///
    /// A shadow merges its `workspace_history` into the main config (only that
    /// field, only while holding `main-config.lock`), then deletes its
    /// directory. The primary removes its lock file. Returns a warning for the
    /// app log when a step failed — nothing here is fatal.
    pub fn shutdown(&self) -> Option<String> {
        if self.finished.swap(true, Ordering::SeqCst) {
            return None;
        }
        match (&self.shadow_dir, self.role) {
            (Some(dir), _) => {
                let mut warning = self.merge_history_into_main(dir);
                if let Err(err) = fs::remove_dir_all(dir) {
                    let message = format!("failed to remove '{}': {err}", dir.display());
                    warning = Some(match warning {
                        Some(previous) => format!("{previous}; {message}"),
                        None => message,
                    });
                }
                warning
            }
            (None, Role::Primary) => {
                // Only the record goes: the role itself is the `flock` this
                // process holds, and the kernel releases that when it exits. The
                // guard file is left in place — see [`PRIMARY_GUARD_FILE`].
                let lock = shadow_root(&self.data_dir).join(PRIMARY_LOCK_FILE);
                if let Err(err) = fs::remove_file(&lock) {
                    if err.kind() != io::ErrorKind::NotFound {
                        return Some(format!("failed to remove '{}': {err}", lock.display()));
                    }
                }
                None
            }
            (None, Role::Shadow) => None,
        }
    }

    /// Merge this shadow's `workspace_history` into the shared config.
    ///
    /// Read-modify-write under the write lock: only the history changes, so a
    /// setting the primary saved meanwhile survives. Every failure is a lost
    /// convenience entry, never a crash on exit.
    fn merge_history_into_main(&self, shadow_dir: &Path) -> Option<String> {
        let Ok(raw) = fs::read_to_string(shadow_dir.join("config.json")) else {
            return None; // already gone: nothing to merge
        };
        let Ok(shadow) = serde_json::from_str::<AppConfig>(&raw) else {
            return Some("shadow config is unreadable, workspace history not merged".to_string());
        };
        if shadow.workspace_history.is_empty() {
            return None;
        }

        let main = self.main_config_path();
        let Some(_guard) = MainConfigLock::acquire(&self.data_dir) else {
            return Some("shared config is busy, workspace history not merged".to_string());
        };
        let mut config: AppConfig = match fs::read_to_string(&main) {
            Ok(raw) => match serde_json::from_str(&raw) {
                Ok(config) => config,
                Err(err) => return Some(format!("shared config is unreadable ({err})")),
            },
            Err(err) if err.kind() == io::ErrorKind::NotFound => AppConfig::default(),
            Err(err) => return Some(format!("shared config cannot be read ({err})")),
        };

        // Oldest first: `remember_workspace` inserts at the head, so the
        // shadow's newest workspace ends up first.
        let mut changed = false;
        for entry in shadow.workspace_history.iter().rev() {
            // The fork directory is temporary — sharing it would fill every
            // window's dropdown with paths that stop existing on exit.
            if self.is_shadow_path(entry) {
                continue;
            }
            changed |= config.remember_workspace(entry);
        }
        if !changed {
            return None;
        }
        match serde_json::to_string_pretty(&config) {
            Ok(json) => {
                if let Err(err) = fs::write(&main, json) {
                    return Some(format!("failed to merge the workspace history: {err}"));
                }
                None
            }
            Err(err) => Some(format!("failed to serialize the shared config: {err}")),
        }
    }
}

/// `<app_data>/shadow`.
pub fn shadow_root(data_dir: &Path) -> PathBuf {
    data_dir.join(SHADOW_DIR)
}

/// Remove shadow directories whose process is gone.
///
/// A shadow deletes its own directory on exit, but a killed process never runs
/// that hook, so startup sweeps the leftovers. A directory is only removed when
/// its owner is a dead pid (or when it carries no owner yet and is older than
/// [`ORPHAN_GRACE`]), so a live sibling window is never touched. Returns how
/// many directories were dropped.
pub fn collect_garbage(data_dir: &Path) -> usize {
    let Ok(entries) = fs::read_dir(shadow_root(data_dir)) else {
        return 0;
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        let is_dir = entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false);
        let name = entry.file_name().to_string_lossy().to_string();
        if !is_dir || !name.starts_with(SHADOW_PREFIX) {
            continue;
        }
        let path = entry.path();
        match read_owner(&path.join(OWNER_FILE)) {
            Some(owner) if pid_is_alive(owner.pid) => continue,
            Some(_) => {}
            None if !is_stale(&path) => continue,
            None => {}
        }
        if fs::remove_dir_all(&path).is_ok() {
            removed += 1;
        }
    }
    removed
}

/// One shadow's directory name: `config-<timestamp>-<random>`.
fn new_shadow_name() -> String {
    let stamp = chrono::Local::now().format("%Y%m%dT%H%M%S");
    let id = uuid::Uuid::new_v4().simple().to_string();
    format!("{SHADOW_PREFIX}{stamp}-{}", &id[..8])
}

fn write_owner(dir: &Path, pid: u32) -> Result<(), String> {
    let owner = Owner {
        pid,
        started_at_ms: now_ms(),
    };
    let json = serde_json::to_string(&owner).map_err(|e| e.to_string())?;
    fs::write(dir.join(OWNER_FILE), json)
        .map_err(|e| format!("failed to write '{OWNER_FILE}': {e}"))
}

/// Read the owner a lock file records, in either format that exists on disk.
///
/// The JSON `Owner` this build writes, or the bare pid an older install left
/// behind (`8254\n`). A file that names no owner at all is `None`: the caller
/// decides whether that means "a sibling is between `create_new` and its pid
/// write" or "nothing can ever read this".
fn read_owner(path: &Path) -> Option<Owner> {
    let raw = fs::read_to_string(path).ok()?;
    let raw = raw.trim();
    if let Ok(owner) = serde_json::from_str::<Owner>(raw) {
        return Some(owner);
    }
    // Legacy format, pid only. Its start time was never recorded, so a pid
    // this process number was recycled to cannot be told apart from the
    // original owner — `0` marks that, and liveness falls back to the number.
    raw.parse::<u32>().ok().map(|pid| Owner {
        pid,
        started_at_ms: 0,
    })
}

/// Whether a directory was last touched long enough ago to be an interrupted
/// creation rather than a sibling that is writing its owner file right now.
fn is_stale(path: &Path) -> bool {
    let Ok(modified) = fs::metadata(path).and_then(|meta| meta.modified()) else {
        return false;
    };
    SystemTime::now()
        .duration_since(modified)
        .map(|age| age > ORPHAN_GRACE)
        .unwrap_or(false)
}

/// Write this process into `path`, creating it exclusively.
///
/// `Ok(None)` — the file already exists, so somebody else claimed it (or left
/// it behind). `Err` — the file system refused the attempt.
fn create_lock_file(path: &Path) -> io::Result<Option<fs::File>> {
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
    {
        Ok(mut file) => {
            let owner = Owner {
                pid: std::process::id(),
                started_at_ms: now_ms(),
            };
            if let Ok(json) = serde_json::to_string(&owner) {
                let _ = file.write_all(json.as_bytes());
                let _ = file.flush();
            }
            Ok(Some(file))
        }
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => Ok(None),
        Err(err) => Err(err),
    }
}

/// Create `path` exclusively, reclaiming it when its recorded owner is dead.
///
/// `Ok(true)` — this process created (or reclaimed) the file. `Ok(false)` — a
/// live process holds it. `Err` — the file system refused the attempt.
fn claim_file(
    path: &Path,
    attempts: u32,
    delay: Duration,
    is_alive: &dyn Fn(u32) -> bool,
) -> io::Result<bool> {
    let attempts = attempts.max(1);
    for attempt in 1..=attempts {
        if create_lock_file(path)?.is_some() {
            return Ok(true);
        }
        match read_owner(path) {
            Some(owner) if is_alive(owner.pid) && owner.pid != std::process::id() => {
                if attempt == attempts {
                    return Ok(false);
                }
            }
            // A dead owner — or our own pid recycled from a crashed run,
            // which cannot name a *different* live process.
            Some(_) => {
                let _ = fs::remove_file(path);
            }
            // Nothing readable yet. A sibling sits between `create_new` and
            // its pid write for microseconds, so give it the retry window.
            None if attempt < attempts => {}
            None => {
                // Still nothing after the whole window: no live writer is that
                // slow, so this is a leftover this build cannot read — an older
                // install's pid-only file, or a truncated write. A lock nobody
                // can attribute must not hold the primary role forever: every
                // later launch would come up as a shadow on a throwaway config,
                // and nothing but a manual delete would ever clear it. Drop it
                // and take the role.
                let _ = fs::remove_file(path);
            }
        }
        std::thread::sleep(delay);
    }
    // The last round only removed an unattributable file; claim it now. If a
    // sibling got there first, this is a shadow after all.
    Ok(create_lock_file(path)?.is_some())
}

/// Short-lived exclusive lock around writes to the shared config.
struct MainConfigLock {
    path: PathBuf,
}

impl MainConfigLock {
    fn acquire(data_dir: &Path) -> Option<Self> {
        let path = shadow_root(data_dir).join(MAIN_CONFIG_LOCK_FILE);
        let _ = fs::create_dir_all(shadow_root(data_dir));
        match claim_file(
            &path,
            WRITE_LOCK_ATTEMPTS,
            WRITE_LOCK_RETRY_DELAY,
            &pid_is_alive,
        ) {
            Ok(true) => Some(Self { path }),
            _ => None,
        }
    }
}

impl Drop for MainConfigLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

/// Whether a process with `pid` is still running.
///
/// Values that cannot name a live process report `false`; on a platform without
/// a probe the answer is `true` (assume alive), because a wrongly reclaimed lock
/// would give the main config two owners.
pub(crate) fn pid_is_alive(pid: u32) -> bool {
    if pid == 0 || pid > i32::MAX as u32 {
        return false;
    }

    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::{CloseHandle, WAIT_TIMEOUT};
        use windows_sys::Win32::System::Threading::{
            OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
        };
        // `PROCESS_SYNCHRONIZE` is the cheapest access right that lets us wait
        // on the process, and it is enough to tell "running" from "exited".
        let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
        if handle.is_null() {
            return false;
        }
        let wait = unsafe { WaitForSingleObject(handle, 0) };
        unsafe { CloseHandle(handle) };
        return wait == WAIT_TIMEOUT;
    }

    #[cfg(unix)]
    {
        // `kill(pid, 0)` probes for existence; EPERM still means "alive, owned
        // by somebody else".
        match unsafe { libc::kill(pid as libc::pid_t, 0) } {
            0 => true,
            _ => io::Error::last_os_error().raw_os_error() == Some(libc::EPERM),
        }
    }

    #[cfg(not(any(windows, unix)))]
    {
        let _ = pid;
        true
    }
}

#[cfg(test)]
mod tests;
