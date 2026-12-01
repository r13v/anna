use serde::Deserialize;
use sha2::{Digest, Sha256};

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
const INSTALLER_ASSET: &str = "AnnaSetup.exe";
const CHECKSUMS_ASSET: &str = "SHA256SUMS.txt";

#[cfg(windows)]
const RELEASES_API_URL: &str = "https://api.github.com/repos/r13v/anna/releases/latest";
#[cfg(windows)]
const CHECK_INTERVAL_SECS: u64 = 12 * 3600;
#[cfg(windows)]
const MAX_METADATA_BYTES: usize = 512 * 1024;
#[cfg(windows)]
const MAX_INSTALLER_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub version: String,
    pub installer_url: String,
    pub checksums_url: String,
}

#[derive(Deserialize)]
struct GitHubRelease {
    tag_name: String,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

#[derive(Deserialize)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
}

pub fn parse_semver(version: &str) -> Option<(u64, u64, u64)> {
    let clean = version.trim().strip_prefix('v').unwrap_or(version.trim());
    if clean.contains('-') || clean.contains('+') {
        return None;
    }
    let mut parts = clean.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }

    Some((major, minor, patch))
}

pub fn is_newer_version(current: &str, latest: &str) -> bool {
    match (parse_semver(current), parse_semver(latest)) {
        (Some(cur), Some(lat)) => lat > cur,
        _ => false,
    }
}

pub fn parse_release(json: &[u8]) -> Result<ReleaseInfo, String> {
    let release: GitHubRelease =
        serde_json::from_slice(json).map_err(|e| format!("Invalid release metadata: {e}"))?;
    if release.draft || release.prerelease {
        return Err("Latest release is not a stable release.".to_owned());
    }

    let version = release
        .tag_name
        .trim()
        .strip_prefix('v')
        .unwrap_or(release.tag_name.trim())
        .to_owned();
    if parse_semver(&version).is_none() {
        return Err(format!("Unsupported release tag: {}", release.tag_name));
    }

    let installer_url = release
        .assets
        .iter()
        .find(|a| a.name == INSTALLER_ASSET)
        .map(|a| a.browser_download_url.clone())
        .ok_or_else(|| format!("Release is missing {INSTALLER_ASSET}."))?;
    let checksums_url = release
        .assets
        .iter()
        .find(|a| a.name == CHECKSUMS_ASSET)
        .map(|a| a.browser_download_url.clone())
        .ok_or_else(|| format!("Release is missing {CHECKSUMS_ASSET}."))?;
    if !installer_url.starts_with("https://") || !checksums_url.starts_with("https://") {
        return Err("Release asset URLs must use https://.".to_owned());
    }

    Ok(ReleaseInfo {
        version,
        installer_url,
        checksums_url,
    })
}

pub fn find_sha256(sums_text: &str, filename: &str) -> Option<String> {
    for line in sums_text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let (Some(hash), Some(raw_name)) = (parts.next(), parts.next()) else {
            continue;
        };
        let name = raw_name.trim_start_matches('*');
        let is_valid_hex = hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit());
        if is_valid_hex && name == filename {
            return Some(hash.to_ascii_lowercase());
        }
    }

    None
}

pub fn verify_sha256(bytes: &[u8], expected_hex: &str) -> bool {
    let digest = Sha256::digest(bytes);
    let mut actual = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut actual, "{byte:02x}");
    }

    actual == expected_hex.trim().to_ascii_lowercase()
}

#[cfg(windows)]
mod win {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::{Mutex, OnceLock};
    use std::thread;
    use std::time::{SystemTime, UNIX_EPOCH};

    use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
    use windows::Win32::Networking::WinHttp::{
        URL_COMPONENTS, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE,
        WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect,
        WinHttpCrackUrl, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
        WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    };
    use windows::Win32::System::Threading::{
        CREATE_NO_WINDOW, CreateProcessW, PROCESS_INFORMATION, STARTUPINFOW,
    };
    use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
    use windows::core::{PCWSTR, PWSTR};

