//! The keychain of the user, with the few functions of the system that this needs

use std::ffi::{c_char, c_void};
use std::ptr::{null, null_mut};

const NOT_FOUND: i32 = -25300;

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    fn SecKeychainAddGenericPassword(
        keychain: *const c_void,
        name_length: u32,
        name: *const c_char,
        account_length: u32,
        account: *const c_char,
        length: u32,
        data: *const c_void,
        item: *mut *mut c_void,
    ) -> i32;
    fn SecKeychainFindGenericPassword(
        keychain: *const c_void,
        name_length: u32,
        name: *const c_char,
        account_length: u32,
        account: *const c_char,
        length: *mut u32,
        data: *mut *mut c_void,
        item: *mut *mut c_void,
    ) -> i32;
    fn SecKeychainItemModifyAttributesAndData(
        item: *mut c_void,
        attributes: *const c_void,
        length: u32,
        data: *const c_void,
    ) -> i32;
    fn SecKeychainItemDelete(item: *mut c_void) -> i32;
    fn SecKeychainItemFreeContent(attributes: *mut c_void, data: *mut c_void) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(object: *const c_void);
}

fn check(status: i32) -> Result<(), String> {
    match status {
        0 => Ok(()),
        _ => Err(format!("the keychain answered with {status}")),
    }
}

/// An entry of the keychain
struct Item(*mut c_void);

impl Drop for Item {
    fn drop(&mut self) {
        // It is ours since it was found.
        unsafe { CFRelease(self.0) };
    }
}

fn find(name: &str, account: &str) -> Result<Option<Item>, String> {
    let mut item = null_mut();
    let status = unsafe {
        SecKeychainFindGenericPassword(
            null(),
            name.len() as u32,
            name.as_ptr().cast(),
            account.len() as u32,
            account.as_ptr().cast(),
            null_mut(),
            null_mut(),
            &mut item,
        )
    };
    match status {
        NOT_FOUND => Ok(None),
        _ => check(status).map(|_| Some(Item(item))),
    }
}

pub fn load(name: &str, account: &str) -> Result<Option<String>, String> {
    let (mut length, mut data) = (0, null_mut());
    let status = unsafe {
        SecKeychainFindGenericPassword(
            null(),
            name.len() as u32,
            name.as_ptr().cast(),
            account.len() as u32,
            account.as_ptr().cast(),
            &mut length,
            &mut data,
            null_mut(),
        )
    };
    if status == NOT_FOUND {
        return Ok(None);
    }
    check(status)?;
    if data.is_null() {
        return Ok(Some(String::new()));
    }
    // The system gave us this memory, which is there until it is freed.
    let key = unsafe {
        let key = std::slice::from_raw_parts(data.cast::<u8>(), length as usize).to_vec();
        SecKeychainItemFreeContent(null_mut(), data);
        key
    };
    let key = String::from_utf8(key).map_err(|_| "the entry is damaged".to_owned())?;
    Ok(Some(key))
}

pub fn save(name: &str, account: &str, key: &str) -> Result<(), String> {
    let (length, data) = (key.len() as u32, key.as_ptr().cast());
    if let Some(item) = find(name, account)? {
        let status =
            unsafe { SecKeychainItemModifyAttributesAndData(item.0, null(), length, data) };
        return check(status);
    }
    check(unsafe {
        SecKeychainAddGenericPassword(
            null(),
            name.len() as u32,
            name.as_ptr().cast(),
            account.len() as u32,
            account.as_ptr().cast(),
            length,
            data,
            null_mut(),
        )
    })
}

pub fn forget(name: &str, account: &str) -> Result<(), String> {
    match find(name, account)? {
        Some(item) => check(unsafe { SecKeychainItemDelete(item.0) }),
        None => Ok(()),
    }
}
