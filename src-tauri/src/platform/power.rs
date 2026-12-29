//! Being told that the computer has woken up.
//!
//! A timer does not tell: Windows stops counting a wait while the computer sleeps, so what was due
//! in twenty seconds when the lid was closed comes twenty seconds after it was opened.

use std::sync::OnceLock;

use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Power::{
    RegisterSuspendResumeNotification, DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS,
};
use windows::Win32::UI::WindowsAndMessaging::{DEVICE_NOTIFY_CALLBACK, PBT_APMRESUMEAUTOMATIC};

static WOKEN: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

/// Calls `what` whenever the computer wakes up, for as long as the app runs. On a thread of the
/// system's, so it should do little. The first caller is the only one.
pub fn on_waking(what: impl Fn() + Send + Sync + 'static) {
    if WOKEN.set(Box::new(what)).is_err() {
        return;
    }

    // Never freed, because the system reads it until the process ends.
    let parameters = Box::leak(Box::new(DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS {
        Callback: Some(heard),
        Context: std::ptr::null_mut(),
    }));

    // SAFETY: with DEVICE_NOTIFY_CALLBACK the "recipient" is a pointer to these parameters, which
    // live for ever, and `heard` has the signature they ask for.
    let registered = unsafe {
        RegisterSuspendResumeNotification(
            HANDLE(std::ptr::from_mut(parameters).cast()),
            DEVICE_NOTIFY_CALLBACK,
        )
    };
    if let Err(error) = registered {
        tracing::warn!(%error, "Windows will not say when the computer wakes up");
    }
}

/// Every change of power comes here. This one is sent first after any kind of sleep, before
/// anybody has touched the computer.
unsafe extern "system" fn heard(
    _context: *const core::ffi::c_void,
    what: u32,
    _setting: *const core::ffi::c_void,
) -> u32 {
    if what == PBT_APMRESUMEAUTOMATIC {
        if let Some(woken) = WOKEN.get() {
            woken();
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use windows::Win32::UI::WindowsAndMessaging::PBT_APMSUSPEND;

    use super::*;

    #[test]
    fn waking_is_passed_on_and_going_to_sleep_is_not() {
        static TIMES: AtomicUsize = AtomicUsize::new(0);
        on_waking(|| {
            TIMES.fetch_add(1, Ordering::SeqCst);
        });

        let nothing = std::ptr::null();
        // SAFETY: what the system does, with a context `heard` does not look at.
        unsafe {
            heard(nothing, PBT_APMSUSPEND, nothing);
            assert_eq!(TIMES.load(Ordering::SeqCst), 0);
            heard(nothing, PBT_APMRESUMEAUTOMATIC, nothing);
        }
        assert_eq!(TIMES.load(Ordering::SeqCst), 1);
    }
}
