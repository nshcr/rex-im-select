//! Control the focused GUI thread, not the short-lived CLI's own layout.
//! HKL identifies an installed input locale for this logon session. Multiple
//! TSF profiles sharing one HKL cannot be independently selected this way.
use crate::{
    engine::Backend,
    model::{Source, SourceKind},
};
use ::windows::Win32::{
    System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize,
    },
    UI::TextServices::{
        CLSID_TF_InputProcessorProfiles, GUID_TFCAT_TIP_KEYBOARD, ITfInputProcessorProfileMgr,
        TF_INPUTPROCESSORPROFILE, TF_IPP_FLAG_ENABLED, TF_IPP_FLAG_SUBSTITUTEDBYINPUTPROCESSOR,
        TF_PROFILETYPE_INPUTPROCESSOR, TF_PROFILETYPE_KEYBOARDLAYOUT,
    },
};
use anyhow::{Context, Result, bail, ensure};
use std::{
    io, ptr, thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HWND},
    Globalization::{GetLocaleInfoW, LOCALE_SLOCALIZEDDISPLAYNAME, LOCALE_SNAME},
    System::RemoteDesktop::ProcessIdToSessionId,
    System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    },
    UI::{
        Input::{
            Ime::{ImmGetDescriptionW, ImmGetIMEFileNameW},
            KeyboardAndMouse::{GetKeyboardLayout, GetKeyboardLayoutList, HKL, VkKeyScanExW},
        },
        WindowsAndMessaging::{
            GUITHREADINFO, GetGUIThreadInfo, GetWindowThreadProcessId, PostMessageW,
            WM_INPUTLANGCHANGEREQUEST,
        },
    },
};

fn gui_path(path: &str) -> bool {
    path.rsplit('\\')
        .next()
        .is_some_and(|name| name.eq_ignore_ascii_case("rexapp.exe"))
}

fn session(pid: u32) -> Option<u32> {
    let mut id = 0;
    // A service in Session 0 may have the right user SID but cannot control
    // the logged-in user's desktop. Never advertise that process as a receiver.
    let ok = unsafe { ProcessIdToSessionId(pid, &mut id) };
    (ok != 0 && id != 0).then_some(id)
}

pub fn is_rex(pid: i32) -> bool {
    let Some(desktop) = session(std::process::id()) else {
        return false;
    };
    if pid <= 0 || session(pid as u32) != Some(desktop) {
        return false;
    }
    // SAFETY: process handle is closed after the single bounded query, including on failure.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid as u32);
        if process.is_null() {
            return false;
        }
        let mut buffer = vec![0u16; 32768];
        let mut size = buffer.len() as u32;
        let ok = QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut size);
        CloseHandle(process);
        ok != 0 && gui_path(&String::from_utf16_lossy(&buffer[..size as usize]))
    }
}

