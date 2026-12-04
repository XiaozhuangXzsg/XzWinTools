use crate::{AudioCommand, SharedRuntime};

pub fn start_system_worker(_runtime: SharedRuntime) {}

pub fn apply_audio_command(_runtime: &SharedRuntime, _cmd: AudioCommand) {}

pub fn current_process_memory_mb() -> f32 {
    18.0
}