    use super::{
        CHECK_INTERVAL_SECS, CURRENT_VERSION, INSTALLER_ASSET, MAX_INSTALLER_BYTES,
        MAX_METADATA_BYTES, RELEASES_API_URL, ReleaseInfo, find_sha256, is_newer_version,
        parse_release, verify_sha256,
    };
    use crate::win_util::wide;

    #[derive(Debug, Clone)]
    pub enum UpdateOutcome {
        Available(ReleaseInfo),
        UpToDate,
        Error(String),
    }

    #[derive(Debug, Clone)]
    pub struct UpdateCheckEvent {
        pub manual: bool,
        pub outcome: UpdateOutcome,
    }

    struct WinHttpHandle(*mut std::ffi::c_void);
    impl Drop for WinHttpHandle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let _ = WinHttpCloseHandle(self.0);
                }
            }
        }
    }

    static PENDING_EVENT: OnceLock<Mutex<Option<UpdateCheckEvent>>> = OnceLock::new();
    static PENDING_INSTALL: OnceLock<Mutex<Option<Result<(), String>>>> = OnceLock::new();

    fn event_slot() -> &'static Mutex<Option<UpdateCheckEvent>> {
        PENDING_EVENT.get_or_init(|| Mutex::new(None))
    }

    fn install_slot() -> &'static Mutex<Option<Result<(), String>>> {
        PENDING_INSTALL.get_or_init(|| Mutex::new(None))
    }

    pub fn take_check_event() -> Option<UpdateCheckEvent> {
        event_slot().lock().ok()?.take()
    }

    pub fn take_install_result() -> Option<Result<(), String>> {
        install_slot().lock().ok()?.take()
    }

    pub fn check_in_background(notify_hwnd: HWND, notify_msg: u32, manual: bool) {
        if !manual && !should_auto_check() {
            return;
        }

        let hwnd_raw = notify_hwnd.0 as usize;
        thread::spawn(move || {
            let outcome = match check_latest_release() {
                Ok(Some(info)) => {
                    record_check_time();
                    UpdateOutcome::Available(info)
                }
                Ok(None) => {
                    record_check_time();
                    UpdateOutcome::UpToDate
                }
                Err(error) => UpdateOutcome::Error(error),
            };
            if let Ok(mut guard) = event_slot().lock() {
                *guard = Some(UpdateCheckEvent { manual, outcome });
            }
            let hwnd = HWND(hwnd_raw as *mut _);
            unsafe {
                let _ = PostMessageW(Some(hwnd), notify_msg, WPARAM(0), LPARAM(0));
            }
        });
    }

    pub fn install_in_background(info: ReleaseInfo, notify_hwnd: HWND, notify_msg: u32) {
        let hwnd_raw = notify_hwnd.0 as usize;
        thread::spawn(move || {
            let result = download_and_run_installer(&info);
            if let Ok(mut guard) = install_slot().lock() {
                *guard = Some(result);
            }
            let hwnd = HWND(hwnd_raw as *mut _);
            unsafe {
                let _ = PostMessageW(Some(hwnd), notify_msg, WPARAM(0), LPARAM(0));
            }
        });
    }

    pub fn download_and_run_installer(info: &ReleaseInfo) -> Result<(), String> {
        let sums_bytes = https_get(&info.checksums_url, MAX_METADATA_BYTES)?;
        let sums_text = String::from_utf8(sums_bytes)
            .map_err(|_| "SHA256SUMS.txt is not valid UTF-8.".to_owned())?;
        let expected_hash = find_sha256(&sums_text, INSTALLER_ASSET)
            .ok_or_else(|| format!("{INSTALLER_ASSET} checksum missing from SHA256SUMS.txt."))?;

        let installer_bytes = https_get(&info.installer_url, MAX_INSTALLER_BYTES)?;
        if !verify_sha256(&installer_bytes, &expected_hash) {
            return Err("Downloaded installer failed SHA-256 verification.".to_owned());
        }

        let installer_path = std::env::temp_dir().join(format!("AnnaSetup-{}.exe", info.version));
        fs::write(&installer_path, &installer_bytes)
            .map_err(|e| format!("Could not save installer: {e}"))?;

        let mut cmd = wide(&format!("\"{}\" /S", installer_path.display()));
        let si = STARTUPINFOW {
            cb: std::mem::size_of::<STARTUPINFOW>() as u32,
            ..Default::default()
        };
        let mut pi = PROCESS_INFORMATION::default();
        unsafe {
            CreateProcessW(
                PCWSTR::null(),
                Some(PWSTR(cmd.as_mut_ptr())),
                None,
                None,
                false,
                CREATE_NO_WINDOW,
                None,
                PCWSTR::null(),
                &si,
                &mut pi,
            )
            .map_err(|e| format!("Could not start installer: {e}"))?;
            let _ = CloseHandle(pi.hThread);
            let _ = CloseHandle(pi.hProcess);
        }

        Ok(())
    }

    fn check_latest_release() -> Result<Option<ReleaseInfo>, String> {
        let body = https_get(RELEASES_API_URL, MAX_METADATA_BYTES)?;
        let info = parse_release(&body)?;
        if is_newer_version(CURRENT_VERSION, &info.version) {
            return Ok(Some(info));
        }

        Ok(None)
    }

    fn https_get(url: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
        if !url.starts_with("https://") {
            return Err("Update URL must use https://.".to_owned());
        }

        let wide_url = wide(url);
        let mut host_buf = [0u16; 256];
        let mut path_buf = [0u16; 2048];
        let mut comps = URL_COMPONENTS {
            dwStructSize: std::mem::size_of::<URL_COMPONENTS>() as u32,
            lpszHostName: PWSTR(host_buf.as_mut_ptr()),
            dwHostNameLength: host_buf.len() as u32,
            lpszUrlPath: PWSTR(path_buf.as_mut_ptr()),
            dwUrlPathLength: path_buf.len() as u32,
            ..Default::default()
        };
        unsafe {
            WinHttpCrackUrl(&wide_url[..wide_url.len() - 1], 0, &mut comps)
                .map_err(|_| "Invalid update URL.".to_owned())?;
        }

        let host_len = comps.dwHostNameLength as usize;
        let path_len = comps.dwUrlPathLength as usize;
        let mut host_w = host_buf[..host_len].to_vec();
        host_w.push(0);
        let mut path_w = path_buf[..path_len].to_vec();
        path_w.push(0);

        let ua = wide(&format!("Anna/{CURRENT_VERSION}"));
        let session = WinHttpHandle(unsafe {
            WinHttpOpen(
                PCWSTR(ua.as_ptr()),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            )
        });
        if session.0.is_null() {
            return Err("Could not open HTTP session.".to_owned());
        }

        let connect = WinHttpHandle(unsafe {
            WinHttpConnect(session.0, PCWSTR(host_w.as_ptr()), comps.nPort, 0)
        });
        if connect.0.is_null() {
            return Err("Could not connect to update server.".to_owned());
        }

        let verb = wide("GET");
        let request = WinHttpHandle(unsafe {
            WinHttpOpenRequest(
                connect.0,
                PCWSTR(verb.as_ptr()),
                PCWSTR(path_w.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                WINHTTP_FLAG_SECURE,
            )
        });
        if request.0.is_null() {
            return Err("Could not create update request.".to_owned());
        }

        let headers = wide("Accept: application/vnd.github+json\r\n");
        unsafe {
            WinHttpSendRequest(
                request.0,
                Some(&headers[..headers.len() - 1]),
                None,
                0,
                0,
                0,
            )
            .map_err(|_| "Could not reach GitHub Releases.".to_owned())?;
            WinHttpReceiveResponse(request.0, std::ptr::null_mut())
                .map_err(|_| "No response from GitHub Releases.".to_owned())?;
        }

        let mut status_code: u32 = 0;
        let mut status_size = std::mem::size_of::<u32>() as u32;
        unsafe {
            WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some(&mut status_code as *mut u32 as *mut _),
                &mut status_size,
                std::ptr::null_mut(),
            )
            .map_err(|_| "Could not read HTTP status.".to_owned())?;
        }
        if status_code != 200 {
            return Err(format!("Update server returned HTTP {status_code}."));
        }

        let mut out = Vec::new();
        loop {
            let mut available = 0u32;
            unsafe {
                WinHttpQueryDataAvailable(request.0, &mut available)
                    .map_err(|_| "Failed reading update response.".to_owned())?;
            }
            if available == 0 {
                break;
            }
            if out.len().saturating_add(available as usize) > max_bytes {
                return Err("Update payload exceeds size limit.".to_owned());
            }
            let mut chunk = vec![0u8; available as usize];
            let mut read = 0u32;
            unsafe {
                WinHttpReadData(request.0, chunk.as_mut_ptr() as *mut _, available, &mut read)
                    .map_err(|_| "Failed reading update bytes.".to_owned())?;
            }
            if read == 0 {
                break;
            }
            out.extend_from_slice(&chunk[..read as usize]);
        }

        Ok(out)
    }

    fn stamp_path() -> Option<PathBuf> {
        let base = std::env::var_os("LOCALAPPDATA")?;

        Some(PathBuf::from(base).join("Anna").join("last-update-check"))
    }

    fn now_secs() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    }

    fn should_auto_check() -> bool {
        let Some(path) = stamp_path() else {
            return true;
        };
        let Ok(raw) = fs::read_to_string(path) else {
            return true;
        };
        let Ok(last) = raw.trim().parse::<u64>() else {
            return true;
        };

        now_secs().saturating_sub(last) >= CHECK_INTERVAL_SECS
    }

    fn record_check_time() {
        let Some(path) = stamp_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::write(path, now_secs().to_string());
    }
}

