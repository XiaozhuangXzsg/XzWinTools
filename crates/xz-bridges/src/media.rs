use crate::{MediaCommand, SharedRuntime};

#[derive(Clone)]
pub struct MediaController;

impl MediaController {
    pub fn send(&self, _cmd: MediaCommand) {}
}

pub fn start_media_worker(_runtime: SharedRuntime) -> MediaController {
    MediaController
}
