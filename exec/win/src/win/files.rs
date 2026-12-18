//! file_open, file_reveal, file_search.

use super::sys;
use crate::result::{Out, ToolError, ToolResult};
use crate::tools::{arg_i64, req_str, Args};
use crate::util::to_wide;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Shell::*;

fn profile() -> PathBuf {
    std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("C:\\"))
}

fn known(folder: &str) -> Option<PathBuf> {
    let p = profile();
    let onedrive = std::env::var_os("OneDrive").map(PathBuf::from);
    let pick = |name: &str| {
        let direct = p.join(name);
        if direct.exists() {
            return direct;
        }
        if let Some(od) = &onedrive {
            let alt = od.join(name);
            if alt.exists() {
                return alt;
            }
        }
        direct
    };
    Some(match folder {
        "home" | "user" | "profile" | "my folder" | "user folder" => p,
        "desktop" => pick("Desktop"),
        "documents" | "docs" | "my documents" => pick("Documents"),
        "downloads" | "download" | "download folder" => p.join("Downloads"),
        "pictures" | "photos folder" | "images" => pick("Pictures"),
        "music" => pick("Music"),
        "videos" | "movies" => pick("Videos"),
        "screenshots" => pick("Pictures").join("Screenshots"),
        "temp" => std::env::temp_dir(),
        "appdata" => std::env::var_os("APPDATA").map(PathBuf::from)?,
        "program files" => PathBuf::from("C:\\Program Files"),
        _ => return None,
    })
}

fn expand_env(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('%') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        match after.find('%') {
            Some(j) => {
                let var = &after[..j];
                match std::env::var(var) {
                    Ok(v) if !var.is_empty() => out.push_str(&v),
                    _ => {
                        out.push('%');
                        out.push_str(var);
                        out.push('%');
                    }
                }
                rest = &after[j + 1..];
            }
            None => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Turn what the user said into an existing path.
pub fn resolve_path(input: &str) -> Result<PathBuf, ToolError> {
    let s = input.trim().trim_matches('"');
    let mut expanded = expand_env(s);
    if let Some(rest) = expanded.strip_prefix("~") {
        expanded = format!("{}{}", profile().display(), rest);
    }
    let lower = expanded.to_ascii_lowercase();
    let lower = lower.trim_start_matches("the ").trim_end_matches(" folder").to_string();
    let p = PathBuf::from(&expanded);
    if p.is_absolute() && p.exists() {
        return Ok(p);
    }
    if let Some(k) = known(&lower) {
        return Ok(k);
    }
    // "downloads/report.pdf" or "documents\notes"
    let norm = expanded.replace('/', "\\");
    if let Some((first, rest)) = norm.split_once('\\') {
        if let Some(base) = known(&first.to_ascii_lowercase()) {
            let p = base.join(rest);
            if p.exists() {
                return Ok(p);
            }
        }
    }
    // a bare file name: look in the usual places
    if !norm.contains('\\') {
        for dir in ["desktop", "documents", "downloads", "pictures", "videos", "music"] {
            if let Some(base) = known(dir) {
                let p = base.join(&norm);
                if p.exists() {
                    return Ok(p);
                }
            }
        }
    }
    Err(ToolError::not_found(format!("'{input}' does not exist")))
}

pub fn file_open(a: &Args) -> ToolResult {
    let input = req_str(a, "path")?;
    let lower = input.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        sys::shell_open(input, None, None)?;
        return Ok(Out::new("Opened the link.").with("path", input));
    }
    if lower == "this pc" || lower == "my computer" {
        sys::shell_open("shell:MyComputerFolder", None, None)?;
        return Ok(Out::new("Opened This PC."));
    }
    if lower == "recycle bin" || lower == "trash" {
        sys::shell_open("shell:RecycleBinFolder", None, None)?;
        return Ok(Out::new("Opened the Recycle Bin."));
    }
    let p = resolve_path(input)?;
    sys::shell_open(&p.to_string_lossy(), None, None)?;
    Ok(Out::new(format!(
        "Opened {}.",
        p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| p.display().to_string())
    ))
    .with("path", p.display().to_string())
    .with("is_folder", p.is_dir()))
}

fn run_sta<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    std::thread::Builder::new()
        .name("sta".into())
        .spawn(move || unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let r = f();
            CoUninitialize();
            r
        })
        .ok()?
        .join()
        .ok()
}

