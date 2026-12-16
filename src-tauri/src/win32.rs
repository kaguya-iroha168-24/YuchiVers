use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

static INSTANCE_MUTEX: Mutex<Option<isize>> = Mutex::new(None);
static BACKEND_JOB: Mutex<Option<isize>> = Mutex::new(None);

pub(crate) fn assign_child_to_kill_on_close_job(child: &Child) {
    use std::os::windows::io::AsRawHandle;

    #[repr(C)]
    struct IoCounters {
        read_op: u64,
        write_op: u64,
        other_op: u64,
        read_tr: u64,
        write_tr: u64,
        other_tr: u64,
    }
    #[repr(C)]
    struct JobObjectBasicLimitInformation {
        per_process_user_time_limit: i64,
        per_job_user_time_limit: i64,
        limit_flags: u32,
        minimum_working_set_size: usize,
        maximum_working_set_size: usize,
        active_process_limit: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
    }
    #[repr(C)]
    struct JobObjectExtendedLimitInformation {
        basic_limit_information: JobObjectBasicLimitInformation,
        io_info: IoCounters,
        process_memory_limit: usize,
        job_memory_limit: usize,
        peak_process_memory_used: usize,
        peak_job_memory_used: usize,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn CreateJobObjectW(attrs: *const core::ffi::c_void, name: *const u16) -> isize;
        fn SetInformationJobObject(job: isize, class: u32, info: *const core::ffi::c_void, len: u32) -> i32;
        fn AssignProcessToJobObject(job: isize, process: isize) -> i32;
    }

    let job_handle = {
        let Ok(mut guard) = BACKEND_JOB.lock() else { return; };
        if let Some(h) = *guard {
            h
        } else {
            unsafe {
                let h = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if h == 0 {
                    return;
                }
                let mut info: JobObjectExtendedLimitInformation = std::mem::zeroed();
                info.basic_limit_information.limit_flags = 0x2000; // JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
                let _ = SetInformationJobObject(
                    h,
                    9, // JobObjectExtendedLimitInformation
                    &info as *const _ as *const core::ffi::c_void,
                    std::mem::size_of::<JobObjectExtendedLimitInformation>() as u32,
                );
                *guard = Some(h);
                h
            }
        }
    };
    unsafe {
        let _ = AssignProcessToJobObject(job_handle, child.as_raw_handle() as isize);
    }
}

pub(crate) fn query_system_ram_gb() -> (f64, f64, i64) {
    #[repr(C)]
    struct MemoryStatusEx {
        dw_length: u32,
        dw_memory_load: u32,
        ull_total_phys: u64,
        ull_avail_phys: u64,
        ull_total_page_file: u64,
        ull_avail_page_file: u64,
        ull_total_virtual: u64,
        ull_avail_virtual: u64,
        ull_avail_extended_virtual: u64,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalMemoryStatusEx(buf: *mut MemoryStatusEx) -> i32;
    }
    unsafe {
        let mut status: MemoryStatusEx = std::mem::zeroed();
        status.dw_length = std::mem::size_of::<MemoryStatusEx>() as u32;
        if GlobalMemoryStatusEx(&mut status) != 0 && status.ull_total_phys > 0 {
            let total_gb = (status.ull_total_phys as f64 / (1024.0 * 1024.0 * 1024.0) * 10.0).round() / 10.0;
            let used_bytes = status.ull_total_phys.saturating_sub(status.ull_avail_phys);
            let used_gb = (used_bytes as f64 / (1024.0 * 1024.0 * 1024.0) * 10.0).round() / 10.0;
            return (total_gb, used_gb, status.dw_memory_load as i64);
        }
    }
    (0.0, 0.0, 0)
}

