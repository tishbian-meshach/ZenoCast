//! External tool discovery (FFmpeg / FFprobe) and console-less process spawning.

use std::process::{Command, Stdio};
use std::sync::OnceLock;

/// A `Command` that never flashes a console window on Windows.
pub fn hidden_command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

fn locate(tool: &str, env_var: &str) -> Option<String> {
    let exe = if cfg!(windows) {
        format!("{tool}.exe")
    } else {
        tool.to_string()
    };
    let mut candidates: Vec<String> = Vec::new();
    if let Ok(explicit) = std::env::var(env_var) {
        candidates.push(explicit);
    }
    // A copy bundled next to the Zenocast executable wins over PATH.
    if let Ok(me) = std::env::current_exe() {
        if let Some(dir) = me.parent() {
            candidates.push(dir.join(&exe).to_string_lossy().into_owned());
        }
    }
    candidates.push(tool.to_string());
    #[cfg(windows)]
    candidates.push(format!(r"C:\ffmpeg\bin\{exe}"));
    #[cfg(target_os = "macos")]
    candidates.extend([
        format!("/opt/homebrew/bin/{tool}"),
        format!("/usr/local/bin/{tool}"),
    ]);

    candidates.into_iter().find(|c| {
        hidden_command(c)
            .arg("-version")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    })
}

/// Path of a working `ffmpeg` (`ZENOCAST_FFMPEG`, next to the app, PATH…), cached.
pub fn find_ffmpeg() -> Option<String> {
    static FOUND: OnceLock<Option<String>> = OnceLock::new();
    FOUND
        .get_or_init(|| locate("ffmpeg", "ZENOCAST_FFMPEG"))
        .clone()
}

/// Path of a working `ffprobe` (`ZENOCAST_FFPROBE`, next to the app, PATH…), cached.
pub fn find_ffprobe() -> Option<String> {
    static FOUND: OnceLock<Option<String>> = OnceLock::new();
    FOUND
        .get_or_init(|| locate("ffprobe", "ZENOCAST_FFPROBE"))
        .clone()
}

/// Basic stream facts about a media file.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MediaInfo {
    pub width: u32,
    pub height: u32,
    pub fps: f32,
    pub duration_seconds: Option<f64>,
    pub has_audio: bool,
}

/// Probes a media file's first video stream with FFprobe.
pub fn probe_media(path: &str) -> Option<MediaInfo> {
    let ffprobe = find_ffprobe()?;
    let out = hidden_command(ffprobe)
        .args([
            "-v",
            "error",
            "-show_entries",
            "stream=codec_type,width,height,avg_frame_rate:format=duration",
            "-of",
            "json",
            "-protocol_whitelist",
            "file",
            path,
        ])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    parse_probe_json(&String::from_utf8_lossy(&out.stdout))
}

fn parse_probe_json(json: &str) -> Option<MediaInfo> {
    // Tiny targeted parser: avoids a JSON dependency in the platform crate.
    let field = |obj: &str, key: &str| -> Option<String> {
        let k = format!("\"{key}\"");
        let i = obj.find(&k)? + k.len();
        let rest = obj[i..].trim_start().strip_prefix(':')?.trim_start();
        let rest = rest.strip_prefix('"').unwrap_or(rest);
        let end = rest.find(['"', ',', '}', '\n']).unwrap_or(rest.len());
        Some(rest[..end].trim().to_string())
    };
    let mut info = MediaInfo {
        width: 0,
        height: 0,
        fps: 30.0,
        duration_seconds: None,
        has_audio: false,
    };
    for obj in json.split('{').skip(1) {
        match field(obj, "codec_type").as_deref() {
            Some("video") if info.width == 0 => {
                info.width = field(obj, "width")?.parse().ok()?;
                info.height = field(obj, "height")?.parse().ok()?;
                if let Some(r) = field(obj, "avg_frame_rate") {
                    if let Some((n, d)) = r.split_once('/') {
                        let (n, d): (f32, f32) =
                            (n.parse().unwrap_or(0.0), d.parse().unwrap_or(0.0));
                        if n > 0.0 && d > 0.0 {
                            info.fps = n / d;
                        }
                    }
                }
            }
            Some("audio") => info.has_audio = true,
            _ => {}
        }
        if let Some(d) = field(obj, "duration").and_then(|d| d.parse::<f64>().ok()) {
            info.duration_seconds = Some(d);
        }
    }
    (info.width > 0 && info.height > 0).then_some(info)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ffprobe_json() {
        let json = r#"{
    "programs": [],
    "streams": [
        { "codec_type": "video", "width": 1280, "height": 720, "avg_frame_rate": "30000/1001" },
        { "codec_type": "audio" }
    ],
    "format": { "duration": "12.500000" }
}"#;
        let info = parse_probe_json(json).unwrap();
        assert_eq!((info.width, info.height), (1280, 720));
        assert!((info.fps - 29.97).abs() < 0.01);
        assert_eq!(info.duration_seconds, Some(12.5));
        assert!(info.has_audio);
    }
}
