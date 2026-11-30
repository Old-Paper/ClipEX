// 职责：集成验证在线目录推导、精确卡片筛选与 IPC 路径拒绝条件。
// 输入：扫描并复扫含多级目录、相似前缀及缺失文件的临时素材库。
// 输出：断言目录关系、递归计数、分页快照与旧请求兼容性。
#[path = "support/stage1.rs"]
mod stage1;

use std::fs;

use clipex_lib::{
    cancel::CancelToken,
    media::scan_root,
    models::{AssetCardPage, AssetCardQuery, FolderNode, MediaType},
};
use stage1::Library;

fn populated_library() -> Library {
    let library = Library::new();
    for path in [
        "root.txt",
        "fx/direct.txt",
        "fx/Sub/nested.txt",
        "fx/Sub/Deeper/deep.txt",
        "fx_extra/out.txt",
        "特效/a.txt",
        "特效/子/b.txt",
        "特效师/c.txt",
        "%_/percent.txt",
        "%X/near.txt",
        "Alone/Only/final.txt",
        "gone/Missing/dropped.txt",
        "fx/Sub/lost.txt",
    ] {
        let full = library.root.join(path);
        fs::create_dir_all(full.parent().unwrap()).unwrap();
        fs::write(full, path.as_bytes()).unwrap();
    }
    fs::create_dir(library.root.join("empty")).unwrap();
    assert_eq!(library.scan(false).indexed, 13);
    for path in ["gone/Missing/dropped.txt", "fx/Sub/lost.txt"] {
        fs::remove_file(library.root.join(path)).unwrap();
    }
    assert_eq!(library.scan(false).marked_missing, 2);
    library
}

fn query(root_id: Option<&str>, folder: Option<&str>, include: Option<bool>) -> AssetCardQuery {
    AssetCardQuery {
        root_id: root_id.map(str::to_owned),
        media_type: None,
        folder_rel_path: folder.map(str::to_owned),
        include_subfolders: include,
        offset: 0,
        limit: 200,
        ..Default::default()
    }
}

fn assert_page(page: AssetCardPage, total: u64, expected: &[&str]) {
    let mut names = page
        .items
        .iter()
        .map(|card| card.file_name.as_deref().unwrap())
        .collect::<Vec<_>>();
    names.sort_unstable();
    assert_eq!(page.total, total);
    assert_eq!(names, expected);
}

#[test]
fn folders_are_relative_sorted_and_count_only_online_assets() {
    let lib = populated_library();
    let db = &lib.state.db;
    let node = |rel_dir: &str, parent: Option<&str>, name: &str, direct, total| FolderNode {
        root_id: lib.root_id.clone(),
        rel_dir: rel_dir.into(),
        parent_rel_dir: parent.map(str::to_owned),
        name: name.into(),
        direct_count: direct,
        total_count: total,
        modified_at: None,
    };
    let expected = [
        node("%X", None, "%X", 1, 1),
        node("%_", None, "%_", 1, 1),
        node("Alone", None, "Alone", 0, 1),
        node("Alone/Only", Some("Alone"), "Only", 1, 1),
        node("fx", None, "fx", 1, 3),
        node("fx/Sub", Some("fx"), "Sub", 1, 2),
        node("fx/Sub/Deeper", Some("fx/Sub"), "Deeper", 1, 1),
        node("fx_extra", None, "fx_extra", 1, 1),
        node("特效", None, "特效", 1, 2),
        node("特效/子", Some("特效"), "子", 1, 1),
        node("特效师", None, "特效师", 1, 1),
    ];
    let sort_key = str::to_lowercase;
    let mut expected = expected.to_vec();
    expected.sort_by_cached_key(|node| sort_key(&node.rel_dir));
    assert_eq!(
        db.list_folders(Some(lib.root_id.clone())).unwrap(),
        expected
    );

    let sibling = lib.root.with_file_name("sibling");
    fs::create_dir_all(sibling.join("fx")).unwrap();
    fs::write(sibling.join("fx/sibling.txt"), b"other root").unwrap();
    let sibling = db.add_root(&sibling, &lib.state.data_dir).unwrap();
    scan_root(&lib.state, &sibling.root_id, false, &CancelToken::new()).unwrap();
    assert_eq!(
        db.list_folders(Some(lib.root_id.clone())).unwrap(),
        expected
    );
    expected.push(FolderNode {
        root_id: sibling.root_id,
        ..node("fx", None, "fx", 1, 1)
    });
    expected.sort_by_cached_key(|node| (node.root_id.clone(), sort_key(&node.rel_dir)));
    assert_eq!(db.list_folders(None).unwrap(), expected);
    assert_eq!(
        db.list_folders(Some("bad-id".into())).unwrap_err().code,
        "invalid_id"
    );
}

