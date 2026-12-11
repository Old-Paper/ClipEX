// 职责：在本机提取中英文查询词并计算可解释相关性。
// 输入：用户查询、可选的显式扩写、本地索引字段。
// 输出：有界查询词、FTS 字面查询、相关性与实际命中原因。
use std::collections::HashSet;
use unicode_normalization::UnicodeNormalization;
use crate::models::{AiExpansion, IpcError};

const MAX_QUERY: usize = 240;
const MAX_CONCEPTS: usize = 48;
const SYNONYMS: &[&[&str]] = &[
    &["bgm", "bgm配乐", "背景音乐", "氛围音乐", "配乐", "音乐"],
    &["sfx", "音效sfx", "音效", "sound effect", "sound effects"],
    &["压抑", "紧张", "悬疑", "suspense", "tense"],
    &["欢快", "轻快", "搞怪", "upbeat", "playful"],
    &["空镜", "空镜视频", "风景", "航拍", "scenery", "aerial"],
];
const FILLER: &[&str] = &[
    "帮我",
    "给我",
    "我想要",
    "我需要",
    "找一些",
    "找一个",
    "找一段",
    "找一张",
    "适合",
    "用于",
    "可以用在",
    "使用在",
    "那种",
    "一段",
    "一些",
    "的",
    "和",
    "与",
    "以及",
    "for",
    "the",
    "to",
    "a",
    "an",
    "some",
    "find",
    "please",
    "looking",
    "with",
    "and",
    "of",
    "me",
];

#[derive(Default)]
pub(crate) struct Terms {
    concepts: Vec<Vec<String>>,
    pub(crate) literal: String,
}

impl Terms {
    pub(crate) fn new(text: &str, expansion: &AiExpansion) -> Result<Self, IpcError> {
        if text.contains('\0') || text.chars().take(MAX_QUERY + 1).count() > MAX_QUERY {
            return Err(IpcError::new(
                "invalid_search",
                "搜索文字过长或包含无效字符。",
            ));
        }
        let text = normalize(text);
        let mut out = Self {
            literal: text.clone(),
            ..Self::default()
        };
        let mut remainder = text.clone();
        for aliases in SYNONYMS {
            if aliases.iter().any(|alias| contains_word(&text, alias)) {
                out.concepts
                    .push(aliases.iter().map(|term| (*term).to_owned()).collect());
                for alias in aliases.iter().filter(|alias| alias.chars().any(is_han)) {
                    remainder = remainder.replace(alias, " ");
                }
            }
        }
        for filler in FILLER.iter().filter(|word| word.chars().any(is_han)) {
            remainder = remainder.replace(filler, " ");
        }
        let mut plain: HashSet<String> = out.concepts.iter().flatten().cloned().collect();
        // Model-proposed words are bounded and do not replace the user's own terms.
        for value in [&expansion.categories, &expansion.moods, &expansion.keywords]
            .into_iter()
            .flat_map(|values| values.iter().take(12))
        {
            if value.chars().take(41).count() <= 40 && !value.contains('\0') {
                add_concept(&mut out, &mut plain, normalize(value));
            }
        }
        let mut offset = 0;
        while offset < remainder.len() {
            let chunk = &remainder[offset..];
            let first = chunk.chars().next().expect("non-empty chunk");
            if !first.is_alphanumeric() {
                offset += first.len_utf8();
                continue;
            }
            let run: String = chunk
                .chars()
                .take_while(|ch| ch.is_alphanumeric() && is_han(*ch) == is_han(first))
                .collect();
            offset += run.len();
            if is_han(first) {
                let chars: Vec<_> = run.chars().collect();
                if chars.len() <= 6 {
                    add_concept(&mut out, &mut plain, run);
                }
                for pair in chars.windows(2) {
                    add_concept(&mut out, &mut plain, pair.iter().collect());
                }
            } else if !FILLER.contains(&run.as_str()) {
                add_concept(&mut out, &mut plain, run);
            }
        }
        Ok(out)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.concepts.is_empty() && self.literal.is_empty()
    }

    pub(crate) fn fts_query(&self) -> String {
        if self.concepts.is_empty() {
            return "\"\"".to_owned();
        }
        self.concepts
            .iter()
            .flatten()
            .map(|word| format!("\"{}\"", word.replace('"', "\"\"")))
            .collect::<Vec<_>>()
            .join(" OR ")
    }
}

fn add_concept(terms: &mut Terms, seen: &mut HashSet<String>, word: String) {
    if terms.concepts.len() < MAX_CONCEPTS
        && word.chars().any(char::is_alphanumeric)
        && seen.insert(word.clone())
    {
        terms.concepts.push(vec![word]);
    }
}

fn is_han(ch: char) -> bool {
    matches!(ch, '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' |
        '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{323af}')
}

