// 同一份文件事务、归档和原生桥，静态库无需 Tauri 或 WebView。
#![allow(dead_code, unused_imports)]
mod cleaner;
mod identities;
mod native;
mod progress;

use serde_json::{json, Value};
use std::ffi::{c_char, CStr, CString};

extern "C" {
    fn ccd_legacy_running() -> i32;
}

fn run(input: &[u8]) -> Result<Value, String> {
    let args: Vec<String> = serde_json::from_slice(input).map_err(|_| "身份参数无效。")?;
    if args == ["version"] {
        return Ok(json!({"abi":1}));
    }
    if unsafe { ccd_legacy_running() } != 0 {
        return Err("请先退出没有共享锁的旧版 CCD Switch，再刷新身份。".into());
    }
    let home = cleaner::identity::root()?;
    let vault = home.join("Library/Application Support/ai.local.requirement-french/identity-vault");
    identities::bridge::execute(&home, &vault, &args)
}

/// 输入须为有效的以零结尾的 JSON 参数数组。返回值只由 ccd_free_v1 释放一次。
#[no_mangle]
pub unsafe extern "C" fn ccd_call_v1(input: *const c_char) -> *mut c_char {
    let result = std::panic::catch_unwind(|| {
        if input.is_null() {
            return Err("缺少身份参数。".to_string());
        }
        run(CStr::from_ptr(input).to_bytes())
    })
    .unwrap_or_else(|_| Err("身份操作中断，请刷新并检查恢复状态。".into()));
    let value = result.unwrap_or_else(|error| json!({"error":error}));
    CString::new(value.to_string()).unwrap().into_raw()
}

#[no_mangle]
pub unsafe extern "C" fn ccd_free_v1(output: *mut c_char) {
    if !output.is_null() {
        drop(CString::from_raw(output));
    }
}
