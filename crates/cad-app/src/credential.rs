//! 系统安全凭据存储：MCP Token 与 AI 模型 API Key 不再明文写入 `settings.ini`。
//!
//! - Windows：Credential Manager（advapi32，无第三方依赖）；
//! - macOS：Keychain（通过系统自带 `security` 工具）；
//! - Linux：优先 Secret Service（`secret-tool`），不可用时回退到 `credentials.json`
//!   （`~/.rustcad/credentials.json`，目录 0700、文件 0600，原子写入）；
//! - 其它平台：同样使用权限受限的本地回退文件。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

const SERVICE: &str = "RustCAD";

/// 从系统安全存储读取凭据；不存在或不可用时尝试本地受限回退文件。
pub(crate) fn load_secret(account: &str) -> Option<String> {
    #[cfg(windows)]
    match windows::load(account) {
        Ok(Some(value)) => return Some(value),
        Ok(None) => {}
        Err(error) => tracing::debug!("读取 Windows 凭据失败：{error}"),
    }
    #[cfg(target_os = "macos")]
    match macos::load(account) {
        Ok(Some(value)) => return Some(value),
        Ok(None) => {}
        Err(error) => tracing::debug!("读取 macOS Keychain 凭据失败：{error}"),
    }
    #[cfg(target_os = "linux")]
    match linux::load(account) {
        Ok(Some(value)) => return Some(value),
        Ok(None) => {}
        Err(error) => tracing::debug!("读取 Secret Service 凭据失败：{error}"),
    }
    fallback::load(account)
}

/// 写入凭据到系统安全存储；平台存储不可用时回退到权限受限的本地文件。
pub(crate) fn store_secret(account: &str, value: &str) -> Result<(), String> {
    #[cfg(windows)]
    match windows::store(account, value) {
        Ok(()) => {
            let _ = fallback::delete(account);
            return Ok(());
        }
        Err(error) => {
            tracing::warn!("写入 Windows 凭据管理器失败，改用本地受限存储：{error}");
        }
    }
    #[cfg(target_os = "macos")]
    match macos::store(account, value) {
        Ok(()) => {
            let _ = fallback::delete(account);
            return Ok(());
        }
        Err(error) => {
            tracing::warn!("写入 macOS Keychain 失败，改用本地受限存储：{error}");
        }
    }
    #[cfg(target_os = "linux")]
    match linux::store(account, value) {
        Ok(()) => {
            let _ = fallback::delete(account);
            return Ok(());
        }
        Err(error) => {
            tracing::debug!("Secret Service 不可用，改用本地受限存储：{error}");
        }
    }
    fallback::store(account, value)
}

/// 删除凭据（系统存储与本地回退文件同时清理）。
pub(crate) fn delete_secret(account: &str) -> Result<(), String> {
    #[cfg(windows)]
    let native = windows::delete(account);
    #[cfg(target_os = "macos")]
    let native = macos::delete(account);
    #[cfg(target_os = "linux")]
    let native = linux::delete(account);
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    let native: Result<(), String> = Ok(());
    let fallback = fallback::delete(account);
    native.and(fallback)
}

fn fallback_path() -> Result<PathBuf, String> {
    crate::settings::config_dir()
        .map(|dir| dir.join("credentials.json"))
        .ok_or_else(|| "无法定位 RustCAD 配置目录".to_string())
}

mod fallback {
    use super::*;

    fn read_map(path: &Path) -> HashMap<String, String> {
        let Ok(text) = std::fs::read_to_string(path) else {
            return HashMap::new();
        };
        if text.trim().is_empty() {
            return HashMap::new();
        }
        match serde_json::from_str(&text) {
            Ok(map) => map,
            Err(error) => {
                tracing::warn!("忽略损坏的凭据回退文件 {}：{error}", path.display());
                HashMap::new()
            }
        }
    }

    fn write_map(path: &Path, map: &HashMap<String, String>) -> Result<(), String> {
        let text =
            serde_json::to_string(map).map_err(|error| format!("序列化凭据失败：{error}"))?;
        crate::settings::atomic_write_private(path, &text)
            .map_err(|error| format!("写入凭据文件 {} 失败：{error}", path.display()))
    }

    pub(super) fn load(account: &str) -> Option<String> {
        let path = fallback_path().ok()?;
        read_map(&path)
            .get(account)
            .filter(|value| !value.is_empty())
            .cloned()
    }

    pub(super) fn store(account: &str, value: &str) -> Result<(), String> {
        let path = fallback_path()?;
        let mut map = read_map(&path);
        if value.is_empty() {
            map.remove(account);
        } else {
            map.insert(account.to_string(), value.to_string());
        }
        write_map(&path, &map)
    }

