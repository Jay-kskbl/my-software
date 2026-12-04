//! Windows 平台能力。
//!
//! 为降低「在没有编译器的环境里写 Win32 绑定」的风险，这里用手写的 `extern "system"` 声明
//! 直接链接系统 DLL（签名与 Windows SDK 头文件一致），没有引入 `windows` crate。
//! 计划 §4.1 写的是 `windows` crate；M0 在 Windows 上实机编译通过后可换回，行为不变。
//!
//! - DPAPI：`CryptProtectData` / `CryptUnprotectData`（当前用户范围，附加固定熵做域隔离）；
//! - 系统事件：隐藏的顶层窗口接收 `WM_POWERBROADCAST`（唤醒）与 `WM_WTSSESSION_CHANGE`（锁屏 / 解锁）；
//!   消息专用窗口（HWND_MESSAGE）收不到广播消息，所以用不可见的顶层窗口；
//! - 勿扰：`SHQueryUserNotificationState`（全屏 D3D、演示模式、安静时段）。

use super::SystemEvent;
use crate::engine;
use diary_core::envelope::KeyProtector;
use diary_core::CoreError;
use std::ffi::c_void;
use std::ptr;
use std::sync::{Arc, OnceLock};
use tauri::AppHandle;
use zeroize::Zeroizing;

// ---------------------------------------------------------------- DPAPI

#[repr(C)]
struct DataBlob {
    cb_data: u32,
    pb_data: *mut u8,
}

const CRYPTPROTECT_UI_FORBIDDEN: u32 = 0x1;
/// 附加熵：把包裹结果绑定到本程序，其他程序即使同账户也要知道这串值才能解开。
const ENTROPY: &[u8] = b"MyDiary/K/v1";

#[link(name = "crypt32")]
extern "system" {
    fn CryptProtectData(
        p_data_in: *const DataBlob,
        sz_data_descr: *const u16,
        p_optional_entropy: *const DataBlob,
        pv_reserved: *mut c_void,
        p_prompt_struct: *mut c_void,
        dw_flags: u32,
        p_data_out: *mut DataBlob,
    ) -> i32;
    fn CryptUnprotectData(
        p_data_in: *const DataBlob,
        ppsz_data_descr: *mut *mut u16,
        p_optional_entropy: *const DataBlob,
        pv_reserved: *mut c_void,
        p_prompt_struct: *mut c_void,
        dw_flags: u32,
        p_data_out: *mut DataBlob,
    ) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn LocalFree(h_mem: *mut c_void) -> *mut c_void;
    fn GetLastError() -> u32;
    fn GetModuleHandleW(lp_module_name: *const u16) -> *mut c_void;
    fn GetProcAddress(
        h_module: *mut c_void,
        lp_proc_name: *const std::ffi::c_char,
    ) -> *const c_void;
}

fn blob(data: &[u8]) -> DataBlob {
    DataBlob {
        cb_data: data.len() as u32,
        pb_data: data.as_ptr() as *mut u8,
    }
}

/// 当前 Windows 用户范围的 DPAPI。
pub struct Dpapi;