#[cfg(windows)]
pub use win::{
    UpdateOutcome, check_in_background, install_in_background, take_check_event,
    take_install_result,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_comparison_handles_v_prefix_and_prereleases() {
        assert!(parse_semver(CURRENT_VERSION).is_some());
        assert!(is_newer_version("0.1.0", "v0.1.1"));
        assert!(is_newer_version("0.1.0", "0.2.0"));
        assert!(!is_newer_version("0.2.0", "v0.2.0"));
        assert!(!is_newer_version("0.2.0", "v0.1.9"));
        assert!(!is_newer_version("0.1.0", "v0.2.0-rc1"));
    }

    #[test]
    fn release_json_and_sha256_verification() {
        let json = br#"{
            "tag_name": "v0.2.0",
            "draft": false,
            "prerelease": false,
            "assets": [
                {"name": "AnnaSetup.exe", "browser_download_url": "https://example.com/AnnaSetup.exe"},
                {"name": "SHA256SUMS.txt", "browser_download_url": "https://example.com/SHA256SUMS.txt"}
            ]
        }"#;
        let info = parse_release(json).expect("valid release");
        assert_eq!(info.version, "0.2.0");
        assert_eq!(info.installer_url, "https://example.com/AnnaSetup.exe");

        let http_json = br#"{
            "tag_name": "v0.2.0",
            "assets": [
                {"name": "AnnaSetup.exe", "browser_download_url": "http://example.com/AnnaSetup.exe"},
                {"name": "SHA256SUMS.txt", "browser_download_url": "https://example.com/SHA256SUMS.txt"}
            ]
        }"#;
        assert!(parse_release(http_json).is_err());

        let payload = b"anna-installer-bytes";
        let digest = Sha256::digest(payload);
        let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
        let sums = format!("#checksums\n{hex}  AnnaSetup.exe\n");

        let found = find_sha256(&sums, "AnnaSetup.exe").expect("checksum present");
        assert!(verify_sha256(payload, &found));
        assert!(!verify_sha256(b"tampered", &found));
    }
}