pub fn file_reveal(a: &Args) -> ToolResult {
    let input = req_str(a, "path")?;
    let p = resolve_path(input)?;
    let s = p.to_string_lossy().to_string();
    let res = run_sta(move || unsafe {
        let w = to_wide(&s);
        let mut pidl: *mut windows::Win32::UI::Shell::Common::ITEMIDLIST = std::ptr::null_mut();
        SHParseDisplayName(PCWSTR(w.as_ptr()), None, &mut pidl, 0, None)?;
        let r = SHOpenFolderAndSelectItems(pidl, None, 0);
        windows::Win32::System::Com::CoTaskMemFree(Some(pidl as *const _));
        r
    });
    match res {
        Some(Ok(())) => Ok(Out::new(format!("Revealed {} in File Explorer.", p.display())).with("path", p.display().to_string())),
        Some(Err(e)) => Err(ToolError::from(e)),
        None => Err(ToolError::failed("could not start the shell worker")),
    }
}

// ------------------------------------------------------------------- search

fn walk(root: &Path, needle: &str, out: &mut Vec<PathBuf>, limit: usize, deadline: Instant, depth: u32) {
    if out.len() >= limit || Instant::now() > deadline || depth > 8 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(root) else { return };
    let mut dirs = Vec::new();
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_ascii_lowercase();
        if name.contains(needle) {
            out.push(e.path());
            if out.len() >= limit {
                return;
            }
        }
        if let Ok(ft) = e.file_type() {
            if ft.is_dir() && !ft.is_symlink() && !matches!(name.as_str(), "node_modules" | ".git" | "appdata" | "target" | "$recycle.bin") {
                dirs.push(e.path());
            }
        }
    }
    for d in dirs {
        walk(&d, needle, out, limit, deadline, depth + 1);
    }
}

fn indexed_search(query: &str, limit: usize) -> Option<Vec<PathBuf>> {
    use windows::core::HSTRING;
    use windows::Storage::Search::{FolderDepth, IndexerOption, QueryOptions};
    use windows::Storage::StorageFolder;
    let folder = StorageFolder::GetFolderFromPathAsync(&HSTRING::from(profile().to_string_lossy().to_string()))
        .ok()?
        .join()
        .ok()?;
    let opts = QueryOptions::new().ok()?;
    opts.SetFolderDepth(FolderDepth::Deep).ok()?;
    opts.SetIndexerOption(IndexerOption::OnlyUseIndexer).ok()?;
    opts.SetUserSearchFilter(&HSTRING::from(query)).ok()?;
    let q = folder.CreateItemQueryWithOptions(&opts).ok()?;
    let items = q.GetItemsAsync(0, limit as u32).ok()?.join().ok()?;
    let mut out = Vec::new();
    for it in items {
        if let Ok(p) = it.Path() {
            out.push(PathBuf::from(p.to_string()));
        }
    }
    Some(out)
}

pub fn file_search(a: &Args) -> ToolResult {
    let query = req_str(a, "query")?;
    let limit = arg_i64(a, "limit").unwrap_or(10).clamp(1, 50) as usize;
    let started = Instant::now();
    let mut backend = "windows-search";
    let mut paths = indexed_search(query, limit).unwrap_or_default();
    if paths.is_empty() {
        backend = "scan";
        let needle = query.to_ascii_lowercase();
        let deadline = Instant::now() + Duration::from_millis(2500);
        for dir in ["desktop", "documents", "downloads", "pictures", "videos", "music"] {
            if let Some(base) = known(dir) {
                walk(&base, &needle, &mut paths, limit, deadline, 0);
            }
            if paths.len() >= limit {
                break;
            }
        }
    }
    let results: Vec<_> = paths
        .iter()
        .take(limit)
        .map(|p| {
            let md = std::fs::metadata(p).ok();
            json!({
                "name": p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
                "path": p.display().to_string(),
                "is_folder": p.is_dir(),
                "size": md.as_ref().filter(|m| m.is_file()).map(|m| m.len()),
                "modified": md.and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs()),
            })
        })
        .collect();
    Ok(Out::new(if results.is_empty() {
        format!("No files match '{query}'.")
    } else {
        format!("Found {} matches for '{query}'.", results.len())
    })
    .with("results", results)
    .with("backend", backend)
    .with("search_ms", started.elapsed().as_millis() as u64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_expansion() {
        std::env::set_var("NF_TEST_VAR", "abc");
        assert_eq!(expand_env("%NF_TEST_VAR%\\x"), "abc\\x");
        assert_eq!(expand_env("100%"), "100%");
        assert_eq!(expand_env("%NOPE_NOT_SET%\\x"), "%NOPE_NOT_SET%\\x");
    }

    #[test]
    fn spoken_folders_resolve() {
        assert!(known("downloads").unwrap().ends_with("Downloads"));
        assert!(known("nonsense").is_none());
        assert!(resolve_path("downloads").is_ok());
        assert!(resolve_path("definitely-not-a-real-file-xyz.abc").is_err());
    }
}
