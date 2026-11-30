// 职责：按本地媒体类型限制 AI 分类，并滤除与媒体矛盾的建议。
// 输入：可信媒体类型、经格式与凭据校验的模型建议。
// 输出：使用同一白名单生成提示，并按需回退、清理建议；无 I/O。
use crate::models::{AiSuggestion, MediaType};

const BGM: &str = "BGM配乐";
pub(super) const SFX: &str = "音效SFX";
// Ready rows require at least one mood in the existing DB contract.
pub(super) const UNASSESSED_MOOD: &str = "未判断";
const VOICEOVER: &str = "人声旁白";
const FOOTAGE: &str = "空镜视频";
const TRANSITION: &str = "转场特效";
const PICTURE: &str = "平面图片";
const TEXTURE: &str = "纹理背景";
const OTHER: &str = "其他";

pub(super) fn allowed(kind: MediaType) -> &'static [&'static str] {
    match kind {
        MediaType::Audio => &[BGM, SFX, VOICEOVER],
        MediaType::Video => &[FOOTAGE, TRANSITION],
        MediaType::Image => &[PICTURE, TEXTURE],
        MediaType::Other => &[OTHER],
    }
}

pub(super) fn is_known(category: &str) -> bool {
    matches!(category, "设计工程" | "参考素材")
        || [
            MediaType::Audio,
            MediaType::Video,
            MediaType::Image,
            MediaType::Other,
        ]
        .into_iter()
        .any(|kind| allowed(kind).contains(&category))
}

pub(super) fn guard(kind: MediaType, suggestion: &mut AiSuggestion) {
    if !allowed(kind).contains(&suggestion.asset_category.as_str()) {
        suggestion.asset_category = match kind {
            // Duration alone is not evidence of music; always use the neutral audio class.
            MediaType::Audio => SFX,
            MediaType::Video => FOOTAGE,
            MediaType::Image => PICTURE,
            MediaType::Other => OTHER,
        }
        .into();
        // A wrong-family audio category makes even apparently neutral tags unreliable.
        if kind == MediaType::Audio {
            suggestion.summary = "分类与音频类型不符，按音效归类。".into();
            suggestion.media_traits.clear();
            suggestion.moods = vec![UNASSESSED_MOOD.into()];
            suggestion.keywords.clear();
            return;
        }
    }

    let markers: &[&str] = match kind {
        MediaType::Audio => &[
            "空镜", "画面", "镜头", "视频", "图像", "图片", "照片", "光线", "色调", "色彩", "构图",
            "景深", "摄影", "特写", "全景", "近景", "远景", "字幕", "画质", "video", "footage",
            "camera", "image", "visual", "b-roll", "b roll",
        ],
        MediaType::Image => &[
            "音频",
            "音效",
            "配乐",
            "旁白",
            "转录",
            "audio",
            "bgm",
            "sfx",
            "voiceover",
        ],
        // Video can carry both visual and audible evidence.
        MediaType::Video | MediaType::Other => return,
    };
    let contradicts = |word: &str| {
        let folded = word.to_ascii_lowercase();
        markers.iter().any(|marker| folded.contains(*marker))
    };
    suggestion.moods.retain(|word| !contradicts(word));
    if suggestion.moods.is_empty() {
        suggestion.moods.push(UNASSESSED_MOOD.into());
    }
    suggestion.keywords.retain(|word| !contradicts(word));
    if kind == MediaType::Audio {
        if contradicts(&suggestion.summary) {
            suggestion.summary = "此素材为音频，未记录画面描述。".into();
        }
        if contradicts(&suggestion.media_traits) {
            suggestion.media_traits.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_replaces_video_category_and_discards_unreliable_descriptions() {
        let mut suggestion = AiSuggestion {
            asset_category: "空镜视频".into(),
            summary: "窗边一只咖啡杯".into(),
            media_traits: "柔和光线".into(),
            moods: vec!["静谧画面".into()],
            keywords: vec!["空镜".into(), "咖啡杯".into()],
        };
        guard(MediaType::Audio, &mut suggestion);
        assert_eq!(suggestion.asset_category, "音效SFX");
        assert_eq!(suggestion.summary, "分类与音频类型不符，按音效归类。");
        assert!(suggestion.media_traits.is_empty());
        assert_eq!(suggestion.moods, [UNASSESSED_MOOD]);
        assert!(suggestion.keywords.is_empty());
    }

    #[test]
    fn valid_audio_category_still_filters_visual_moods_and_tags() {
        let mut suggestion = AiSuggestion {
            asset_category: "BGM配乐".into(),
            summary: "轻快的合成器旋律".into(),
            media_traits: "镜头拉近".into(),
            moods: vec!["轻快".into(), "明亮画面".into()],
            keywords: vec!["合成器".into(), "咖啡杯空镜".into(), "B-Roll".into()],
        };
        guard(MediaType::Audio, &mut suggestion);
        assert_eq!(suggestion.asset_category, "BGM配乐");
        assert_eq!(suggestion.summary, "轻快的合成器旋律");
        assert!(suggestion.media_traits.is_empty());
        assert_eq!(suggestion.moods, ["轻快"]);
        assert_eq!(suggestion.keywords, ["合成器"]);
    }

    #[test]
    fn video_and_image_keep_allowed_categories_and_use_generic_fallbacks() {
        for (kind, wrong, fallback, valid) in [
            (MediaType::Video, "平面图片", "空镜视频", "转场特效"),
            (MediaType::Image, "转场特效", "平面图片", "纹理背景"),
        ] {
            let mut suggestion = AiSuggestion {
                asset_category: wrong.into(),
                keywords: vec!["配乐".into(), "山景".into()],
                ..Default::default()
            };
            guard(kind, &mut suggestion);
            assert_eq!(suggestion.asset_category, fallback);
            if kind == MediaType::Image {
                assert_eq!(suggestion.keywords, ["山景"]);
            } else {
                assert_eq!(suggestion.keywords, ["配乐", "山景"]);
            }
            suggestion.asset_category = valid.into();
            guard(kind, &mut suggestion);
            assert_eq!(suggestion.asset_category, valid);
        }
    }
}
