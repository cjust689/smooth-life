//! GitHub Releases update checker, SHA-256 verifier (Windows CNG), and atomic self-updater.

use crate::winutil::wide;
use smooth_life_core::compat::SemVer;
use smooth_life_core::update::{
    expected_sha256, parse_newer_release, ReleaseInfo, LATEST_RELEASE_API,
};
use std::path::{Path, PathBuf};
use windows::core::PCWSTR;
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpCrackUrl, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest, URL_COMPONENTS, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};
use windows::Win32::Security::Cryptography::{
    BCryptCloseAlgorithmProvider, BCryptCreateHash, BCryptDestroyHash, BCryptFinishHash,
    BCryptHashData, BCryptOpenAlgorithmProvider, BCRYPT_SHA256_ALGORITHM,
};

pub fn current_version() -> SemVer {
    SemVer::parse(env!("CARGO_PKG_VERSION")).unwrap_or(SemVer::new(0, 1, 0))
}

/// Queries GitHub Releases for a newer stable release of `cjust689/smooth-life`.
pub fn check_latest_release() -> Result<Option<ReleaseInfo>, String> {
    let bytes = http_get(LATEST_RELEASE_API)?;
    let text =
        String::from_utf8(bytes).map_err(|e| format!("invalid UTF-8 from GitHub API: {e}"))?;
    Ok(parse_newer_release(&text, current_version()))
}

/// Downloads and verifies the release binaries against `SHA256SUMS.txt`, atomically swaps the
/// running executable(s), and spawns the updated `smooth-life-widget.exe`.
pub fn apply_update(rel: &ReleaseInfo) -> Result<(), String> {
    let widget_url = rel
        .widget_url
        .as_deref()
        .ok_or("release is missing smooth-life-widget.exe")?;
    let sums_url = rel
        .sums_url
        .as_deref()
        .ok_or("release is missing SHA256SUMS.txt")?;
    let sums_bytes = http_get(sums_url)?;
    let sums_text =
        String::from_utf8(sums_bytes).map_err(|e| format!("invalid SHA256SUMS.txt: {e}"))?;

    let expected_widget = expected_sha256(&sums_text, "smooth-life-widget.exe")
        .ok_or("SHA256SUMS.txt missing smooth-life-widget.exe")?;
    let widget_bytes = http_get(widget_url)?;
    let actual_widget = sha256_hex(&widget_bytes)?;
    if actual_widget != expected_widget {
        return Err(format!("checksum mismatch for smooth-life-widget.exe (expected {expected_widget}, got {actual_widget})"));
    }

    let current_exe =
        std::env::current_exe().map_err(|e| format!("cannot locate current exe: {e}"))?;
    let dir = current_exe
        .parent()
        .ok_or("invalid executable parent directory")?;
    let new_widget = dir.join("smooth-life-widget.new.exe");
    let old_widget = dir.join("smooth-life-widget.old.exe");
    std::fs::write(&new_widget, &widget_bytes)
        .map_err(|e| format!("failed to stage update: {e}"))?;

    // Also update smooth-life.exe alongside the widget if present in the same directory or ~/.t3/bin.
    if let (Some(cli_url), Some(expected_cli)) = (
        rel.cli_url.as_deref(),
        expected_sha256(&sums_text, "smooth-life.exe"),
    ) {
        if let Ok(cli_bytes) = http_get(cli_url) {
            if sha256_hex(&cli_bytes).is_ok_and(|h| h == expected_cli) {
                let sibling_cli = dir.join("smooth-life.exe");
                if sibling_cli.exists() {
                    let _ = replace_file(&sibling_cli, &cli_bytes);
                }
            }
        }
    }

    let _ = std::fs::remove_file(&old_widget);
    std::fs::rename(&current_exe, &old_widget)
        .map_err(|e| format!("failed to move current binary aside: {e}"))?;
    if let Err(e) = std::fs::rename(&new_widget, &current_exe) {
        let _ = std::fs::rename(&old_widget, &current_exe);
        return Err(format!("failed to finalize updated binary: {e}"));
    }

    let _ = std::process::Command::new(&current_exe).spawn();
    Ok(())
}

