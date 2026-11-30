// 职责：把 MemoryTier 换算为整树预算与 WebView V8 启动参数，登记剪辑黑名单与阈值。
// 输入：MemoryTier。
// 输出：纯函数与常量；不读取系统状态，不修改 WebView2 环境。
use crate::models::MemoryTier;

const GIB: u64 = 1024 * 1024 * 1024;

/// 达到预算 80% 进入压力态；连续 3 次低于 65% 才解除。
pub const PRESSURE_ENTER_PERCENT: u8 = 80;
pub const PRESSURE_EXIT_PERCENT: u8 = 65;

/// 内置剪辑软件黑名单（basename，不区分大小写比较）。
pub const BUILTIN_EDITOR_PROCESSES: &[&str] =
    &["Adobe Premiere Pro.exe", "AfterFX.exe", "Adobe Media Encoder.exe", "Resolve.exe"];

/// 整树 RSS（工作集）预算；无限档返回 None（关闭预算阈值）。
pub fn budget_bytes(tier: MemoryTier) -> Option<u64> {
    match tier {
        MemoryTier::OneGib => Some(GIB),
        MemoryTier::TwoGib => Some(2 * GIB),
        MemoryTier::Unlimited => None,
    }
}

/// `--js-flags=--max-old-space-size=<MiB>` 初始试值；无限档不加参数。
pub fn v8_old_space_mib(tier: MemoryTier) -> Option<u32> {
    match tier {
        MemoryTier::OneGib => Some(192),
        MemoryTier::TwoGib => Some(384),
        MemoryTier::Unlimited => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiers_map_to_documented_values() {
        assert_eq!(budget_bytes(MemoryTier::OneGib), Some(1 << 30));
        assert_eq!(budget_bytes(MemoryTier::TwoGib), Some(2 << 30));
        assert_eq!(budget_bytes(MemoryTier::Unlimited), None);
        assert_eq!(v8_old_space_mib(MemoryTier::OneGib), Some(192));
        assert_eq!(v8_old_space_mib(MemoryTier::TwoGib), Some(384));
        assert_eq!(v8_old_space_mib(MemoryTier::Unlimited), None);
    }
}