pub(crate) fn shell_execute_open(target: &str) -> bool {
    #[link(name = "shell32")]
    extern "system" {
        fn ShellExecuteW(
            hwnd: isize,
            op: *const u16,
            file: *const u16,
            params: *const u16,
            dir: *const u16,
            show_cmd: i32,
        ) -> isize;
    }
    let op_w: Vec<u16> = "open\0".encode_utf16().collect();
    let target_w: Vec<u16> = format!("{target}\0").encode_utf16().collect();
    let rc = unsafe {
        ShellExecuteW(0, op_w.as_ptr(), target_w.as_ptr(), std::ptr::null(), std::ptr::null(), 1)
    };
    rc > 32
}

pub(crate) fn pick_folder_modern_win32(title: &str, initial_dir: Option<&str>) -> Result<Option<String>, String> {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    const CLSID_FILE_OPEN_DIALOG: Guid = Guid {
        data1: 0xDC1C5A9C,
        data2: 0xE88A,
        data3: 0x4DDE,
        data4: [0xA5, 0xA1, 0x60, 0xF8, 0x2A, 0x20, 0xAE, 0xF7],
    };
    const IID_IFILE_OPEN_DIALOG: Guid = Guid {
        data1: 0xD57C7288,
        data2: 0xD4AD,
        data3: 0x4768,
        data4: [0xBE, 0x02, 0x9D, 0x96, 0x95, 0x32, 0xD9, 0x60],
    };
    const IID_ISHELL_ITEM: Guid = Guid {
        data1: 0x43826D1E,
        data2: 0xE718,
        data3: 0x42EE,
        data4: [0xBC, 0x55, 0xA1, 0xE2, 0x61, 0xC3, 0x7B, 0xFE],
    };
    const COINIT_APARTMENTTHREADED: u32 = 0x2;
    const CLSCTX_INPROC_SERVER: u32 = 0x1;
    const FOS_PICKFOLDERS: u32 = 0x0000_0020;
    const FOS_FORCEFILESYSTEM: u32 = 0x0000_0040;
    const SIGDN_FILESYSPATH: u32 = 0x8005_8000;
    const HRESULT_CANCELLED: i32 = 0x8007_04C7u32 as i32;

    #[link(name = "ole32")]
    extern "system" {
        fn CoInitializeEx(reserved: *mut c_void, coinit: u32) -> i32;
        fn CoUninitialize();
        fn CoCreateInstance(
            rclsid: *const Guid,
            outer: *mut c_void,
            clsctx: u32,
            riid: *const Guid,
            out: *mut *mut c_void,
        ) -> i32;
        fn CoTaskMemFree(pv: *mut c_void);
    }
    #[link(name = "shell32")]
    extern "system" {
        fn SHCreateItemFromParsingName(
            path: *const u16,
            bind_ctx: *mut c_void,
            riid: *const Guid,
            out: *mut *mut c_void,
        ) -> i32;
    }

    unsafe {
        let init_hr = CoInitializeEx(null_mut(), COINIT_APARTMENTTHREADED);
        let should_uninit = init_hr >= 0;

        let mut dlg_raw: *mut c_void = null_mut();
        let hr = CoCreateInstance(
            &CLSID_FILE_OPEN_DIALOG,
            null_mut(),
            CLSCTX_INPROC_SERVER,
            &IID_IFILE_OPEN_DIALOG,
            &mut dlg_raw,
        );
        if hr < 0 || dlg_raw.is_null() {
            if should_uninit {
                CoUninitialize();
            }
            return Err(format!("Could not create folder dialog (hr=0x{:08X})", hr as u32));
        }

        let vtbl = *(dlg_raw as *const *const *const c_void);
        let release_dlg: extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(*vtbl.add(2));
        let show_fn: extern "system" fn(*mut c_void, isize) -> i32 = std::mem::transmute(*vtbl.add(3));
        let set_options_fn: extern "system" fn(*mut c_void, u32) -> i32 = std::mem::transmute(*vtbl.add(9));
        let get_options_fn: extern "system" fn(*mut c_void, *mut u32) -> i32 = std::mem::transmute(*vtbl.add(10));
        let set_folder_fn: extern "system" fn(*mut c_void, *mut c_void) -> i32 = std::mem::transmute(*vtbl.add(12));
        let set_title_fn: extern "system" fn(*mut c_void, *const u16) -> i32 = std::mem::transmute(*vtbl.add(17));
        let get_result_fn: extern "system" fn(*mut c_void, *mut *mut c_void) -> i32 = std::mem::transmute(*vtbl.add(20));

        let mut opts: u32 = 0;
        let _ = get_options_fn(dlg_raw, &mut opts);
        let _ = set_options_fn(dlg_raw, opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM);

        let title_w: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
        let _ = set_title_fn(dlg_raw, title_w.as_ptr());

        if let Some(dir) = initial_dir.filter(|d| !d.trim().is_empty() && Path::new(d).is_dir()) {
            let dir_w: Vec<u16> = dir.encode_utf16().chain(std::iter::once(0)).collect();
            let mut item_raw: *mut c_void = null_mut();
            if SHCreateItemFromParsingName(dir_w.as_ptr(), null_mut(), &IID_ISHELL_ITEM, &mut item_raw) >= 0
                && !item_raw.is_null()
            {
                let _ = set_folder_fn(dlg_raw, item_raw);
                let item_vtbl = *(item_raw as *const *const *const c_void);
                let release_item: extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(*item_vtbl.add(2));
                release_item(item_raw);
            }
        }

        let show_hr = show_fn(dlg_raw, 0);
        let mut chosen: Option<String> = None;
        if show_hr >= 0 {
            let mut res_raw: *mut c_void = null_mut();
            if get_result_fn(dlg_raw, &mut res_raw) >= 0 && !res_raw.is_null() {
                let res_vtbl = *(res_raw as *const *const *const c_void);
                let release_res: extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(*res_vtbl.add(2));
                let get_name_fn: extern "system" fn(*mut c_void, u32, *mut *mut u16) -> i32 =
                    std::mem::transmute(*res_vtbl.add(5));
                let mut name_ptr: *mut u16 = null_mut();
                if get_name_fn(res_raw, SIGDN_FILESYSPATH, &mut name_ptr) >= 0 && !name_ptr.is_null() {
                    let mut len = 0usize;
                    while *name_ptr.add(len) != 0 {
                        len += 1;
                    }
                    let slice = std::slice::from_raw_parts(name_ptr, len);
                    let path_str = String::from_utf16_lossy(slice).trim().to_string();
                    if !path_str.is_empty() {
                        chosen = Some(path_str);
                    }
                    CoTaskMemFree(name_ptr as *mut c_void);
                }
                release_res(res_raw);
            }
        } else if show_hr != HRESULT_CANCELLED {
            release_dlg(dlg_raw);
            if should_uninit {
                CoUninitialize();
            }
            return Err(format!("Folder dialog error (hr=0x{:08X})", show_hr as u32));
        }

        let _ = null::<u16>();
        release_dlg(dlg_raw);
        if should_uninit {
            CoUninitialize();
        }
        Ok(chosen)
    }
}

