//! Low-level helpers: registry, processes, shell launch, key state.

use crate::result::ToolError;
use crate::util::{from_wide, to_wide};
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, WIN32_ERROR};
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

pub fn reg_err(code: WIN32_ERROR, what: &str) -> ToolError {
    ToolError::failed(format!("registry {what} failed (error {})", code.0))
}

pub fn reg_get_dword(root: HKEY, subkey: &str, name: &str) -> Option<u32> {
    unsafe {
        let mut key = HKEY::default();
        let sk = to_wide(subkey);
        if RegOpenKeyExW(root, PCWSTR(sk.as_ptr()), None, KEY_READ, &mut key).is_err() {
            return None;
        }
        let nm = to_wide(name);
        let mut val: u32 = 0;
        let mut size = 4u32;
        let mut ty = REG_VALUE_TYPE::default();
        let r = RegQueryValueExW(
            key,
            PCWSTR(nm.as_ptr()),
            None,
            Some(&mut ty),
            Some(&mut val as *mut u32 as *mut u8),
            Some(&mut size),
        );
        let _ = RegCloseKey(key);
        if r.is_ok() && ty == REG_DWORD {
            Some(val)
        } else {
            None
        }
    }
}

pub fn reg_set_dword(root: HKEY, subkey: &str, name: &str, value: u32) -> Result<(), ToolError> {
    unsafe {
        let mut key = HKEY::default();
        let sk = to_wide(subkey);
        let r = RegCreateKeyExW(
            root,
            PCWSTR(sk.as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut key,
            None,
        );
        if r.is_err() {
            return Err(reg_err(r, "open"));
        }
        let nm = to_wide(name);
        let bytes = value.to_le_bytes();
        let r = RegSetValueExW(key, PCWSTR(nm.as_ptr()), None, REG_DWORD, Some(&bytes));
        let _ = RegCloseKey(key);
        if r.is_err() {
            return Err(reg_err(r, "write"));
        }
        Ok(())
    }
}

pub fn reg_get_binary(root: HKEY, subkey: &str, name: &str) -> Option<Vec<u8>> {
    unsafe {
        let mut key = HKEY::default();
        let sk = to_wide(subkey);
        if RegOpenKeyExW(root, PCWSTR(sk.as_ptr()), None, KEY_READ, &mut key).is_err() {
            return None;
        }
        let nm = to_wide(name);
        let mut size = 0u32;
        let mut ty = REG_VALUE_TYPE::default();
        let r = RegQueryValueExW(key, PCWSTR(nm.as_ptr()), None, Some(&mut ty), None, Some(&mut size));
        if r.is_err() {
            let _ = RegCloseKey(key);
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        let r = RegQueryValueExW(
            key,
            PCWSTR(nm.as_ptr()),
            None,
            Some(&mut ty),
            Some(buf.as_mut_ptr()),
            Some(&mut size),
        );
        let _ = RegCloseKey(key);
        if r.is_ok() {
            buf.truncate(size as usize);
            Some(buf)
        } else {
            None
        }
    }
}

pub fn reg_set_binary(root: HKEY, subkey: &str, name: &str, data: &[u8]) -> Result<(), ToolError> {
    unsafe {
        let mut key = HKEY::default();
        let sk = to_wide(subkey);
        let r = RegCreateKeyExW(
            root,
            PCWSTR(sk.as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut key,
            None,
        );
        if r.is_err() {
            return Err(reg_err(r, "open"));
        }
        let nm = to_wide(name);
        let r = RegSetValueExW(key, PCWSTR(nm.as_ptr()), None, REG_BINARY, Some(data));
        let _ = RegCloseKey(key);
        if r.is_err() {
            return Err(reg_err(r, "write"));
        }
        Ok(())
    }
}

/// Registry string value (REG_SZ / REG_EXPAND_SZ).
pub fn reg_get_string(root: HKEY, subkey: &str, name: &str) -> Option<String> {
    let bytes = reg_get_binary(root, subkey, name)?;
    let wide: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    Some(from_wide(&wide))
}

pub fn reg_delete_value(root: HKEY, subkey: &str, name: &str) {
    unsafe {
        let mut key = HKEY::default();
        let sk = to_wide(subkey);
        if RegOpenKeyExW(root, PCWSTR(sk.as_ptr()), None, KEY_SET_VALUE, &mut key).is_ok() {
            let nm = to_wide(name);
            let _ = RegDeleteValueW(key, PCWSTR(nm.as_ptr()));
            let _ = RegCloseKey(key);
        }
    }
}

/// Enumerate subkey names of a registry key.
pub fn reg_subkeys(root: HKEY, subkey: &str) -> Vec<String> {
    let mut out = Vec::new();
    unsafe {
        let mut key = HKEY::default();
        let sk = to_wide(subkey);
        if RegOpenKeyExW(root, PCWSTR(sk.as_ptr()), None, KEY_READ, &mut key).is_err() {
            return out;
        }
        let mut i = 0u32;
        loop {
            let mut buf = [0u16; 512];
            let mut len = buf.len() as u32;
            let r = RegEnumKeyExW(
                key,
                i,
                Some(PWSTR(buf.as_mut_ptr())),
                &mut len,
                None,
                None,
                None,
                None,
            );
            if r.is_err() {
                break;
            }
            out.push(String::from_utf16_lossy(&buf[..len as usize]));
            i += 1;
        }
        let _ = RegCloseKey(key);
    }
    out
}

/// Image path of a process, or None when it cannot be opened.
pub fn process_image(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(h);
        ok.ok()?;
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }
}

/// Lowercase file stem of a path: `C:\x\Chrome.EXE` -> `chrome`.
pub fn exe_stem(path: &str) -> String {
    let file = path.rsplit(['\\', '/']).next().unwrap_or(path);
    let stem = match file.rfind('.') {
        Some(i) if i > 0 => &file[..i],
        _ => file,
    };
    stem.to_ascii_lowercase()
}

pub fn is_process_alive(pid: u32) -> bool {
    unsafe {
        match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            Ok(h) => {
                let mut code = 0u32;
                let alive = windows::Win32::System::Threading::GetExitCodeProcess(h, &mut code).is_ok()
                    && code == 259; // STILL_ACTIVE
                let _ = CloseHandle(h);
                alive
            }
            Err(_) => false,
        }
    }
}

pub fn terminate_process(pid: u32) -> Result<(), ToolError> {
    unsafe {
        let h: HANDLE = OpenProcess(PROCESS_TERMINATE, false, pid)?;
        let r = TerminateProcess(h, 1);
        let _ = CloseHandle(h);
        r.map_err(ToolError::from)
    }
}

/// Launch a file, folder, URI or shell: target through ShellExecuteEx.
/// `verb` is `open` by default. Returns an error with the Win32 code.
pub fn shell_open(target: &str, args: Option<&str>, verb: Option<&str>) -> Result<(), ToolError> {
    let target_w = to_wide(target);
    let args_w = args.map(to_wide);
    let verb_w = to_wide(verb.unwrap_or("open"));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_NOCLOSEPROCESS | SEE_MASK_FLAG_NO_UI,
        hwnd: HWND::default(),
        lpVerb: PCWSTR(verb_w.as_ptr()),
        lpFile: PCWSTR(target_w.as_ptr()),
        lpParameters: args_w.as_ref().map(|a| PCWSTR(a.as_ptr())).unwrap_or(PCWSTR::null()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe {
        match ShellExecuteExW(&mut info) {
            Ok(()) => {
                if !info.hProcess.is_invalid() {
                    let _ = CloseHandle(info.hProcess);
                }
                Ok(())
            }
            Err(e) => {
                let code = e.code().0 as u32 & 0xFFFF;
                Err(match code {
                    2 | 3 | 1155 => ToolError::not_found(format!("nothing is registered to open '{target}'")),
                    5 => ToolError::denied(format!("access denied opening '{target}'")),
                    _ => ToolError::failed(format!("cannot open '{target}': {}", e.message().trim())),
                })
            }
        }
    }
}
