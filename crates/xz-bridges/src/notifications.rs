use crate::SharedRuntime;

pub fn probe_notifications(_runtime: SharedRuntime) {
    #[cfg(windows)]
    {
        use windows::{
            core::PWSTR,
            Win32::{
                Foundation::ERROR_INSUFFICIENT_BUFFER,
                Storage::Packaging::Appx::GetCurrentPackageFullName,
            },
            UI::Notifications::Management::UserNotificationListener,
        };
        let mut length = 0;
        if unsafe { GetCurrentPackageFullName(&mut length, PWSTR::null()) }
            != ERROR_INSUFFICIENT_BUFFER
        {
            return;
        }
        if let Ok(_apartment) = crate::Apartment::enter() {
            // Query existing access without prompting from the non-activating notch.
            let _ =
                UserNotificationListener::Current().and_then(|listener| listener.GetAccessStatus());
        }
    }
}