pub fn foreground_rex() -> Option<i32> {
    let pid = Focus::capture().ok()?.pid;
    is_rex(pid).then_some(pid)
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Focus {
    window: HWND,
    thread: u32,
    pid: i32,
}

impl Focus {
    fn capture() -> Result<Self> {
        ensure!(
            session(std::process::id()).is_some(),
            "input control requires an interactive Windows session"
        );
        let mut info = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: zero requests the foreground thread. cbSize describes a writable buffer.
        if unsafe { GetGUIThreadInfo(0, &mut info) } == 0 {
            return Err(io::Error::last_os_error()).context("no foreground Windows GUI thread");
        }
        let window = info.hwndFocus;
        ensure!(!window.is_null(), "no Windows keyboard focus");
        let mut pid = 0;
        let thread = unsafe { GetWindowThreadProcessId(window, &mut pid) };
        ensure!(thread != 0 && pid != 0, "focused window no longer exists");
        Ok(Self {
            window,
            thread,
            pid: pid.try_into()?,
        })
    }

    fn layout(self) -> Result<HKL> {
        ensure!(Self::capture()? == self, "Windows keyboard focus changed");
        // SAFETY: a nonzero GUI thread ID was obtained from the focused HWND.
        let hkl = unsafe { GetKeyboardLayout(self.thread) };
        ensure!(
            !hkl.is_null(),
            "no input locale on the focused Windows thread"
        );
        Ok(hkl)
    }
}

fn id(hkl: HKL) -> String {
    // The low and high words are LANGID and device respectively. Windows
    // may sign extend the handle on 64-bit systems. Never rebuild it from input.
    format!("{:08X}", hkl as u32)
}

fn layouts() -> Result<Vec<HKL>> {
    let count = unsafe { GetKeyboardLayoutList(0, ptr::null_mut()) };
    ensure!(count > 0, "no Windows keyboard layouts loaded");
    let mut list = vec![ptr::null_mut(); count as usize];
    // SAFETY: count is the allocated number of handles. Use the returned
    // handles even when the number changed between the two calls.
    let written = unsafe { GetKeyboardLayoutList(count, list.as_mut_ptr()) };
    ensure!(written > 0, "failed to enumerate Windows keyboard layouts");
    list.truncate(written as usize);
    Ok(list)
}

// TSF text services may have no IMM DLL. A service with no substitute
// layout can share its language's HKL, so exclude ambiguous automatic targets.
fn composes(p: &TF_INPUTPROCESSORPROFILE, layout: HKL) -> bool {
    match p.dwProfileType {
        TF_PROFILETYPE_INPUTPROCESSOR => {
            p.catid == GUID_TFCAT_TIP_KEYBOARD
                && p.dwFlags & TF_IPP_FLAG_ENABLED != 0
                && if p.hklSubstitute.0.is_null() {
                    p.langid == layout as u16
                } else {
                    p.hklSubstitute.0 as u32 == layout as u32
                }
        }
        TF_PROFILETYPE_KEYBOARDLAYOUT => {
            p.hkl.0 as u32 == layout as u32
                && p.dwFlags & TF_IPP_FLAG_SUBSTITUTEDBYINPUTPROCESSOR != 0
        }
        _ => false,
    }
}

fn profiles() -> ::windows::core::Result<Vec<TF_INPUTPROCESSORPROFILE>> {
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe { CoUninitialize() }
        }
    }
    // SAFETY: all COM interfaces drop before the apartment, on this thread.
    // Enumerating profiles neither activates nor enables any text service.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let _apartment = Apartment;
        let manager: ITfInputProcessorProfileMgr =
            CoCreateInstance(&CLSID_TF_InputProcessorProfiles, None, CLSCTX_INPROC_SERVER)?;
        let enumerator = manager.EnumProfiles(0)?;
        let mut rows = Vec::new();
        let mut batch = [TF_INPUTPROCESSORPROFILE::default(); 16];
        loop {
            let mut fetched = 0;
            enumerator.Next(&mut batch, &mut fetched)?;
            rows.extend_from_slice(&batch[..fetched as usize]);
            if fetched < batch.len() as u32 {
                return Ok(rows);
            }
        }
    }
}

fn locale(layout: HKL, property: u32) -> Option<String> {
    let mut buf = [0u16; 256];
    // LANGID with the default sort order is an LCID. Result includes NUL.
    let len = unsafe {
        GetLocaleInfoW(
            layout as u16 as u32,
            property,
            buf.as_mut_ptr(),
            buf.len() as i32,
        )
    };
    (len > 1).then(|| String::from_utf16_lossy(&buf[..len as usize - 1]))
}

fn describe(layout: HKL, profiles: Option<&[TF_INPUTPROCESSORPROFILE]>) -> Source {
    let id = id(layout);
    let mut buf = [0u16; 256];
    // SAFETY: IMM accepts a null output pointer for a size query.
    let imm = unsafe { ImmGetIMEFileNameW(layout, ptr::null_mut(), 0) } != 0;
    let kind = if imm || profiles.is_some_and(|rows| rows.iter().any(|p| composes(p, layout))) {
        SourceKind::InputMethod
    } else if profiles.is_none() {
        // Explicit set/restore still work when the TSF catalog is unavailable.
        SourceKind::Unknown
    } else if (b'a'..=b'z').all(|ch| {
        // Check direct keystrokes, not a language whitelist or an AltGr mapping.
        let key = unsafe { VkKeyScanExW(ch.into(), layout) };
        (0..=255).contains(&key)
    }) {
        SourceKind::AsciiLayout
    } else {
        SourceKind::NonAsciiLayout
    };
    let len = unsafe { ImmGetDescriptionW(layout, buf.as_mut_ptr(), buf.len() as u32) };
    let name = if len > 0 {
        String::from_utf16_lossy(&buf[..len as usize])
    } else {
        locale(layout, LOCALE_SLOCALIZEDDISPLAYNAME).unwrap_or_else(|| id.clone())
    };
    Source {
        id,
        name,
        kind,
        languages: locale(layout, LOCALE_SNAME).into_iter().collect(),
    }
}

#[derive(Default)]
pub struct Windows {
    focus: Option<Focus>,
    initial: Option<HKL>,
    layouts: Vec<HKL>,
}

