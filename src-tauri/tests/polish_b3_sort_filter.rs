// 职责：经真实分页接口验证九项排序、筛选及旧请求。
// 输入：迁移后的临时库、两个挂载根与七条带边界值的素材。
// 输出：可重复的分页、徽章和筛选结果断言。
use clipex_lib::{db::AppDb, models::*};
use rusqlite::params;
use serde_json::{json, Value};

struct Library {
    db: AppDb,
    _dir: tempfile::TempDir,
}

fn id(n: u8) -> String {
    format!("318b0000-0000-4000-8000-{n:012}")
}

impl Library {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let db = AppDb::open(&dir.path().join("library.db")).unwrap();
        let roots: Vec<_> = ["first", "second"]
            .into_iter()
            .map(|root| {
                let path = dir.path().join(root);
                std::fs::create_dir(&path).unwrap();
                path.to_string_lossy().into_owned()
            })
            .collect();
        db.writer().execute(move |conn| {
            let tx = conn.transaction()?;
            for (i,path) in roots.iter().enumerate() {
                tx.execute("INSERT INTO roots VALUES (?1,?2,?2)", params![id(90+i as u8),path])?;
            }
            let now: i64 = tx.query_row("SELECT CAST(unixepoch('subsec') * 1000 AS INTEGER)", [], |r| r.get(0))?;
            // file, kind, size, rating, duration ms, birth, modification, import age days
            let rows = [
                ("a2", "image", 10, 5, Some(2000), Some(5), 1, Some(0)),
                ("A10", "audio", 20, 3, Some(1000), Some(1), 4, Some(2)),
                ("a02", "video", 10, 5, Some(2000), Some(5), 1, Some(0)),
                ("中文2", "other", 0, 0, None, None, 6, Some(40)),
                ("中文10", "image", 30, 1, Some(0), Some(3), 3, Some(12)),
                ("b1", "audio", 15, 0, None, Some(2), 5, None),
                ("c3", "video", 40, 1, Some(3000), Some(4), 2, Some(6)),
            ];
            for (i, (name, kind, size, rating, duration, birth, mtime, age)) in rows.into_iter().enumerate() {
                let asset = id(i as u8 + 1);
                let root = id(if i < 4 { 90 } else { 91 });
                tx.execute("INSERT INTO assets(asset_id,size_bytes,fingerprint,rating,updated_at,device_id) VALUES(?1,?2,'fixture',?3,1,'fixture')", params![asset,size,rating])?;
                tx.execute("INSERT INTO locations(asset_id,root_id,rel_path,file_name,file_mtime,path_key,file_created) VALUES(?1,?2,?3,?4,?5,?6,?7)", params![asset,root,format!("sets/{name}"),name,mtime,format!("{}/sets/{name}", roots[usize::from(i >= 4)]),birth])?;
                tx.execute("UPDATE assets SET imported_at=?3-?2*86400000 WHERE asset_id=?1",params![asset,age,now])?;
                tx.execute("INSERT INTO media_meta(asset_id,media_type,ext,duration_ms,indexed_at) VALUES(?1,?2,'fake',?3,1)",params![asset,kind,duration])?;
            }
            let rights = [
                (1, "royalty_free", "Pixabay", "certificate"),
                (2, "royalty_free", "example", ""),
                (3, "attribution_required", "Pixabay", "certificate"),
                (4, "non_commercial", "Pixabay", "certificate"),
                (5, "unverified", "", "\u{2000}"),
                (7, "paid_commercial", "example", ""),
            ];
            for (n,status,platform,cert) in rights {
                tx.execute("INSERT INTO asset_rights(asset_id,license_status,source_platform,certificate_text,certificate_saved_at,updated_at,device_id) VALUES(?1,?2,?3,?4,?5,1,'fixture')",params![id(n),status,platform,cert,(!cert.is_empty()).then_some(1)])?;
            }
            for (n,note) in [(1,"indexed note"),(3," \u{3000}"),(5,"second note")] {
                tx.execute("INSERT INTO notes(asset_id,body,updated_at,device_id) VALUES(?1,?2,1,'fixture')",params![id(n),note])?;
            }
            for n in [1, 5] {
                tx.execute("INSERT INTO label_sets(asset_id,updated_at,device_id) VALUES(?1,1,'fixture')",[id(n)])?;
                tx.execute("INSERT INTO asset_tags(asset_id,tag) VALUES(?1,'fx/live')",[id(n)])?;
            }
            tx.commit()
        }).unwrap();
        Self { db, _dir: dir }
    }

    fn assert_page(&self, query: Value, expected: &[u8]) {
        let mut query = query;
        query["limit"] = json!(200);
        let page = self
            .db
            .list_asset_cards(serde_json::from_value(query.clone()).unwrap())
            .unwrap();
        assert_eq!(page.total, expected.len() as u64, "{query}");
        assert_eq!(
            page.items
                .into_iter()
                .map(|row| row.asset_id)
                .collect::<Vec<_>>(),
            expected.iter().copied().map(id).collect::<Vec<_>>()
        );
    }
}

