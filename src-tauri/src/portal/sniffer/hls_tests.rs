// 职责：离线校验 HLS 播放列表的安全语法和失败清理。
// 输入：合成列表、缺失或不可运行的本地 FFmpeg 路径。
// 输出：结构化选择、危险指令拒绝和暂存清理断言。
use std::time::Duration;

use crate::cancel::CancelToken;

use super::*;

#[test]
fn selects_best_self_contained_variant() {
    let text = "#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,URI=\"track.m3u8\"\n#EXT-X-STREAM-INF:BANDWIDTH=500,AUDIO=\"group\"\nexternal.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=10\nsmall.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=50,CODECS=\"avc1.4d401f,mp4a.40.2\"\nbest.m3u8\n";
    assert!(matches!(
        parse::parse(text).unwrap(),
        Playlist::Master("best.m3u8")
    ));
}

#[test]
fn collects_only_typed_hls_directives() {
    let text = "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-TARGETDURATION:6\n#EXT-X-KEY:METHOD=AES-128,URI=\"key?id=x\",IV=0x00000000000000000000000000000001\n#EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:1.8,not forwarded\nsub.mp4\n#EXT-X-ENDLIST\n";
    let Playlist::Media(lines) = parse::parse(text).unwrap() else {
        panic!("expected media")
    };
    assert!(matches!(
        lines[2],
        Line::Key {
            uri: "key?id=x",
            iv: Some(_)
        }
    ));
    assert!(matches!(lines[3], Line::Init("init.mp4")));
    assert!(matches!(lines[4], Line::Duration(1.8)));
    assert!(matches!(lines[5], Line::Segment("sub.mp4")));
}

#[test]
fn rejects_unknown_live_and_unsafe_control_directives() {
    let prefix = "#EXTM3U\n#EXT-X-TARGETDURATION:6\n";
    let suffix = "#EXTINF:2,\na.ts\n#EXT-X-ENDLIST\n";
    for line in [
        "#EXT-X-BYTERANGE:800@0",
        "#EXT-X-PRELOAD-HINT:TYPE=PART,URI=\"next.ts\"",
        "#EXT-X-MAP:URI=\"first.mp4\",BYTERANGE=\"900@0\"",
        "#EXT-X-KEY:METHOD=SAMPLE-AES,URI=\"key\"",
        "#EXT-X-KEY:METHOD=AES-128,URI=\"key\",IV=0xinjected",
        "#EXT-X-DEFINE:NAME=\"x\",VALUE=\"y\"",
        "#EXT-X-UNKNOWN:URI=thing",
    ] {
        assert_eq!(
            parse::parse(&format!("{prefix}{line}\n{suffix}"))
                .unwrap_err()
                .code,
            "sniffer_hls_playlist"
        );
    }
    assert!(parse::parse("#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXTINF:2,\na.ts\n").is_err());
}

#[test]
fn missing_ffmpeg_has_specific_error_without_inspecting_path() {
    assert_eq!(
        mux::require_tool(None).unwrap_err().code,
        "sniffer_ffmpeg_missing"
    );
}

#[test]
fn remux_failure_cleans_entire_private_work_directory() {
    let root = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir_in(root.path()).unwrap();
    let manifest = work.path().join("input.m3u8");
    std::fs::write(&manifest, "#EXTM3U\n").unwrap();
    std::fs::write(work.path().join("segment.ts"), "temporary").unwrap();
    let missing_tool = root.path().join("synthetic-missing-ffmpeg");
    let error = mux::remux(
        missing_tool,
        work,
        manifest,
        root.path(),
        Duration::from_secs(1),
        &CancelToken::new(),
    )
    .unwrap_err();
    assert_eq!(error.code, "sniffer_hls_remux");
    assert_eq!(root.path().read_dir().unwrap().count(), 0);
}
