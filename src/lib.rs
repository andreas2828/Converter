pub mod app;
mod conversion_audio;
pub mod conversion;
pub mod source_inspection;
pub mod source_preparation;
pub mod deinterlace;
pub mod encoding;
pub mod repair;
mod stabilization;
pub mod conversion_profiles;
pub mod jobs;
pub mod ffmpeg;
pub mod ffmpeg_compat;
pub mod ffmpeg_encoders;
mod ffmpeg_download;
pub mod folders;
pub mod watch_folder;
pub mod gpu;
pub mod gpu_service;

pub mod process;
pub mod platform;
pub mod output;
pub mod portable;

pub mod settings;
pub mod settings_store;
pub mod ui_style;

pub const INITIAL_WINDOW_SIZE: [f32; 2] = [600.0, 640.0];
pub const MINIMUM_WINDOW_SIZE: [f32; 2] = [600.0, 640.0];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_compact_without_forcing_a_fixed_window_size() {
        assert_eq!(INITIAL_WINDOW_SIZE, [600.0, 640.0]);
        assert!(MINIMUM_WINDOW_SIZE[0] <= INITIAL_WINDOW_SIZE[0]);
        assert_eq!(MINIMUM_WINDOW_SIZE, [600.0, 640.0]);
    }
}