#[test]
fn all_orders_both_directions_and_legacy_default() {
    let lib = Library::new();
    let cases = [
        ("imported_at", [4, 5, 7, 2, 1, 3, 6], [1, 3, 2, 7, 5, 4, 6]),
        ("created_at", [2, 6, 5, 7, 1, 3, 4], [1, 3, 7, 5, 6, 2, 4]),
        ("modified_at", [1, 3, 7, 5, 2, 6, 4], [4, 6, 2, 5, 7, 1, 3]),
        ("name", [1, 3, 2, 6, 7, 4, 5], [5, 4, 7, 6, 2, 1, 3]),
        ("kind", [3, 7, 2, 6, 1, 5, 4], [4, 1, 5, 2, 6, 3, 7]),
        (
            "rights_status",
            [1, 2, 3, 4, 6, 5, 7],
            [7, 6, 5, 4, 3, 2, 1],
        ),
        ("size", [4, 1, 3, 6, 2, 5, 7], [7, 5, 2, 6, 1, 3, 4]),
        ("rating", [7, 5, 2, 1, 3, 6, 4], [1, 3, 2, 7, 5, 6, 4]),
        ("duration", [5, 2, 1, 3, 7, 6, 4], [7, 1, 3, 2, 5, 6, 4]),
    ];
    for (field, asc, desc) in cases {
        lib.assert_page(json!({"sort_field":field,"sort_dir":"asc"}), &asc);
        lib.assert_page(json!({"sort_field":field,"sort_dir":"desc"}), &desc);
    }
    lib.assert_page(
        json!({"root_id":null,"media_type":null,"offset":0}),
        &cases[0].2,
    );
}

#[test]
fn offset_pages_are_stable_with_natural_name_and_id_ties() {
    let lib = Library::new();
    let mut ids = Vec::new();
    for offset in (0..9).step_by(2) {
        let page = lib
            .db
            .list_asset_cards(AssetCardQuery {
                sort_field: Some(AssetSortField::Size),
                sort_dir: Some(AssetSortDir::Asc),
                limit: 2,
                offset,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(page.total, 7);
        ids.extend(page.items.into_iter().map(|row| row.asset_id));
    }
    assert_eq!(ids, [4, 1, 3, 6, 2, 5, 7].map(id));
}

#[test]
fn filters_are_objective_and_compose_across_roots() {
    let lib = Library::new();
    for (filter, expected) in [
        (json!({"media_kinds":["audio","video"]}), vec![3, 2, 6, 7]),
        (json!({"rights_badges":["pixabay_certified"]}), vec![1]),
        (json!({"rights_badges":["free_commercial"]}), vec![2]),
        (json!({"rights_badges":["attribution_commercial"]}), vec![3]),
        (json!({"rights_badges":["non_commercial"]}), vec![4]),
        (json!({"rights_badges":["unverified"]}), vec![6, 5]),
        (json!({"rights_badges":["paid_commercial"]}), vec![7]),
        (json!({"rights_badges":["unfilled"]}), vec![6, 5]),
        (
            json!({"rights_badges":["missing_certificate"]}),
            vec![2, 6, 7, 5],
        ),
        (
            json!({"rights_badges":["pixabay_certified","paid_commercial"]}),
            vec![1, 7],
        ),
        (json!({"ratings":[0,5]}), vec![1, 3, 6, 4]),
        (
            json!({"duration_min_secs":2,"duration_max_secs":2}),
            vec![1, 3],
        ),
        (json!({"duration_min_secs":2.001}), vec![7]),
        (json!({"duration_max_secs":0}), vec![5]),
        (json!({"imported_within":"today"}), vec![1, 3]),
        (json!({"imported_within":"last7d"}), vec![1, 3, 2, 7]),
        (json!({"imported_within":"last30d"}), vec![1, 3, 2, 7, 5]),
        (json!({"untagged":true}), vec![3, 2, 6, 7, 4]),
        (json!({"untagged":false}), vec![1, 5]),
        (json!({"has_note":true}), vec![1, 5]),
        (json!({"has_note":false}), vec![3, 2, 6, 7, 4]),
        (
            json!({"media_kinds":["image"],"tag_prefix":"fx","has_note":true,"rights_badges":["pixabay_certified","unverified"],"ratings":[1,5]}),
            vec![1, 5],
        ),
        (
            json!({"root_id":id(90),"folder_rel_path":"sets","media_kinds":["image"],"tag_prefix":"fx","has_note":true,"min_rating":4}),
            vec![1],
        ),
    ] {
        let mut query = filter;
        query["sort_field"] = json!("name");
        query["sort_dir"] = json!("asc");
        lib.assert_page(query, &expected);
    }
    for (query, code) in [
        (
            AssetCardQuery {
                ratings: Some(vec![6]),
                ..Default::default()
            },
            "invalid_rating",
        ),
        (
            AssetCardQuery {
                duration_min_secs: Some(1.0),
                duration_max_secs: Some(0.0),
                ..Default::default()
            },
            "invalid_duration",
        ),
        (
            AssetCardQuery {
                duration_min_secs: Some(f64::INFINITY),
                ..Default::default()
            },
            "invalid_duration",
        ),
    ] {
        assert_eq!(lib.db.list_asset_cards(query).unwrap_err().code, code);
    }
}