    pub(super) fn delete(account: &str) -> Result<(), String> {
        let path = fallback_path()?;
        let mut map = read_map(&path);
        if map.remove(account).is_none() {
            return Ok(());
        }
        if map.is_empty() {
            match std::fs::remove_file(&path) {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(format!("删除凭据文件 {} 失败：{error}", path.display())),
            }
        } else {
            write_map(&path, &map)
        }
    }
}

#[cfg(windows)]
mod windows {
    use super::SERVICE;
    use std::ffi::c_void;
    use std::ptr;

    const CRED_TYPE_GENERIC: u32 = 1;
    const CRED_PERSIST_LOCAL_MACHINE: u32 = 2;
    const ERROR_NOT_FOUND: i32 = 1168;
    const CRED_MAX_CREDENTIAL_BLOB_SIZE: usize = 2560;

    #[repr(C)]
    struct FileTime {
        low_date_time: u32,
        high_date_time: u32,
    }

    #[repr(C)]
    struct CredentialW {
        flags: u32,
        credential_type: u32,
        target_name: *mut u16,
        comment: *mut u16,
        last_written: FileTime,
        credential_blob_size: u32,
        credential_blob: *mut u8,
        persist: u32,
        attribute_count: u32,
        attributes: *mut c_void,
        target_alias: *mut u16,
        user_name: *mut u16,
    }

