use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

static INSTANCE_MUTEX: Mutex<Option<isize>> = Mutex::new(None);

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

pub(crate) fn pick_open_files_modern_win32(
    title: &str,
    allow_multiple: bool,
    initial_dir: Option<&str>,
) -> Result<Vec<String>, String> {
    use std::ffi::c_void;
    use std::ptr::null_mut;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    #[repr(C)]
    struct ComDlgFilterSpec {
        psz_name: *const u16,
        psz_spec: *const u16,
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
    const FOS_FORCEFILESYSTEM: u32 = 0x0000_0040;
    const FOS_ALLOWMULTISELECT: u32 = 0x0000_0200;
    const FOS_FILEMUSTEXIST: u32 = 0x0000_1000;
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
            return Err(format!("Could not create file dialog (hr=0x{:08X})", hr as u32));
        }

        let vtbl = *(dlg_raw as *const *const *const c_void);
        let release_dlg: extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(*vtbl.add(2));
        let show_fn: extern "system" fn(*mut c_void, isize) -> i32 = std::mem::transmute(*vtbl.add(3));
        let set_file_types_fn: extern "system" fn(*mut c_void, u32, *const ComDlgFilterSpec) -> i32 =
            std::mem::transmute(*vtbl.add(4));
        let set_file_type_index_fn: extern "system" fn(*mut c_void, u32) -> i32 =
            std::mem::transmute(*vtbl.add(5));
        let set_options_fn: extern "system" fn(*mut c_void, u32) -> i32 = std::mem::transmute(*vtbl.add(9));
        let get_options_fn: extern "system" fn(*mut c_void, *mut u32) -> i32 = std::mem::transmute(*vtbl.add(10));
        let set_folder_fn: extern "system" fn(*mut c_void, *mut c_void) -> i32 = std::mem::transmute(*vtbl.add(12));
        let set_title_fn: extern "system" fn(*mut c_void, *const u16) -> i32 = std::mem::transmute(*vtbl.add(17));
        let get_results_fn: extern "system" fn(*mut c_void, *mut *mut c_void) -> i32 =
            std::mem::transmute(*vtbl.add(27));

        let mut opts: u32 = 0;
        let _ = get_options_fn(dlg_raw, &mut opts);
        let mut next_opts = opts | FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST;
        if allow_multiple {
            next_opts |= FOS_ALLOWMULTISELECT;
        }
        let _ = set_options_fn(dlg_raw, next_opts);

        let f1_name: Vec<u16> = "Manga & Proyek (*.png;*.jpg;*.webp;*.yui;*.yuipack;*.cbz;*.zip)\0"
            .encode_utf16()
            .collect();
        let f1_spec: Vec<u16> = "*.png;*.jpg;*.jpeg;*.webp;*.yui;*.yuipack;*.yuchiclean;*.mangaclean;*.cbz;*.zip\0"
            .encode_utf16()
            .collect();
        let f2_name: Vec<u16> = "Semua Berkas (*.*)\0".encode_utf16().collect();
        let f2_spec: Vec<u16> = "*.*\0".encode_utf16().collect();
        let filters = [
            ComDlgFilterSpec {
                psz_name: f1_name.as_ptr(),
                psz_spec: f1_spec.as_ptr(),
            },
            ComDlgFilterSpec {
                psz_name: f2_name.as_ptr(),
                psz_spec: f2_spec.as_ptr(),
            },
        ];
        let _ = set_file_types_fn(dlg_raw, filters.len() as u32, filters.as_ptr());
        let _ = set_file_type_index_fn(dlg_raw, 1);

        let title_w: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
        let _ = set_title_fn(dlg_raw, title_w.as_ptr());

        if let Some(dir) = initial_dir.filter(|d| !d.trim().is_empty()) {
            let dir_path = Path::new(dir);
            let folder_target = if dir_path.is_dir() {
                Some(dir_path)
            } else {
                dir_path.parent().filter(|p| p.is_dir())
            };
            if let Some(folder) = folder_target {
                let dir_w: Vec<u16> = folder
                    .to_string_lossy()
                    .encode_utf16()
                    .chain(std::iter::once(0))
                    .collect();
                let mut item_raw: *mut c_void = null_mut();
                if SHCreateItemFromParsingName(dir_w.as_ptr(), null_mut(), &IID_ISHELL_ITEM, &mut item_raw) >= 0
                    && !item_raw.is_null()
                {
                    let _ = set_folder_fn(dlg_raw, item_raw);
                    let item_vtbl = *(item_raw as *const *const *const c_void);
                    let release_item: extern "system" fn(*mut c_void) -> u32 =
                        std::mem::transmute(*item_vtbl.add(2));
                    release_item(item_raw);
                }
            }
        }

        let show_hr = show_fn(dlg_raw, 0);
        let mut chosen: Vec<String> = Vec::new();
        if show_hr >= 0 {
            let mut arr_raw: *mut c_void = null_mut();
            if get_results_fn(dlg_raw, &mut arr_raw) >= 0 && !arr_raw.is_null() {
                let arr_vtbl = *(arr_raw as *const *const *const c_void);
                let release_arr: extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(*arr_vtbl.add(2));
                let get_count_fn: extern "system" fn(*mut c_void, *mut u32) -> i32 =
                    std::mem::transmute(*arr_vtbl.add(7));
                let get_item_at_fn: extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32 =
                    std::mem::transmute(*arr_vtbl.add(8));
                let mut count: u32 = 0;
                if get_count_fn(arr_raw, &mut count) >= 0 {
                    for idx in 0..count {
                        let mut item_raw: *mut c_void = null_mut();
                        if get_item_at_fn(arr_raw, idx, &mut item_raw) >= 0 && !item_raw.is_null() {
                            let item_vtbl = *(item_raw as *const *const *const c_void);
                            let release_item: extern "system" fn(*mut c_void) -> u32 =
                                std::mem::transmute(*item_vtbl.add(2));
                            let get_name_fn: extern "system" fn(*mut c_void, u32, *mut *mut u16) -> i32 =
                                std::mem::transmute(*item_vtbl.add(5));
                            let mut name_ptr: *mut u16 = null_mut();
                            if get_name_fn(item_raw, SIGDN_FILESYSPATH, &mut name_ptr) >= 0 && !name_ptr.is_null() {
                                let mut len = 0usize;
                                while *name_ptr.add(len) != 0 {
                                    len += 1;
                                }
                                let slice = std::slice::from_raw_parts(name_ptr, len);
                                let path_str = String::from_utf16_lossy(slice).trim().to_string();
                                if !path_str.is_empty() {
                                    chosen.push(path_str);
                                }
                                CoTaskMemFree(name_ptr as *mut c_void);
                            }
                            release_item(item_raw);
                        }
                    }
                }
                release_arr(arr_raw);
            }
        } else if show_hr != HRESULT_CANCELLED {
            release_dlg(dlg_raw);
            if should_uninit {
                CoUninitialize();
            }
            return Err(format!("File dialog error (hr=0x{:08X})", show_hr as u32));
        }

        release_dlg(dlg_raw);
        if should_uninit {
            CoUninitialize();
        }
        Ok(chosen)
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

/// Ensure Windows Explorer displays the custom `.yui` file icon (`yui-file.ico`) in HKCU.
/// Fast, idempotent, requires no elevation, and refreshes Shell icon cache only when updated.
pub(crate) fn ensure_yui_file_association(root: &Path) {
    const HKEY_CURRENT_USER: isize = 0x8000_0001u32 as isize;
    const KEY_READ: u32 = 0x20019;
    const KEY_WRITE: u32 = 0x20006;
    const REG_SZ: u32 = 1;
    const SHCNE_ASSOCCHANGED: i32 = 0x0800_0000;

    #[link(name = "advapi32")]
    extern "system" {
        fn RegOpenKeyExW(
            hkey: isize,
            subkey: *const u16,
            options: u32,
            sam: u32,
            result: *mut isize,
        ) -> i32;
        fn RegCreateKeyExW(
            hkey: isize,
            subkey: *const u16,
            reserved: u32,
            class: *const u16,
            options: u32,
            sam: u32,
            sec: *const core::ffi::c_void,
            result: *mut isize,
            disp: *mut u32,
        ) -> i32;
        fn RegQueryValueExW(
            hkey: isize,
            name: *const u16,
            reserved: *const u32,
            ty: *mut u32,
            data: *mut u8,
            size: *mut u32,
        ) -> i32;
        fn RegSetValueExW(
            hkey: isize,
            name: *const u16,
            reserved: u32,
            ty: u32,
            data: *const u8,
            size: u32,
        ) -> i32;
        fn RegCloseKey(hkey: isize) -> i32;
    }
    #[link(name = "shell32")]
    extern "system" {
        fn SHChangeNotify(event_id: i32, flags: u32, item1: *const core::ffi::c_void, item2: *const core::ffi::c_void);
    }

    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let mut candidates = Vec::new();
    if let Some(dir) = exe.parent() {
        candidates.push(dir.join("icons").join("yui-file.ico"));
        candidates.push(dir.join("resources").join("icons").join("yui-file.ico"));
    }
    candidates.push(root.join("src-tauri").join("icons").join("yui-file.ico"));
    candidates.push(root.join("icons").join("yui-file.ico"));

    let Some(icon_path) = candidates.into_iter().find(|p| p.is_file()) else {
        return;
    };
    let icon_val = format!("\"{}\",0", icon_path.to_string_lossy());
    let cmd_val = format!("\"{}\" \"%1\"", exe.to_string_lossy());

    let to_wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };

    let read_default = |subkey: &str| -> Option<String> {
        let sk = to_wide(subkey);
        let mut hk: isize = 0;
        unsafe {
            if RegOpenKeyExW(HKEY_CURRENT_USER, sk.as_ptr(), 0, KEY_READ, &mut hk) != 0 {
                return None;
            }
            let mut ty: u32 = 0;
            let mut size: u32 = 0;
            let rc = RegQueryValueExW(hk, std::ptr::null(), std::ptr::null(), &mut ty, std::ptr::null_mut(), &mut size);
            if rc != 0 || ty != REG_SZ || size < 2 || size > 4096 {
                RegCloseKey(hk);
                return None;
            }
            let mut buf = vec![0u16; (size as usize) / 2];
            let rc2 = RegQueryValueExW(hk, std::ptr::null(), std::ptr::null(), &mut ty, buf.as_mut_ptr() as *mut u8, &mut size);
            RegCloseKey(hk);
            if rc2 != 0 {
                return None;
            }
            while buf.last() == Some(&0) {
                buf.pop();
            }
            Some(String::from_utf16_lossy(&buf))
        }
    };

    let write_value = |subkey: &str, name: Option<&str>, value: &str| -> bool {
        let sk = to_wide(subkey);
        let nm = name.map(&to_wide);
        let val = to_wide(value);
        let mut hk: isize = 0;
        unsafe {
            if RegCreateKeyExW(
                HKEY_CURRENT_USER,
                sk.as_ptr(),
                0,
                std::ptr::null(),
                0,
                KEY_WRITE,
                std::ptr::null(),
                &mut hk,
                std::ptr::null_mut(),
            ) != 0
            {
                return false;
            }
            let ok = RegSetValueExW(
                hk,
                nm.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
                0,
                REG_SZ,
                val.as_ptr() as *const u8,
                (val.len() * 2) as u32,
            ) == 0;
            RegCloseKey(hk);
            ok
        }
    };

    if read_default(r"Software\Classes\.yui").as_deref() == Some("YuchiVers.yui")
        && read_default(r"Software\Classes\YuchiVers.yui\DefaultIcon").as_deref() == Some(icon_val.as_str())
    {
        return;
    }

    let ok1 = write_value(r"Software\Classes\.yui", None, "YuchiVers.yui");
    let _ = write_value(r"Software\Classes\.yui", Some("Content Type"), "application/x-yuchivers-project");
    let _ = write_value(r"Software\Classes\YuchiVers.yui", None, "YuchiVers Manga Project");
    let ok2 = write_value(r"Software\Classes\YuchiVers.yui\DefaultIcon", None, &icon_val);
    let _ = write_value(r"Software\Classes\YuchiVers.yui\shell\open\command", None, &cmd_val);
    if ok1 && ok2 {
        unsafe {
            SHChangeNotify(SHCNE_ASSOCCHANGED, 0, std::ptr::null(), std::ptr::null());
        }
    }
}