/// Removes any `.old.exe` left behind by a prior self-update.
pub fn cleanup_old_binary() {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let _ = std::fs::remove_file(dir.join("smooth-life-widget.old.exe"));
        }
    }
}

/// Installs `smooth-life-widget.exe` (and sibling `smooth-life.exe` if present) into
/// `%LOCALAPPDATA%\Programs\SmoothLife\`.
pub fn install_self() -> Result<PathBuf, String> {
    let lad = crate::winutil::local_app_data().ok_or("LOCALAPPDATA is not set")?;
    let dest_dir = lad.join("Programs").join("SmoothLife");
    std::fs::create_dir_all(&dest_dir)
        .map_err(|e| format!("cannot create {}: {e}", dest_dir.display()))?;
    let cur = std::env::current_exe().map_err(|e| e.to_string())?;
    let dest_widget = dest_dir.join("smooth-life-widget.exe");
    if cur != dest_widget {
        let bytes = std::fs::read(&cur).map_err(|e| e.to_string())?;
        replace_file(&dest_widget, &bytes)?;
    }
    if let Some(src_cli) = cur
        .parent()
        .map(|d| d.join("smooth-life.exe"))
        .filter(|p| p.exists())
    {
        let dest_cli = dest_dir.join("smooth-life.exe");
        if src_cli != dest_cli {
            if let Ok(bytes) = std::fs::read(&src_cli) {
                let _ = replace_file(&dest_cli, &bytes);
            }
        }
    }
    Ok(dest_widget)
}

fn replace_file(dest: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = dest.with_extension("new.exe");
    let old = dest.with_extension("old.exe");
    std::fs::write(&tmp, bytes).map_err(|e| format!("write {}: {e}", tmp.display()))?;
    let _ = std::fs::remove_file(&old);
    if dest.exists() {
        let _ = std::fs::rename(dest, &old);
    }
    std::fs::rename(&tmp, dest).map_err(|e| format!("rename {}: {e}", dest.display()))?;
    let _ = std::fs::remove_file(&old);
    Ok(())
}

fn sha256_hex(data: &[u8]) -> Result<String, String> {
    unsafe {
        let mut alg = windows::Win32::Security::Cryptography::BCRYPT_ALG_HANDLE::default();
        BCryptOpenAlgorithmProvider(&mut alg, BCRYPT_SHA256_ALGORITHM, None, Default::default())
            .ok()
            .map_err(|e| format!("BCryptOpenAlgorithmProvider: {e}"))?;
        let mut hash = windows::Win32::Security::Cryptography::BCRYPT_HASH_HANDLE::default();
        let res = (|| -> Result<String, String> {
            BCryptCreateHash(alg, &mut hash, None, None, 0)
                .ok()
                .map_err(|e| format!("BCryptCreateHash: {e}"))?;
            BCryptHashData(hash, data, 0)
                .ok()
                .map_err(|e| format!("BCryptHashData: {e}"))?;
            let mut digest = [0u8; 32];
            BCryptFinishHash(hash, &mut digest, 0)
                .ok()
                .map_err(|e| format!("BCryptFinishHash: {e}"))?;
            let mut hex = String::with_capacity(64);
            for b in digest {
                hex.push_str(&format!("{b:02x}"));
            }
            Ok(hex)
        })();
        if !hash.0.is_null() {
            let _ = BCryptDestroyHash(hash);
        }
        let _ = BCryptCloseAlgorithmProvider(alg, 0);
        res
    }
}

