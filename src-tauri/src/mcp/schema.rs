// 职责：发布 MCP 工具白名单、输入约束和返回结构说明。
// 输入：只读、受控写入及撤销的固定契约。
// 输出：供外部客户端发现的 JSON Schema 和工具说明。
use serde_json::{json, Value};

use crate::rights_rules::EffectiveRightsBadge;

use super::{
    ai_status::FAILURE_LIMIT,
    read_rights_filter::STATUS_TOKENS,
    tools_read::{CURSOR_LIMIT, DETAIL_FIELDS, DETAIL_LIMIT, SEARCH_FIELDS, SEARCH_LIMIT},
};

pub(super) fn tools() -> Vec<Value> {
    let text = json!({"type":"string","minLength":1});
    let maybe_text = json!({"type":"string"});
    let switches = json!({"type":"boolean","default":false});
    let enabled = json!({"type":"boolean","default":true});
    let skip = json!({"type":"boolean","default":false,
        "description":"跳过缺失或挂载不可访问的素材，结果见 skipped_assets；未知素材 ID 不跳过"});
    let ids = json!({"type":"array","items":text,"minItems":1,"maxItems":200,"uniqueItems":true});
    let tags = json!({"type":"array","items":text,"maxItems":200,"uniqueItems":true});
    let mut tag_selection = tags.clone();
    tag_selection["minItems"] = json!(1);
    let mut rights_status = json!(STATUS_TOKENS).as_array().unwrap().clone();
    for badge in EffectiveRightsBadge::ALL {
        let token = json!(badge);
        if !rights_status.contains(&token) {
            rights_status.push(token);
        }
    }
    let mut tools = vec![
        tool("clipex_list_libraries", "返回在线素材库及未分类计数（items）", json!({}), &[], false),
        tool("clipex_list_folders", "返回在线库的目录树与直接素材数（items）",
            json!({"root_id":text}), &["root_id"], false),
        tool("clipex_list_tags", "按绑定频次或名称列出在线库标签（items）",
            json!({"root_id":text,"sort":{"enum":["frequency","name"]}}), &[], false),
        tool(
            "clipex_search_assets",
            "检索在线库素材，返回 items 和 next_cursor；未分类可使用 folder_rel=未分类。版权摘要不含证书原文。",
            json!({
                "root_id":text,"folder_rel":maybe_text,"query":maybe_text,"tag":text,"untagged_only":switches,
                "missing_certificate_only":switches,"ai_category":text,"ai_mood":text,"media_kind":text,
                "rights_badge":{"type":"string","enum":EffectiveRightsBadge::ALL,"description":"生效徽章；待核实包括无版权记录素材"},
                "commercial_allowed":{"type":"boolean","description":"true 仅可商用（仍须满足使用条件），false 仅明确不可商用，不含待核实"},
                "attribution_required":{"type":"boolean","description":"true 仅需署名，false 仅不标记署名义务"},
                "note_contains":{"type":"string","description":"备注字面子串，大小写不敏感"},
                "filename_contains":{"type":"string","description":"文件名字面子串，大小写不敏感"},
                "has_note":{"type":"boolean"},"has_ai":{"type":"boolean"},"has_certificate":{"type":"boolean"},
                "rights_status":{"type":"string","enum":rights_status,"description":"支持基础状态与六档徽章；精确徽章请用 rights_badge"},
                "missing":{"type":"boolean","default":false,"description":"true 仅索引已标记缺失的记录；false 仅正常素材"},
                "limit":{"type":"integer","minimum":1,"maximum":SEARCH_LIMIT,"default":50},
                "offset":{"type":"integer","minimum":0,"maximum":10000,"default":0},
                "cursor":{"type":"string","minLength":1,"maxLength":CURSOR_LIMIT,
                    "description":"原样传入上一页 next_cursor，保留原筛选条件；勿与非零 offset 同用"},
                "fields":fields(SEARCH_FIELDS)
            }),
            &[], false,
        ),
        tool(
            "clipex_get_assets_detail",
            "读取最多 500 个在线素材的备注、标签、技术规格、AI 与版权摘要（items；无证书原文）",
            json!({"asset_ids":{"type":"array","items":text,"minItems":1,"maxItems":DETAIL_LIMIT},
                "fields":fields(DETAIL_FIELDS)}),
            &["asset_ids"], false,
        ),
        tool("clipex_batch_tag_assets", "追加或移除素材标签",
            json!({"asset_ids":ids,"add_tags":tags,"remove_tags":tags,"skip_offline":skip,"dry_run":switches}),
            &["asset_ids"], true),
        tool("clipex_batch_move_assets", "按相对路径同库移动，不覆盖文件；默认移动关联边车，未移动项见 orphan_sidecars",
            json!({"asset_ids":ids,"target_rel_dir":maybe_text,"create_dir_if_missing":switches,
                "move_sidecar_files":enabled,"skip_offline":skip,"dry_run":switches}),
            &["asset_ids","target_rel_dir"], true),
        tool("clipex_batch_update_assets", "同目录安全改名（扩展名不变）、评分与编辑备注",
            json!({"items":{"type":"array","minItems":1,"maxItems":200,"items":{
                "type":"object","properties":{"asset_id":text,"new_name":text,"rating":{
                    "type":"integer","minimum":0,"maximum":5},"note":maybe_text,"note_mode":{"enum":["append","replace"]}},
                "required":["asset_id"],"additionalProperties":false}},"skip_offline":skip,"dry_run":switches}),
            &["items"], true),
        tool("clipex_list_recent_batches", "列出最近 20 个可撤销整理批次（items）", json!({}), &[], false),
        tool("clipex_undo_batch", "安全撤销未冲突的 MCP 批次",
            json!({"batch_id":text,"dry_run":switches}), &["batch_id"], true),
    ];
    let mut governance = tool(
        "clipex_merge_or_rename_tags",
        "用 merge(source_tags, target_tag)、rename(source_tag, target_tag) 或 cleanup(tags) 治理标签绑定；跳过项保留原绑定。",
        json!({"mode":{"enum":["merge","rename","cleanup"]},"source_tags":tag_selection,"source_tag":text,
            "target_tag":text,"tags":tag_selection,"skip_offline":skip,"dry_run":switches}),
        &["mode"], true,
    );
    governance["inputSchema"]["oneOf"] = json!([
        {"properties":{"mode":{"const":"merge"}},"required":["source_tags","target_tag"],
            "not":{"anyOf":[{"required":["source_tag"]},{"required":["tags"]}]}},
        {"properties":{"mode":{"const":"rename"}},"required":["source_tag","target_tag"],
            "not":{"anyOf":[{"required":["source_tags"]},{"required":["tags"]}]}},
        {"properties":{"mode":{"const":"cleanup"}},"required":["tags"],
            "not":{"anyOf":[{"required":["source_tag"]},{"required":["source_tags"]},{"required":["target_tag"]}]}}
    ]);
    tools.push(governance);
    let mut rights = tool(
        "clipex_batch_fill_rights",
        "默认只补全缺失的基础版权字段；overwrite=true 覆盖 items 显式提供的值，永不修改证书。",
        json!({"asset_ids":ids,"items":{"type":"array","minItems":1,"maxItems":200,
            "items":{"type":"object","required":["asset_id"],"additionalProperties":false,
                "properties":{"asset_id":text,"source_platform":maybe_text,"author":maybe_text,
                    "source_url":maybe_text,"rights_status":{"enum":STATUS_TOKENS}}}},
            "overwrite":switches,"skip_offline":skip,"dry_run":switches}),
        &[],
        true,
    );
    rights["inputSchema"]["oneOf"] = json!([{"required":["asset_ids"]},{"required":["items"]}]);
    tools.push(rights);
    tools.push(tool(
        "clipex_find_duplicates",
        "返回在线库重复候选（items，旧别名 groups）；每组含 confidence、basis，只有 hash 模式验证完整内容。",
        json!({"mode":{"enum":["hash","size_duration","name_pattern"]},"root_id":text,
            "offset":{"type":"integer","minimum":0,"maximum":10000},
            "limit":{"type":"integer","minimum":1,"maximum":200,"default":50}}),
        &["mode"], false,
    ));
    let mut folders = tool(
        "clipex_manage_folders",
        "新建目录、同库改名或移除空目录；非空错误返回 blocking_entries。remove_empty 可将仅存的边车移入 ClipEX 回收区。",
        json!({"op":{"enum":["create","rename","remove_empty"]},"root_id":text,
            "relative_path":text,"new_name":text,"ignore_sidecar_files":switches,"dry_run":switches}),
        &["op","root_id","relative_path"], true,
    );
    folders["inputSchema"]["oneOf"] = json!([
        {"properties":{"op":{"const":"create"}},"not":{"anyOf":[
            {"required":["new_name"]},{"required":["ignore_sidecar_files"]}]}},
        {"properties":{"op":{"const":"rename"}},"required":["new_name"],
            "not":{"required":["ignore_sidecar_files"]}},
        {"properties":{"op":{"const":"remove_empty"}},"not":{"required":["new_name"]}}
    ]);
    tools.push(folders);
    let mut ai = tool(
        "clipex_enqueue_ai_analyze",
        "以本机 AI 批量队列分析在线素材，返回实际或计划 queued；不创建撤销批次。",
        json!({"asset_ids":ids,"force_reanalyze":switches,"skip_offline":skip,"dry_run":switches}),
        &["asset_ids"],
        true,
    );
    ai["annotations"]["destructiveHint"] = json!(false);
    tools.push(ai);
    tools.push(tool(
        "clipex_ai_queue_status",
        "查询实时队列状态、在线库当前分析状态计数、失败分类及近期失败 items；不含提供方回复。",
        json!({"recent_failures_limit":{"type":"integer","minimum":0,"maximum":FAILURE_LIMIT,"default":20}}),
        &[], false,
    ));
    tools.push(tool(
        "clipex_delete_assets",
        "删除在线素材并清理索引；缺失原件只清索引。默认使用 Windows 系统回收站，不降级为永久删除；显式 to_trash=false 永久删除。不会创建撤销批次；部分失败见 error.receipt.items。",
        json!({"asset_ids":ids,"to_trash":enabled,"dry_run":switches,"skip_offline":{"type":"boolean","default":false,
            "description":"跳过不可访问的挂载；在线但已缺失的素材仍清理索引"}}),
        &["asset_ids"], true,
    ));
    tools
}

fn fields(names: &[&str]) -> Value {
    json!({"type":"array","items":{"type":"string","enum":names},"uniqueItems":true,
        "maxItems":names.len(),"description":"仅返回所选顶层字段；始终含 asset_id；不传则返回完整条目"})
}

fn tool(
    name: &str,
    description: &str,
    properties: Value,
    required: &[&str],
    writes: bool,
) -> Value {
    let description = if writes {
        format!("{description} 成功返回整数 affected_count（dry_run 时为计划数）、dry_run 和可为空的 batch_id；限流错误返回 retry_after_ms。")
    } else {
        description.to_owned()
    };
    json!({"name":name,"description":description,"inputSchema":{
        "type":"object","properties":properties,"required":required,"additionalProperties":false
    },"annotations":{"readOnlyHint":!writes,"destructiveHint":writes,"openWorldHint":false}})
}
