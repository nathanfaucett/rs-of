use std::{
    ffi::{CStr, CString, c_char},
    path::Path,
    ptr,
};

/// # Safety
/// All inputs must be valid C strings for this call. Only selection may be null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn provider_query(
    path: *const c_char,
    password: *const c_char,
    target: *const c_char,
    selection: *const c_char,
) -> *mut c_char {
    let query = || {
        let read = |value| unsafe { CStr::from_ptr(value) }.to_str().ok();
        let selected = if selection.is_null() {
            None
        } else {
            Some(read(selection)?)
        };
        let result = autofill::query(
            Path::new(read(path)?),
            read(password)?,
            read(target)?,
            selected,
        )?;
        CString::new(result).ok()
    };
    query().map_or(ptr::null_mut(), CString::into_raw)
}

/// # Safety
/// Pass a non-null result of provider_query exactly once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn provider_free(result: *mut c_char) {
    drop(unsafe { CString::from_raw(result) });
}
