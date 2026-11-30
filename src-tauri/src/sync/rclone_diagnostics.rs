// 职责：按 Rclone 官方退出状态生成脱敏的同步错误。
// 输入：已退出的 Rclone 进程的数值状态，不接收任何日志或命令参数。
// 输出：固定的 IPC 错误码和提示；未知状态使用固定兜底。
use crate::models::IpcError;

pub(super) fn exit_error(code: i32) -> IpcError {
    // Rclone v1.76.0 lib/exitcode: an exit category is not a root-cause diagnosis.
    let (code, message) = match code {
        1 => ("rclone_exit_uncategorized", "Rclone 报告未分类错误。"),
        2 => ("rclone_exit_usage", "Rclone 拒绝了调用参数。"),
        3 => ("rclone_remote_missing", "Rclone 未找到源或目标目录。"),
        4 => ("rclone_exit_file_missing", "Rclone 未找到源或目标文件。"),
        5 => ("rclone_exit_temporary", "Rclone 报告可重试的临时错误。"),
        6 => ("rclone_exit_no_retry", "Rclone 报告不应自动重试的错误。"),
        7 => ("rclone_exit_fatal", "Rclone 遇到不能通过重试解决的错误。"),
        8 => ("rclone_exit_transfer_limit", "Rclone 达到传输量上限。"),
        9 => ("rclone_exit_no_transfer", "Rclone 报告没有发生传输。"),
        10 => ("rclone_exit_duration_limit", "Rclone 达到传输时长上限。"),
        _ => ("rclone_exit_unknown", "Rclone 返回了无法识别的退出状态。"),
    };
    IpcError::new(code, message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync::{provider::ProviderError, transfer::provider_error};

    #[test]
    fn rclone_exit_categories_cross_ipc_as_fixed_codes() {
        let cases = [
            "rclone_exit_uncategorized",
            "rclone_exit_usage",
            "rclone_remote_missing",
            "rclone_exit_file_missing",
            "rclone_exit_temporary",
            "rclone_exit_no_retry",
            "rclone_exit_fatal",
            "rclone_exit_transfer_limit",
            "rclone_exit_no_transfer",
            "rclone_exit_duration_limit",
        ];
        for (index, expected) in cases.into_iter().enumerate() {
            let status = index as i32 + 1;
            let failure = if status == 3 {
                ProviderError::RcloneDirectoryMissing
            } else {
                ProviderError::RcloneExit(status)
            };
            assert_eq!(provider_error(failure).code, expected);
        }
        let unknown = exit_error(11);
        assert_eq!(unknown.code, "rclone_exit_unknown");
        for status in [0, 42, i32::MIN, i32::MAX] {
            assert_eq!(provider_error(ProviderError::RcloneExit(status)), unknown);
        }
    }

    #[test]
    fn rclone_app_side_failures_have_distinct_codes_without_exit_status() {
        for (failure, expected) in [
            (ProviderError::RcloneStartFailed, "rclone_start_failed"),
            (ProviderError::RcloneWaitFailed, "rclone_wait_failed"),
            (ProviderError::RcloneOutputFailed, "rclone_output_failed"),
            (ProviderError::RcloneMissing, "rclone_missing"),
            (ProviderError::Cancelled, "sync_cancelled"),
            (ProviderError::Integrity, "sync_integrity"),
        ] {
            assert_eq!(provider_error(failure).code, expected);
        }
    }
}
