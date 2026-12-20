//! The ADB boundary. Everything the executor does to a phone goes through the `Adb` trait, so
//! tests run against `MockAdb` and no real device (or `adb` binary) is ever needed.
//!
//! `RealAdb` shells out to the `adb` binary: `adb [-s SERIAL] shell <command>` and
//! `adb [-s SERIAL] exec-out <command>` (raw bytes, no CRLF translation, used for PNG).

use crate::result::ToolError;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::Duration;

pub trait Adb: Send + Sync {
    /// Run `command` in the device shell and return stdout as text.
    fn shell(&self, command: &str) -> Result<String, ToolError>;
    /// Run `command` and return its raw stdout bytes (for `screencap -p`).
    fn exec_out(&self, command: &str) -> Result<Vec<u8>, ToolError>;
    /// The device serial, when known. A serial with a colon is a TCP/IP (wireless) connection.
    fn serial(&self) -> Option<String> {
        None
    }
}

/// Quote one argument for the device's `sh` (single quotes, `'` becomes `'\''`).
pub fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

pub struct RealAdb {
    program: String,
    serial: Option<String>,
    timeout: Duration,
}

impl RealAdb {
    pub fn new(serial: Option<String>) -> Self {
        let program = std::env::var("NF_ADB").unwrap_or_else(|_| "adb".to_string());
        RealAdb {
            program,
            serial,
            timeout: Duration::from_secs(20),
        }
    }

    fn run(&self, mode: &str, command: &str) -> Result<Vec<u8>, ToolError> {
        let mut cmd = Command::new(&self.program);
        if let Some(s) = &self.serial {
            cmd.arg("-s").arg(s);
        }
        cmd.arg(mode).arg(command);
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let child = cmd.spawn().map_err(|e| {
            ToolError::failed(format!(
                "cannot start '{}': {e}. Install Android platform-tools and put adb on PATH (or set NF_ADB)",
                self.program
            ))
        })?;
        let deadline = std::time::Instant::now() + self.timeout;
        // wait_with_output blocks; poll with a watchdog thread instead of a busy loop
        let pid = child.id();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(child.wait_with_output());
        });
        let out = loop {
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(r) => break r.map_err(|e| ToolError::failed(format!("adb failed: {e}")))?,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    if std::time::Instant::now() > deadline {
                        let _ = Command::new("kill").arg(pid.to_string()).status();
                        return Err(ToolError::timeout(format!(
                            "adb did not answer within {} s",
                            self.timeout.as_secs()
                        )));
                    }
                }
                Err(_) => return Err(ToolError::failed("adb worker stopped")),
            }
        };
        if !out.status.success() {
            let mut err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            if err.is_empty() {
                // device commands (uiautomator, grep) report on stdout and only set the exit code
                let so = String::from_utf8_lossy(&out.stdout);
                err = so
                    .lines()
                    .rev()
                    .find(|l| !l.trim().is_empty())
                    .unwrap_or("")
                    .trim()
                    .chars()
                    .take(300)
                    .collect();
                if err.is_empty() {
                    err = format!("exit status {}", out.status.code().unwrap_or(-1));
                }
            }
            return Err(classify_adb_error(&err));
        }
        Ok(out.stdout)
    }
}

/// Turn adb's stderr into a spec error code the planner can act on.
pub fn classify_adb_error(stderr: &str) -> ToolError {
    let l = stderr.to_ascii_lowercase();
    if l.contains("no devices")
        || l.contains("device offline")
        || l.contains("not found") && l.contains("device")
    {
        ToolError::not_found(format!("no Android device is connected over ADB: {stderr}"))
    } else if l.contains("unauthorized") {
        ToolError::denied("the phone has not authorised this computer: accept the USB or Wi-Fi debugging prompt on the phone")
    } else if l.contains("more than one device") {
        ToolError::ambiguous("more than one device is connected: pass --device SERIAL")
    } else {
        ToolError::failed(format!("adb error: {stderr}"))
    }
}

