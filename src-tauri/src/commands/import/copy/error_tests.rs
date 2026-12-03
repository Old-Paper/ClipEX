// 职责：验证相同 Windows 错误在源端与目标端的提示及互斥计数。
// 输入：来源错误码、普通文件和注入同类写入错误的目标。
// 输出：区分共享冲突、普通权限拒绝和目标写入错误的导入回归断言。
use super::*;

#[test]
fn source_sharing_lock_and_access_denied_have_distinct_counters() {
    let path = Path::new("clip.wav");
    let mut result = ImportDropResult::default();
    let mut context = CopyContext {
        private: Path::new(""),
        result: &mut result,
    };
    for code in [32, 33] {
        let err = source_open_error(io::Error::from_raw_os_error(code));
        assert_eq!(err.code, "import_source_locked");
        context.skip(path, err);
    }
    let denied = source_open_error(io::Error::from_raw_os_error(5));
    assert_eq!(denied.code, "import_source_access_denied");
    assert!(denied.message.contains("访问权限"));
    context.skip(path, denied);
    assert_eq!((result.locked_sources, result.skipped), (2, 1));
}

struct FailingTarget(i32);
impl io::Write for FailingTarget {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::Error::from_raw_os_error(self.0))
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn destination_write_failure_does_not_count_as_source_lock() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("readable.wav");
    fs::write(&source, b"sample").unwrap();
    let mut result = ImportDropResult::default();
    let mut context = CopyContext {
        private: Path::new(""),
        result: &mut result,
    };
    for code in [32, 33, 5] {
        let mut input = File::open(&source).unwrap();
        let err = copy_stable(&source, &mut input, &mut FailingTarget(code)).unwrap_err();
        assert_eq!(err.code, "import_target_write_failed");
        assert!(err.message.contains("目标"));
        context.skip(&source, err);
    }
    assert_eq!(
        (result.locked_sources, result.skipped, result.copied),
        (0, 3, 0)
    );
}
