// 职责：验证本地查询的四种素材字段与特殊字符处理。
// 输入：已索引的合成文件、标签、备注和 AI 摘要。
// 输出：通过公开服务验证命中原因和字面标点，不使用端点。
#[path = "support/stage5b_ai_fixture.rs"]
#[allow(dead_code)]
mod fixture;

use clipex_lib::models::AiSearchMode;
use fixture::{request, Fixture};

#[tokio::test]
async fn local_search_hits_four_fields_and_accepts_literal_punctuation() {
    let f = Fixture::new();
    let db = &f.state.db;
    let baseline = db.get_asset_detail(&f.winner).unwrap().note_updated_at;
    db.upsert_note(
        &f.winner,
        r#"手写 needle-note %_\"#.into(),
        baseline,
        &f.state.device_id,
    )
    .unwrap();
    let id = f.winner.clone();
    f.state
        .db
        .writer()
        .execute(move |db| {
            db.execute(
                "UPDATE asset_ai SET summary='distinctsummarytoken' WHERE asset_id=?1",
                [&id],
            )?;
            Ok(())
        })
        .unwrap();
    let search = f.service();
    for (query, reason) in [
        ("first", "文件名"),
        ("候选", "手动标签"),
        ("needle-note", "备注"),
        ("distinctsummarytoken", "AI 摘要"),
        (r"%_\", "备注"),
    ] {
        let res = search
            .search_assets(request(Some(&f.a), query, AiSearchMode::Local))
            .await
            .unwrap();
        assert_eq!(res.page.total, 1, "{query}: {res:?}");
        assert_eq!(res.page.items[0].asset_id, f.winner);
        assert!(
            res.reasons[0]
                .reasons
                .iter()
                .any(|item| item.starts_with(reason)),
            "{query}: {res:?}"
        );
    }
    for query in [r#"\""#, "()[]*^: + -", "NEAR( AND OR NOT"] {
        let result = search
            .search_assets(request(Some(&f.a), query, AiSearchMode::Local))
            .await
            .unwrap();
        assert_eq!(result.page.total, 0, "{query}: {result:?}");
    }
}
