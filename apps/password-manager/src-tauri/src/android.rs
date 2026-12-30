use jni::{
    JNIEnv,
    objects::{JClass, JString},
    sys::jstring,
};
use std::{path::Path, ptr};

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_aicacia_passwordmanager_UnlockActivity_query(
    mut env: JNIEnv,
    _class: JClass,
    path: JString,
    password: JString,
    target: JString,
    selection: JString,
) -> jstring {
    let mut read = |value: &JString| env.get_string(value).ok().map(String::from);
    let result = (|| {
        let path = read(&path)?;
        let password = read(&password)?;
        let target = read(&target)?;
        let selection = read(&selection)?;
        autofill::query(
            Path::new(&path),
            &password,
            &target,
            (!selection.is_empty()).then_some(selection.as_str()),
        )
    })();
    result
        .and_then(|value| env.new_string(value).ok())
        .map_or(ptr::null_mut(), |value| value.into_raw())
}