pub(crate) fn current_process_creation_filetime() -> Option<u64> {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> isize;
        fn GetProcessTimes(process: isize, creation: *mut u64, exit: *mut u64, kernel: *mut u64, user: *mut u64) -> i32;
    }
    unsafe {
        let (mut ctime, mut etime, mut ktime, mut utime) = (0u64, 0u64, 0u64, 0u64);
        if GetProcessTimes(GetCurrentProcess(), &mut ctime, &mut etime, &mut ktime, &mut utime) != 0 {
            Some(ctime)
        } else {
            None
        }
    }
}

fn process_image_path(pid: u32) -> Option<PathBuf> {
    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> isize;
        fn QueryFullProcessImageNameW(process: isize, flags: u32, buf: *mut u16, size: *mut u32) -> i32;
        fn CloseHandle(handle: isize) -> i32;
    }
    unsafe {
        let handle = OpenProcess(0x1000, 0, pid);
        if handle == 0 {
            return None;
        }
        let mut buf = [0u16; 1024];
        let mut size = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut size);
        CloseHandle(handle);
        if ok == 0 || size == 0 {
            return None;
        }
        let raw = String::from_utf16_lossy(&buf[..size as usize]);
        std::fs::canonicalize(&raw).ok().or_else(|| Some(PathBuf::from(raw)))
    }
}

