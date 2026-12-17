//! Linux sleep lock: hold every sleep-inhibit mechanism the session offers.
//!
//! Two are worth having and they are not interchangeable:
//!
//! * `org.freedesktop.login1` (systemd-logind) — the portable one. It lives
//!   on the *system* bus and exists on every systemd distribution whatever
//!   the desktop, which is exactly where the desktop-specific service is
//!   missing: Fedora MATE, for one, exports `org.mate.ScreenSaver` and
//!   nothing under `org.freedesktop.*`.
//! * the desktop screensaver — what keeps the display awake on GNOME, KDE,
//!   Xfce and MATE, so it is held *in addition* when it answers.
//!
//! Each inhibition dies with its own handle (logind: the file descriptor it
//! returns, closed by dropping it; screensaver: the cookie, released with
//! `UnInhibit`; session bus: closing it drops whatever it owned), so an app
//! crash cannot leak an awake machine. When no service answers at all,
//! nothing is held and the log says so once — an unusual session is not an
//! error worth stopping a long task over.

use std::sync::{mpsc, OnceLock};
use zbus::fdo::Result as FdoResult;
use zbus::zvariant::OwnedFd;

/// Desktop screensaver inhibit — returns a cookie that must pair with
/// the matching `UnInhibit` call.
#[zbus::proxy(
    default_service = "org.freedesktop.ScreenSaver",
    default_path = "/org/freedesktop/ScreenSaver",
    interface = "org.freedesktop.ScreenSaver"
)]
trait ScreenSaver {
    fn inhibit(&self, application_name: &str, reason_for_inhibit: &str) -> FdoResult<u32>;
    // The freedesktop spec spells it `UnInhibit` — the odd capital I
    // comes from the method's lifetime as `UnInhibit`, so the snake
    // name must be `un_inhibit` to land on it.
    fn un_inhibit(&self, cookie: u32) -> FdoResult<()>;
}

/// MATE exports the same idea under its own name and interface.
#[zbus::proxy(
    default_service = "org.mate.ScreenSaver",
    default_path = "/org/mate/ScreenSaver",
    interface = "org.mate.ScreenSaver"
)]
trait MateScreenSaver {
    fn inhibit(&self, application_name: &str, reason: &str) -> FdoResult<u32>;
    fn un_inhibit(&self, cookie: u32) -> FdoResult<()>;
}

/// systemd-logind. `Inhibit` answers with a file descriptor and the
/// inhibition lives exactly as long as that descriptor stays open.
#[zbus::proxy(
    default_service = "org.freedesktop.login1",
    default_path = "/org/freedesktop/login1",
    interface = "org.freedesktop.login1.Manager"
)]
trait Login1Manager {
    fn inhibit(&self, what: &str, who: &str, why: &str, mode: &str) -> FdoResult<OwnedFd>;
}

const APP_NAME: &str = "rabbit-chat-studio";
const REASON: &str = "long task in progress";
/// `idle` is the inhibit logind grants without a polkit prompt, and the
/// one power managers consult before suspending on their own.
const LOGIND_WHAT: &str = "idle";

/// Which screensaver answered, so the release knows who to call.
#[derive(Clone, Copy)]
enum Saver {
    Freedesktop,
    Mate,
}

/// One mechanism actually held, together with everything releasing it
/// needs. Dropping the value is safe: logind's descriptor closes, and a
/// dropped session bus drops its own inhibition.
enum Hold {
    Logind {
        /// Kept alive so the descriptor below stays valid.
        _bus: zbus::blocking::Connection,
        _fd: OwnedFd,
    },
    ScreenSaver {
        bus: zbus::blocking::Connection,
        saver: Saver,
        cookie: u32,
    },
}

/// One D-Bus worker owns the inhibit for the app's lifetime, so the
/// cookie/connection pairing never races.
static REQUESTS: OnceLock<mpsc::Sender<bool>> = OnceLock::new();

pub(crate) fn apply(on: bool) -> Result<(), String> {
    let requests = REQUESTS.get_or_init(spawn_worker);
    requests
        .send(on)
        .map_err(|_| "sleep-lock D-Bus worker exited".to_string())
}

