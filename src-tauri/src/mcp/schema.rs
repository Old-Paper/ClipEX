// 职责：发布 MCP 工具的封闭白名单与参数约束。
// 输入：只读、受控整理与撤销的固定契约。
// 输出：供外部客户端发现的 JSON Schema，不列出任何物理删除或证书编辑能力。
use serde_json::{json, Value};

use crate::rights_rules::EffectiveRightsBadge;

use super::{read_rights_filter::STATUS_TOKENS, tools_read::DETAIL_LIMIT};

pub(super) fn tools() -> Vec<Value> {
    let text = json!({"type":"string","minLength":1});
    let maybe_text = json!({"type":"string"});
    let switches = json!({"type":"boolean","default":false});
    let ids = json!({"type":"array","items":text,"minItems":1,"maxItems":200,"uniqueItems":true});
    let tags = json!({"type":"array","items":text,"maxItems":200,"uniqueItems":true});
    let mut rights_status = json!(STATUS_TOKENS).as_array().unwrap().clone();
    for badge in EffectiveRightsBadge::ALL {
        let token = json!(badge);
        if !rights_status.contains(&token) {
            rights_status.push(token);
        }
    }
    let mut tools = vec![
        tool(
            "clipex_list_libraries",
            "列出当前在线素材库与未分类计数",
            json!({}),
            &[],
            false,
        ),
        tool(
            "clipex_list_folders",
            "列出在线库的目录树与直接素材数",
            json!({"root_id":text}),
            &["root_id"],
            false,
        ),
        tool(
            "clipex_list_tags",
            "按绑定频次或名称列出在线库标签",
            json!({"root_id":text,"sort":{"enum":["frequency","name"]}}),
            &[],
            false,
        ),
        tool(
            "clipex_search_assets",
            "在在线库内组合检索；可按版权生效徽章、商用许可和署名义务筛选，返回使用规则与署名（不含证书原文）；未分类可使用 folder_rel=未分类",
            json!({
                "root_id":text,"folder_rel":maybe_text,"query":maybe_text,"tag":text,"untagged_only":switches,
                "missing_certificate_only":switches,"ai_category":text,"ai_mood":text,"media_kind":text,
                "rights_badge":{"type":"string","enum":EffectiveRightsBadge::ALL,"description":"生效徽章；待核实包括无版权记录素材"},
                "commercial_allowed":{"type":"boolean","description":"true 仅可商用（仍须满足使用条件），false 仅明确不可商用，不含待核实"},
                "attribution_required":{"type":"boolean","description":"true 仅需署名，false 仅不标记署名义务"},
                "note_contains":{"type":"string","description":"备注字面子串，大小写不敏感"},
                "filename_contains":{"type":"string","description":"文件名字面子串，大小写不敏感"},
                "has_note":{"type":"boolean"},"has_ai":{"type":"boolean"},"has_certificate":{"type":"boolean"},
                "rights_status":{"type":"string","enum":rights_status,"description":"支持基础状态与六档徽章；同名时匹配基础状态，精确徽章请用 rights_badge"},
                "limit":{"type":"integer","minimum":1,"maximum":100},"offset":{"type":"integer","minimum":0}
            }),
            &[],
            false,
        ),
        tool(
            "clipex_get_assets_detail",
            "读取 1 至 50 个在线素材的备注、标签、技术规格、AI 与版权摘要（不含证书原文）",
            json!({"asset_ids":{"type":"array","items":text,"minItems":1,"maxItems":DETAIL_LIMIT}}),
            &["asset_ids"],
            false,
        ),
        tool(
            "clipex_merge_or_rename_tags",
            "合并、重命名或清理标签绑定（不删除素材）",
            json!({
                "mode":{"enum":["merge","rename","cleanup"]},"source_tags":tags,"source_tag":text,"target_tag":text,"tags":tags,"dry_run":switches
            }),
            &["mode"],
            true,
        ),
        tool(
            "clipex_batch_tag_assets",
            "追加或移除素材标签",
            json!({"asset_ids":ids,"add_tags":tags,"remove_tags":tags,"dry_run":switches}),
            &["asset_ids"],
            true,
        ),
        tool(
            "clipex_batch_move_assets",
            "按相对路径同库移动，不覆盖文件",
            json!({"asset_ids":ids,"target_rel_dir":maybe_text,"create_dir_if_missing":switches,"dry_run":switches}),
            &["asset_ids", "target_rel_dir"],
            true,
        ),
        tool(
            "clipex_batch_update_assets",
            "同目录安全改名（扩展名不变）、评分与编辑备注",
            json!({"items":{
            "type":"array","minItems":1,"maxItems":200,"items":{"type":"object","properties":{
                "asset_id":text,"new_name":text,"rating":{"type":"integer","minimum":0,"maximum":5},"note":maybe_text,"note_mode":{"enum":["append","replace"]}
            },"required":["asset_id"],"additionalProperties":false}
        },"dry_run":switches}),
            &["items"],
            true,
        ),
        tool(
            "clipex_list_recent_batches",
            "列出最近 20 个可审计整理批次",
            json!({}),
            &[],
            false,
        ),
        tool(
            "clipex_undo_batch",
            "安全撤销未冲突的 MCP 批次",
            json!({"batch_id":text,"dry_run":{"type":"boolean"}}),
            &["batch_id"],
            true,
        ),
    ];
    let mut rights = tool(
        "clipex_batch_fill_rights",
        "仅补全缺失的基础版权字段（不修改证书）",
        json!({"asset_ids": ids, "items":{"type":"array","minItems":1,"maxItems":200,
            "items":{"type":"object","required":["asset_id"],"additionalProperties":false,
                "properties":{"asset_id":text,"source_platform":maybe_text,"author":maybe_text,
                    "source_url":maybe_text,"rights_status":{"enum":STATUS_TOKENS}}}},
            "dry_run":switches}),
        &[],
        true,
    );
    rights["inputSchema"]["oneOf"] = json!([{"required":["asset_ids"]},{"required":["items"]}]);
    tools.push(rights);
    tools.push(tool(
        "clipex_find_duplicates",
        "只读查找在线库的重复候选",
        json!({"mode":{"enum":["hash","size_duration","name_pattern"]},"root_id":text,
            "offset":{"type":"integer","minimum":0,"maximum":10000},
            "limit":{"type":"integer","minimum":1,"maximum":200,"default":50}}),
        &["mode"],
        false,
    ));
    let mut folders = tool(
        "clipex_manage_folders",
        "新建多级相对目录、同库目录改名或移除空目录",
        json!({"op":{"enum":["create","rename","remove_empty"]}, "root_id":text,
            "relative_path":text,"new_name":text,"dry_run":switches}),
        &["op", "root_id", "relative_path"],
        true,
    );
    folders["inputSchema"]["if"] = json!({"properties":{"op":{"const":"rename"}}});
    folders["inputSchema"]["then"] = json!({"required":["new_name"]});
    folders["inputSchema"]["else"] = json!({"not":{"required":["new_name"]}});
    tools.push(folders);
    let mut ai = tool(
        "clipex_enqueue_ai_analyze",
        "以本机 AI 批量队列分析在线素材（不要求撤销）",
        json!({"asset_ids":ids,"force_reanalyze":switches,"dry_run":switches}),
        &["asset_ids"],
        true,
    );
    ai["annotations"]["destructiveHint"] = json!(false);
    tools.push(ai);
    tools
}

fn tool(
    name: &str,
    description: &str,
    properties: Value,
    required: &[&str],
    writes: bool,
) -> Value {
    json!({"name":name,"description":description,"inputSchema":{
        "type":"object","properties":properties,"required":required,"additionalProperties":false
    },"annotations":{"readOnlyHint":!writes,"destructiveHint":writes,"openWorldHint":false}})
}
