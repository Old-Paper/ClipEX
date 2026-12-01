// 职责：解析有限的 HLS 主列表与点播列表，拒绝未知控制指令。
// 输入：不可信的 UTF-8 HLS 文本。
// 输出：结构化变体或安全语句，原始指令绝不交给 FFmpeg。
#[path = "hls_attrs.rs"]
mod attributes;

use crate::models::IpcError;

use attributes::{attr, attrs};

use super::super::http::error;

const MAX_LINES: usize = 12_288;
const MAX_SEGMENTS: usize = 2048;
const MAX_RESOURCES: usize = 4096;
const MAX_DURATION: f64 = 8.0 * 3600.0;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(super) enum Resource {
    Segment,
    Init,
    Key,
}

#[derive(Debug)]
pub(super) enum Line<'a> {
    Version(u32),
    Target(u32),
    Sequence(u64),
    Duration(f64),
    Discontinuity,
    Segment(&'a str),
    Init(&'a str),
    Key { uri: &'a str, iv: Option<&'a str> },
    NoKey,
}

#[derive(Debug)]
pub(super) enum Playlist<'a> {
    Master(&'a str),
    Media(Vec<Line<'a>>),
}

pub(super) fn parse(text: &str) -> Result<Playlist<'_>, IpcError> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if text.lines().count() > MAX_LINES
        || text
            .lines()
            .any(|line| line.len() > 16 * 1024 || line.chars().any(|c| c.is_control() && c != '\t'))
    {
        return Err(invalid());
    }
    let mut lines = text.lines();
    if lines.next() != Some("#EXTM3U") {
        return Err(invalid());
    }
    let is_master = lines
        .clone()
        .any(|line| line.starts_with("#EXT-X-STREAM-INF:"));
    if is_master {
        master(lines)
    } else {
        media(lines)
    }
}

fn master<'a>(mut lines: std::str::Lines<'a>) -> Result<Playlist<'a>, IpcError> {
    let mut best: Option<(u64, &str)> = None;
    let mut count = 0;
    while let Some(line) = lines.next() {
        if let Some(raw) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            count += 1;
            let attrs = attrs(raw)?;
            let uri = lines.next().filter(|s| valid_uri(s)).ok_or_else(invalid)?;
            let bandwidth = attr(&attrs, "BANDWIDTH")
                .and_then(parse_unsigned::<u64>)
                .filter(|&n| n > 0)
                .ok_or_else(invalid)?;
            if count > 128 {
                return Err(invalid());
            }
            // External renditions need independent playlists and ordered track mapping.
            // Prefer the best self-contained stream over silently saving video without audio.
            if attr(&attrs, "AUDIO").is_none()
                && attr(&attrs, "VIDEO").is_none()
                && best.is_none_or(|(prior, _)| bandwidth > prior)
            {
                best = Some((bandwidth, uri));
            }
        } else if !(comment(line)
            || matches!(line, "#EXT-X-INDEPENDENT-SEGMENTS")
            || [
                "#EXT-X-VERSION:",
                "#EXT-X-MEDIA:",
                "#EXT-X-I-FRAME-STREAM-INF:",
            ]
            .iter()
            .any(|prefix| line.starts_with(prefix)))
        {
            return Err(invalid());
        }
    }
    best.map(|(_, uri)| Playlist::Master(uri))
        .ok_or_else(invalid)
}

#[derive(Default)]
struct MediaState<'a> {
    output: Vec<Line<'a>>,
    segments: usize,
    resources: usize,
    total_duration: f64,
    need_segment: bool,
    ended: bool,
    target: bool,
    version: bool,
    sequence: bool,
}

fn media<'a>(lines: std::str::Lines<'a>) -> Result<Playlist<'a>, IpcError> {
    let mut state = MediaState::default();
    for line in lines {
        if comment(line) {
            continue;
        }
        if state.ended || state.need_segment && line.starts_with('#') {
            return Err(invalid());
        }
        if !line.starts_with('#') {
            if !state.need_segment || !valid_uri(line) || state.segments >= MAX_SEGMENTS {
                return Err(invalid());
            }
            state.need_segment = false;
            state.segments += 1;
            state.resources += 1;
            state.output.push(Line::Segment(line));
        } else if let Some(value) = line.strip_prefix("#EXTINF:") {
            let duration = duration(value)?;
            state.total_duration += duration;
            if state.total_duration > MAX_DURATION {
                return Err(invalid());
            }
            state.output.push(Line::Duration(duration));
            state.need_segment = true;
        } else {
            state.directive(line)?;
        }
        if state.resources > MAX_RESOURCES {
            return Err(invalid());
        }
    }
    if !state.ended || !state.target || state.segments == 0 {
        return Err(invalid());
    }
    Ok(Playlist::Media(state.output))
}

