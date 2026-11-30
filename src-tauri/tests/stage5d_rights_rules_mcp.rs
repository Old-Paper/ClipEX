// 职责：核对版权标识优先级、回环 MCP 组合筛选及公开字段边界。
// 输入：合成版权记录、临时 SQLite 与挂载根、受控回环请求。
// 输出：规则矩阵、可信署名、分页分面与证书/来源脱敏断言。
use clipex_lib::{
    models::{AssetRights, LicenseStatus as Manual},
    rights_rules::{evaluate_rights_rule, EffectiveRightsBadge as Badge},
};

const URL: &str = "https://pixabay.com/music/synthetic-source-1234/";
const CERT: &str = "SYNTHETIC_CERT_SECRET\r\n授权证书全文\n";
const BLANK: &str = " \t\n\u{3000}";

#[test]
fn effective_badges_respect_explicit_decisions_and_real_certificate_content() {
    let absent = evaluate_rights_rule(None);
    assert_eq!(absent.effective_badge, Badge::Unverified);
    assert_eq!(absent.commercial_allowed, None);

    let mut row = AssetRights {
        source_platform: " PIXABAY ".into(),
        ..Default::default()
    };
    use Badge::*;
    for (manual, cert, expected, allowed) in [
        (Manual::Unknown, "", Unverified, None),
        (Manual::Unknown, CERT, PixabayCertified, Some(true)),
        (Manual::RoyaltyFree, BLANK, FreeCommercial, Some(true)),
        (
            Manual::AttributionRequired,
            CERT,
            AttributionCommercial,
            Some(true),
        ),
        (Manual::PaidCommercial, CERT, PaidCommercial, Some(true)),
        (Manual::NonCommercial, CERT, NonCommercial, Some(false)),
    ] {
        row.license_status = manual;
        row.certificate_text = cert.into();
        row.certificate_saved_at = Some(1); // A timestamp cannot make whitespace a certificate.
        let rule = evaluate_rights_rule(Some(&row));
        assert_eq!(rule.effective_badge, expected, "{manual:?}");
        assert_eq!(rule.commercial_allowed, allowed, "{manual:?}");
        assert_eq!(rule.attribution_required, expected == AttributionCommercial);
        assert_eq!(rule.certificate_recommended, expected == FreeCommercial);
        assert_eq!(rule.certificate_verified, expected == PixabayCertified);
        assert!(!rule.usage_rule.trim().is_empty(), "{manual:?}");
    }
    row.source_platform = "其他素材网".into();
    row.license_status = Manual::RoyaltyFree;
    assert_eq!(
        evaluate_rights_rule(Some(&row)).effective_badge,
        FreeCommercial
    );
    row.license_label = "pIxAbAy Content License".into();
    assert_eq!(
        evaluate_rights_rule(Some(&row)).effective_badge,
        PixabayCertified
    );
}

#[test]
fn local_attribution_uses_source_fields_without_certificate_text() {
    let mut row = AssetRights {
        license_status: Manual::AttributionRequired,
        source_platform: "Pixabay".into(),
        author_name: "合成作者".into(),
        source_url: URL.into(),
        certificate_text: CERT.into(),
        ..Default::default()
    };
    let rule = evaluate_rights_rule(Some(&row));
    let expected = format!("素材：合成作者 · 来源：Pixabay（{URL}）");
    assert_eq!(rule.attribution_line.as_deref(), Some(expected.as_str()));
    row.author_name = BLANK.into();
    let expected = format!("来源：Pixabay（{URL}）");
    let partial = evaluate_rights_rule(Some(&row));
    assert!(partial.attribution_required);
    assert_eq!(partial.attribution_line.as_deref(), Some(expected.as_str()));
}

#[cfg(windows)]
#[path = "support/stage5c_mcp_support.rs"]
mod support;

#[cfg(windows)]
mod loopback {
    use super::*;
    use clipex_lib::{db::AppDb, mcp::McpService, models::SaveAssetRightsRequest};
    use serde_json::{json, Value};
    use std::{collections::BTreeSet, fs, sync::Arc};
    use uuid::Uuid;

    const SEARCH: &str = "clipex_search_assets";
    const AUTHOR: &str = "合成作者";
    const UNSAFE_AUTHOR: &str = "api_key=RIGHTS_AUTHOR_SECRET";