fn http_get(url: &str) -> Result<Vec<u8>, String> {
    unsafe {
        let wurl = wide(url);
        let mut host = [0u16; 256];
        let mut path = [0u16; 2048];
        let mut comp = URL_COMPONENTS {
            dwStructSize: std::mem::size_of::<URL_COMPONENTS>() as u32,
            lpszHostName: windows::core::PWSTR(host.as_mut_ptr()),
            dwHostNameLength: host.len() as u32,
            lpszUrlPath: windows::core::PWSTR(path.as_mut_ptr()),
            dwUrlPathLength: path.len() as u32,
            ..Default::default()
        };
        WinHttpCrackUrl(&wurl[..wurl.len() - 1], 0, &mut comp)
            .map_err(|e| format!("WinHttpCrackUrl: {e}"))?;
        let host_str = String::from_utf16_lossy(&host[..comp.dwHostNameLength as usize]);
        let path_str = String::from_utf16_lossy(&path[..comp.dwUrlPathLength as usize]);
        let agent = wide(&format!("smooth-life/{}", env!("CARGO_PKG_VERSION")));
        let session = WinHttpOpen(
            PCWSTR(agent.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if session.is_null() {
            return Err("WinHttpOpen failed".into());
        }
        let result = (|| -> Result<Vec<u8>, String> {
            let whost = wide(&host_str);
            let conn = WinHttpConnect(session, PCWSTR(whost.as_ptr()), comp.nPort, 0);
            if conn.is_null() {
                return Err("WinHttpConnect failed".into());
            }
            let r = (|| -> Result<Vec<u8>, String> {
                let wpath = wide(&path_str);
                let verb = wide("GET");
                let flags = if url.starts_with("https://") {
                    WINHTTP_FLAG_SECURE
                } else {
                    Default::default()
                };
                let req = WinHttpOpenRequest(
                    conn,
                    PCWSTR(verb.as_ptr()),
                    PCWSTR(wpath.as_ptr()),
                    PCWSTR::null(),
                    PCWSTR::null(),
                    std::ptr::null(),
                    flags,
                );
                if req.is_null() {
                    return Err("WinHttpOpenRequest failed".into());
                }
                let r2 = (|| -> Result<Vec<u8>, String> {
                    let hdrs = wide("Accept: application/vnd.github+json\r\n");
                    WinHttpSendRequest(req, Some(&hdrs[..hdrs.len() - 1]), None, 0, 0, 0)
                        .map_err(|e| format!("WinHttpSendRequest: {e}"))?;
                    WinHttpReceiveResponse(req, std::ptr::null_mut())
                        .map_err(|e| format!("WinHttpReceiveResponse: {e}"))?;
                    let mut status: u32 = 0;
                    let mut slen = std::mem::size_of::<u32>() as u32;
                    WinHttpQueryHeaders(
                        req,
                        WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                        PCWSTR::null(),
                        Some(&mut status as *mut u32 as *mut _),
                        &mut slen,
                        std::ptr::null_mut(),
                    )
                    .map_err(|e| format!("WinHttpQueryHeaders: {e}"))?;
                    if !(200..300).contains(&status) {
                        return Err(format!("HTTP {status} for {url}"));
                    }
                    let mut out = Vec::new();
                    loop {
                        let mut avail: u32 = 0;
                        WinHttpQueryDataAvailable(req, &mut avail)
                            .map_err(|e| format!("WinHttpQueryDataAvailable: {e}"))?;
                        if avail == 0 {
                            break;
                        }
                        let mut chunk = vec![0u8; avail as usize];
                        let mut read: u32 = 0;
                        WinHttpReadData(req, chunk.as_mut_ptr() as *mut _, avail, &mut read)
                            .map_err(|e| format!("WinHttpReadData: {e}"))?;
                        if read == 0 {
                            break;
                        }
                        out.extend_from_slice(&chunk[..read as usize]);
                        if out.len() > 64 * 1024 * 1024 {
                            return Err("download exceeded 64 MB safety limit".into());
                        }
                    }
                    Ok(out)
                })();
                let _ = WinHttpCloseHandle(req);
                r2
            })();
            let _ = WinHttpCloseHandle(conn);
            r
        })();
        let _ = WinHttpCloseHandle(session);
        result
    }
}