pub(crate) fn find_and_focus_same_exe_window() -> (Option<u32>, bool) {
    #[repr(C)]
    struct ProcessEntry32W {
        dw_size: u32,
        cnt_usage: u32,
        th32_process_id: u32,
        th32_default_heap_id: usize,
        th32_module_id: u32,
        cnt_threads: u32,
        th32_parent_process_id: u32,
        pc_pri_class_base: i32,
        dw_flags: u32,
        sz_exe_file: [u16; 260],
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> isize;
        fn Process32FirstW(snapshot: isize, entry: *mut ProcessEntry32W) -> i32;
        fn Process32NextW(snapshot: isize, entry: *mut ProcessEntry32W) -> i32;
        fn CloseHandle(handle: isize) -> i32;
    }
    #[link(name = "user32")]
    extern "system" {
        fn EnumWindows(cb: unsafe extern "system" fn(isize, isize) -> i32, lparam: isize) -> i32;
        fn GetWindowThreadProcessId(hwnd: isize, pid: *mut u32) -> u32;
        fn IsWindowVisible(hwnd: isize) -> i32;
        fn IsWindowEnabled(hwnd: isize) -> i32;
        fn IsIconic(hwnd: isize) -> i32;
        fn ShowWindow(hwnd: isize, cmd: i32) -> i32;
        fn SetForegroundWindow(hwnd: isize) -> i32;
        fn GetClassNameW(hwnd: isize, buf: *mut u16, max: i32) -> i32;
    }
    let self_pid = std::process::id();
    let Some(self_exe) = std::env::current_exe().ok().and_then(|p| std::fs::canonicalize(&p).ok().or(Some(p))) else {
        return (None, false);
    };
    struct WindowProbe {
        self_pid: u32,
        self_exe: PathBuf,
        matched_pid: Option<u32>,
        focused_hwnd: isize,
    }
    unsafe extern "system" fn callback(hwnd: isize, lparam: isize) -> i32 {
        let probe = &mut *(lparam as *mut WindowProbe);
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid != 0 && pid != probe.self_pid && IsWindowVisible(hwnd) != 0 && IsWindowEnabled(hwnd) != 0 {
            let mut cls = [0u16; 64];
            let len = GetClassNameW(hwnd, cls.as_mut_ptr(), cls.len() as i32);
            if len > 0 && String::from_utf16_lossy(&cls[..len as usize]) == "Tauri Window" {
                if process_image_path(pid).as_ref() == Some(&probe.self_exe) {
                    probe.matched_pid = Some(pid);
                    probe.focused_hwnd = hwnd;
                    return 0;
                }
            }
        }
        1
    }
    let mut probe = WindowProbe {
        self_pid,
        self_exe: self_exe.clone(),
        matched_pid: None,
        focused_hwnd: 0,
    };
    unsafe {
        EnumWindows(callback, &mut probe as *mut WindowProbe as isize);
        if probe.focused_hwnd != 0 {
            if IsIconic(probe.focused_hwnd) != 0 {
                let _ = ShowWindow(probe.focused_hwnd, 9); // SW_RESTORE
            }
            let _ = SetForegroundWindow(probe.focused_hwnd);
            return (probe.matched_pid, true);
        }
        let snap = CreateToolhelp32Snapshot(0x00000002, 0);
        if snap != -1 && snap != 0 {
            let mut entry: ProcessEntry32W = std::mem::zeroed();
            entry.dw_size = std::mem::size_of::<ProcessEntry32W>() as u32;
            let mut ok = Process32FirstW(snap, &mut entry);
            while ok != 0 {
                let pid = entry.th32_process_id;
                if pid != 0 && pid != self_pid && process_image_path(pid).as_ref() == Some(&self_exe) {
                    CloseHandle(snap);
                    return (Some(pid), false);
                }
                ok = Process32NextW(snap, &mut entry);
            }
            CloseHandle(snap);
        }
    }
    (None, false)
}

