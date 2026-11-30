// 职责：验证旧版标签表回退以及导入开关的隔离。
// 输入：合成 Billfish 表结构、临时挂载根和本机库。
// 输出：预览和应用的标签范围、改动计数与源文件完整性断言。

use super::{apply, preview, request, source, write, Connection, Library, DDL, FILES};

pub(super) fn legacy_tag_table_respects_apply_switches() {
    let lib = Library::new();
    write(&lib, "Photos/frame.txt");
    lib.scan(false);
    let asset_id = lib.card("frame.txt").asset_id;
    let path = source(&lib).join(FILES[0]);
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(DDL).unwrap();
    conn.execute_batch(
        "DROP TABLE bf_tag_v2;
         CREATE TABLE bf_tag(id INTEGER PRIMARY KEY, name TEXT, color INTEGER);
         INSERT INTO bf_folder(id,pid,name,seq) VALUES(1,0,'Photos',1);
         INSERT INTO bf_file(id,pid,name) VALUES(1,1,'frame.txt');
         INSERT INTO bf_material_userdata(file_id,note,score) VALUES(1,'ignore note',4);
         INSERT INTO bf_tag VALUES(1,'旧标签',0);
         INSERT INTO bf_tag_join_file VALUES(1,1);",
    )
    .unwrap();
    drop(conn);
    let original = std::fs::read(&path).unwrap();
    let p = preview(&lib.state, &lib.root_id).unwrap();
    assert_eq!((p.matched, p.tags_create, p.tag_bindings), (1, 1, 1));
    let mut req = request(&lib);
    req.import_notes = false;
    req.import_ratings = false;
    req.import_folder_order = false;
    let added = apply(&lib.state, req).unwrap();
    assert_eq!((added.tags_created, added.tag_bindings_added), (1, 1));
    assert_eq!((added.notes_updated, added.ratings_updated), (0, 0));
    assert_eq!(
        (added.folder_groups_updated, added.folders_reordered),
        (0, 0)
    );
    let detail = lib.state.db.get_asset_detail(&asset_id).unwrap();
    assert_eq!(detail.tags, ["旧标签"]);
    assert_eq!(detail.note_body, "");
    assert_eq!(detail.card.rating, 0);
    assert_eq!(std::fs::read(path).unwrap(), original);
}
