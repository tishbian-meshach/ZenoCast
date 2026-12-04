//! # zeno-output
//!
//! Recording and streaming through a supervised FFmpeg process per output: encoder
//! detection (NVENC, AMF, Quick Sync, x264/x265), GPU frame readback, and RTMP(S) / SRT /
//! file targets with live statistics.

pub mod encoder;
pub mod error;
pub mod readback;
pub mod session;

pub use encoder::{
    create_hidden_command, AudioEncoderSettings, EncoderKind, EncoderPreset, EncoderProbe,
    EncoderProfile, RateControl, VideoEncoderSettings,
};
pub use error::{OutputError, OutputResult};
pub use session::{
    find_ffmpeg, redact_stream_url, timestamped_recording_path, OutputSession, OutputTarget,
    SessionConfig, SessionState, SessionStats,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_encoder_kind_properties() {
        assert_eq!(EncoderKind::NvencH264.ffmpeg_codec_name(), "h264_nvenc");
        assert_eq!(EncoderKind::AmfH264.ffmpeg_codec_name(), "h264_amf");
        assert_eq!(EncoderKind::QsvH264.ffmpeg_codec_name(), "h264_qsv");
        assert_eq!(EncoderKind::X264.ffmpeg_codec_name(), "libx264");

        assert!(EncoderKind::NvencH264.is_hardware());
        assert!(EncoderKind::AmfH264.is_hardware());
        assert!(!EncoderKind::X264.is_hardware());
    }

    #[test]
    fn test_encoder_auto_probing_finds_available_encoder() {
        let (best_h264, notice) = EncoderProbe::auto_select_best_h264();
        // Host has AMF or x264 fallback
        assert!(
            best_h264 == EncoderKind::AmfH264
                || best_h264 == EncoderKind::NvencH264
                || best_h264 == EncoderKind::QsvH264
                || best_h264 == EncoderKind::X264
        );
        if best_h264 == EncoderKind::X264 {
            assert!(notice.is_some());
        }
    }
}
