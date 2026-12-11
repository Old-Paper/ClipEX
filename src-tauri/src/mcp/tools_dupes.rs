// 职责：从在线库索引筛选、分组并验证重复候选。
// 输入：匹配模式、可选库范围、分页参数及 SQLite 索引。
// 输出：相对路径、素材标识、置信度和分组依据。
#[path = "read_duplicate_candidates.rs"]
mod candidates;
#[path = "read_duplicate_content.rs"]
mod content;

use std::{collections::BTreeMap, path::Path};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::{invalid_args, scoped_roots};
use crate::{db::AppDb, models::IpcError};

const DURATION_WINDOW_MS: u64 = 50;

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Mode {
    Hash,
    SizeDuration,
    NamePattern,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Args {
    mode: Mode,
    root_id: Option<String>,
    #[serde(default)]
    offset: usize,
    limit: Option<usize>,
}

#[derive(Serialize)]
struct Asset {
    asset_id: String,
    relative_path: String,
    size: u64,
    duration: Option<f64>,
}

struct Candidate {
    asset: Asset,
    root_id: String,
    duration_ms: Option<u64>,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct MediaKey {
    size: u64,
    kind: String,
    extension: String,
    codec: Option<String>,
    dimensions: Option<(u32, u32)>,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Hash(u64, String),
    Media(MediaKey),
    Name(String),
}

#[derive(Serialize)]
struct Group {
    key: String,
    confidence: &'static str,
    basis: Vec<&'static str>,
    assets: Vec<Asset>,
}

fn normalized_name(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path).to_lowercase();
    let (mut stem, extension) = name.rsplit_once('.').unwrap_or((&name, ""));
    loop {
        let old = stem;
        stem = stem.strip_prefix("copy of ").unwrap_or(stem);
        for suffix in [" - 副本", "副本", " copy"] {
            stem = stem.strip_suffix(suffix).unwrap_or(stem).trim_end();
        }
        if let Some((base, number)) = stem.strip_suffix(')').and_then(|s| s.rsplit_once('(')) {
            if !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()) {
                stem = base.trim_end();
            }
        }
        if old == stem {
            break;
        }
    }
    format!("{stem}.{extension}")
}

pub(super) fn find(db: &AppDb, data: &Path, args: Args) -> Result<Value, IpcError> {
    let limit = args.limit.unwrap_or(50);
    if !(1..=200).contains(&limit) || args.offset > 10_000 {
        return Err(invalid_args());
    }
    let roots = scoped_roots(db, data, args.root_id.as_deref())?;
    let (candidates, missing_hash) = candidates::candidates(db, &roots, args.mode)?;
    let roots = roots
        .iter()
        .map(|root| (root.root_id.as_str(), root))
        .collect::<BTreeMap<_, _>>();
    let mut budget = content::Budget::new();
    let mut skipped_unverified = 0;
    let mut groups = Vec::new();
    for (key, mut candidates) in candidates {
        if candidates.len() < 2 {
            continue;
        }
        let full = match &key {
            Key::Name(name) => {
                groups.push(group(name.clone(), "low", &["normalized_name"], candidates));
                continue;
            }
            Key::Hash(..) => true,
            Key::Media(_) => {
                candidates = nearby(candidates);
                false
            }
        };
        let mut verified: BTreeMap<String, Vec<Candidate>> = BTreeMap::new();
        for candidate in candidates {
            let asset = &candidate.asset;
            let root = roots[candidate.root_id.as_str()];
            if let Some(digest) = content::digest(
                &mut budget,
                root,
                data,
                &asset.relative_path,
                asset.size,
                full,
            )? {
                verified.entry(digest).or_default().push(candidate);
            } else {
                skipped_unverified += 1;
            }
        }
        for (digest, matches) in verified.into_iter().filter(|(_, group)| group.len() > 1) {
            match &key {
                Key::Hash(size, _) => groups.push(group(
                    format!("{size}:{digest}"),
                    "exact",
                    &["sha256"],
                    matches,
                )),
                Key::Media(media) => group_durations(media, matches, &mut groups),
                Key::Name(_) => unreachable!("name groups do not require content checks"),
            }
        }
    }
    groups.sort_unstable_by(|a, b| a.key.cmp(&b.key));
    let total = groups.len();
    let groups = groups
        .into_iter()
        .skip(args.offset)
        .take(limit)
        .collect::<Vec<_>>();
    Ok(json!({"items": groups, "groups": groups, "total": total,
              "skipped_no_hash": missing_hash, "skipped_unverified": skipped_unverified}))
}

fn nearby(candidates: Vec<Candidate>) -> Vec<Candidate> {
    // A row can belong to a duration group only if it has a close neighbor in time order.
    let mask = (0..candidates.len())
        .map(|index| {
            let duration = candidates[index].duration_ms.unwrap_or_default();
            [index.checked_sub(1), Some(index + 1)]
                .into_iter()
                .flatten()
                .any(|neighbor| {
                    candidates
                        .get(neighbor)
                        .and_then(|item| item.duration_ms)
                        .is_some_and(|other| duration.abs_diff(other) < DURATION_WINDOW_MS)
                })
        })
        .collect::<Vec<_>>();
    candidates
        .into_iter()
        .zip(mask)
        .filter_map(|(row, keep)| keep.then_some(row))
        .collect()
}

fn group_durations(media: &MediaKey, matches: Vec<Candidate>, groups: &mut Vec<Group>) {
    let mut basis = vec![
        "size",
        "duration_within_50ms",
        "media_type",
        "extension",
        "sampled_fingerprint",
    ];
    if media.codec.is_some() {
        basis.push("video_codec");
    }
    if media.dimensions.is_some() {
        basis.push("video_dimensions");
    }
    let mut start = 0;
    let mut cluster = Vec::new();
    for candidate in matches {
        let duration = candidate.duration_ms.unwrap_or_default();
        if duration - start >= DURATION_WINDOW_MS {
            add_duration_group(groups, &basis, start, std::mem::take(&mut cluster));
        }
        if cluster.is_empty() {
            start = duration;
        }
        cluster.push(candidate);
    }
    add_duration_group(groups, &basis, start, cluster);
}

fn add_duration_group(
    groups: &mut Vec<Group>,
    basis: &[&'static str],
    start: u64,
    matches: Vec<Candidate>,
) {
    if matches.len() > 1 {
        let first = &matches[0].asset;
        let key = format!("{}:{start}:{}", first.size, first.asset_id);
        groups.push(group(key, "medium", basis, matches));
    }
}

fn group(
    key: String,
    confidence: &'static str,
    basis: &[&'static str],
    matches: Vec<Candidate>,
) -> Group {
    Group {
        key,
        confidence,
        basis: basis.to_vec(),
        assets: matches
            .into_iter()
            .map(|candidate| candidate.asset)
            .collect(),
    }
}
