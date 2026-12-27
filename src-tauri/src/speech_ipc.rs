//! Shared stdio framing for local Python speech workers (ASR and TTS).
//!
//! Both workers speak the same tiny binary framing on stdin/stdout so Python
//! never has to base64 audio and Rust never has to serialize PCM through JSON:
//!
//! `<u32 LE header_len> <header_len bytes UTF-8 JSON> <bytes payload bytes>`
//!
//! The JSON header always carries `"bytes": <payload length>` (0 for control
//! messages). Any stray text a library prints goes to stderr, which a drainer
//! thread keeps reading (so the pipe can never fill up) and stores a short tail
//! of for error diagnostics.

use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

/// Largest header JSON we accept before treating the stream as corrupt.
const MAX_HEADER_BYTES: u32 = 4 * 1024 * 1024;
/// Largest single binary payload (one TTS chunk WAV is a few MB).
const MAX_PAYLOAD_BYTES: u64 = 512 * 1024 * 1024;

/// Serialize and write one frame to `writer`, flushing before returning.
pub(crate) fn write_frame<W: Write>(
    writer: &mut W,
    header: &Value,
    payload: &[u8],
) -> io::Result<()> {
    let mut obj = match header {
        Value::Object(map) => map.clone(),
        _ => serde_json::Map::new(),
    };
    obj.insert("bytes".to_string(), json!(payload.len()));
    let raw = serde_json::to_vec(&Value::Object(obj))
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    if raw.len() > MAX_HEADER_BYTES as usize {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "frame header too large",
        ));
    }
    writer.write_all(&(raw.len() as u32).to_le_bytes())?;
    writer.write_all(&raw)?;
    if !payload.is_empty() {
        writer.write_all(payload)?;
    }
    writer.flush()
}

fn read_exact_or_eof<R: Read>(reader: &mut R, buf: &mut [u8]) -> io::Result<bool> {
    let mut filled = 0usize;
    while filled < buf.len() {
        match reader.read(&mut buf[filled..]) {
            Ok(0) if filled == 0 => return Ok(false),
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "unexpected end of frame",
                ))
            }
            Ok(n) => filled += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(true)
}

/// Read one frame. `Ok(None)` means clean EOF between frames; a partial frame
/// is an error (the peer died mid-write).
pub(crate) fn read_frame<R: Read>(reader: &mut R) -> io::Result<Option<(Value, Vec<u8>)>> {
    let mut len_buf = [0u8; 4];
    if !read_exact_or_eof(reader, &mut len_buf)? {
        return Ok(None);
    }
    let header_len = u32::from_le_bytes(len_buf);
    if header_len == 0 || header_len > MAX_HEADER_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid frame header length {header_len}"),
        ));
    }
    let mut header_bytes = vec![0u8; header_len as usize];
    if !read_exact_or_eof(reader, &mut header_bytes)? {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "eof inside frame header",
        ));
    }
    let header: Value = serde_json::from_slice(&header_bytes)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let payload_len = header.get("bytes").and_then(Value::as_u64).unwrap_or(0);
    if payload_len > MAX_PAYLOAD_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("payload too large: {payload_len}"),
        ));
    }
    let mut payload = vec![0u8; payload_len as usize];
    if payload_len > 0 && !read_exact_or_eof(reader, &mut payload)? {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "eof inside frame payload",
        ));
    }
    Ok(Some((header, payload)))
}

/// Write `content` to `<dir>/<name>` only when the on-disk bytes differ.
/// Returns the path either way. Used to materialize embedded Python workers.
pub(crate) fn materialize_file(dir: &Path, name: &str, content: &[u8]) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("创建目录 {} 失败: {e}", dir.display()))?;
    let target = dir.join(name);
    let same = std::fs::read(&target)
        .map(|existing| existing == content)
        .unwrap_or(false);
    if !same {
        let tmp = dir.join(format!("{name}.tmp-{}", std::process::id()));
        std::fs::write(&tmp, content)
            .map_err(|e| format!("写入 {} 失败: {e}", tmp.display()))?;
        std::fs::rename(&tmp, &target).or_else(|_| {
            // Windows rename fails if target is held briefly; overwrite directly.
            std::fs::write(&target, content)
                .map_err(|e| format!("写入 {} 失败: {e}", target.display()))
        })?;
        let _ = std::fs::remove_file(&tmp);
    }
    Ok(target)
}

