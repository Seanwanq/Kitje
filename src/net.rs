//! Plain HTTPS GET through WinINet: uses the system proxy settings and adds no TLS library.

use std::ffi::c_void;

use windows::Win32::Networking::WinInet::{
    HttpQueryInfoW, InternetCloseHandle, InternetOpenUrlW, InternetOpenW, InternetReadFile, InternetSetOptionW,
};
use windows::core::{HSTRING, PCWSTR};

use crate::i18n::{t, tf};

const INTERNET_OPEN_TYPE_PRECONFIG: u32 = 0;
const INTERNET_FLAG_RELOAD: u32 = 0x8000_0000;
const INTERNET_FLAG_NO_CACHE_WRITE: u32 = 0x0400_0000;
const INTERNET_FLAG_NO_UI: u32 = 0x0000_0200;
const INTERNET_OPTION_CONNECT_TIMEOUT: u32 = 2;
const INTERNET_OPTION_SEND_TIMEOUT: u32 = 5;
const INTERNET_OPTION_RECEIVE_TIMEOUT: u32 = 6;
const HTTP_QUERY_STATUS_CODE: u32 = 19;
const HTTP_QUERY_FLAG_NUMBER: u32 = 0x2000_0000;

struct Handle(*mut c_void);

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = InternetCloseHandle(self.0);
            }
        }
    }
}

/// GET `url` and return the body as text. Gives up after `timeout_ms` per step.
pub fn get(url: &str, timeout_ms: u32) -> Result<String, String> {
    unsafe {
        let session = Handle(InternetOpenW(
            &HSTRING::from("Mozilla/5.0 (Windows NT 10.0; Win64; x64) kitje"),
            INTERNET_OPEN_TYPE_PRECONFIG,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ));
        if session.0.is_null() {
            return Err(t("network.no_connection"));
        }
        for opt in [INTERNET_OPTION_CONNECT_TIMEOUT, INTERNET_OPTION_SEND_TIMEOUT, INTERNET_OPTION_RECEIVE_TIMEOUT] {
            let _ = InternetSetOptionW(
                Some(session.0),
                opt,
                Some(&timeout_ms as *const u32 as *const c_void),
                size_of::<u32>() as u32,
            );
        }
        let request = Handle(InternetOpenUrlW(
            session.0,
            &HSTRING::from(url),
            None,
            INTERNET_FLAG_RELOAD | INTERNET_FLAG_NO_CACHE_WRITE | INTERNET_FLAG_NO_UI,
            None,
        ));
        if request.0.is_null() {
            return Err(t("network.request_failed"));
        }
        let mut status = 0u32;
        let mut len = size_of::<u32>() as u32;
        if HttpQueryInfoW(
            request.0,
            HTTP_QUERY_STATUS_CODE | HTTP_QUERY_FLAG_NUMBER,
            Some(&mut status as *mut u32 as *mut c_void),
            &mut len,
            None,
        )
        .is_ok()
            && status >= 400
        {
            return Err(tf("network.status", &[("status", &status.to_string())]));
        }
        let mut body = Vec::new();
        let mut buf = [0u8; 16 * 1024];
        loop {
            let mut read = 0u32;
            if InternetReadFile(request.0, buf.as_mut_ptr() as *mut c_void, buf.len() as u32, &mut read).is_err() {
                return Err(t("network.read_failed"));
            }
            if read == 0 {
                break;
            }
            body.extend_from_slice(&buf[..read as usize]);
            if body.len() > 4 * 1024 * 1024 {
                break;
            }
        }
        Ok(String::from_utf8_lossy(&body).into_owned())
    }
}
