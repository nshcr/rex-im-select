//! The macOS backend runs on the main thread in the user's GUI session.
//! Re-read the enabled sources on each request, including after a layout change.
mod focus;

use crate::{
    engine::Backend,
    model::{Source, SourceKind},
};
use anyhow::{Context, Result, bail, ensure};
use core_foundation::{
    array::{CFArray, CFArrayRef},
    base::{CFType, CFTypeRef, TCFType},
    boolean::CFBoolean,
    dictionary::{CFDictionary, CFDictionaryRef},
    runloop::{CFRunLoop, kCFRunLoopDefaultMode},
    string::{CFString, CFStringRef},
};
use objc2::{MainThreadMarker, rc::autoreleasepool};
use std::time::{Duration, Instant};

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn TISCopyCurrentKeyboardInputSource() -> CFTypeRef;
    fn TISCopyCurrentASCIICapableKeyboardLayoutInputSource() -> CFTypeRef;
    fn TISCreateInputSourceList(filter: CFDictionaryRef, include_all: u8) -> CFArrayRef;
    fn TISGetInputSourceProperty(source: CFTypeRef, key: CFStringRef) -> CFTypeRef;
    fn TISSelectInputSource(source: CFTypeRef) -> i32;

    static kTISPropertyInputSourceID: CFStringRef;
    static kTISPropertyLocalizedName: CFStringRef;
    static kTISPropertyInputSourceCategory: CFStringRef;
    static kTISCategoryKeyboardInputSource: CFStringRef;
    static kTISPropertyInputSourceType: CFStringRef;
    static kTISTypeKeyboardLayout: CFStringRef;
    static kTISTypeKeyboardInputMode: CFStringRef;
    static kTISTypeKeyboardInputMethodWithoutModes: CFStringRef;
    static kTISTypeKeyboardInputMethodModeEnabled: CFStringRef;
    static kTISPropertyInputSourceIsASCIICapable: CFStringRef;
    static kTISPropertyInputSourceIsSelectCapable: CFStringRef;
    static kTISPropertyInputSourceLanguages: CFStringRef;
}

/// One instance per invocation. Validation and selection share the same
/// retained TIS objects, without caching settings across requests.
#[derive(Default)]
pub struct Mac {
    inputs: Vec<Input>,
    rex_pid: Option<i32>,
}

impl Mac {
    pub fn for_rex(pid: i32) -> Result<Self> {
        check_focus(pid)?;
        Ok(Self {
            rex_pid: Some(pid),
            ..Self::default()
        })
    }

    fn inputs(&mut self) -> Result<&[Input]> {
        if self.inputs.is_empty() {
            self.inputs = Input::enabled()?;
        }
        Ok(&self.inputs)
    }
}

fn check_focus(pid: i32) -> Result<()> {
    // Process focus changes queued while the pipe was idle or TSM was busy.
    request(|| {
        ensure!(
            foreground_rex() == Some(pid),
            "the expected Rex app is no longer in the foreground"
        );
        Ok(())
    })
}

/// Identify the actual keyboard app before resolving a Rex pane. A remote
/// shell on a headless Mac may have no foreground application.
pub fn foreground_rex() -> Option<i32> {
    use objc2::{class, msg_send, runtime::AnyObject};
    autoreleasepool(|_| {
        // SAFETY: AppKit property getters on the CLI main thread.
        let pid: i32 = unsafe {
            let ws: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
            let app: *mut AnyObject = msg_send![ws, frontmostApplication];
            if app.is_null() {
                return None;
            }
            msg_send![app, processIdentifier]
        };
        is_rex(pid).then_some(pid)
    })
}

pub fn is_rex(pid: i32) -> bool {
    let mut path = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: proc_pidpath is bounded by the supplied array size.
    let n = unsafe { libc::proc_pidpath(pid, path.as_mut_ptr().cast(), path.len() as u32) };
    n > 0 && path[..n as usize].ends_with(b".app/Contents/MacOS/Rex")
}

struct Input(CFType);