/// A running Python child speaking the framing above on stdio.
///
/// `Drop` kills the whole process tree so closing the voice bar or exiting the
/// app never leaves a model-loaded Python process behind.
pub(crate) struct PythonWorker {
    label: String,
    pid: u32,
    child: Child,
    stdin: Arc<Mutex<ChildStdin>>,
    rx: mpsc::Receiver<(Value, Vec<u8>)>,
    stderr_tail: Arc<Mutex<VecDeque<String>>>,
}

impl PythonWorker {
    pub(crate) fn spawn(
        python: &Path,
        script: &Path,
        label: &str,
    ) -> Result<Self, String> {
        let mut cmd = Command::new(python);
        cmd.arg("-B")
            .arg("-u")
            .arg(script)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env("PYTHONUTF8", "1")
            .env("PYTHONIOENCODING", "utf-8")
            .env("PYTHONDONTWRITEBYTECODE", "1");
        crate::platform::no_window(&mut cmd);
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("启动 {label} Python 进程失败: {e}"))?;
        let pid = child.id();
        let stdin = match child.stdin.take() {
            Some(s) => s,
            None => {
                let _ = child.kill();
                return Err(format!("{label} 进程 stdin 不可用"));
            }
        };
        let stdout = match child.stdout.take() {
            Some(s) => s,
            None => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{label} 进程 stdout 不可用"));
            }
        };
        let stderr_tail = Arc::new(Mutex::new(VecDeque::new()));
        if let Some(stderr) = child.stderr.take() {
            let tail = Arc::clone(&stderr_tail);
            let label_owned = label.to_string();
            thread::Builder::new()
                .name(format!("{label_owned}-stderr"))
                .spawn(move || {
                    use std::io::BufRead;
                    let reader = io::BufReader::new(stderr);
                    for line in reader.lines() {
                        let Ok(line) = line else { break };
                        let mut guard = crate::util::lock_recover(&tail);
                        if guard.len() >= 40 {
                            guard.pop_front();
                        }
                        let clipped: String = line.chars().take(400).collect();
                        guard.push_back(clipped);
                    }
                })
                .map_err(|e| {
                    let _ = child.kill();
                    format!("启动 {label} stderr 线程失败: {e}")
                })?;
        }

        let (tx, rx) = mpsc::channel::<(Value, Vec<u8>)>();
        thread::Builder::new()
            .name(format!("{label}-stdout"))
            .spawn(move || {
                let mut reader = io::BufReader::new(stdout);
                loop {
                    match read_frame(&mut reader) {
                        Ok(Some(frame)) => {
                            if tx.send(frame).is_err() {
                                break;
                            }
                        }
                        Ok(None) | Err(_) => break,
                    }
                }
            })
            .map_err(|e| {
                let _ = child.kill();
                let _ = child.wait();
                format!("启动 {label} stdout 线程失败: {e}")
            })?;

        let worker = Self {
            label: label.to_string(),
            pid,
            child,
            stdin: Arc::new(Mutex::new(stdin)),
            rx,
            stderr_tail,
        };
        worker.wait_for_hello(Duration::from_secs(60))?;
        Ok(worker)
    }

    pub(crate) fn stdin_handle(&self) -> Arc<Mutex<ChildStdin>> {
        Arc::clone(&self.stdin)
    }

    pub(crate) fn send(&self, header: Value, payload: &[u8]) -> Result<(), String> {
        let mut guard = crate::util::lock_recover(&self.stdin);
        write_frame(&mut *guard, &header, payload)
            .map_err(|e| format!("写入 {} 进程输入失败: {e}", self.label))
    }

    pub(crate) fn send_shared(
        handle: &Arc<Mutex<ChildStdin>>,
        header: Value,
        payload: &[u8],
    ) -> Result<(), String> {
        let mut guard = crate::util::lock_recover(handle);
        write_frame(&mut *guard, &header, payload)
            .map_err(|e| format!("写入推理进程输入失败: {e}"))
    }

    pub(crate) fn try_recv(&self) -> Option<(Value, Vec<u8>)> {
        self.rx.try_recv().ok()
    }

    pub(crate) fn recv_timeout(
        &self,
        timeout: Duration,
    ) -> Result<Option<(Value, Vec<u8>)>, String> {
        match self.rx.recv_timeout(timeout) {
            Ok(frame) => Ok(Some(frame)),
            Err(mpsc::RecvTimeoutError::Timeout) => Ok(None),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(format!(
                "{} 推理进程意外退出{}",
                self.label,
                self.stderr_suffix()
            )),
        }
    }

    pub(crate) fn stderr_suffix(&self) -> String {
        let lines = crate::util::lock_recover(&self.stderr_tail);
        let text: Vec<&str> = lines.iter().map(String::as_str).collect();
        let joined = text.join("\n");
        if joined.trim().is_empty() {
            String::new()
        } else {
            let clipped: String = joined
                .chars()
                .rev()
                .take(600)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            format!("：{clipped}")
        }
    }

    fn wait_for_hello(&self, timeout: Duration) -> Result<(), String> {
        let deadline = Instant::now() + timeout;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(format!(
                    "{} 进程初始化超时{}",
                    self.label,
                    self.stderr_suffix()
                ));
            }
            match self.recv_timeout(remaining)? {
                Some((header, _)) => match header.get("type").and_then(Value::as_str) {
                    Some("hello") => return Ok(()),
                    Some("error") => {
                        let msg = header
                            .get("message")
                            .and_then(Value::as_str)
                            .unwrap_or("初始化失败");
                        return Err(format!("{msg}{}", self.stderr_suffix()));
                    }
                    _ => continue,
                },
                None => {
                    return Err(format!(
                        "{} 进程初始化超时{}",
                        self.label,
                        self.stderr_suffix()
                    ))
                }
            }
        }
    }
}

