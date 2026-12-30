//! The Credential Manager. Windows encrypts what is in there for the account of the user.

use std::io::Error;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{ERROR_NOT_FOUND, GetLastError};
use windows_sys::Win32::Security::Credentials::{
    CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW,
    CredWriteW,
};

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// After a call that has failed. It is fine if there is no entry.
fn check() -> Result<(), String> {
    match unsafe { GetLastError() } {
        ERROR_NOT_FOUND => Ok(()),
        code => Err(Error::from_raw_os_error(code as i32).to_string()),
    }
}

pub fn load(name: &str, _account: &str) -> Result<Option<String>, String> {
    let name = wide(name);
    let mut found: *mut CREDENTIALW = null_mut();
    if unsafe { CredReadW(name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut found) } == 0 {
        return check().map(|_| None);
    }
    // Windows gave us this entry, which is there until it is freed.
    let key = unsafe {
        let (start, length) = ((*found).CredentialBlob, (*found).CredentialBlobSize);
        let key = match length {
            0 => vec![],
            _ => std::slice::from_raw_parts(start, length as usize).to_vec(),
        };
        CredFree(found.cast());
        key
    };
    let key = String::from_utf8(key).map_err(|_| "the entry is damaged".to_owned())?;
    Ok(Some(key))
}

pub fn save(name: &str, account: &str, key: &str) -> Result<(), String> {
    let (mut name, mut account, mut key) = (wide(name), wide(account), key.as_bytes().to_vec());
    let entry = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: name.as_mut_ptr(),
        CredentialBlobSize: key.len() as u32,
        CredentialBlob: key.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        UserName: account.as_mut_ptr(),
        Flags: 0,
        Comment: null_mut(),
        LastWritten: Default::default(),
        AttributeCount: 0,
        Attributes: null_mut(),
        TargetAlias: null::<u16>().cast_mut(),
    };
    match unsafe { CredWriteW(&entry, 0) } {
        0 => Err(Error::last_os_error().to_string()),
        _ => Ok(()),
    }
}

pub fn forget(name: &str, _account: &str) -> Result<(), String> {
    let name = wide(name);
    match unsafe { CredDeleteW(name.as_ptr(), CRED_TYPE_GENERIC, 0) } {
        0 => check(),
        _ => Ok(()),
    }
}