impl KeyProtector for Dpapi {
    fn protect(&self, data: &[u8]) -> diary_core::Result<Vec<u8>> {
        let input = blob(data);
        let entropy = blob(ENTROPY);
        let mut out = DataBlob {
            cb_data: 0,
            pb_data: ptr::null_mut(),
        };
        // SAFETY: 输入缓冲在调用期间有效；输出由系统分配，复制后用 LocalFree 释放。
        unsafe {
            let ok = CryptProtectData(
                &input,
                ptr::null(),
                &entropy,
                ptr::null_mut(),
                ptr::null_mut(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            );
            if ok == 0 || out.pb_data.is_null() {
                return Err(CoreError::Protector(format!(
                    "CryptProtectData 失败（{}）",
                    GetLastError()
                )));
            }
            let bytes = std::slice::from_raw_parts(out.pb_data, out.cb_data as usize).to_vec();
            LocalFree(out.pb_data as *mut c_void);
            Ok(bytes)
        }
    }

    fn unprotect(&self, data: &[u8]) -> diary_core::Result<Zeroizing<Vec<u8>>> {
        let input = blob(data);
        let entropy = blob(ENTROPY);
        let mut out = DataBlob {
            cb_data: 0,
            pb_data: ptr::null_mut(),
        };
        // SAFETY: 同上；明文复制出来后先把系统缓冲清零再释放。
        unsafe {
            let ok = CryptUnprotectData(
                &input,
                ptr::null_mut(),
                &entropy,
                ptr::null_mut(),
                ptr::null_mut(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            );
            if ok == 0 || out.pb_data.is_null() {
                return Err(CoreError::Protector(format!(
                    "CryptUnprotectData 失败（{}）",
                    GetLastError()
                )));
            }
            let len = out.cb_data as usize;
            let plain = Zeroizing::new(std::slice::from_raw_parts(out.pb_data, len).to_vec());
            ptr::write_bytes(out.pb_data, 0, len);
            LocalFree(out.pb_data as *mut c_void);
            Ok(plain)
        }
    }
}

pub fn protector() -> Option<Arc<dyn KeyProtector>> {
    Some(Arc::new(Dpapi))
}

// ---------------------------------------------------------------- 勿扰检测

#[link(name = "shell32")]
extern "system" {
    fn SHQueryUserNotificationState(pquns: *mut i32) -> i32;
}

const QUNS_BUSY: i32 = 2;
const QUNS_RUNNING_D3D_FULL_SCREEN: i32 = 3;
const QUNS_PRESENTATION_MODE: i32 = 4;
const QUNS_QUIET_TIME: i32 = 6;

/// `WNF_SHEL_QUIETHOURS_ACTIVE_PROFILE_CHANGED`：Windows 10 专注助手 / Windows 11 勿扰状态。
/// 返回值 0 = 关闭，1 = 仅优先通知 / 勿扰，2 = 仅闹钟。
const WNF_SHEL_QUIETHOURS_ACTIVE_PROFILE_CHANGED: [u32; 2] = [0xA3BF_1C75, 0x0D83_063E];

type NtQueryWnfStateDataFn = unsafe extern "system" fn(
    state_name: *const [u32; 2],
    type_id: *const c_void,
    explicit_scope: *const c_void,
    change_stamp: *mut u32,
    buffer: *mut c_void,
    buffer_size: *mut u32,
) -> i32;

/// 查询 Windows 10/11「勿扰 / 专注助手」是否开启；接口不可用或失败时保守返回 false。
fn focus_assist_active() -> bool {
    let ntdll = wide("ntdll.dll");
    // SAFETY: GetModuleHandleW / GetProcAddress 参数均以 NUL 结尾；函数签名与 ntdll 导出一致。
    unsafe {
        let h = GetModuleHandleW(ntdll.as_ptr());
        if h.is_null() {
            return false;
        }
        let proc = GetProcAddress(h, c"NtQueryWnfStateData".as_ptr());
        if proc.is_null() {
            return false;
        }
        let query: NtQueryWnfStateDataFn =
            std::mem::transmute::<*const c_void, NtQueryWnfStateDataFn>(proc);
        let mut stamp: u32 = 0;
        let mut profile: u32 = 0;
        let mut size: u32 = std::mem::size_of::<u32>() as u32;
        let status = query(
            &WNF_SHEL_QUIETHOURS_ACTIVE_PROFILE_CHANGED,
            ptr::null(),
            ptr::null(),
            &mut stamp,
            (&mut profile as *mut u32).cast::<c_void>(),
            &mut size,
        );
        // 【审查修改 2026-12-04】原为 `profile != 0`。
        // 原因：NtQueryWnfStateData 与该 WNF 状态名都不是公开文档接口，不同 Windows 版本
        // 可能改动数据布局；若读到 0/1/2 以外的值，说明布局已不是我们认识的样子，
        // 此时按「不忙」处理（照常弹提醒），而不是把未知值当成勿扰而一直压住提醒。
        // 风险取舍：最坏情况是勿扰时仍弹提醒（可见、可关），优于提醒被永久静默。
        // 待 Windows 10 / 11 实机核对（to-test.md SY-06），未测试（Not Tested）。
        status >= 0
            && size == std::mem::size_of::<u32>() as u32
            && matches!(profile, 1 | 2)
    }
}

/// 全屏应用、D3D 全屏、演示模式、安静时段、Windows 勿扰 / 专注助手 → 不弹提醒（§3.4.2）。
/// 查询失败按「不忙」处理。
pub fn busy() -> bool {
    let mut state: i32 = 0;
    // SAFETY: 传入有效的输出指针。
    let hr = unsafe { SHQueryUserNotificationState(&mut state) };
    if hr == 0
        && matches!(
            state,
            QUNS_BUSY | QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE | QUNS_QUIET_TIME
        )
    {
        return true;
    }
    focus_assist_active()
}

// ---------------------------------------------------------------- 电源 / 会话事件

type Hwnd = *mut c_void;
type WndProc = unsafe extern "system" fn(Hwnd, u32, usize, isize) -> isize;

#[repr(C)]
struct WndClassExW {
    cb_size: u32,
    style: u32,
    lpfn_wnd_proc: Option<WndProc>,
    cb_cls_extra: i32,
    cb_wnd_extra: i32,
    h_instance: *mut c_void,
    h_icon: *mut c_void,
    h_cursor: *mut c_void,
    hbr_background: *mut c_void,
    lpsz_menu_name: *const u16,
    lpsz_class_name: *const u16,
    h_icon_sm: *mut c_void,
}

/// MSG；末尾多留 4 字节余量（新版 SDK 在某些配置下有 lPrivate 字段）。
#[repr(C)]
struct Msg {
    hwnd: Hwnd,
    message: u32,
    w_param: usize,
    l_param: isize,
    time: u32,
    pt_x: i32,
    pt_y: i32,
    _private: u32,
}

#[link(name = "user32")]
extern "system" {
    fn RegisterClassExW(lpwcx: *const WndClassExW) -> u16;
    fn CreateWindowExW(
        dw_ex_style: u32,
        lp_class_name: *const u16,
        lp_window_name: *const u16,
        dw_style: u32,
        x: i32,
        y: i32,
        n_width: i32,
        n_height: i32,
        h_wnd_parent: Hwnd,
        h_menu: *mut c_void,
        h_instance: *mut c_void,
        lp_param: *mut c_void,
    ) -> Hwnd;
    fn DefWindowProcW(hwnd: Hwnd, msg: u32, w_param: usize, l_param: isize) -> isize;
    fn GetMessageW(
        lp_msg: *mut Msg,
        hwnd: Hwnd,
        w_msg_filter_min: u32,
        w_msg_filter_max: u32,
    ) -> i32;
    fn TranslateMessage(lp_msg: *const Msg) -> i32;
    fn DispatchMessageW(lp_msg: *const Msg) -> isize;
}

#[link(name = "wtsapi32")]
extern "system" {
    fn WTSRegisterSessionNotification(hwnd: Hwnd, dw_flags: u32) -> i32;
}

const WM_POWERBROADCAST: u32 = 0x0218;
const PBT_APMRESUMESUSPEND: usize = 0x0007;
const PBT_APMRESUMEAUTOMATIC: usize = 0x0012;
const WM_WTSSESSION_CHANGE: u32 = 0x02B1;
const WTS_SESSION_LOCK: usize = 0x7;
const WTS_SESSION_UNLOCK: usize = 0x8;
const NOTIFY_FOR_THIS_SESSION: u32 = 0;
const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
const WS_POPUP: u32 = 0x8000_0000;

static EVENTS_APP: OnceLock<AppHandle> = OnceLock::new();

unsafe extern "system" fn wnd_proc(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> isize {
    match msg {
        WM_POWERBROADCAST => {
            if wparam == PBT_APMRESUMEAUTOMATIC || wparam == PBT_APMRESUMESUSPEND {
                if let Some(app) = EVENTS_APP.get() {
                    engine::on_system_event(app, SystemEvent::Resume);
                }
            }
            1
        }
        WM_WTSSESSION_CHANGE => {
            if let Some(app) = EVENTS_APP.get() {
                match wparam {
                    WTS_SESSION_LOCK => engine::on_system_event(app, SystemEvent::SessionLock),
                    WTS_SESSION_UNLOCK => engine::on_system_event(app, SystemEvent::SessionUnlock),
                    _ => {}
                }
            }
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 在专用线程上创建隐藏窗口并运行消息循环。
pub fn start_system_events(app: AppHandle) {
    if EVENTS_APP.set(app).is_err() {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("diary-sysevents".into())
        .spawn(|| unsafe { run_event_window() });
}

unsafe fn run_event_window() {
    let class = wide("MyDiarySystemEvents");
    let hinstance = GetModuleHandleW(ptr::null());
    let wc = WndClassExW {
        cb_size: std::mem::size_of::<WndClassExW>() as u32,
        style: 0,
        lpfn_wnd_proc: Some(wnd_proc),
        cb_cls_extra: 0,
        cb_wnd_extra: 0,
        h_instance: hinstance,
        h_icon: ptr::null_mut(),
        h_cursor: ptr::null_mut(),
        hbr_background: ptr::null_mut(),
        lpsz_menu_name: ptr::null(),
        lpsz_class_name: class.as_ptr(),
        h_icon_sm: ptr::null_mut(),
    };
    if RegisterClassExW(&wc) == 0 {
        eprintln!("[platform] RegisterClassExW 失败（{}）", GetLastError());
        return;
    }
    let hwnd = CreateWindowExW(
        WS_EX_TOOLWINDOW,
        class.as_ptr(),
        class.as_ptr(),
        WS_POPUP,
        0,
        0,
        0,
        0,
        ptr::null_mut(),
        ptr::null_mut(),
        hinstance,
        ptr::null_mut(),
    );
    if hwnd.is_null() {
        eprintln!("[platform] CreateWindowExW 失败（{}）", GetLastError());
        return;
    }
    if WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) == 0 {
        eprintln!(
            "[platform] 会话通知注册失败（{}），Win+L 落锁不可用",
            GetLastError()
        );
    }
    let mut msg: Msg = std::mem::zeroed();
    while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
}
