use std::path::PathBuf;
use std::sync::OnceLock;

use parking_lot::Mutex;
use rf3d_core::RawPointerEvent;

/// Pending results pushed back from Android Java/Kotlin Activity (`SAF` file pickers).
#[derive(Clone, Debug)]
pub struct PickerResult {
    pub tag: String,
    pub paths: Vec<PathBuf>,
}

static PENDING_POINTERS: OnceLock<Mutex<Vec<RawPointerEvent>>> = OnceLock::new();
static PENDING_PICKERS: OnceLock<Mutex<Vec<PickerResult>>> = OnceLock::new();

pub fn push_pointer_event(ev: RawPointerEvent) {
    PENDING_POINTERS.get_or_init(|| Mutex::new(Vec::new())).lock().push(ev);
}

pub fn drain_pointer_events() -> Vec<RawPointerEvent> {
    let lock = PENDING_POINTERS.get_or_init(|| Mutex::new(Vec::new()));
    let mut g = lock.lock();
    std::mem::take(&mut *g)
}

pub fn push_picker_result(tag: String, paths: Vec<PathBuf>) {
    PENDING_PICKERS
        .get_or_init(|| Mutex::new(Vec::new()))
        .lock()
        .push(PickerResult { tag, paths });
}

pub fn drain_picker_results() -> Vec<PickerResult> {
    let lock = PENDING_PICKERS.get_or_init(|| Mutex::new(Vec::new()));
    let mut g = lock.lock();
    std::mem::take(&mut *g)
}

#[cfg(target_os = "android")]
pub mod android;

pub fn has_all_files_access() -> bool {
    #[cfg(target_os = "android")]
    {
        return android::has_all_files_access();
    }
    #[cfg(not(target_os = "android"))]
    true
}

pub fn request_all_files_access() {
    #[cfg(target_os = "android")]
    android::request_all_files_access();
}

pub fn launch_open_document(tag: &str, allow_multiple: bool) {
    #[cfg(target_os = "android")]
    android::launch_open_document(tag, allow_multiple);
    #[cfg(not(target_os = "android"))]
    let _ = (tag, allow_multiple);
}

pub fn launch_create_document(tag: &str, suggested_name: &str, mime: &str) {
    #[cfg(target_os = "android")]
    android::launch_create_document(tag, suggested_name, mime);
    #[cfg(not(target_os = "android"))]
    let _ = (tag, suggested_name, mime);
}

pub fn commit_saf_output(path: &std::path::Path) {
    #[cfg(target_os = "android")]
    if let Some(s) = path.to_str() {
        android::commit_saf_output(s);
    }
    #[cfg(not(target_os = "android"))]
    let _ = path;
}

pub fn default_storage_root() -> PathBuf {
    #[cfg(target_os = "android")]
    {
        let ext = PathBuf::from("/storage/emulated/0");
        if ext.exists() {
            return ext;
        }
    }
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}