    #[link(name = "advapi32")]
    unsafe extern "system" {
        #[link_name = "CredWriteW"]
        fn cred_write_w(credential: *const CredentialW, flags: u32) -> i32;
        #[link_name = "CredReadW"]
        fn cred_read_w(
            target_name: *const u16,
            credential_type: u32,
            flags: u32,
            credential: *mut *mut CredentialW,
        ) -> i32;
        #[link_name = "CredDeleteW"]
        fn cred_delete_w(target_name: *const u16, credential_type: u32, flags: u32) -> i32;
        #[link_name = "CredFree"]
        fn cred_free(buffer: *mut c_void);
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn target_name(account: &str) -> Vec<u16> {
        wide(&format!("{SERVICE}:{account}"))
    }

    fn last_error() -> std::io::Error {
        std::io::Error::last_os_error()
    }

    pub(super) fn load(account: &str) -> Result<Option<String>, String> {
        let target = target_name(account);
        let mut raw: *mut CredentialW = ptr::null_mut();
        let ok = unsafe { cred_read_w(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut raw) };
        if ok == 0 {
            let error = last_error();
            if error.raw_os_error() == Some(ERROR_NOT_FOUND) {
                return Ok(None);
            }
            return Err(error.to_string());
        }
        if raw.is_null() {
            return Ok(None);
        }
        // SAFETY: CredReadW 成功时返回由 CredFree 释放的有效 CREDENTIALW 指针。
        let credential = unsafe { &*raw };
        let bytes = if credential.credential_blob.is_null() || credential.credential_blob_size == 0
        {
            &[][..]
        } else {
            unsafe {
                std::slice::from_raw_parts(
                    credential.credential_blob,
                    credential.credential_blob_size as usize,
                )
            }
        };
        let value = String::from_utf8_lossy(bytes).to_string();
        unsafe { cred_free(raw as *mut c_void) };
        if value.is_empty() {
            Ok(None)
        } else {
            Ok(Some(value))
        }
    }

    pub(super) fn store(account: &str, value: &str) -> Result<(), String> {
        let blob = value.as_bytes();
        if blob.len() > CRED_MAX_CREDENTIAL_BLOB_SIZE {
            return Err(format!(
                "凭据长度 {} 超过 Credential Manager 上限 {} 字节",
                blob.len(),
                CRED_MAX_CREDENTIAL_BLOB_SIZE
            ));
        }
        let mut target = target_name(account);
        let mut user = wide(SERVICE);
        let mut blob = blob.to_vec();
        let credential = CredentialW {
            flags: 0,
            credential_type: CRED_TYPE_GENERIC,
            target_name: target.as_mut_ptr(),
            comment: ptr::null_mut(),
            last_written: FileTime {
                low_date_time: 0,
                high_date_time: 0,
            },
            credential_blob_size: blob.len() as u32,
            credential_blob: if blob.is_empty() {
                ptr::null_mut()
            } else {
                blob.as_mut_ptr()
            },
            persist: CRED_PERSIST_LOCAL_MACHINE,
            attribute_count: 0,
            attributes: ptr::null_mut(),
            target_alias: ptr::null_mut(),
            user_name: user.as_mut_ptr(),
        };
        let ok = unsafe { cred_write_w(&credential, 0) };
        if ok != 0 {
            Ok(())
        } else {
            Err(last_error().to_string())
        }
    }

    pub(super) fn delete(account: &str) -> Result<(), String> {
        let target = target_name(account);
        let ok = unsafe { cred_delete_w(target.as_ptr(), CRED_TYPE_GENERIC, 0) };
        if ok != 0 {
            return Ok(());
        }
        let error = last_error();
        if error.raw_os_error() == Some(ERROR_NOT_FOUND) {
            Ok(())
        } else {
            Err(error.to_string())
        }
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use super::SERVICE;
    use std::process::{Command, Stdio};

    const SECURITY: &str = "/usr/bin/security";

    fn output(args: &[&str]) -> Result<std::process::Output, String> {
        Command::new(SECURITY)
            .args(args)
            .stdin(Stdio::null())
            .output()
            .map_err(|error| format!("无法运行 security：{error}"))
    }

    fn stderr_text(output: &std::process::Output) -> String {
        String::from_utf8_lossy(&output.stderr).trim().to_string()
    }

    fn is_not_found(output: &std::process::Output) -> bool {
        output.status.code() == Some(44)
            || stderr_text(output)
                .to_ascii_lowercase()
                .contains("could not be found")
    }

    pub(super) fn load(account: &str) -> Result<Option<String>, String> {
        let out = output(&["find-generic-password", "-a", account, "-s", SERVICE, "-w"])?;
        if out.status.success() {
            let value = String::from_utf8_lossy(&out.stdout)
                .trim_end_matches(['\r', '\n'])
                .to_string();
            return Ok(if value.is_empty() { None } else { Some(value) });
        }
        if is_not_found(&out) {
            return Ok(None);
        }
        Err(format!(
            "security 退出码 {:?}：{}",
            out.status.code(),
            stderr_text(&out)
        ))
    }

    pub(super) fn store(account: &str, value: &str) -> Result<(), String> {
        let out = output(&[
            "add-generic-password",
            "-U",
            "-a",
            account,
            "-s",
            SERVICE,
            "-w",
            value,
        ])?;
        if out.status.success() {
            Ok(())
        } else {
            Err(format!(
                "security 退出码 {:?}：{}",
                out.status.code(),
                stderr_text(&out)
            ))
        }
    }

    pub(super) fn delete(account: &str) -> Result<(), String> {
        let out = output(&["delete-generic-password", "-a", account, "-s", SERVICE])?;
        if out.status.success() || is_not_found(&out) {
            Ok(())
        } else {
            Err(format!(
                "security 退出码 {:?}：{}",
                out.status.code(),
                stderr_text(&out)
            ))
        }
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::SERVICE;
    use std::io::Write;
    use std::process::{Command, Stdio};

    const SECRET_TOOL: &str = "secret-tool";

    fn attrs<'a>(account: &'a str) -> [&'a str; 4] {
        ["service", SERVICE, "account", account]
    }

    fn stderr_text(output: &std::process::Output) -> String {
        String::from_utf8_lossy(&output.stderr).trim().to_string()
    }

    pub(super) fn load(account: &str) -> Result<Option<String>, String> {
        let details = attrs(account);
        let mut command = Command::new(SECRET_TOOL);
        command
            .arg("lookup")
            .args(details)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let out = command
            .output()
            .map_err(|error| format!("无法运行 secret-tool：{error}"))?;
        if !out.status.success() {
            // 退出码 1 表示未找到；DBus/密钥环未解锁时同样回退本地受限存储。
            return Ok(None);
        }
        let value = String::from_utf8_lossy(&out.stdout)
            .trim_end_matches(['\r', '\n'])
            .to_string();
        Ok(if value.is_empty() { None } else { Some(value) })
    }

    pub(super) fn store(account: &str, value: &str) -> Result<(), String> {
        let details = attrs(account);
        let mut child = Command::new(SECRET_TOOL)
            .arg("store")
            .arg("--label=RustCAD credential")
            .args(details)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("无法运行 secret-tool：{error}"))?;
        let write_result = if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(value.as_bytes())
                .and_then(|_| stdin.flush())
                .map_err(|error| format!("写入 secret-tool 失败：{error}"))
        } else {
            Err("secret-tool 标准输入不可用".to_string())
        };
        let out = child
            .wait_with_output()
            .map_err(|error| format!("等待 secret-tool 失败：{error}"))?;
        if let Err(error) = write_result {
            return Err(error);
        }
        if out.status.success() {
            Ok(())
        } else {
            Err(format!(
                "secret-tool 退出码 {:?}：{}",
                out.status.code(),
                stderr_text(&out)
            ))
        }
    }

    pub(super) fn delete(account: &str) -> Result<(), String> {
        let details = attrs(account);
        let _ = Command::new(SECRET_TOOL)
            .arg("clear")
            .args(details)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        Ok(())
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    #[ignore = "手动验证 Windows Credential Manager 读写（不污染真实用户配置）"]
    fn windows_credential_roundtrip() {
        let account = format!("test_{}", uuid::Uuid::new_v4().simple());
        windows::store(&account, "secret-value").unwrap();
        assert_eq!(
            windows::load(&account).unwrap().as_deref(),
            Some("secret-value")
        );
        windows::delete(&account).unwrap();
        assert!(windows::load(&account).unwrap().is_none());
    }
}
