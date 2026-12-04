// 职责：创建 STEP 13-B 双库、在线/离线素材与查询夹具。
// 输入：合成图片、中文 AI 字段与临时目录。
// 输出：测试作用域、可验证素材与隔离的 AI 服务。
use clipex_lib::{
    ai::AiService,
    cancel::CancelToken,
    media::scan_root,
    models::{AiSearchMode, AiSearchRequest, AssetCardQuery},
    state::AppState,
};
use std::fs;

pub const QUERY: &str = "适合夜晚追逐戏的紧张压抑氛围音乐";
pub const PRIVATE_FILE: &str = "private-first.png";
pub const PRIVATE_NOTE: &str = "绝密手写备注 alpha_private";

pub struct Fixture {
    pub state: AppState,
    pub a: String,
    pub b: String,
    pub winner: String,
    pub weaker: String,
    _temp: tempfile::TempDir,
}

impl Fixture {
    pub fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let state = AppState::open(temp.path().join("private-data"), None).unwrap();
        let seed = |root_name: &str, names: &[&str]| {
            let root = temp.path().join(root_name);
            fs::create_dir(&root).unwrap();
            for (i, name) in names.iter().enumerate() {
                let path = root.join(name);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                let color = [i as u8, root_name.as_bytes()[3], 140];
                image::RgbImage::from_pixel(40, 40, image::Rgb(color))
                    .save(path)
                    .unwrap();
            }
            let id = state.db.add_root(&root, &state.data_dir).unwrap().root_id;
            assert_eq!(
                scan_root(&state, &id, false, &CancelToken::new())
                    .unwrap()
                    .indexed,
                names.len() as u32
            );
            let cards = state
                .db
                .list_asset_cards(AssetCardQuery {
                    root_id: Some(id.clone()),
                    limit: 20,
                    ..Default::default()
                })
                .unwrap();
            let ids: Vec<_> = names
                .iter()
                .map(|name| {
                    let base = name.rsplit('/').next().unwrap();
                    cards
                        .items
                        .iter()
                        .find(|card| card.file_name.as_deref() == Some(base))
                        .unwrap()
                        .asset_id
                        .clone()
                })
                .collect();
            (id, ids)
        };
        let (a, ids) = seed(
            "LibA",
            &[
                "scene/private-first.png",
                "private-second.png",
                "private-offline.png",
            ],
        );
        let (b, foreign) = seed("LibB", &["bright-foreign.png"]);
        let asset = ids[0].clone();
        let weaker = ids[1].clone();
        state
            .db
            .upsert_note(&asset, PRIVATE_NOTE.into(), None, &state.device_id)
            .unwrap();
        state
            .db
            .set_asset_tags(&asset, vec!["后期/候选".into()], &state.device_id)
            .unwrap();
        state
            .db
            .set_asset_rating(vec![asset.clone()], 4, &state.device_id)
            .unwrap();
        let for_write = asset.clone();
        let second = weaker.clone();
        let removed = ids[2].clone();
        let unrelated = foreign[0].clone();
        state.db.writer().execute(move |db| {
            for (id, cat, moods, words, summary) in [
                (&for_write, "BGM配乐", r#"["悬疑","压抑"]"#, r#"["追逐","夜晚","暗黑"]"#, "夜晚追逐的暗黑合成器"),
                (&second, "参考素材", r#"["中性"]"#, "[]", "夜晚的镜头"),
                (&removed, "BGM配乐", r#"["悬疑"]"#, r#"["追逐"]"#, "夜晚追逐"),
                (&unrelated, "空镜视频", r#"["轻快"]"#, r#"["草地"]"#, "晴朗白日的山坡空镜"),
            ] {
                db.execute("INSERT INTO asset_ai(asset_id,status,asset_category,summary,moods_json,keywords_json,
                    media_traits,provider_kind,model_id,source_fingerprint,analyzed_at,updated_at)
                    VALUES(?1,'ready',?2,?3,?4,?5,'合成','local','fixture','fixture',1,1)",
                    rusqlite::params![id, cat, summary, moods, words])?;
            }
            db.execute("UPDATE locations SET missing=1 WHERE asset_id=?1", [&removed])?;
            Ok(())
        }).unwrap();
        Self {
            state,
            a,
            b,
            winner: asset,
            weaker,
            _temp: temp,
        }
    }

    pub fn service(&self) -> AiService {
        AiService::new(
            self.state.db.clone(),
            self.state.data_dir.clone(),
            None,
            || false,
        )
    }
}

pub fn request(root: Option<&str>, text: &str, mode: AiSearchMode) -> AiSearchRequest {
    AiSearchRequest {
        query: AssetCardQuery {
            root_id: root.map(str::to_owned),
            search_text: Some(text.into()),
            limit: 20,
            ..Default::default()
        },
        mode,
        ..Default::default()
    }
}