impl Windows {
    pub fn for_rex(pid: i32) -> Result<Self> {
        let focus = Focus::capture()?;
        ensure!(
            focus.pid == pid && is_rex(pid),
            "the expected Rex app is no longer in the foreground"
        );
        Ok(Self {
            focus: Some(focus),
            ..Default::default()
        })
    }

    fn focus(&mut self) -> Result<Focus> {
        if let Some(focus) = self.focus {
            return Ok(focus);
        }
        let focus = Focus::capture()?;
        self.focus = Some(focus);
        Ok(focus)
    }

    fn layouts(&mut self) -> Result<&[HKL]> {
        if self.layouts.is_empty() {
            self.layouts = layouts()?;
        }
        Ok(&self.layouts)
    }
}

impl Backend for Windows {
    fn current(&mut self) -> Result<String> {
        let current = self.focus()?.layout()?;
        self.initial = Some(current);
        Ok(id(current))
    }

    fn list(&mut self) -> Result<Vec<Source>> {
        let profiles = profiles().ok();
        Ok(self
            .layouts()?
            .iter()
            .map(|&hkl| describe(hkl, profiles.as_deref()))
            .collect())
    }

    fn select(&mut self, target: &str, check: &dyn Fn() -> Result<()>) -> Result<()> {
        let hkl = self
            .layouts()?
            .iter()
            .copied()
            .find(|&hkl| id(hkl) == target)
            .context("Windows keyboard layout not loaded")?;
        let focus = self.focus()?;
        let current = focus.layout()?;
        // A user may switch manually while TSF enumerates the enabled profiles.
        ensure!(
            self.initial
                .is_none_or(|first| first as u32 == current as u32),
            "Windows input source changed during the request"
        );
        if current as u32 == hkl as u32 {
            return Ok(());
        }
        check()?;
        // SAFETY: the target comes from the system's own layout list and
        // the message goes only to the verified focused window. Posting
        // succeeds even if the application later rejects the request.
        if unsafe { PostMessageW(focus.window, WM_INPUTLANGCHANGEREQUEST, 0, hkl as isize) } == 0 {
            return Err(io::Error::last_os_error())
                .context("Windows rejected the input language request");
        }
        let deadline = Instant::now() + Duration::from_millis(400);
        loop {
            let actual = focus.layout()?;
            if actual as u32 == hkl as u32 {
                return Ok(());
            }
            if Instant::now() >= deadline {
                bail!(
                    "Windows did not switch to {target} (current source: {})",
                    id(actual)
                );
            }
            thread::sleep(Duration::from_millis(5));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::Input::KeyboardAndMouse::HKL as ProfileLayout;

    #[test]
    fn full_layout_ids_distinguish_variants_and_ignore_pointer_extension() {
        assert_ne!(id(0x04090409usize as HKL), id(0xf0020409usize as HKL));
        assert_eq!(id(0xf0020409u32 as i32 as HKL), "F0020409");
    }

    #[test]
    fn only_enabled_keyboard_services_or_substitutions_block_direct_input() {
        let layout = 0x08040804usize as HKL;
        let mut p = TF_INPUTPROCESSORPROFILE {
            langid: 0x0804,
            dwProfileType: TF_PROFILETYPE_INPUTPROCESSOR,
            catid: GUID_TFCAT_TIP_KEYBOARD,
            ..Default::default()
        };
        assert!(!composes(&p, layout));
        p.dwFlags = TF_IPP_FLAG_ENABLED;
        assert!(composes(&p, layout));
        assert!(!composes(&p, 0x04090409usize as HKL));
        p.hklSubstitute = ProfileLayout(0xe0010804usize as HKL);
        assert!(!composes(&p, layout));
        assert!(composes(&p, p.hklSubstitute.0));
        p.dwProfileType = TF_PROFILETYPE_KEYBOARDLAYOUT;
        p.hkl = ProfileLayout(layout);
        assert!(!composes(&p, layout));
        p.dwFlags |= TF_IPP_FLAG_SUBSTITUTEDBYINPUTPROCESSOR;
        assert!(composes(&p, layout));
    }

    #[test]
    fn rex_cli_and_proxy_processes_are_not_the_gui() {
        assert!(gui_path(r"C:\Apps\Rex\RexApp.EXE"));
        for path in [
            r"C:\Rex\rex.exe",
            r"C:\Rex\otherrexapp.exe",
            r"C:\rexapp.exe\proxy.exe",
        ] {
            assert!(!gui_path(path));
        }
    }
}
