// 职责：给独立双向交换目录保留具名配对输入。
// 输入：交换配对 UUID 和用户指定本地目录。
// 输出：供受管双向同步校验和执行的配对描述。
use std::path::PathBuf;

pub struct ExchangePair {
    pub id: String,
    pub directory: PathBuf,
}
