//! Synthetic input through SendInput: key chords, text, mouse, wheel and
//! media keys.

use crate::gesture::{self, Sink, Step};
use crate::keys::{self, Chord, Key};
use crate::result::{Out, ToolError, ToolResult};
use crate::tools::{req_str, Args};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetSystemMetrics, SetCursorPos, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN};
use windows::Win32::Foundation::POINT;

fn kb(vk: u16, extended: bool, up: bool) -> INPUT {
    let mut flags = KEYBD_EVENT_FLAGS(0);
    if extended {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn unicode(unit: u16, up: bool) -> INPUT {
    let mut flags = KEYEVENTF_UNICODE;
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(0),
                wScan: unit,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn mouse(flags: MOUSE_EVENT_FLAGS, data: i32) -> INPUT {
    mouse_at(flags, data, 0, 0)
}

fn mouse_at(flags: MOUSE_EVENT_FLAGS, data: i32, dx: i32, dy: i32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: data as u32,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

pub fn send(inputs: &[INPUT]) -> Result<(), ToolError> {
    if inputs.is_empty() {
        return Ok(());
    }
    let n = unsafe { SendInput(inputs, std::mem::size_of::<INPUT>() as i32) };
    if (n as usize) < inputs.len() {
        return Err(ToolError::denied(
            "Windows blocked synthetic input (the front window may be running as administrator)",
        ));
    }
    Ok(())
}

/// A harmless keystroke that lets this process call SetForegroundWindow.
pub fn tap_unassigned_key() {
    let _ = send(&[kb(0xE8, false, false), kb(0xE8, false, true)]);
}

fn chord_events(c: &Chord) -> Vec<INPUT> {
    let mut v = Vec::new();
    for m in &c.mods {
        v.push(kb(m.vk, m.extended, false));
    }
    v.push(kb(c.key.vk, c.key.extended, false));
    v.push(kb(c.key.vk, c.key.extended, true));
    for m in c.mods.iter().rev() {
        v.push(kb(m.vk, m.extended, true));
    }
    v
}

pub fn press_chord(c: &Chord) -> Result<(), ToolError> {
    send(&chord_events(c))
}

pub fn press(chord: &str) -> Result<(), ToolError> {
    let seq = keys::parse_sequence(chord).map_err(ToolError::failed)?;
    for (i, c) in seq.iter().enumerate() {
        if i > 0 {
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
        press_chord(c)?;
    }
    Ok(())
}

pub fn press_key(vk: u16, extended: bool) -> Result<(), ToolError> {
    send(&[kb(vk, extended, false), kb(vk, extended, true)])
}

pub fn ui_key(a: &Args) -> ToolResult {
    let chord = req_str(a, "chord")?;
    let hold = gesture::args_ms(a, "hold_ms", 0).map_err(ToolError::failed)?;
    if hold > 0 {
        let seq = keys::parse_sequence(chord).map_err(ToolError::failed)?;
        if seq.len() != 1 {
            return Err(ToolError::failed("hold_ms works with a single chord, not a sequence"));
        }
        run_gesture(&gesture::key_hold_steps(&seq[0], hold))?;
        return Ok(Out::new(format!("Held {chord} for {hold} ms.")).with("chord", chord).with("hold_ms", hold));
    }
    let typing = keys::parse_sequence(chord)
        .map(|seq| seq.iter().any(crate::secure::types_character))
        .unwrap_or(false);
    if typing {
        super::uia::guard_typing(a, None)?;
    }
    press(chord)?;
    Ok(Out::new(format!("Pressed {chord}.")).with("chord", chord))
}

/// Type text into whatever has keyboard focus. Newlines become Enter and
/// tabs become Tab; everything else is sent as Unicode so layouts and
/// non-ASCII characters work.
pub fn type_text(text: &str) -> Result<usize, ToolError> {
    let mut events: Vec<INPUT> = Vec::new();
    let mut count = 0usize;
    for ch in text.chars() {
        match ch {
            '\r' => continue,
            '\n' => {
                events.push(kb(0x0D, false, false));
                events.push(kb(0x0D, false, true));
            }
            '\t' => {
                events.push(kb(0x09, false, false));
                events.push(kb(0x09, false, true));
            }
            c => {
                let mut buf = [0u16; 2];
                for u in c.encode_utf16(&mut buf) {
                    events.push(unicode(*u, false));
                    events.push(unicode(*u, true));
                }
            }
        }
        count += 1;
        if events.len() >= 200 {
            send(&events)?;
            events.clear();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
    send(&events)?;
    Ok(count)
}

fn screen_to_absolute(x: i32, y: i32) -> (i32, i32) {
    unsafe {
        let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1);
        let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1);
        (
            (((x - vx) as f64 + 0.5) * 65535.0 / vw as f64) as i32,
            (((y - vy) as f64 + 0.5) * 65535.0 / vh as f64) as i32,
        )
    }
}

pub fn move_cursor(x: i32, y: i32) -> Result<(), ToolError> {
    unsafe {
        SetCursorPos(x, y).map_err(ToolError::from)?;
    }
    Ok(())
}

pub fn cursor_pos() -> (i32, i32) {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    (p.x, p.y)
}

pub use crate::gesture::Button;

pub fn click_at(x: i32, y: i32, button: Button, count: u32) -> Result<(), ToolError> {
    move_cursor(x, y)?;
    std::thread::sleep(std::time::Duration::from_millis(15));
    let (down, up) = match button {
        Button::Left => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
        Button::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
        Button::Middle => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
    };
    let mut ev = Vec::new();
    for _ in 0..count.max(1) {
        ev.push(mouse(down, 0));
        ev.push(mouse(up, 0));
    }
    send(&ev)
}

/// Click with modifiers and/or a long press (spec 0.3.0). A plain click keeps the original path.
pub fn click_with(x: i32, y: i32, button: Button, count: u32, mods: &[Key], hold_ms: u64) -> Result<(), ToolError> {
    if mods.is_empty() && hold_ms == 0 {
        return click_at(x, y, button, count);
    }
    run_gesture(&gesture::click_steps(x, y, button, count, mods, hold_ms))
}

// ------------------------------------------------------------ gesture sink

static ABORT_EPOCH: AtomicU64 = AtomicU64::new(0);

#[derive(Default)]
struct Held {
    buttons: Vec<Button>,
    keys: Vec<Key>,
}

static HELD: Mutex<Held> = Mutex::new(Held { buttons: Vec::new(), keys: Vec::new() });

fn button_flags(b: Button, down: bool) -> MOUSE_EVENT_FLAGS {
    match (b, down) {
        (Button::Left, true) => MOUSEEVENTF_LEFTDOWN,
        (Button::Left, false) => MOUSEEVENTF_LEFTUP,
        (Button::Right, true) => MOUSEEVENTF_RIGHTDOWN,
        (Button::Right, false) => MOUSEEVENTF_RIGHTUP,
        (Button::Middle, true) => MOUSEEVENTF_MIDDLEDOWN,
        (Button::Middle, false) => MOUSEEVENTF_MIDDLEUP,
    }
}

/// Posts gesture steps with SendInput. Moves are absolute events over the virtual desktop, so
/// drags produce real mouse-move messages while a button is down.
pub struct SendInputSink {
    epoch: u64,
}

impl SendInputSink {
    pub fn new() -> Self {
        SendInputSink { epoch: ABORT_EPOCH.load(Ordering::SeqCst) }
    }
}

impl Default for SendInputSink {
    fn default() -> Self {
        Self::new()
    }
}

fn sleep_checked(ms: u64, epoch: u64) {
    let mut left = ms;
    while left > 0 && ABORT_EPOCH.load(Ordering::SeqCst) == epoch {
        let slice = left.min(25);
        std::thread::sleep(std::time::Duration::from_millis(slice));
        left -= slice;
    }
}

impl Sink for SendInputSink {
    fn apply(&mut self, step: &Step) -> Result<(), String> {
        let r = match step {
            Step::Move(x, y) => {
                let (ax, ay) = screen_to_absolute(*x, *y);
                send(&[mouse_at(MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK, 0, ax, ay)])
            }
            Step::ButtonDown(b) => {
                HELD.lock().unwrap().buttons.push(*b);
                send(&[mouse(button_flags(*b, true), 0)])
            }
            Step::ButtonUp(b) => {
                let r = send(&[mouse(button_flags(*b, false), 0)]);
                HELD.lock().unwrap().buttons.retain(|x| x != b);
                r
            }
            Step::KeyDown(k) => {
                HELD.lock().unwrap().keys.push(*k);
                send(&[kb(k.vk, k.extended, false)])
            }
            Step::KeyUp(k) => {
                let r = send(&[kb(k.vk, k.extended, true)]);
                HELD.lock().unwrap().keys.retain(|x| x != k);
                r
            }
            Step::Wheel { dy, dx } => scroll(*dx, *dy),
            Step::Sleep(ms) => {
                sleep_checked(*ms, self.epoch);
                Ok(())
            }
        };
        r.map_err(|e| e.message)
    }

    fn aborted(&self) -> bool {
        ABORT_EPOCH.load(Ordering::SeqCst) != self.epoch
    }
}

/// Run a gesture; whatever it pressed is released before this returns.
pub fn run_gesture(steps: &[Step]) -> Result<(), ToolError> {
    let mut sink = SendInputSink::new();
    gesture::run(&mut sink, steps).map_err(|e| {
        if e.contains("Windows blocked") {
            ToolError::denied(e)
        } else if e.contains("abandoned") {
            ToolError::timeout(e)
        } else {
            ToolError::failed(e)
        }
    })
}

/// Release every key and mouse button this process still holds down (timeout, console close).
pub fn release_all_held() {
    let (buttons, keys) = {
        let mut h = HELD.lock().unwrap_or_else(|e| e.into_inner());
        (std::mem::take(&mut h.buttons), std::mem::take(&mut h.keys))
    };
    for b in buttons.iter().rev() {
        let _ = send(&[mouse(button_flags(*b, false), 0)]);
    }
    for k in keys.iter().rev() {
        let _ = send(&[kb(k.vk, k.extended, true)]);
    }
}

/// A call timed out: tell its gesture to stop, then release what it holds.
pub fn abort_and_release() {
    ABORT_EPOCH.fetch_add(1, Ordering::SeqCst);
    release_all_held();
}

/// Console close, Ctrl+C and shutdown release held input before the process ends.
pub fn install_exit_release() {
    use windows::core::BOOL;
    use windows::Win32::System::Console::SetConsoleCtrlHandler;
    unsafe extern "system" fn handler(_event: u32) -> BOOL {
        abort_and_release();
        BOOL(0)
    }
    unsafe {
        let _ = SetConsoleCtrlHandler(Some(handler), true);
    }
}

/// Scroll the wheel at the current pointer. Positive `dy` scrolls down,
/// positive `dx` scrolls right; arguments are wheel delta units (120 is one
/// notch, see `util::scroll_wheel_delta`).
pub fn scroll(dx: i32, dy: i32) -> Result<(), ToolError> {
    let mut ev = Vec::new();
    if dy != 0 {
        ev.push(mouse(MOUSEEVENTF_WHEEL, -dy));
    }
    if dx != 0 {
        ev.push(mouse(MOUSEEVENTF_HWHEEL, dx));
    }
    send(&ev)
}

#[derive(Clone, Copy)]
pub enum Media {
    PlayPause,
    Next,
    Previous,
}

pub fn media(_a: &Args, which: Media) -> ToolResult {
    let (vk, label) = match which {
        Media::PlayPause => (0xB3u16, "Toggled play/pause."),
        Media::Next => (0xB0, "Skipped to the next track."),
        Media::Previous => (0xB1, "Went to the previous track."),
    };
    let before = super::media_info::now_playing();
    press_key(vk, true)?;
    std::thread::sleep(std::time::Duration::from_millis(250));
    let after = super::media_info::now_playing();
    let mut out = Out::new(label);
    if let Some(info) = after {
        out = out.with("now_playing", info);
    }
    if before.is_none() {
        out = out.with("note", "no active media session was reported; the key was still sent");
    }
    Ok(out)
}
