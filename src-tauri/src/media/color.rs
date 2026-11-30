// 职责：从私有 WebP 缩略图有界提取主色，订阅索引事件并提供补提。
// 输入：已提交的索引、取消令牌和最长边 320 px 的 WebP。
// 输出：最多 5 个按像素占比排序的 D65 CIELAB 代表色。
use std::{
    fs::File,
    io::{Cursor, Read},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use image::{codecs::webp::WebPDecoder, ImageDecoder};

use super::{paths::resolve_current_file, probe::thumbnail_rel_path, THUMB_MAX_EDGE_PX};
use crate::{
    cancel::CancelToken,
    db::{colors::ColorCandidate, AppDb},
    hooks::HookSubscriber,
    models::{IpcError, LabColor},
};

const MAX_BYTES: u64 = 1024 * 1024;
const MAX_COLORS: usize = 5;
const MAX_BACKFILL: u32 = 100;

pub struct ColorExtractHook {
    db: Arc<AppDb>,
    data_dir: PathBuf,
    device_id: String,
    cursor: Mutex<String>,
}

impl ColorExtractHook {
    pub(crate) fn new(db: Arc<AppDb>, data_dir: PathBuf, device_id: String) -> Self {
        Self {
            db,
            data_dir,
            device_id,
            cursor: Mutex::new(String::new()),
        }
    }

    pub(crate) fn backfill(
        &self,
        limit: Option<u32>,
        cancel: &CancelToken,
    ) -> Result<u32, IpcError> {
        let limit = limit.unwrap_or(MAX_BACKFILL).min(MAX_BACKFILL);
        if limit == 0 || cancel.is_cancelled() {
            return Ok(0);
        }
        let mut cursor = self
            .cursor
            .try_lock()
            .map_err(|_| IpcError::new("color_busy", "A color pass is running."))?;
        let mut saved = 0;
        for candidate in self.db.color_candidates(&cursor, limit)? {
            if cancel.is_cancelled() {
                break;
            }
            let id = candidate.asset_id.clone();
            saved += u32::from(self.extract(candidate, cancel)?);
            if !cancel.is_cancelled() {
                *cursor = id;
            }
        }
        Ok(saved)
    }

    fn extract(&self, candidate: ColorCandidate, cancel: &CancelToken) -> Result<bool, IpcError> {
        if cancel.is_cancelled() {
            return Ok(false);
        }
        let expected = thumbnail_rel_path(&candidate.asset_id);
        if expected.is_empty() || candidate.thumb_rel_path != expected {
            return Ok(false);
        }
        let relative = Path::new("thumbs").join(expected);
        let Ok(path) = resolve_current_file(&self.data_dir, &relative) else {
            return Ok(false);
        };
        let Some(palette) = read_palette(&path, cancel) else {
            return Ok(false);
        };
        self.db
            .insert_palette(candidate, palette, self.device_id.clone(), cancel.clone())
    }
}

impl HookSubscriber for ColorExtractHook {
    fn on_asset_indexed(&self, asset_id: &str, cancel: &CancelToken) {
        if cancel.is_cancelled() {
            return;
        }
        let result = self
            .db
            .color_candidate(asset_id)
            .and_then(|candidate| candidate.map_or(Ok(false), |c| self.extract(c, cancel)));
        if let Err(err) = result {
            eprintln!("color hook skipped {asset_id}: {}", err.code);
        }
    }
}

fn read_palette(path: &Path, cancel: &CancelToken) -> Option<Vec<LabColor>> {
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if cancel.is_cancelled() || bytes.len() as u64 > MAX_BYTES {
        return None;
    }
    let decoder = WebPDecoder::new(Cursor::new(bytes)).ok()?;
    let (w, h) = decoder.dimensions();
    if w == 0 || h == 0 || w > THUMB_MAX_EDGE_PX || h > THUMB_MAX_EDGE_PX || cancel.is_cancelled() {
        return None;
    }
    let channels = usize::from(decoder.color_type().channel_count());
    let mut data = vec![0; w as usize * h as usize * channels];
    decoder.read_image(&mut data).ok()?;
    let mut pixels: Vec<[u8; 3]> = data
        .chunks_exact(channels)
        .filter(|p| channels != 4 || p[3] != 0)
        .map(|p| [p[0], p[1], p[2]])
        .collect();
    median_cut(&mut pixels, cancel)
}

fn median_cut(pixels: &mut [[u8; 3]], cancel: &CancelToken) -> Option<Vec<LabColor>> {
    if pixels.is_empty() || cancel.is_cancelled() {
        return None;
    }
    let mut groups = vec![pixels];
    while groups.len() < MAX_COLORS {
        if cancel.is_cancelled() {
            return None;
        }
        let best = groups
            .iter()
            .enumerate()
            .filter_map(|(i, group)| {
                let (channel, spread) = widest_channel(group);
                (spread != 0).then_some((i, channel, spread, group.len()))
            })
            .max_by_key(|&(i, _, spread, len)| (spread, len, std::cmp::Reverse(i)));
        let Some((i, channel, _, _)) = best else {
            break;
        };
        let group = groups.remove(i);
        let middle = group.len() / 2;
        group.select_nth_unstable_by_key(middle, |p| (p[channel], *p));
        let (left, right) = group.split_at_mut(middle);
        groups.insert(i, right);
        groups.insert(i, left);
    }
    groups.sort_by_key(|g| std::cmp::Reverse(g.len()));
    Some(
        groups
            .into_iter()
            .map(|group| {
                let mut sum = [0u32; 3];
                for pixel in group.iter() {
                    for (c, &value) in pixel.iter().enumerate() {
                        sum[c] += u32::from(value);
                    }
                }
                rgb_to_lab(sum.map(|v| f64::from(v) / group.len() as f64 / 255.0))
            })
            .collect(),
    )
}

fn widest_channel(pixels: &[[u8; 3]]) -> (usize, u8) {
    let mut low = [u8::MAX; 3];
    let mut high = [u8::MIN; 3];
    for pixel in pixels {
        for (c, &v) in pixel.iter().enumerate() {
            low[c] = low[c].min(v);
            high[c] = high[c].max(v);
        }
    }
    (0..3)
        .map(|c| (c, high[c] - low[c]))
        .max_by_key(|&(c, spread)| (spread, std::cmp::Reverse(c)))
        .unwrap()
}

fn rgb_to_lab(rgb: [f64; 3]) -> LabColor {
    let [r, g, b] = rgb.map(|v| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    });
    let [x, y, z] = [
        (0.4124564 * r + 0.3575761 * g + 0.1804375 * b) / 0.95047,
        0.2126729 * r + 0.7151522 * g + 0.0721750 * b,
        (0.0193339 * r + 0.1191920 * g + 0.9503041 * b) / 1.08883,
    ]
    .map(|t| {
        let d = 6.0_f64 / 29.0;
        if t > d.powi(3) {
            t.cbrt()
        } else {
            t / (3.0 * d * d) + 4.0 / 29.0
        }
    });
    LabColor {
        l: (116.0 * y - 16.0).clamp(0.0, 100.0),
        a: (500.0 * (x - y)).clamp(-128.0, 127.0),
        b: (200.0 * (y - z)).clamp(-128.0, 127.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn median_cut_caps_slots_and_sorts_heavier_buckets_first() {
        let mut pixels: Vec<_> = (0..16).rev().map(|v| [v * 16; 3]).collect();
        let cancel = CancelToken::new();
        let colors = median_cut(&mut pixels, &cancel).unwrap();
        assert_eq!(colors.len(), MAX_COLORS);
        // Equal-spread ties split the earliest bucket; the first three buckets
        // below contain four pixels each, the last two contain two each.
        let means = [88.0, 152.0, 216.0, 8.0, 40.0];
        for (lab, mean) in colors.into_iter().zip(means) {
            assert_eq!(lab, rgb_to_lab([mean / 255.0; 3]));
            assert!((0.0..=100.0).contains(&lab.l));
            assert!((-128.0..=127.0).contains(&lab.a));
            assert!((-128.0..=127.0).contains(&lab.b));
        }
        cancel.cancel();
        assert!(median_cut(&mut pixels, &cancel).is_none());
    }
}
