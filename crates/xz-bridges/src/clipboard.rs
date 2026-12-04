use crate::SharedRuntime;

pub fn start_clipboard_worker(_runtime: SharedRuntime) {}

pub fn write_clipboard_text(_text: &str) -> Result<(), String> {
    Ok(())
}
