// 职责：验证同步备注变更使用本地 CAS 版本而不改变便携 LWW 顺序。
// 输入：两个临时库及同一时钟不同作者的快照。
// 输出：三方顺序收敛、幂等、冲突档案与旧草稿拒绝的断言。
use super::{asset, export, merge, note, AppDb, ALPHA, ASSET, BRAVO, NOW};
use clipex_lib::{models::NoteWriteResult, sync::merge::list_sync_conflicts};

#[test]
fn equal_clock_winners_advance_local_revision_without_changing_portable_order() {
    const CHARLIE: &str = "42222222-2222-4222-8222-222222222222";
    let dir = tempfile::tempdir().unwrap();
    let left = AppDb::open(&dir.path().join("left.db")).unwrap();
    let right = AppDb::open(&dir.path().join("right.db")).unwrap();
    let left_archive = dir.path().join("left-conflicts");
    let right_archive = dir.path().join("right-conflicts");
    let initial = vec![asset(NOW, ALPHA), note("initial", NOW, ALPHA)];
    merge(&left, &left_archive, initial.clone()).unwrap();
    merge(&right, &right_archive, initial).unwrap();
    let original_revision = left.get_asset_detail(ASSET).unwrap().note_updated_at;
    merge(&left, &left_archive, vec![note("middle", NOW, BRAVO)]).unwrap();
    let middle_revision = left.get_asset_detail(ASSET).unwrap().note_updated_at;
    assert!(middle_revision > original_revision);
    let exported = export(&left, &dir.path().join("middle.json"));
    let middle_wire = exported["records"][1].clone();
    assert_eq!(middle_wire["updated_at"], NOW);
    assert_eq!(middle_wire["device_id"], BRAVO);
    assert_eq!(middle_wire["data"]["extra_json"], serde_json::json!({}));

    let last = note("winner", NOW, CHARLIE);
    merge(&right, &right_archive, vec![last.clone()]).unwrap();
    let right_revision = right.get_asset_detail(ASSET).unwrap().note_updated_at;
    assert_eq!(
        merge(&right, &right_archive, vec![middle_wire])
            .unwrap()
            .unchanged,
        1
    );
    assert_eq!(
        right.get_asset_detail(ASSET).unwrap().note_updated_at,
        right_revision
    );
    merge(&left, &left_archive, vec![last]).unwrap();
    let detail = left.get_asset_detail(ASSET).unwrap();
    assert_eq!(detail.note_body, "winner");
    assert!(detail.note_updated_at > middle_revision);
    assert!(matches!(
        left.upsert_note(ASSET, "stale edit".into(), middle_revision, ALPHA).unwrap(),
        NoteWriteResult::Conflict { body, updated_at }
            if body == "winner" && updated_at == detail.note_updated_at
    ));
    let conflicts = list_sync_conflicts(&left_archive).unwrap();
    assert_eq!(conflicts.len(), 2);
    assert!(conflicts.iter().all(|entry| entry.timestamp == NOW));

    let left_wire = export(&left, &dir.path().join("left-result.json"))["records"][1].clone();
    let right_wire = export(&right, &dir.path().join("right-result.json"))["records"][1].clone();
    assert_eq!(left_wire, right_wire);
    assert_eq!(
        merge(&left, &left_archive, vec![right_wire])
            .unwrap()
            .unchanged,
        1
    );
    assert_eq!(
        left.get_asset_detail(ASSET).unwrap().note_updated_at,
        detail.note_updated_at
    );

    // A metadata-only newer winner can advance its portable clock without replacing the body
    // or rolling back a revision that is already farther ahead.
    merge(&left, &left_archive, vec![note("winner", NOW + 1, ALPHA)]).unwrap();
    assert_eq!(
        left.get_asset_detail(ASSET).unwrap().note_updated_at,
        detail.note_updated_at
    );
    let saved = left
        .upsert_note(ASSET, "authored edit".into(), detail.note_updated_at, ALPHA)
        .unwrap();
    let NoteWriteResult::Saved(saved) = saved else {
        panic!("expected authored edit to save")
    };
    let authored_wire = export(&left, &dir.path().join("authored.json"))["records"][1].clone();
    assert_eq!(authored_wire["updated_at"], saved.updated_at);
    assert_eq!(authored_wire["data"]["body"], "authored edit");
}
