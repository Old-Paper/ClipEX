// 职责：只用具有正常删除护栏的常规 bisync 收敛已选择的媒体版本。
// 输入：已绑定交换对、事前清单、处置涉及的准确路径和内容摘要。
// 输出：经双端重新读取验证的结果，或保留所有候选版本等待复查。
use std::path::{Path, PathBuf};

use crate::{
    cancel::CancelToken,
    models::IpcError,
    sync::{rclone::RcloneStorageProvider, transfer::provider_error},
};

use super::{baseline, disk, stale, Exchange};

pub(super) struct Convergence<'a> {
    pub(super) provider: &'a RcloneStorageProvider,
    pub(super) exchange: &'a Exchange,
    pub(super) workdir: PathBuf,
    pub(super) app_data: &'a Path,
    pub(super) cancel: &'a CancelToken,
}

impl Convergence<'_> {
    pub(super) fn preflight(&self, permitted: &[&str]) -> Result<(), IpcError> {
        let [first, second] =
            baseline::prior(&self.workdir, self.cancel).map_err(provider_error)?;
        let local = self
            .provider
            .conflict_local_inventory(&self.exchange.pair.directory, self.cancel)
            .map_err(provider_error)?;
        let remote = self.remote(true)?;
        if !baseline::matches(&local, &first, permitted)
            || !baseline::matches(&remote, &second, permitted)
        {
            return Err(IpcError::new(
                "media_conflict_exchange_changed",
                "交换对有其它未同步的变化，请先运行普通双向同步，再重新处置。",
            ));
        }
        Ok(())
    }

    pub(super) fn run(&self) -> Result<(), IpcError> {
        self.provider
            .bisync(
                self.app_data,
                &self.exchange.library,
                &self.exchange.pair,
                &self.exchange.mounted,
                self.cancel,
            )
            .map_err(provider_error)
    }

    pub(super) fn verify(&self, name: &str, expected: Option<&str>) -> Result<(), IpcError> {
        self.verify_compatible(name, expected, false)
    }

    pub(super) fn verify_compatible(
        &self,
        name: &str,
        expected: Option<&str>,
        allow_absent: bool,
    ) -> Result<(), IpcError> {
        let local =
            disk::target(&self.exchange.pair.directory, name, false).map_err(provider_error)?;
        let remote = self.remote(false)?;
        let remote = match remote.get(name) {
            Some(size) => Some(
                self.provider
                    .conflict_remote_hash(
                        &self.exchange.library,
                        &self.exchange.pair.id,
                        name,
                        size.size,
                        self.cancel,
                    )
                    .map_err(provider_error)?,
            ),
            None if remote
                .keys()
                .any(|entry| entry.to_lowercase() == name.to_lowercase()) =>
            {
                return Err(stale())
            }
            None => None,
        };
        for actual in [local.hash(self.cancel).map_err(provider_error)?, remote] {
            if actual.as_deref() != expected && !(allow_absent && actual.is_none()) {
                return Err(stale());
            }
        }
        Ok(())
    }

    pub(super) fn absent(&self, name: &str) -> Result<bool, IpcError> {
        let local =
            disk::target(&self.exchange.pair.directory, name, false).map_err(provider_error)?;
        let remote = self.remote(false)?;
        Ok(local.hash(self.cancel).map_err(provider_error)?.is_none()
            && !remote
                .keys()
                .any(|candidate| candidate.to_lowercase() == name.to_lowercase()))
    }

    fn remote(&self, checksum: bool) -> Result<baseline::Inventory, IpcError> {
        self.provider
            .conflict_remote_inventory(
                &self.exchange.library,
                &self.exchange.pair.id,
                checksum,
                self.cancel,
            )
            .map_err(provider_error)
    }
}
