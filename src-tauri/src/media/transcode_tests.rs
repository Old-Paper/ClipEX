// 职责：检验不依赖运行环境的播放路线及 FFmpeg 参数。
// 输入：合成的通道、编解码、像素规格和尺寸。
// 输出：兼容路线、转码矩阵和静音输出断言。
use super::*;

fn h264() -> VideoProbe {
    VideoProbe {
        container: "mp4".into(),
        video_codec: "h264".into(),
        pixel_format: Some("yuv420p".into()),
        bit_depth: Some(8),
        width: 320,
        height: 240,
        fps: Some(1.0),
        duration_ms: Some(1000),
        ..VideoProbe::default()
    }
}

#[test]
fn direct_and_remux_keep_compatible_single_frame_video() {
    let mut probe = h264();
    let direct = plan(&probe, 4096, PreviewMode::Quicklook);
    assert_eq!(direct.route, PlaybackRoute::Direct);
    assert!(direct.args.is_empty());

    probe.container = "mov".into();
    let remux = plan(&probe, 4096, PreviewMode::Quicklook);
    assert_eq!(remux.route, PlaybackRoute::RemuxCache);
    assert!(remux.args.windows(2).any(|args| args == ["-c:v", "copy"]));
}

#[test]
fn incompatible_pixels_alpha_and_odd_dimensions_require_software_vp8() {
    for (codec, pixels, depth, width, height) in [
        ("h264", "yuv444p", 8, 320, 240),
        ("h264", "yuvj420p", 8, 320, 240),
        ("h264", "yuv420p10le", 10, 320, 240),
        ("prores", "yuva444p10le", 10, 320, 240),
        ("qtrle", "argb", 8, 320, 240),
        ("png", "rgba", 8, 320, 240),
        ("h264", "yuv420p", 8, 321, 240),
        ("h264", "yuv420p", 8, 320, 241),
    ] {
        let probe = VideoProbe {
            video_codec: codec.into(),
            pixel_format: Some(pixels.into()),
            bit_depth: Some(depth),
            width,
            height,
            ..h264()
        };
        for mode in [PreviewMode::Hover, PreviewMode::Quicklook] {
            let plan = plan(&probe, 4096, mode);
            assert_eq!(plan.route, PlaybackRoute::LiveStream, "{probe:?}");
            assert!(plan.args.windows(2).any(|args| args == ["-c:v", "libvpx"]));
            assert!(plan
                .args
                .windows(2)
                .any(|args| args == ["-pix_fmt", "yuv420p"]));
            let vf = plan.args.windows(2).find(|args| args[0] == "-vf").unwrap();
            let vf = vf[1].to_str().unwrap();
            assert!(vf.contains("scale=trunc(iw/2)*2:trunc(ih/2)*2"));
            assert!(!vf.contains(",fps="));
            assert!(plan.args.iter().all(|arg| arg != "-c:a"));
        }
    }
}
