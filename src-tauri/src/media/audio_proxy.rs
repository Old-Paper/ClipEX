// 职责：构造并运行只含音轨的 AAC 预览代理。
// 输入：受信源路径、已选音轨、起播位置与唯一预览工作槽。
// 输出：有限 MP4 所需的参数，或带背压的实时音频 fMP4。
use std::ffi::OsString;
use std::io;
use std::path::Path;
use tokio::sync::mpsc;

use crate::media::stream_slot::{Lease, Output};
use crate::media::transcode::{argv, input, LIVE_TIMEOUT};
use crate::media::video_contract::PreviewMode;
use crate::media::video_probe::VideoProbe;

fn map_audio(args: &mut Vec<OsString>, index: u32) {
    args.extend(argv(&[
        "-map",
        &format!("0:{index}"),
        "-vn",
        "-sn",
        "-dn",
        "-map_metadata",
        "-1",
        "-map_chapters",
        "-1",
        "-threads",
        "2",
        "-c:a",
        "aac",
        "-ac",
        "2",
        "-ar",
        "48000",
        "-b:a",
        "128k",
    ]));
}

pub(in crate::media) fn finite_args(args: &mut Vec<OsString>, probe: &VideoProbe) {
    map_audio(args, probe.stream_index);
}

pub(in crate::media) fn live_args(
    source: &Path,
    probe: &VideoProbe,
    mode: PreviewMode,
    start: f64,
) -> io::Result<Vec<OsString>> {
    let mut args = input(source, start)?;
    if mode == PreviewMode::Hover {
        let input = args.len() - 2;
        args.splice(input..input, argv(&["-readrate", "1"]));
    }
    map_audio(&mut args, probe.stream_index);
    args.extend(argv(&[
        "-movflags",
        "+empty_moov+default_base_moof+skip_trailer",
        "-frag_duration",
        "500000",
        "-flush_packets",
        "1",
        "-f",
        "mp4",
        "pipe:1",
    ]));
    Ok(args)
}

pub(in crate::media) fn live(
    lease: &Lease,
    ffmpeg: &Path,
    source: &Path,
    probe: &VideoProbe,
    mode: PreviewMode,
    start: f64,
    output: mpsc::Sender<Vec<u8>>,
) -> io::Result<()> {
    let args = live_args(source, probe, mode, start)?;
    let status = lease.run(ffmpeg, &args, LIVE_TIMEOUT, Output::Stream(&output))?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "live audio encode failed ({status})"
        )))
    }
}
