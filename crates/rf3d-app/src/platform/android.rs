use std::path::PathBuf;
use std::sync::OnceLock;

use jni::objects::{Global, JClass, JObject, JString};
use jni::sys::{jboolean, jfloat, jint, jlong};
use jni::JavaVM;
use rf3d_core::{PointerAction, RawPointerEvent, ToolType};

use super::{push_picker_result, push_pointer_event};

static JVM: OnceLock<JavaVM> = OnceLock::new();
static ACTIVITY: OnceLock<Global<JObject<'static>>> = OnceLock::new();

pub fn init_from_android_app(app: &android_activity::AndroidApp) {
    unsafe {
        let vm_ptr = app.vm_as_ptr() as *mut jni::sys::JavaVM;
        if !vm_ptr.is_null() {
            let vm = JavaVM::from_raw(vm_ptr);
            let _ = JVM.set(vm);
        }
        if let Some(vm) = JVM.get() {
            let _ = vm.attach_current_thread(|env| -> jni::errors::Result<()> {
                let act_raw = app.activity_as_ptr() as jni::sys::jobject;
                let obj = JObject::from_raw(env, act_raw);
                if let Ok(glob) = env.new_global_ref(&obj) {
                    let _ = ACTIVITY.set(glob);
                }
                Ok(())
            });
        }
    }
}

pub fn has_all_files_access() -> bool {
    let (Some(vm), Some(act)) = (JVM.get(), ACTIVITY.get()) else {
        return false;
    };
    vm.attach_current_thread(|env| -> jni::errors::Result<bool> {
        let res = env.call_method(
            act.as_obj(),
            jni::jni_str!("hasAllFilesAccess"),
            jni::jni_sig!("()Z"),
            &[],
        )?;
        res.z()
    })
    .unwrap_or(false)
}

pub fn request_all_files_access() {
    let (Some(vm), Some(act)) = (JVM.get(), ACTIVITY.get()) else {
        return;
    };
    let _ = vm.attach_current_thread(|env| -> jni::errors::Result<()> {
        let _ = env.call_method(
            act.as_obj(),
            jni::jni_str!("requestAllFilesAccess"),
            jni::jni_sig!("()V"),
            &[],
        )?;
        Ok(())
    });
}

pub fn launch_open_document(tag: &str, allow_multiple: bool) {
    let (Some(vm), Some(act)) = (JVM.get(), ACTIVITY.get()) else {
        return;
    };
    let tag_owned = tag.to_string();
    let _ = vm.attach_current_thread(|env| -> jni::errors::Result<()> {
        let jtag = env.new_string(&tag_owned)?;
        let _ = env.call_method(
            act.as_obj(),
            jni::jni_str!("launchOpenDocument"),
            jni::jni_sig!("(Ljava/lang/String;Z)V"),
            &[(&jtag).into(), allow_multiple.into()],
        )?;
        Ok(())
    });
}

pub fn launch_create_document(tag: &str, suggested_name: &str, mime: &str) {
    let (Some(vm), Some(act)) = (JVM.get(), ACTIVITY.get()) else {
        return;
    };
    let t = tag.to_string();
    let n = suggested_name.to_string();
    let m = mime.to_string();
    let _ = vm.attach_current_thread(|env| -> jni::errors::Result<()> {
        let jt = env.new_string(&t)?;
        let jn = env.new_string(&n)?;
        let jm = env.new_string(&m)?;
        let _ = env.call_method(
            act.as_obj(),
            jni::jni_str!("launchCreateDocument"),
            jni::jni_sig!("(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V"),
            &[(&jt).into(), (&jn).into(), (&jm).into()],
        )?;
        Ok(())
    });
}

pub fn commit_saf_output(src_path: &str) {
    let (Some(vm), Some(act)) = (JVM.get(), ACTIVITY.get()) else {
        return;
    };
    let p = src_path.to_string();
    let _ = vm.attach_current_thread(|env| -> jni::errors::Result<()> {
        let jp = env.new_string(&p)?;
        let _ = env.call_method(
            act.as_obj(),
            jni::jni_str!("commitSafOutput"),
            jni::jni_sig!("(Ljava/lang/String;)V"),
            &[(&jp).into()],
        )?;
        Ok(())
    });
}

/// Called from `Rf3dActivity.kt` `dispatchTouchEvent` & `onGenericMotionEvent` with exact
/// Android `TOOL_TYPE_STYLUS` / `TOOL_TYPE_ERASER` / `TOOL_TYPE_FINGER`, pressure, and touchMajor.
#[no_mangle]
pub extern "system" fn Java_com_rf3d_app_Rf3dActivity_nativeOnMotionEvent(
    _env: jni::EnvUnowned<'_>,
    _class: JClass<'_>,
    pointer_id: jint,
    tool_type: jint,
    action: jint,
    x: jfloat,
    y: jfloat,
    pressure: jfloat,
    touch_major: jfloat,
    primary_btn: jboolean,
    timestamp_ms: jlong,
) {
    let tt = match tool_type {
        2 => ToolType::Stylus,
        4 => ToolType::Eraser,
        1 => ToolType::Finger,
        3 => ToolType::Mouse,
        _ => ToolType::Unknown,
    };
    let act = match action {
        0 => PointerAction::Down,
        1 => PointerAction::Move,
        2 => PointerAction::Up,
        3 => PointerAction::Cancel,
        _ => PointerAction::Hover,
    };
    push_pointer_event(RawPointerEvent {
        pointer_id,
        tool_type: tt,
        action: act,
        x,
        y,
        pressure,
        touch_major,
        stylus_primary_btn: primary_btn,
        timestamp_ms: timestamp_ms.max(0) as u64,
    });
}

/// Called from `Rf3dActivity.kt` when SAF file picker completes.
#[no_mangle]
pub extern "system" fn Java_com_rf3d_app_Rf3dActivity_nativeOnPickerResult(
    mut env: jni::EnvUnowned<'_>,
    _class: JClass<'_>,
    tag: JString<'_>,
    paths_joined: JString<'_>,
) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        let tag_str = tag.try_to_string(env)?;
        let raw = paths_joined.try_to_string(env)?;
        let paths: Vec<PathBuf> = raw
            .lines()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .collect();
        if !paths.is_empty() {
            push_picker_result(tag_str, paths);
        }
        Ok(())
    });
}