fn spawn_worker() -> mpsc::Sender<bool> {
    let (sender, receiver) = mpsc::channel::<bool>();
    // If the spawn fails, the closure — and with it the receiver — is
    // dropped too, so `send` fails fast from then on.
    let _ = std::thread::Builder::new()
        .name(crate::events::SLEEP_LOCK.to_string())
        .spawn(move || {
            let mut holds: Vec<Hold> = Vec::new();
            // One line per cause: a session without any inhibit service
            // re-arms on every turn and must not repeat itself.
            let mut reported: Option<String> = None;
            while let Ok(on) = receiver.recv() {
                if on {
                    if holds.is_empty() {
                        match establish_inhibit() {
                            Ok(held) => {
                                holds = held;
                                reported = None;
                            }
                            Err(err) => {
                                if reported.as_deref() != Some(err.as_str()) {
                                    eprintln!("sleep-lock: {err}");
                                    reported = Some(err);
                                }
                            }
                        }
                    }
                } else {
                    lift_holds(std::mem::take(&mut holds));
                }
            }
        });
    sender
}

/// Acquire every mechanism that answers rather than stopping at the
/// first: logind asks the power manager to stay up, the screensaver
/// keeps the display on, and a desktop honouring only one of them is
/// still covered.
fn establish_inhibit() -> Result<Vec<Hold>, String> {
    let mut holds = Vec::new();
    let mut notes: Vec<String> = Vec::new();

    match logind_inhibit() {
        Ok(hold) => holds.push(hold),
        Err(note) => notes.push(note),
    }
    match screensaver_inhibit() {
        Ok(hold) => holds.push(hold),
        Err(note) => notes.push(note),
    }

    if holds.is_empty() {
        return Err(format!(
            "no sleep-inhibit service answered ({})",
            notes.join("; ")
        ));
    }
    Ok(holds)
}

fn logind_inhibit() -> Result<Hold, String> {
    let bus =
        zbus::blocking::Connection::system().map_err(|err| format!("system D-Bus failed: {err}"))?;
    let manager = Login1ManagerProxyBlocking::new(&bus)
        .map_err(|err| format!("logind proxy failed: {err}"))?;
    let fd = manager
        .inhibit(LOGIND_WHAT, APP_NAME, REASON, "block")
        .map_err(|err| format!("logind Inhibit failed: {err}"))?;
    Ok(Hold::Logind { _bus: bus, _fd: fd })
}

fn screensaver_inhibit() -> Result<Hold, String> {
    let bus = zbus::blocking::Connection::session()
        .map_err(|err| format!("session D-Bus failed: {err}"))?;
    let mut notes: Vec<String> = Vec::new();

    match ScreenSaverProxyBlocking::new(&bus) {
        Ok(proxy) => match proxy.inhibit(APP_NAME, REASON) {
            Ok(cookie) => {
                return Ok(Hold::ScreenSaver {
                    bus,
                    saver: Saver::Freedesktop,
                    cookie,
                })
            }
            Err(err) => notes.push(err.to_string()),
        },
        Err(err) => notes.push(err.to_string()),
    }

    match MateScreenSaverProxyBlocking::new(&bus) {
        Ok(proxy) => match proxy.inhibit(APP_NAME, REASON) {
            Ok(cookie) => {
                return Ok(Hold::ScreenSaver {
                    bus,
                    saver: Saver::Mate,
                    cookie,
                })
            }
            Err(err) => notes.push(err.to_string()),
        },
        Err(err) => notes.push(err.to_string()),
    }

    Err(format!("screensaver unavailable ({})", notes.join("; ")))
}

fn lift_holds(holds: Vec<Hold>) {
    for hold in holds {
        if let Err(err) = release(hold) {
            eprintln!("sleep-lock: {err}");
        }
    }
}

fn release(hold: Hold) -> Result<(), String> {
    match hold {
        // Dropping the value closes the descriptor, which is the whole
        // release as far as logind is concerned.
        Hold::Logind { .. } => Ok(()),
        Hold::ScreenSaver { bus, saver, cookie } => match saver {
            Saver::Freedesktop => ScreenSaverProxyBlocking::new(&bus)
                .map_err(|err| format!("ScreenSaver proxy failed: {err}"))?
                .un_inhibit(cookie)
                .map_err(|err| format!("ScreenSaver UnInhibit failed: {err}")),
            Saver::Mate => MateScreenSaverProxyBlocking::new(&bus)
                .map_err(|err| format!("MATE ScreenSaver proxy failed: {err}"))?
                .un_inhibit(cookie)
                .map_err(|err| format!("MATE ScreenSaver UnInhibit failed: {err}")),
        },
    }
}
