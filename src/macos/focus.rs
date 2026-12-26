//! Optional focused-app activation based on macism v4.0.0 (see LICENSE).
//! TIS alone can change the menu bar while the focused app still types Latin.
//! Resolve private symbols at runtime so missing symbols, unavailable ports
//! and failed replies can fall back to TIS.
use super::Input;
use core_foundation::{
    base::{CFAllocatorRef, CFType, CFTypeRef, TCFType},
    data::CFData,
    dictionary::{CFDictionary, CFDictionaryRef},
    number::CFNumber,
    propertylist::{
        create_data, create_with_data, kCFPropertyListImmutable, kCFPropertyListXMLFormat_v1_0,
    },
    runloop::kCFRunLoopDefaultMode,
    string::{CFString, CFStringRef},
};
use core_foundation_sys::messageport::{
    CFMessagePortRef, CFMessagePortSendRequest, kCFMessagePortSuccess,
};
use libc::pid_t;
use objc2::{class, msg_send, runtime::AnyObject};
use std::{ptr, sync::Once};

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGSessionCopyCurrentDictionary() -> CFDictionaryRef;
}

// ProcessSerialNumber has two UInt32 fields in MacTypes.h. Darwin Boolean is a byte.
type ProcessSerialNumber = [u32; 2];
type KeyFocus = unsafe extern "C" fn(*mut ProcessSerialNumber, *mut u8) -> i32;
type GetPid = unsafe extern "C" fn(*const ProcessSerialNumber, *mut pid_t) -> i32;
type Flatten = unsafe extern "C" fn(CFTypeRef, *mut CFTypeRef) -> u8;
type RemotePort = unsafe extern "C" fn(CFAllocatorRef, CFStringRef, pid_t) -> CFMessagePortRef;

// Each call supplies a concrete C ABI. Never link private symbols at load time.
macro_rules! symbol {
    ($name:expr, $ty:ty) => {{
        let address = unsafe { libc::dlsym(libc::RTLD_DEFAULT, $name.as_ptr()) };
        if address.is_null() {
            return None;
        }
        unsafe { std::mem::transmute::<*mut libc::c_void, $ty>(address) }
    }};
}

fn focused_pid() -> Option<pid_t> {
    let key_focus = symbol!(c"CPSGetKeyFocusProcess", KeyFocus);
    let get_pid = symbol!(c"GetProcessPID", GetPid);
    // Only initialize NSApplication on the main thread in a Quartz session.
    // CPSGetKeyFocusProcess needs the resulting WindowServer connection.
    let session = unsafe { CGSessionCopyCurrentDictionary() };
    if session.is_null() {
        return None;
    }
    let _session: CFDictionary = unsafe { CFDictionary::wrap_under_create_rule(session) };
    static INITIALIZE: Once = Once::new();
    INITIALIZE.call_once(|| unsafe {
        // NSApplicationActivationPolicyProhibited keeps this CLI from
        // becoming the keyboard target or occupying a Dock slot.
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let _: bool = msg_send![app, setActivationPolicy: 2_isize];
    });
    let mut psn = [0; 2];
    let mut ignored = 0;
    let mut pid = -1;
    let ok = unsafe { key_focus(&mut psn, &mut ignored) == 0 && get_pid(&psn, &mut pid) == 0 };
    (ok && pid > 0).then_some(pid)
}

fn prepare(input: &Input, rex_pid: Option<pid_t>) -> Option<(CFType, CFData)> {
    let flatten = symbol!(c"_CreateFlattenedInputSource", Flatten);
    let remote_port = symbol!(c"CFMessagePortCreatePerProcessRemote", RemotePort);
    let pid = focused_pid()?;
    if rex_pid.is_some_and(|expected| pid != expected) {
        return None;
    }
    let mut flat = ptr::null();
    if unsafe { flatten(input.0.as_CFTypeRef(), &mut flat) } == 0 || flat.is_null() {
        return None;
    }
    let request = CFDictionary::from_CFType_pairs(&[(
        CFString::new("tsmInputSourceSelectedInpSrcKey"),
        unsafe { CFType::wrap_under_create_rule(flat) },
    )]);
    let data = create_data(request.as_CFTypeRef(), kCFPropertyListXMLFormat_v1_0).ok()?;
    let name = CFString::new("com.apple.tsm.portname");
    let port = unsafe { remote_port(ptr::null(), name.as_concrete_TypeRef(), pid) };
    if port.is_null() {
        return None;
    }
    // Retain the Create result for the whole synchronous TSM request.
    Some((unsafe { CFType::wrap_under_create_rule(port.cast()) }, data))
}

pub(super) fn select(
    input: &Input,
    rex_pid: Option<pid_t>,
    check: &dyn Fn() -> anyhow::Result<()>,
) -> anyhow::Result<bool> {
    let Some((port, data)) = prepare(input, rex_pid) else {
        return Ok(false);
    };
    // Cancellation during AppKit startup must also prevent the TIS fallback.
    check()?;
    let mut reply = ptr::null();
    let status = unsafe {
        CFMessagePortSendRequest(
            port.as_CFTypeRef().cast_mut().cast(),
            7,
            data.as_concrete_TypeRef(),
            0.3,
            0.3,
            kCFRunLoopDefaultMode,
            &mut reply,
        )
    };
    let reply = (!reply.is_null()).then(|| unsafe { CFData::wrap_under_create_rule(reply) });
    Ok(status == kCFMessagePortSuccess && reply.is_none_or(accepted))
}

fn accepted(data: CFData) -> bool {
    let Ok((raw, _)) = create_with_data(data, kCFPropertyListImmutable) else {
        return false;
    };
    let Some(dict) = unsafe { CFType::wrap_under_create_rule(raw) }.downcast_into::<CFDictionary>()
    else {
        return false;
    };
    let key = CFString::new("tsmInputModeReplyToServerErrorKey");
    dict.find(key.as_CFTypeRef()).is_none_or(|value| {
        unsafe { CFType::wrap_under_get_rule(*value) }
            .downcast_into::<CFNumber>()
            .and_then(|code| code.to_i32())
            == Some(0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_replies_and_unknown_formats_fall_back_to_tis() {
        let reply = |code| {
            let dict = CFDictionary::from_CFType_pairs(&[(
                CFString::new("tsmInputModeReplyToServerErrorKey"),
                CFNumber::from(code),
            )]);
            create_data(dict.as_CFTypeRef(), kCFPropertyListXMLFormat_v1_0).unwrap()
        };
        assert!(accepted(reply(0)));
        assert!(!accepted(reply(-1)));
        assert!(!accepted(CFData::from_buffer(b"invalid")));
    }
}