#[test]
fn folder_filters_use_boundaries_and_keep_totals_for_every_page() {
    let lib = populated_library();
    let db = &lib.state.db;
    let root = Some(lib.root_id.as_str());
    for (dir, include, expected) in [
        ("fx", None, &["deep.txt", "direct.txt", "nested.txt"][..]),
        ("fx", Some(false), &["direct.txt"][..]),
        ("fx\\Sub/", Some(true), &["deep.txt", "nested.txt"][..]),
        ("fx/Sub", Some(false), &["nested.txt"][..]),
        ("fx_extra", None, &["out.txt"][..]),
        ("特效", None, &["a.txt", "b.txt"][..]),
        ("特效", Some(false), &["a.txt"][..]),
        ("特效师", None, &["c.txt"][..]),
        ("%_", None, &["percent.txt"][..]),
        ("empty", None, &[][..]),
        ("gone/Missing", None, &[][..]),
    ] {
        let page = db
            .list_asset_cards(query(root, Some(dir), include))
            .unwrap();
        assert_page(page, expected.len() as u64, expected);
    }
    #[cfg(windows)]
    assert_page(
        db.list_asset_cards(query(root, Some("FX\\sub"), None))
            .unwrap(),
        2,
        &["deep.txt", "nested.txt"],
    );
    let mut page_query = query(root, Some("fx"), None);
    for (offset, limit, len) in [(0, 1, 1), (1, 2, 2), (3, 2, 0), (0, 0, 0)] {
        page_query.offset = offset;
        page_query.limit = limit;
        let page = db.list_asset_cards(page_query.clone()).unwrap();
        assert_eq!(page.items.len(), len);
        assert_eq!(page.total, 3);
    }
    page_query.media_type = Some(MediaType::Image);
    page_query.limit = 200;
    assert_page(db.list_asset_cards(page_query).unwrap(), 0, &[]);
}

#[test]
fn old_queries_and_empty_folders_preserve_scope_but_invalid_inputs_fail() {
    let lib = populated_library();
    let db = &lib.state.db;
    let root = Some(lib.root_id.as_str());
    let old: AssetCardQuery = serde_json::from_value(serde_json::json!({
        "root_id": lib.root_id, "media_type": null, "offset": 0, "limit": 20,
    }))
    .unwrap();
    assert_eq!(old.folder_rel_path, None);
    assert_eq!(old.include_subfolders, None);
    assert_eq!(db.list_asset_cards(old).unwrap().total, 11);
    assert_eq!(lib.page(root, None, 0, 20).total, 11);
    assert_eq!(lib.card("root.txt").file_name.as_deref(), Some("root.txt"));
    for folder in [None, Some("")] {
        // The library root is a directory; the unscoped all-library view is not.
        for (selection, direct_count) in [(None, 11), (root, 1)] {
            assert_eq!(
                db.list_asset_cards(query(selection, folder, Some(false)))
                    .unwrap()
                    .total,
                direct_count
            );
        }
    }
    for folder in [
        "..",
        "../escape",
        "fx/../fx_extra",
        "fx\\..\\fx_extra",
        ".",
        "fx/./Sub",
        "C:fx",
        r"C:\Windows",
        "D:/fx",
        "/fx",
        "\\fx",
        "\\\\host\\share",
        "fx/a\0b",
        "fx/a\nb",
        "fx/a\u{7f}b",
        "fx/last. ",
    ] {
        let error = db
            .list_asset_cards(query(root, Some(folder), None))
            .unwrap_err();
        assert_eq!(error.code, "invalid_path", "{folder:?}: {error}");
    }
    assert_eq!(
        db.list_asset_cards(query(None, Some("fx"), None))
            .unwrap_err()
            .code,
        "invalid_path"
    );
    let missing_root = uuid::Uuid::new_v4().to_string();
    assert_eq!(
        db.list_asset_cards(query(Some(&missing_root), Some("fx"), None))
            .unwrap_err()
            .code,
        "root_not_found"
    );
    assert_eq!(
        db.list_asset_cards(query(Some("bad-id"), Some("fx"), None))
            .unwrap_err()
            .code,
        "invalid_id"
    );
}