fn normalize(text: &str) -> String {
    let folded: String = text.nfkc().flat_map(char::to_lowercase).collect();
    folded.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn contains_word(haystack: &str, word: &str) -> bool {
    if word.chars().any(is_han) {
        return haystack.contains(word);
    }
    let word_neighbor = |c: char| c.is_alphanumeric() && !is_han(c);
    haystack.match_indices(word).any(|(start, matched)| {
        !haystack[..start]
            .chars()
            .next_back()
            .is_some_and(word_neighbor)
            && !haystack[start + matched.len()..]
                .chars()
                .next()
                .is_some_and(word_neighbor)
    })
}

#[derive(Default)]
pub(crate) struct SearchFields<'a> {
    pub category: &'a str,
    pub moods: &'a [String],
    pub keywords: &'a [String],
    pub summary: &'a str,
    pub traits: &'a str,
    pub tags: &'a [String],
    pub name: &'a str,
    pub note: &'a str,
    pub fts_hit: bool,
}

// Ordering is lexicographic: high-confidence fields cannot be outweighed by
// many low-confidence hits. Coverage distinguishes equal-tier candidates.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub(crate) struct Rank {
    tier: u8,
    coverage: u16,
    points: u16,
    fts_hit: bool,
}

impl Rank {
    pub(crate) fn matched(self) -> bool {
        self.tier != 0 || self.fts_hit
    }
}

pub(crate) fn score(terms: &Terms, fields: SearchFields<'_>) -> (Rank, Vec<String>) {
    let category = normalize(fields.category);
    let moods = fields
        .moods
        .iter()
        .map(|word| normalize(word))
        .collect::<Vec<_>>();
    let keywords = fields
        .keywords
        .iter()
        .map(|word| normalize(word))
        .collect::<Vec<_>>();
    let tags = fields
        .tags
        .iter()
        .map(|tag| normalize(tag))
        .collect::<Vec<_>>();
    let summary = normalize(fields.summary);
    let traits = normalize(fields.traits);
    let name = normalize(fields.name);
    let note = normalize(fields.note);
    let mut rank = Rank {
        fts_hit: fields.fts_hit,
        ..Rank::default()
    };
    let mut reasons = [const { None }; 8];
    for aliases in &terms.concepts {
        let contains = |value: &str| aliases.iter().any(|alias| contains_word(value, alias));
        let exact_match = |value: &str| aliases.iter().any(|alias| value == alias);
        let evidence = [
            exact_match(&category).then_some(("AI 类型", fields.category)),
            moods
                .iter()
                .position(|word| exact_match(word))
                .map(|i| ("AI 情绪", fields.moods[i].as_str())),
            keywords
                .iter()
                .position(|word| contains(word))
                .map(|i| ("AI 关键词", fields.keywords[i].as_str())),
            aliases
                .iter()
                .find(|word| contains_word(&summary, word))
                .map(|word| ("AI 摘要", word.as_str())),
            aliases
                .iter()
                .find(|word| contains_word(&traits, word))
                .map(|word| ("AI 特征", word.as_str())),
            aliases
                .iter()
                .find(|word| tags.iter().any(|tag| contains_word(tag, word)))
                .map(|word| ("手动标签", word.as_str())),
            aliases
                .iter()
                .find(|word| contains_word(&name, word))
                .map(|word| ("文件名", word.as_str())),
            aliases
                .iter()
                .find(|word| contains_word(&note, word))
                .map(|word| ("备注", word.as_str())),
        ];
        let tiers = [5, 5, 4, 3, 3, 2, 1, 1];
        if let Some(index) = evidence.iter().position(Option::is_some) {
            rank.tier = rank.tier.max(tiers[index]);
            rank.coverage += 1;
            rank.points += u16::from(tiers[index]);
        }
        for (index, hit) in evidence.into_iter().enumerate() {
            if let Some((label, value)) = hit.filter(|_| reasons[index].is_none()) {
                reasons[index] = Some(format_reason(label, value));
            }
        }
    }
    // Literal lookup also covers punctuation/CJK substrings in tags and cached summaries.
    for (label, value) in [("文件名", &name), ("备注", &note), ("AI 摘要", &summary)]
        .into_iter()
        .chain(tags.iter().map(|tag| ("手动标签", tag)))
    {
        if !rank.matched() && !terms.literal.is_empty() && value.contains(&terms.literal) {
            rank.tier = 1;
            return (rank, vec![format_reason(label, &terms.literal)]);
        }
    }
    let mut reasons: Vec<_> = reasons.into_iter().flatten().take(3).collect();
    if reasons.is_empty() && rank.fts_hit {
        reasons.push("AI 索引词命中".to_owned());
    }
    (rank, reasons)
}

fn format_reason(label: &str, value: &str) -> String {
    let value: String = value.chars().filter(|c| !c.is_control()).take(24).collect();
    format!("{label}：{value}")
}

#[cfg(test)]
#[path = "search_local_tests.rs"]
mod tests;