pub(crate) fn acquire_instance_mutex(root: &Path) -> bool {
    #[link(name = "kernel32")]
    extern "system" {
        fn CreateMutexW(attrs: *const core::ffi::c_void, initial_owner: i32, name: *const u16) -> isize;
        fn WaitForSingleObject(handle: isize, milliseconds: u32) -> u32;
        fn CloseHandle(handle: isize) -> i32;
    }
    let canon = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let key = canon.to_string_lossy().to_lowercase();
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in key.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    let mut wide_name: Vec<u16> = format!("Local\\YuchiVersLabsYuchiClean_{hash:016x}").encode_utf16().collect();
    wide_name.push(0);
    unsafe {
        let handle = CreateMutexW(std::ptr::null(), 0, wide_name.as_ptr());
        if handle == 0 {
            return true;
        }
        let wait = WaitForSingleObject(handle, 400);
        if wait == 0x00000000 || wait == 0x00000080 {
            if let Ok(mut guard) = INSTANCE_MUTEX.lock() {
                *guard = Some(handle);
            }
            true
        } else {
            CloseHandle(handle);
            false
        }
    }
}

pub(crate) fn release_instance_mutex() {
    #[link(name = "kernel32")]
    extern "system" {
        fn ReleaseMutex(handle: isize) -> i32;
        fn CloseHandle(handle: isize) -> i32;
    }
    if let Ok(mut guard) = INSTANCE_MUTEX.lock() {
        if let Some(handle) = guard.take() {
            unsafe {
                let _ = ReleaseMutex(handle);
                let _ = CloseHandle(handle);
            }
        }
    }
}

pub(crate) fn record_and_notify_startup_guard(
    root: &Path,
    status: &str,
    reason: &str,
    existing_pid: Option<u32>,
    focused: bool,
    message: &str,
) {
    let cache = root.join(".cache");
    let _ = std::fs::create_dir_all(&cache);
    let ts = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let report = serde_json::json!({
        "status": status,
        "reason": reason,
        "existingPid": existing_pid,
        "focusedExistingWindow": focused,
        "guardedPid": std::process::id(),
        "message": message,
        "timestampMs": ts,
    });
    let _ = std::fs::write(
        cache.join("startup-guard.json"),
        serde_json::to_string_pretty(&report).unwrap_or_default(),
    );
    eprintln!("[YuchiVers Startup Guard] {message}");
    if !focused && std::env::var("YUCHI_SUPPRESS_STARTUP_DIALOG").ok().as_deref() != Some("1") {
        #[link(name = "user32")]
        extern "system" {
            fn MessageBoxTimeoutW(
                hwnd: isize,
                text: *const u16,
                caption: *const u16,
                utype: u32,
                wlanguage: u16,
                milliseconds: u32,
            ) -> i32;
        }
        let mut text_w: Vec<u16> = message.encode_utf16().collect();
        text_w.push(0);
        let mut title_w: Vec<u16> = "YuchiVers".encode_utf16().collect();
        title_w.push(0);
        unsafe {
            // MB_OK (0) | MB_ICONINFORMATION (0x40) | MB_SETFOREGROUND (0x10000)
            let _ = MessageBoxTimeoutW(0, text_w.as_ptr(), title_w.as_ptr(), 0x00010040, 0, 2500);
        }
    }
}