    fn ids(page: &Value) -> impl Iterator<Item = &str> {
        page["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["asset_id"].as_str().unwrap())
    }

    fn assert_no_leaks(page: &Value) {
        let wire = page.to_string();
        for secret in [
            URL,
            "SYNTHETIC_CERT_SECRET",
            "授权证书全文",
            "certificate_text",
            "source_url",
            "RIGHTS_AUTHOR_SECRET",
        ] {
            assert!(!wire.contains(secret), "MCP leaked {secret}");
        }
    }

    #[test]
    fn rights_filters_precede_pagination_and_keep_private_fields_out_of_mcp() {
        use Manual::{AttributionRequired, PaidCommercial, RoyaltyFree};
        let temp = tempfile::tempdir().unwrap();
        let data = temp.path().join("private-data");
        let db = Arc::new(AppDb::open(&data.join("library.db")).unwrap());
        let device = Uuid::new_v4().to_string();
        let library = temp.path().join("SyntheticLibrary");
        let offline = temp.path().join("OfflineLibrary");
        for path in [&library, &offline] {
            fs::create_dir(path).unwrap();
        }
        let root = db.add_root(&library, &data).unwrap().root_id;
        let off_root = db.add_root(&offline, &data).unwrap().root_id;
        let save = |id: &str, status, author: &str, text: &str| {
            db.save_asset_rights(
                SaveAssetRightsRequest {
                    asset_id: id.into(),
                    license_status: status,
                    source_platform: "Pixabay".into(),
                    author_name: author.into(),
                    source_url: URL.into(),
                    license_label: "Pixabay Content License".into(),
                    certificate_text: Some(text.into()),
                    ..Default::default()
                },
                &device,
            )
            .unwrap();
        };
        let seed = |path: &str| support::seed(&db, &library, &root, &device, path, path.as_bytes());
        let cases = [
            ("pixabay_certified", Manual::Unknown, Some(true)),
            ("free_commercial", RoyaltyFree, Some(true)),
            ("attribution_commercial", AttributionRequired, Some(true)),
            ("paid_commercial", PaidCommercial, Some(true)),
            ("non_commercial", Manual::NonCommercial, Some(false)),
            ("unverified", Manual::Unknown, None),
        ];
        let mut expected_ids = Vec::new();
        for (badge, manual, _) in cases {
            let id = seed(&format!("音效/scary-{badge}.mp3"));
            if badge != "unverified" {
                let cert = if badge == "free_commercial" {
                    BLANK
                } else {
                    CERT
                };
                save(&id, manual, AUTHOR, cert);
            }
            let category = if badge == "pixabay_certified" {
                "BGM配乐"
            } else {
                "音效SFX"
            };
            db.set_asset_tags(&id, vec!["test/恐怖".into()], &device)
                .unwrap();
            let sql_id = id.clone();
            db.writer().execute(move |conn| {
                conn.execute(
                    "INSERT INTO asset_ai(asset_id,status,asset_category,summary,moods_json,keywords_json,
                     media_traits,provider_kind,model_id,source_fingerprint,analyzed_at,updated_at)
                     VALUES(?1,'ready',?2,'合成摘要','[\"悬疑\"]','[]','合成','local','fixture','fixture',1,1)",
                    rusqlite::params![sql_id, category],
                )
            }).unwrap();
            expected_ids.push(id);
        }
        let suspicious = seed("音乐/suspicious.mp3");
        save(&suspicious, AttributionRequired, UNSAFE_AUTHOR, CERT);
        let missing = seed("音效/missing.mp3");
        save(&missing, RoyaltyFree, AUTHOR, CERT);
        db.writer()
            .execute(move |conn| {
                conn.execute(
                    "UPDATE locations SET missing=1 WHERE asset_id=?1",
                    [&missing],
                )
            })
            .unwrap();
        let off_id = support::seed(&db, &offline, &off_root, &device, "offline.mp3", b"off");
        save(&off_id, RoyaltyFree, AUTHOR, CERT);
        fs::rename(&offline, temp.path().join("OfflineRenamed")).unwrap();

        let paid = db.get_asset_rights(&expected_ids[3]).unwrap().unwrap();
        assert_eq!(paid.license_status, PaidCommercial);
        let service = McpService::new(db, data);
        let c = support::client(&service, true);
        let schema = c.rpc("tools/list", json!({}));
        let tools = schema["result"]["tools"].as_array().unwrap();
        let search = tools.iter().find(|tool| tool["name"] == SEARCH).unwrap();
        assert!(tools.iter().all(|tool| {
            let name = tool["name"].as_str().unwrap();
            name == "clipex_batch_fill_rights" || !["rights", "license", "certificate"]
                .iter()
                .any(|key| name.contains(key))
        }));
        let filters = &search["inputSchema"]["properties"];
        assert_eq!(search["annotations"]["readOnlyHint"], true);
        c.refused(SEARCH, json!({"rights_badge":"invented"}));
        c.refused(SEARCH, json!({"commercial_allowed":"true"}));

        let all = c.ok(SEARCH, json!({"root_id":root,"folder_rel":"音效"}));
        assert_eq!(all["total"], 6);
        assert_no_leaks(&all);
        for ((badge, _, allowed), id) in cases.into_iter().zip(&expected_ids) {
            let badges = filters["rights_badge"]["enum"].as_array().unwrap();
            assert!(badges.contains(&json!(badge)));
            let args = json!({"root_id":root,"folder_rel":"音效","rights_badge":badge});
            let page = c.ok(SEARCH, args);
            assert_eq!(page["total"], 1);
            assert!(ids(&page).eq([id.as_str()]));
            let full = all["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["asset_id"] == *id);
            let rights = &page["items"][0]["rights"];
            assert_eq!(*rights, full.unwrap()["rights"]);
            assert_eq!(rights["effective_badge"], badge);
            assert_eq!(rights.get("commercial_allowed"), Some(&json!(allowed)));
            assert_eq!(
                rights["attribution_required"],
                badge == "attribution_commercial"
            );
            assert_eq!(rights["certificate_verified"], badge == "pixabay_certified");
            assert_eq!(
                rights["certificate_recommended"],
                badge == "free_commercial"
            );
            assert!(rights["usage_rule"]
                .as_str()
                .is_some_and(|s| !s.trim().is_empty()));
            if badge == "attribution_commercial" {
                assert_eq!(rights["attribution_line"], "素材：合成作者 · 来源：Pixabay");
            }
            assert_no_leaks(&page);
        }

        let (certified, free, paid, noncommercial) = (
            &expected_ids[0],
            &expected_ids[1],
            &expected_ids[3],
            &expected_ids[4],
        );
        let mut remaining = BTreeSet::from([certified.as_str(), free.as_str(), paid.as_str()]);
        for offset in 0..=3 {
            let args = json!({"root_id":root,"folder_rel":"音效","query":"scary",
                "tag":"test","media_kind":"audio","ai_mood":"悬疑","commercial_allowed":true,
                "attribution_required":false,"offset":offset,"limit":1});
            let page = c.ok(SEARCH, args);
            assert_eq!(page["total"], 3);
            assert_eq!(page["facets"]["moods"], json!([{"value":"悬疑","count":3}]));
            let categories = json!([{"value":"音效SFX","count":2},{"value":"BGM配乐","count":1}]);
            assert_eq!(page["facets"]["categories"], categories);
            assert_eq!(ids(&page).count(), if offset < 3 { 1 } else { 0 });
            for id in ids(&page) {
                assert!(remaining.remove(id));
            }
        }
        assert!(remaining.is_empty());
        let conflict =
            json!({"rights_badge":"attribution_commercial","attribution_required":false});
        assert_eq!(c.ok(SEARCH, conflict)["total"], 0);
        let denied = c.ok(SEARCH, json!({"commercial_allowed":false}));
        assert!(ids(&denied).eq([noncommercial.as_str()]));
        let online = c.ok(SEARCH, json!({"rights_badge":"pixabay_certified"}));
        assert!(ids(&online).eq([certified.as_str()]));
        let flagged = c.ok(
            SEARCH,
            json!({"query":"suspicious","attribution_required":true}),
        );
        assert!(ids(&flagged).eq([suspicious.as_str()]));
        assert_eq!(flagged["items"][0]["rights"]["author"], Value::Null);
        assert_no_leaks(&flagged);
    }
}
