// 职责：识别受支持站点的稳定素材标识。
// 输入：经站点验证的素材 URL 与下载建议文件名。
// 输出：符合各平台格式的素材标识。
use crate::folders::paths::name;
use url::Url;

pub(in crate::portal) fn numeric_id(s: &str) -> Option<&str> {
    (!s.is_empty()
        && s.len() <= 32
        && s.bytes().all(|b| b.is_ascii_digit())
        && s.bytes().any(|b| b != b'0'))
    .then_some(s)
}

fn trailing_numeric(s: &str) -> Option<&str> {
    numeric_id(s.rsplit_once('-').map_or(s, |(_, id)| id))
}

const PIXABAY_CATEGORIES: &[&str] = &[
    "music",
    "sound-effects",
    "videos",
    "photos",
    "illustrations",
    "vectors",
    "images",
    "gifs",
];

fn locale(segment: &str, pixabay: bool) -> bool {
    let (language, region) = segment
        .split_once('-')
        .map_or((segment, None), |(lang, region)| (lang, Some(region)));
    let language_ok = if pixabay {
        (2..=5).contains(&language.len()) && language.bytes().all(|b| b.is_ascii_alphabetic())
    } else {
        language.len() == 2 && language.bytes().all(|b| b.is_ascii_lowercase())
    };
    language_ok
        && region.map_or(true, |region| {
            matches!(region.len(), 2 | 4) && region.bytes().all(|b| b.is_ascii_alphabetic())
        })
}

fn parts(page: &Url, pixabay: bool) -> Option<Vec<&str>> {
    if pixabay && page.path().contains("//") {
        return None;
    }
    let mut parts: Vec<_> = page.path_segments()?.filter(|s| !s.is_empty()).collect();
    if parts.first().is_some_and(|first| {
        locale(first, pixabay)
            && (!pixabay
                || (!first.eq_ignore_ascii_case("users")
                    && !PIXABAY_CATEGORIES
                        .iter()
                        .any(|category| first.eq_ignore_ascii_case(category))))
    }) {
        parts.remove(0);
    }
    Some(parts)
}

pub(in crate::portal) fn pixabay_parts(page: &Url) -> Option<Vec<&str>> {
    parts(page, true)
}

pub(in crate::portal) fn is_pixabay_category(category: &str) -> bool {
    PIXABAY_CATEGORIES.contains(&category)
}

pub(in crate::portal) fn pixabay_path_id<'a>(category: &str, value: &'a str) -> Option<&'a str> {
    if !is_pixabay_category(category) {
        return None;
    }
    trailing_numeric(value)
}

pub(super) fn page_parts(page: &Url) -> Option<(&str, &str)> {
    match parts(page, false)?.as_slice() {
        [category, value] => Some((*category, *value)),
        _ => None,
    }
}

pub(super) fn pixabay_filename_id(filename: &str) -> Option<&str> {
    let stem = std::path::Path::new(filename).file_stem()?.to_str()?;
    if let Some((site, rest)) = stem.split_once('-') {
        if let Some((id, title)) = rest.split_once('-') {
            if site.eq_ignore_ascii_case("pixabay") && !title.is_empty() {
                if let Some(id) = numeric_id(id) {
                    return Some(id);
                }
            }
        }
    }
    let (title, id) = stem.rsplit_once(['-', '_'])?;
    if title.is_empty() || !(4..=10).contains(&id.len()) {
        return None;
    }
    numeric_id(id)
}

pub(super) fn id_for<'a>(site: &str, page: &'a Url) -> Option<&'a str> {
    let path_id = |categories: &[&str]| {
        let (category, value) = page_parts(page)?;
        categories.contains(&category).then_some(value)
    };
    match site {
        "pixabay" => match pixabay_parts(page)?.as_slice() {
            [category, value] => pixabay_path_id(category, value),
            _ => None,
        },
        "pexels" => trailing_numeric(path_id(&["photo", "video"])?),
        "mixkit" => {
            let id = path_id(&[
                "free-stock-video",
                "free-stock-music",
                "free-sound-effects",
                "free-stock-photo",
            ])?;
            slug(id).then_some(id)
        }
        "freesound" => match parts(page, false)?.as_slice() {
            ["people", _, "sounds", id] | ["sounds", id] => numeric_id(id),
            _ => None,
        },
        "unsplash" => {
            let value = path_id(&["photos"])?;
            let id = value.get(value.len().checked_sub(11)?..)?;
            let delimited = value.len() == 11 || value.as_bytes()[value.len() - 12] == b'-';
            (delimited && slug(id)).then_some(id)
        }
        "openverse" => {
            let id = path_id(&["image", "audio"])?;
            uuid::Uuid::parse_str(id)
                .ok()
                .filter(|uuid| uuid.to_string() == id)
                .map(|_| id)
        }
        _ => None,
    }
}

pub(super) fn freepd_id(page: &Url) -> Option<String> {
    let parts: Vec<_> = page.path_segments()?.filter(|s| !s.is_empty()).collect();
    let track = match parts.as_slice() {
        ["music", track] | ["music", _, track] => *track,
        _ => return None,
    };
    let basename = track.strip_suffix(".mp3").unwrap_or(track);
    let mut bytes = basename.bytes();
    let mut decoded = Vec::with_capacity(basename.len());
    while let Some(byte) = bytes.next() {
        let value = if byte == b'%' {
            let hex = |b| char::from(b).to_digit(16).map(|n| n as u8);
            hex(bytes.next()?)? * 16 + hex(bytes.next()?)?
        } else {
            byte
        };
        decoded.push(value);
    }
    let id = String::from_utf8(decoded).ok()?;
    (id.chars().count() <= 128 && name(&id).is_ok()).then_some(id)
}

fn slug(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}
