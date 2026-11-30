// 职责：回归 Pixabay 双语及其他合法语言路径的生产解析和素材绑定。
// 输入：合成页面地址、媒体名称、弹窗结果与纯文本证书。
// 输出：内容分类、同源详情与证书编号匹配断言；不访问网络。
use clipex_lib::{
    models::PortalContentKind as Kind,
    portal::{
        certificate, metadata, pixabay_modal::PixabayDownload, sites, transfer::PageMetadata,
    },
};
use serde_json::json;
use url::Url;

const ORIGIN: &str = "https://pixabay.com";
const EN_LIST: &str = "https://pixabay.com/music/";
const ZH_LIST: &str = "https://pixabay.com/zh/music/";
const EN: &str = "https://pixabay.com/music/winter-track-642079/";
const ZH: &str = "https://pixabay.com/zh/music/winter-track-642079/";

#[test]
fn root_chinese_and_optional_locale_share_category_and_identity_rules() {
    let site = sites::normalize_builtin("pixabay").unwrap();
    assert_eq!(site.url, format!("{ORIGIN}/"));
    for prefix in ["", "/en", "/zh", "/abc", "/abcde", "/pt-BR", "/zh-Hans"] {
        for (category, filename, kind) in [
            ("music", "fixture.mp3", Kind::Music),
            ("sound-effects", "fixture.mp3", Kind::Sfx),
            ("videos", "fixture.mp4", Kind::Video),
            ("photos", "fixture.jpg", Kind::Image),
            ("illustrations", "fixture.jpg", Kind::Image),
            ("vectors", "fixture.png", Kind::Image),
            ("images", "fixture.png", Kind::Image),
            ("gifs", "fixture.gif", Kind::Image),
        ] {
            let page = format!("{ORIGIN}{prefix}/{category}/synthetic-642079/");
            let item =
                metadata::derive(&site, &page, filename, &PageMetadata::default(), false).unwrap();
            assert_eq!(item.content_kind, kind, "{page}");
            assert_eq!(item.source_asset_id, "642079", "{page}");
            assert_eq!(item.source_url, page);
        }
    }
    for page in [
        "https://pixabay.com/abcdef/music/synthetic-642079/",
        "https://pixabay.com/a1/music/synthetic-642079/",
        "https://pixabay.com/zh/en/music/synthetic-642079/",
        "https://pixabay.com/music//synthetic-642079/",
        "https://pixabay.com/music/music/synthetic-642079/",
        "https://pixabay.com/users/music/synthetic-642079/",
        "https://www.pixabay.com/zh/music/synthetic-642079/",
        "https://pixabay.com:444/zh/music/synthetic-642079/",
        "https://pixabay.com.example.org/zh/music/synthetic-642079/",
    ] {
        let item =
            metadata::derive(&site, page, "fixture.mp3", &PageMetadata::default(), false).unwrap();
        assert!(
            item.source_asset_id.is_empty() && item.source_url.is_empty(),
            "{page}"
        );
    }
}

#[test]
fn cross_language_probe_binds_only_the_same_origin_and_asset() {
    for (list, detail, prefix) in [(EN_LIST, ZH, "/zh"), (ZH_LIST, EN, "")] {
        let list = Url::parse(list).unwrap();
        let route = format!("{ORIGIN}{prefix}/music/winter-track-642079/certificate/");
        let download = PixabayDownload::new("642079".into());
        let probe = |source_url: &str, href: &str| {
            json!({ "author": "Synthetic Author", "source_url": source_url,
                "routes": [{ "href": href, "dialog": true, "labeled": true }]
            })
            .to_string()
        };
        for suspect in [
            detail.replace("642079", "642080"),
            detail.replace("pixabay.com", "www.pixabay.com"),
            detail.replace("pixabay.com", "pixabay.com.example.org"),
            detail.replace("pixabay.com", "pixabay.com:444"),
        ] {
            assert!(download.claim_tag_detail(&list, &suspect, false).is_none());
            assert!(download
                .certificate_url(&list, &probe(&suspect, &route))
                .is_none());
        }
        for suspect in [
            route.replace("642079", "642080"),
            route.replace("pixabay.com", "www.pixabay.com"),
            format!("{route}?asset_id=642080"),
        ] {
            assert!(download
                .certificate_url(&list, &probe(detail, &suspect))
                .is_none());
        }
        assert_eq!(
            download
                .certificate_url(&list, &probe(detail, &route))
                .unwrap()
                .as_str(),
            route
        );
        let tracked = format!("{detail}?utm_source=fixture#anchor");
        assert_eq!(
            download
                .claim_tag_detail(&list, &tracked, false)
                .unwrap()
                .as_str(),
            detail
        );
        assert!(download.claim_tag_detail(&list, detail, false).is_none());
        let text = format!(
            "PIXABAY LICENSE CERTIFICATE\nAudio File ID: 642079\nAudio File URL: {detail}\n"
        );
        let cert = certificate::parse(text.as_bytes(), "opaque.txt", list.as_str(), None).unwrap();
        assert_eq!(cert.asset_id, "642079");
        assert_eq!(cert.source_url, detail);
        let wrong = text.replace(detail, &detail.replace("642079", "642080"));
        assert_eq!(
            certificate::parse(wrong.as_bytes(), "opaque.txt", list.as_str(), None),
            Err(certificate::CertificateError::Format)
        );
    }
}