impl Adb for RealAdb {
    fn shell(&self, command: &str) -> Result<String, ToolError> {
        let b = self.run("shell", command)?;
        Ok(String::from_utf8_lossy(&b).replace("\r\n", "\n"))
    }
    fn exec_out(&self, command: &str) -> Result<Vec<u8>, ToolError> {
        self.run("exec-out", command)
    }
    fn serial(&self) -> Option<String> {
        self.serial.clone()
    }
}

/// A scripted device for tests and `--mock`. Rules are matched in insertion order by
/// `command.contains(pattern)`; the first match answers. Every command is recorded.
type Rule = (String, Result<Vec<u8>, ToolError>);

pub struct MockAdb {
    rules: Mutex<Vec<Rule>>,
    log: Mutex<Vec<String>>,
    serial: Option<String>,
}

impl MockAdb {
    pub fn new() -> Self {
        MockAdb {
            rules: Mutex::new(Vec::new()),
            log: Mutex::new(Vec::new()),
            serial: Some("mock-serial".to_string()),
        }
    }

    pub fn with_serial(mut self, s: Option<&str>) -> Self {
        self.serial = s.map(String::from);
        self
    }

    /// Answer commands containing `pattern` with `text`.
    pub fn on(self, pattern: &str, text: &str) -> Self {
        self.rules
            .lock()
            .unwrap()
            .push((pattern.to_string(), Ok(text.as_bytes().to_vec())));
        self
    }

    pub fn on_bytes(self, pattern: &str, bytes: Vec<u8>) -> Self {
        self.rules
            .lock()
            .unwrap()
            .push((pattern.to_string(), Ok(bytes)));
        self
    }

    pub fn on_err(self, pattern: &str, e: ToolError) -> Self {
        self.rules
            .lock()
            .unwrap()
            .push((pattern.to_string(), Err(e)));
        self
    }

    /// Every command run so far, in order.
    pub fn commands(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }

    /// Commands that changed the phone (everything but reads).
    pub fn actions(&self) -> Vec<String> {
        self.commands()
            .into_iter()
            .filter(|c| {
                !(c.starts_with("getprop")
                    || c.starts_with("wm ")
                    || c.starts_with("dumpsys")
                    || c.starts_with("pm ")
                    || c.starts_with("cmd package")
                    || c.starts_with("uiautomator")
                    || c.starts_with("screencap")
                    || c.starts_with("cat ")
                    || c.starts_with("settings get"))
            })
            .collect()
    }

    fn answer(&self, command: &str) -> Result<Vec<u8>, ToolError> {
        self.log.lock().unwrap().push(command.to_string());
        for (pat, res) in self.rules.lock().unwrap().iter() {
            if command.contains(pat.as_str()) {
                return res.clone();
            }
        }
        Ok(Vec::new())
    }
}

impl Default for MockAdb {
    fn default() -> Self {
        Self::new()
    }
}

impl Adb for MockAdb {
    fn shell(&self, command: &str) -> Result<String, ToolError> {
        self.answer(command)
            .map(|b| String::from_utf8_lossy(&b).to_string())
    }
    fn exec_out(&self, command: &str) -> Result<Vec<u8>, ToolError> {
        self.answer(command)
    }
    fn serial(&self) -> Option<String> {
        self.serial.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting_survives_single_quotes() {
        assert_eq!(sh_quote("it's"), "'it'\\''s'");
        assert_eq!(sh_quote("a b"), "'a b'");
    }

    #[test]
    fn mock_matches_first_rule_and_records() {
        let m = MockAdb::new()
            .on("wm size", "Physical size: 1x2")
            .on("wm", "other");
        assert_eq!(m.shell("wm size").unwrap(), "Physical size: 1x2");
        assert_eq!(m.shell("wm density").unwrap(), "other");
        assert_eq!(m.shell("nothing").unwrap(), "");
        assert_eq!(m.commands().len(), 3);
    }

    #[test]
    fn adb_errors_map_to_spec_codes() {
        assert_eq!(
            classify_adb_error("error: no devices/emulators found").code,
            "not_found"
        );
        assert_eq!(
            classify_adb_error("error: device unauthorized.").code,
            "permission_denied"
        );
        assert_eq!(
            classify_adb_error("error: more than one device/emulator").code,
            "ambiguous"
        );
        assert_eq!(classify_adb_error("boom").code, "failed");
    }
}