fn classify(ty: &CFString, ascii: bool) -> SourceKind {
    // Compare CF values rather than assuming pointer identity. IMEs such
    // as Telex may advertise ASCII support while composing ordinary keys.
    let is = |value: CFStringRef| unsafe {
        core_foundation_sys::base::CFEqual(ty.as_CFTypeRef(), value.cast()) != 0
    };
    // SAFETY: TIS exports these string constants for the lifetime of the process.
    unsafe {
        if is(kTISTypeKeyboardLayout) {
            if ascii {
                SourceKind::AsciiLayout
            } else {
                SourceKind::NonAsciiLayout
            }
        } else if is(kTISTypeKeyboardInputMode)
            || is(kTISTypeKeyboardInputMethodWithoutModes)
            || is(kTISTypeKeyboardInputMethodModeEnabled)
        {
            SourceKind::InputMethod
        } else {
            SourceKind::Unknown
        }
    }
}

impl Input {
    fn current_id() -> Result<String> {
        // Copy returns an owned TISInputSourceRef, or null outside a GUI session.
        let raw = unsafe { TISCopyCurrentKeyboardInputSource() };
        ensure!(
            !raw.is_null(),
            "macOS has no current keyboard input source. Run in a logged-in GUI session"
        );
        Self(unsafe { CFType::wrap_under_create_rule(raw) }).id()
    }

    fn enabled() -> Result<Vec<Self>> {
        // Filter out parent input methods, palettes, ink and disabled layouts.
        let filter = unsafe {
            CFDictionary::from_CFType_pairs(&[
                (
                    CFString::wrap_under_get_rule(kTISPropertyInputSourceCategory),
                    CFString::wrap_under_get_rule(kTISCategoryKeyboardInputSource).into_CFType(),
                ),
                (
                    CFString::wrap_under_get_rule(kTISPropertyInputSourceIsSelectCapable),
                    CFBoolean::true_value().into_CFType(),
                ),
            ])
        };
        let raw = unsafe { TISCreateInputSourceList(filter.as_concrete_TypeRef(), 0) };
        ensure!(
            !raw.is_null(),
            "macOS could not enumerate keyboard input sources"
        );
        // Create transfers the array; retain the TIS objects before releasing it.
        let array = unsafe { CFArray::<CFType>::wrap_under_create_rule(raw) };
        Ok(array.iter().map(|item| Self(item.as_CFType())).collect())
    }

    fn property(&self, key: CFStringRef) -> Option<CFType> {
        // Only CF-valued keys declared above are used; Get returns a borrowed value.
        let value = unsafe { TISGetInputSourceProperty(self.0.as_CFTypeRef(), key) };
        (!value.is_null()).then(|| unsafe { CFType::wrap_under_get_rule(value) })
    }

    fn text(&self, key: CFStringRef) -> Option<String> {
        Some(self.property(key)?.downcast_into::<CFString>()?.to_string())
    }

    fn id(&self) -> Result<String> {
        self.text(unsafe { kTISPropertyInputSourceID })
            .filter(|id| !id.is_empty())
            .context("macOS returned a keyboard input source without an ID")
    }

    fn languages(&self) -> Vec<String> {
        let Some(array) = self
            .property(unsafe { kTISPropertyInputSourceLanguages })
            .and_then(CFType::downcast_into::<CFArray>)
        else {
            return Vec::new();
        };
        // TextInputSources.h defines languages as CFArray of CFString.
        array
            .iter()
            .map(|item| unsafe { CFString::wrap_under_get_rule((*item).cast()).to_string() })
            .collect()
    }

    fn kind(&self) -> SourceKind {
        let Some(ty) = self
            .property(unsafe { kTISPropertyInputSourceType })
            .and_then(CFType::downcast_into::<CFString>)
        else {
            return SourceKind::Unknown;
        };
        let ascii = self
            .property(unsafe { kTISPropertyInputSourceIsASCIICapable })
            .and_then(CFType::downcast_into::<CFBoolean>)
            .is_some_and(bool::from);
        classify(&ty, ascii)
    }

    fn describe(&self) -> Result<Source> {
        let id = self.id()?;
        let name = self
            .text(unsafe { kTISPropertyLocalizedName })
            .unwrap_or_else(|| id.clone());
        Ok(Source {
            id,
            name,
            kind: self.kind(),
            languages: self.languages(),
        })
    }