impl<'a> MediaState<'a> {
    fn directive(&mut self, line: &'a str) -> Result<(), IpcError> {
        match line.split_once(':').unwrap_or((line, "")) {
            ("#EXT-X-ENDLIST", "") => self.ended = true,
            ("#EXT-X-DISCONTINUITY", "") => self.output.push(Line::Discontinuity),
            ("#EXT-X-VERSION", value) if !self.version && self.segments == 0 => {
                self.output.push(Line::Version(number(value, 1, 15)?));
                self.version = true;
            }
            ("#EXT-X-TARGETDURATION", value) if !self.target && self.segments == 0 => {
                self.output.push(Line::Target(number(value, 1, 3600)?));
                self.target = true;
            }
            ("#EXT-X-MEDIA-SEQUENCE", value) if !self.sequence && self.segments == 0 => {
                self.output.push(Line::Sequence(
                    parse_unsigned(value)
                        .filter(|&n: &u64| n < 1 << 48)
                        .ok_or_else(invalid)?,
                ));
                self.sequence = true;
            }
            ("#EXT-X-MAP", value) => {
                let attrs = attrs(value)?;
                let uri = attr(&attrs, "URI")
                    .filter(|s| valid_uri(s))
                    .ok_or_else(invalid)?;
                if attrs.len() != 1 {
                    return Err(invalid());
                }
                self.resources += 1;
                self.output.push(Line::Init(uri));
            }
            ("#EXT-X-KEY", value) => {
                let key = key(value)?;
                self.resources += usize::from(matches!(key, Line::Key { .. }));
                self.output.push(key);
            }
            ("#EXT-X-PLAYLIST-TYPE", "VOD" | "EVENT")
            | ("#EXT-X-INDEPENDENT-SEGMENTS", "")
            | ("#EXT-X-PROGRAM-DATE-TIME" | "#EXT-X-DISCONTINUITY-SEQUENCE" | "#EXT-X-START", _) => {
            }
            _ => return Err(invalid()),
        }
        Ok(())
    }
}

fn key(value: &str) -> Result<Line<'_>, IpcError> {
    let attrs = attrs(value)?;
    match attr(&attrs, "METHOD") {
        Some("NONE") if attrs.len() == 1 => Ok(Line::NoKey),
        Some("AES-128")
            if attrs.iter().all(|(name, _)| {
                matches!(
                    *name,
                    "METHOD" | "URI" | "IV" | "KEYFORMAT" | "KEYFORMATVERSIONS"
                )
            }) && attr(&attrs, "KEYFORMAT").is_none_or(|s| s == "identity")
                && attr(&attrs, "KEYFORMATVERSIONS").is_none_or(|s| s == "1") =>
        {
            let uri = attr(&attrs, "URI")
                .filter(|s| valid_uri(s))
                .ok_or_else(invalid)?;
            let iv = attr(&attrs, "IV");
            if iv.is_some_and(|s| {
                s.strip_prefix("0x")
                    .or_else(|| s.strip_prefix("0X"))
                    .is_none_or(|hex| {
                        hex.len() != 32 || !hex.bytes().all(|b| b.is_ascii_hexdigit())
                    })
            }) {
                return Err(invalid());
            }
            Ok(Line::Key { uri, iv })
        }
        _ => Err(invalid()),
    }
}

fn valid_uri(value: &str) -> bool {
    !value.is_empty() && !value.starts_with('#') && value.trim() == value
}

fn comment(value: &str) -> bool {
    value.is_empty() || value.starts_with('#') && !value.starts_with("#EXT")
}

fn parse_unsigned<T: std::str::FromStr>(s: &str) -> Option<T> {
    (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
        .then(|| s.parse().ok())
        .flatten()
}

fn number(value: &str, min: u32, max: u32) -> Result<u32, IpcError> {
    parse_unsigned(value)
        .filter(|&n| (min..=max).contains(&n))
        .ok_or_else(invalid)
}

fn duration(value: &str) -> Result<f64, IpcError> {
    let raw = value.split_once(',').ok_or_else(invalid)?.0;
    if !raw.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return Err(invalid());
    }
    raw.parse::<f64>()
        .ok()
        .filter(|&n| n > 0.0 && n <= 3600.0)
        .ok_or_else(invalid)
}

pub(super) fn invalid() -> IpcError {
    error(
        "sniffer_hls_playlist",
        "HLS 播放列表无效或使用了不支持的特性",
    )
}
