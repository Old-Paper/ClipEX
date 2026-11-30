// 职责：声明固定 AI 服务预设与各自请求策略。
// 输入：强类型预设选择，而非用户填写的云端地址。
// 输出：协议族、固定 HTTPS 基址和模型，以及支持的媒体选项。
use crate::models::{AiConfig, AiProviderKind as Kind, AiProviderPreset as Preset};

struct Cloud {
    kind: Kind,
    base: &'static str,
    model: &'static str,
    audio: bool,
}

fn cloud(preset: Preset) -> Option<Cloud> {
    Some(match preset {
        Preset::QwenOmni => Cloud {
            kind: Kind::OpenAi,
            base: "https://dashscope.aliyuncs.com/compatible-mode/v1",
            model: "qwen3.8-omni-flash",
            audio: true,
        },
        Preset::Gemini => Cloud {
            kind: Kind::Gemini,
            base: "https://generativelanguage.googleapis.com",
            model: "gemini-3.1-flash-lite",
            audio: true,
        },
        Preset::Deepseek => Cloud {
            kind: Kind::OpenAi,
            base: "https://api.deepseek.com/v1",
            model: "deepseek-flash",
            audio: false,
        },
        Preset::CustomOrLocal => return None,
    })
}

pub fn console_url(preset: Preset) -> Option<&'static str> {
    Some(match preset {
        Preset::QwenOmni => "https://bailian.console.aliyun.com/",
        Preset::Gemini => "https://aistudio.google.com/apikey",
        Preset::Deepseek => "https://platform.deepseek.com/api_keys",
        Preset::CustomOrLocal => return None,
    })
}

pub(super) fn normalize(settings: &mut AiConfig) {
    let Some(preset) = settings.preset else {
        return;
    };
    if let Some(fixed) = cloud(preset) {
        settings.provider_kind = fixed.kind;
        settings.base_url = fixed.base.into();
        if preset != Preset::Gemini || settings.model_id.is_empty() {
            settings.model_id = fixed.model.into();
        }
        settings.audio_enabled &= fixed.audio;
        settings.disable_thinking &= preset != Preset::Gemini;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cloud_identity_cannot_be_overridden_and_audio_is_capability_limited() {
        for (preset, kind, base, model, audio, disable_thinking) in [
            (
                Preset::QwenOmni,
                Kind::OpenAi,
                "https://dashscope.aliyuncs.com/compatible-mode/v1",
                "qwen3.8-omni-flash",
                true,
                true,
            ),
            (
                Preset::Gemini,
                Kind::Gemini,
                "https://generativelanguage.googleapis.com",
                "gemini-3.1-flash-lite",
                true,
                false,
            ),
            (
                Preset::Deepseek,
                Kind::OpenAi,
                "https://api.deepseek.com/v1",
                "deepseek-flash",
                false,
                true,
            ),
        ] {
            let mut settings = AiConfig {
                preset: Some(preset),
                provider_kind: Kind::Local,
                base_url: "http://localhost:8080".into(),
                model_id: if preset == Preset::Gemini { String::new() } else { "wrong-model".into() },
                disable_thinking: true,
                ..AiConfig::default()
            };
            normalize(&mut settings);
            assert_eq!(settings.provider_kind, kind);
            assert_eq!(settings.base_url, base);
            assert_eq!(settings.model_id, model);
            assert_eq!(settings.audio_enabled, audio);
            assert_eq!(settings.disable_thinking, disable_thinking);
        }
    }

    #[test]
    fn strong_console_dispatch_never_accepts_a_user_address() {
        assert_eq!(
            console_url(Preset::QwenOmni),
            Some("https://bailian.console.aliyun.com/")
        );
        assert_eq!(
            console_url(Preset::Gemini),
            Some("https://aistudio.google.com/apikey")
        );
        assert_eq!(
            console_url(Preset::Deepseek),
            Some("https://platform.deepseek.com/api_keys")
        );
        assert_eq!(console_url(Preset::CustomOrLocal), None);
        assert!(serde_json::from_str::<Preset>(r#""https://example.invalid""#).is_err());
    }
}
