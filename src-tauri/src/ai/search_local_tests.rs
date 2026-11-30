// 职责：验证本地混合检索的分词、排序和解释。
// 输入：合成中文句子及公开测试字段。
// 输出：不访问网络或真实素材的规则回归。
use super::*;

#[test]
fn mixed_chinese_sentence_matches_synonyms_and_context() {
    let terms = Terms::new("适合夜晚追逐戏的紧张压抑氛围音乐", &AiExpansion::default()).unwrap();
    let moods = ["悬疑".to_owned()];
    let (rank, reasons) = score(
        &terms,
        SearchFields {
            category: "BGM配乐",
            moods: &moods,
            summary: "夜晚的街头追逐",
            ..Default::default()
        },
    );
    assert_eq!(rank.tier, 5);
    assert!(rank.coverage > 2);
    assert_eq!(
        reasons,
        ["AI 类型：BGM配乐", "AI 情绪：悬疑", "AI 摘要：夜晚"]
    );
    assert!(!terms.fts_query().contains("适合"));
}

#[test]
fn literal_notes_do_not_expose_surrounding_text() {
    let terms = Terms::new("PIANO", &AiExpansion::default()).unwrap();
    let (_, reasons) = score(
        &terms,
        SearchFields {
            note: "sensitive phrase - piano clip",
            ..Default::default()
        },
    );
    assert_eq!(reasons, ["备注：piano"]);
    let (rank, _) = score(
        &terms,
        SearchFields {
            keywords: &["pianola".to_owned()],
            ..Default::default()
        },
    );
    assert!(!rank.matched());
    let (rank, reasons) = score(
        &terms,
        SearchFields {
            name: "pianola.wav",
            ..Default::default()
        },
    );
    assert!(rank.matched());
    assert_eq!(reasons, ["文件名：piano"]);
}
