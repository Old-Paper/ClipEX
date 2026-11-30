// 职责：按已验证页面语义识别素材内容类型，而非猜测音频扩展名。
// 输入：站点 ID、详情路径、只读 DOM 提示和实际媒体类型。
// 输出：归档内容类型与建议标签。
use url::Url;

use super::ids::{page_parts, pixabay_parts};
use crate::models::{MediaType, PortalContentKind as Kind};

pub(super) fn classify(
    site: Option<&str>,
    page: Option<&Url>,
    hint: &str,
    media: MediaType,
) -> Kind {
    let from_url = site.zip(page).and_then(|(site, page)| {
        let category = if site == "pixabay" {
            pixabay_parts(page)?.first().copied()
        } else {
            page_parts(page).map(|(category, _)| category)
        }
        .unwrap_or_default();
        match (site, category) {
            ("pixabay", "sound-effects") | ("mixkit", "free-sound-effects") | ("freesound", _) => {
                Some(Kind::Sfx)
            }
            ("pixabay", "music") | ("freepd", _) | ("mixkit", "free-stock-music") => {
                Some(Kind::Music)
            }
            ("pixabay", "videos") | ("pexels", "video") | ("mixkit", "free-stock-video") => {
                Some(Kind::Video)
            }
            ("pixabay", "photos" | "illustrations" | "vectors" | "images" | "gifs")
            | ("unsplash", _)
            | ("pexels", "photo")
            | ("openverse", "image")
            | ("mixkit", "free-stock-photo") => Some(Kind::Image),
            _ => None,
        }
    });
    let from_dom = match hint {
        "sfx" => Some(Kind::Sfx),
        "music" => Some(Kind::Music),
        "video" => Some(Kind::Video),
        "image" => Some(Kind::Image),
        _ => None,
    };
    from_url
        .into_iter()
        .chain(from_dom)
        .find(|hint| {
            matches!(
                (*hint, media),
                (Kind::Sfx | Kind::Music, MediaType::Audio)
                    | (Kind::Video, MediaType::Video)
                    | (Kind::Image, MediaType::Image)
            )
        })
        .unwrap_or_else(|| match media {
            MediaType::Video => Kind::Video,
            MediaType::Image => Kind::Image,
            _ => Kind::Other,
        })
}

pub(super) fn tag(kind: Kind) -> Option<&'static str> {
    match kind {
        Kind::Sfx => Some("音效"),
        Kind::Music => Some("音乐"),
        Kind::Video => Some("视频"),
        Kind::Image => Some("图片"),
        Kind::Other => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verified_semantic_context_precedes_dom_and_audio_extension_does_not_guess() {
        let cases = [
            (
                "pixabay",
                "https://pixabay.com/zh/sound-effects/zap-123/",
                "music",
                MediaType::Audio,
                Kind::Sfx,
            ),
            (
                "pixabay",
                "https://pixabay.com/pt-br/music/piano-123/",
                "sfx",
                MediaType::Audio,
                Kind::Music,
            ),
            (
                "pixabay",
                "https://pixabay.com/gifs/wave-123/",
                "",
                MediaType::Image,
                Kind::Image,
            ),
            (
                "freesound",
                "https://freesound.org/",
                "music",
                MediaType::Audio,
                Kind::Sfx,
            ),
            (
                "freepd",
                "https://freepd.com/",
                "sfx",
                MediaType::Audio,
                Kind::Music,
            ),
            (
                "unsplash",
                "https://unsplash.com/",
                "",
                MediaType::Image,
                Kind::Image,
            ),
            (
                "openverse",
                "https://openverse.org/audio/1",
                "music",
                MediaType::Audio,
                Kind::Music,
            ),
            (
                "openverse",
                "https://openverse.org/audio/1",
                "",
                MediaType::Audio,
                Kind::Other,
            ),
            (
                "example",
                "https://example.org/clip",
                "image",
                MediaType::Video,
                Kind::Video,
            ),
        ];
        for (site, page, hint, media, expected) in cases {
            let page = Url::parse(page).unwrap();
            assert_eq!(
                classify(Some(site), Some(&page), hint, media),
                expected,
                "{page}"
            );
        }
    }
}