impl Drop for PythonWorker {
    fn drop(&mut self) {
        crate::platform::kill_tree(self.pid);
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_round_trip_unicode_and_binary_payloads() {
        let mut buf = Vec::new();
        let h1 = json!({"cmd": "speak", "id": 7, "text": "你好，世界"});
        let p1 = b"\x00\xff\nhello";
        write_frame(&mut buf, &h1, p1).unwrap();
        write_frame(&mut buf, &json!({"type": "ping"}), b"").unwrap();
        let mut cur = io::Cursor::new(buf);
        let (r1, rp1) = read_frame(&mut cur).unwrap().unwrap();
        assert_eq!(r1["cmd"], "speak");
        assert_eq!(r1["bytes"], p1.len());
        assert_eq!(rp1, p1);
        let (r2, rp2) = read_frame(&mut cur).unwrap().unwrap();
        assert_eq!(r2["type"], "ping");
        assert!(rp2.is_empty());
        assert!(read_frame(&mut cur).unwrap().is_none());
    }

    #[test]
    fn partial_payload_is_an_error() {
        let mut buf = Vec::new();
        write_frame(&mut buf, &json!({"a": 1}), b"123456").unwrap();
        buf.truncate(buf.len() - 2);
        let mut cur = io::Cursor::new(buf);
        assert!(read_frame(&mut cur).is_err());
    }

    #[test]
    fn materialize_skips_identical_writes() {
        let dir = std::env::temp_dir().join(format!("speech-mat-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let p1 = materialize_file(&dir, "a.py", b"print(1)\n").unwrap();
        assert!(p1.is_file());
        let p2 = materialize_file(&dir, "a.py", b"print(1)\n").unwrap();
        assert_eq!(p1, p2);
        assert_eq!(std::fs::read(&p2).unwrap(), b"print(1)\n");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