    fn select(&self, id: &str, rex_pid: Option<i32>, check: &dyn Fn() -> Result<()>) -> Result<()> {
        // In some IMEs an earlier switch updated the menu bar alone. Give the
        // focused app a chance to re-activate even the already-selected mode.
        if std::env::var_os("REX_IM_SELECT_TIS_ONLY").as_deref() != Some("1".as_ref())
            // Switching *out* of an IME can also leave the first key marked
            // even when the keyboard input source already reports a direct layout.
            && (Self::current_id()? != id || self.kind() == SourceKind::InputMethod)
            && focus::select(self, rex_pid, check)?
            && wait_for(id)? == id
        {
            return Ok(());
        }
        if Self::current_id()? == id {
            return Ok(());
        }
        // The per-process request may have waited for a reply. Never fall
        // back to the system-wide selector after another app took focus.
        if let Some(pid) = rex_pid {
            check_focus(pid)?;
        }
        check()?;
        let status = unsafe { TISSelectInputSource(self.0.as_CFTypeRef()) };
        ensure!(
            status == 0,
            "TISSelectInputSource({id}) failed with OSStatus {status}"
        );
        let actual = wait_for(id)?;
        ensure!(
            actual == id,
            "macOS did not switch to {id} (current source: {actual})"
        );
        Ok(())
    }
}

fn wait_for(id: &str) -> Result<String> {
    let deadline = Instant::now() + Duration::from_millis(150);
    loop {
        let current = Input::current_id()?;
        if current == id || Instant::now() >= deadline {
            return Ok(current);
        }
        CFRunLoop::run_in_mode(
            unsafe { kCFRunLoopDefaultMode },
            Duration::from_millis(5),
            false,
        );
    }
}

fn request<T>(f: impl FnOnce() -> Result<T>) -> Result<T> {
    ensure!(
        MainThreadMarker::new().is_some(),
        "macOS input sources require the main thread"
    );
    autoreleasepool(|_| {
        // Pump queued source-change notifications before reading TIS again.
        CFRunLoop::run_in_mode(unsafe { kCFRunLoopDefaultMode }, Duration::ZERO, false);
        f()
    })
}

impl Backend for Mac {
    fn current(&mut self) -> Result<String> {
        request(Input::current_id)
    }

    fn list(&mut self) -> Result<Vec<Source>> {
        request(|| self.inputs()?.iter().map(Input::describe).collect())
    }

    fn preferred_layout(&mut self) -> Result<Option<String>> {
        request(|| {
            // The most recently used ASCII *layout* may be disabled or missing.
            let raw = unsafe { TISCopyCurrentASCIICapableKeyboardLayoutInputSource() };
            if raw.is_null() {
                return Ok(None);
            }
            Input(unsafe { CFType::wrap_under_create_rule(raw) })
                .id()
                .map(Some)
        })
    }

    fn select(&mut self, id: &str, check: &dyn Fn() -> Result<()>) -> Result<()> {
        request(|| {
            let rex_pid = self.rex_pid;
            for input in self.inputs()? {
                if input.id()? == id {
                    return input.select(id, rex_pid, check);
                }
            }
            bail!("no enabled macOS keyboard input source with ID {id:?}")
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tis_modes_never_become_direct_layouts_even_if_ascii_capable() {
        use SourceKind::*;
        // No live keyboard or GUI thread is needed for the constant values.
        let string = |raw| unsafe { CFString::wrap_under_get_rule(raw) };
        unsafe {
            let layout = string(kTISTypeKeyboardLayout);
            assert_eq!(classify(&layout, true), AsciiLayout);
            assert_eq!(classify(&layout, false), NonAsciiLayout);
            for ty in [
                kTISTypeKeyboardInputMode,
                kTISTypeKeyboardInputMethodWithoutModes,
                kTISTypeKeyboardInputMethodModeEnabled,
            ] {
                for ascii in [false, true] {
                    assert_eq!(classify(&string(ty), ascii), InputMethod);
                }
            }
        }
        assert_eq!(classify(&CFString::new("unrecognized"), true), Unknown);
    }
}
