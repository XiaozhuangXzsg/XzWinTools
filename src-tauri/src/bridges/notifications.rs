#[cfg(windows)]
pub(crate) fn probe() {
    use windows::{
        core::PWSTR,
        Win32::{
            Foundation::ERROR_INSUFFICIENT_BUFFER,
            Storage::Packaging::Appx::GetCurrentPackageFullName,
        },
        UI::Notifications::Management::{
            UserNotificationListener, UserNotificationListenerAccessStatus,
        },
    };

    let log_fallback = || {
        eprintln!("Windows notification access unavailable; using the internal XzIsland notification queue.")
    };
    let mut identity_len = 0;
    if unsafe { GetCurrentPackageFullName(&mut identity_len, PWSTR::null()) }
        != ERROR_INSUFFICIENT_BUFFER
    {
        log_fallback();
        return;
    }

    // RequestAccessAsync must start on the UI thread. Completing it must not block that thread.
    match UserNotificationListener::Current().and_then(|listener| listener.RequestAccessAsync()) {
        Ok(operation) => {
            std::thread::spawn(move || {
                let access = super::ComApartment::enter().and_then(|_apartment| operation.get());
                if access.ok() != Some(UserNotificationListenerAccessStatus::Allowed) {
                    log_fallback();
                }
            });
        }
        Err(_) => log_fallback(),
    }
}
