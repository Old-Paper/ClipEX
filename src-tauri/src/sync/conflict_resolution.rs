// 职责：按一次显式选择进行可重试的冲突处置和挂载索引刷新。
// 输入：已登记冲突、目标根、选择、普通 bisync 适配器与取消令牌。
// 输出：准确的双端文件与挂载索引；失败时保存两份候选和进度。
use tauri::Manager;

use crate::{
    cancel::CancelToken,
    folders::paths::PinnedDir,
    media,
    models::{IpcError, SyncMediaConflictResolution, SyncPhase},
    state::AppState,
    sync::{
        account::proxy_error, engine::SyncEngine, proxy, rclone::RcloneStorageProvider,
        rclone_paths as paths, transfer::provider_error,
    },
};

use super::{
    baseline, disk, hex_id,
    journal::{Intent, Store},
    scope, Conflict, Exchange,
};

#[path = "conflict_converge.rs"]
mod converge;
use converge::Convergence;
#[path = "conflict_mount.rs"]
mod mount;
use mount::{outputs, preflight_mount, publish_mounted};

fn stale() -> IpcError {
    IpcError::new(
        "media_conflict_stale",
        "冲突或挂载目标已变更，请刷新后重试。原有文件未覆盖。",
    )
}

fn collision() -> IpcError {
    IpcError::new(
        "media_conflict_target_exists",
        "目标已有不属于此冲突的文件，不会覆盖。",
    )
}

impl SyncEngine {
    pub fn resolve_media_conflict(
        &self,
        request: SyncMediaConflictResolution,
        app: &tauri::AppHandle,
    ) -> Result<(), IpcError> {
        let state = app.state::<AppState>();
        self.with_conflict_lease(|cancel| {
            let (config, route) = {
                let settings = self.settings.read().unwrap();
                (settings.sync.clone(), proxy::effective(&settings))
            };
            let exchange = self.conflict_exchange()?.ok_or_else(stale)?;
            let proxy = proxy::resolve(&route).map_err(proxy_error)?;
            let provider = self.provider(&config, proxy, cancel)?;
            self.phase(SyncPhase::BisyncMedia);
            let root_id =
                self.resolve_conflict_with(&state, &exchange, &provider, &request, cancel)?;
            if app.try_state::<media::live_queue::LiveMedia>().is_some() {
                media::live_events::publish_root(app, root_id);
            }
            Ok(())
        })
    }

    pub(super) fn resolve_conflict_with(
        &self,
        state: &AppState,
        exchange: &Exchange,
        provider: &RcloneStorageProvider,
        request: &SyncMediaConflictResolution,
        cancel: &CancelToken,
    ) -> Result<String, IpcError> {
        let choice = request.choice.ok_or_else(stale)?;
        if !hex_id(&request.id) || paths::uuid(&request.root_id).is_err() {
            return Err(stale());
        }
        let (private, namespace) = provider.conflict_private();
        let scope = scope(
            &exchange.library,
            &exchange.pair.id,
            &exchange.pair.directory,
            namespace,
        )
        .map_err(provider_error)?;
        let store = Store::existing(&private.join("media-conflicts").join(&scope), &scope)
            .map_err(provider_error)?
            .ok_or_else(stale)?;
        let id = request.id.as_str();
        let item = store
            .conflict(id)
            .map_err(provider_error)?
            .ok_or_else(stale)?;
        let root = exchange
            .roots
            .iter()
            .find(|root| root.root_id == request.root_id)
            .ok_or_else(stale)?;
        let workdir = provider
            .bisync_workdir(
                &self.data_dir,
                &exchange.library,
                &exchange.pair,
                &exchange.mounted,
            )
            .map_err(provider_error)?;
        let outputs = outputs(&item, id, choice)?;
        let mounted = PinnedDir::root(root, &self.data_dir).map_err(|_| stale())?;
        preflight_mount(state, &mounted.path, &outputs, &item.local_hash, cancel)?;
        let converge = Convergence {
            provider,
            exchange,
            workdir,
            app_data: &self.data_dir,
            cancel,
        };
        let local = store.backup(id, true).map_err(provider_error)?;
        let remote = store.backup(id, false).map_err(provider_error)?;
        let intent = store.intent(id).map_err(provider_error)?;
        if let Some(intent) = &intent {
            if intent.root_id != root.root_id
                || intent.path_key != root.path_key
                || intent.choice != Some(choice)
            {
                return Err(IpcError::new(
                    "media_conflict_pending",
                    "请使用先前选择的版本和目标，继续这次未完成的处置。",
                ));
            }
        } else {
            converge.preflight(&[])?;
            converge.verify(&item.local, Some(&item.local_hash))?;
            converge.verify(&item.remote, Some(&item.remote_hash))?;
            for (path, _) in &outputs {
                // No output may have been independently recreated on either endpoint.
                if !converge.absent(path)? {
                    return Err(collision());
                }
            }
            let source = &exchange.pair.directory;
            let a = disk::target(source, &item.local, false).map_err(provider_error)?;
            let b = disk::target(source, &item.remote, false).map_err(provider_error)?;
            local
                .publish(&a, &item.local_hash, cancel)
                .map_err(provider_error)?;
            remote
                .publish(&b, &item.remote_hash, cancel)
                .map_err(provider_error)?;
            store
                .commit_intent(
                    id,
                    &Intent {
                        root_id: root.root_id.clone(),
                        path_key: root.path_key.clone(),
                        choice: Some(choice),
                    },
                )
                .map_err(provider_error)?;
        }
        let output_names = outputs
            .iter()
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>();
        if !store.marker(id, "published").map_err(provider_error)? {
            converge.preflight(&output_names)?;
            converge.verify_compatible(&item.local, Some(&item.local_hash), false)?;
            converge.verify_compatible(&item.remote, Some(&item.remote_hash), false)?;
            for (name, expected) in &outputs {
                converge.verify_compatible(name, Some(expected), true)?;
                let backup = if *expected == item.local_hash {
                    &local
                } else {
                    &remote
                };
                disk::target(&exchange.pair.directory, name, false)
                    .map_err(provider_error)?
                    .publish(backup, expected, cancel)
                    .map_err(provider_error)?;
            }
            converge.run()?;
            for (name, expected) in &outputs {
                converge.verify(name, Some(expected))?;
            }
            store.advance(id, "published").map_err(provider_error)?;
        }
        publish_mounted(
            state,
            root,
            &mounted.path,
            &outputs,
            &item.local_hash,
            &local,
            &remote,
            cancel,
        )?;
        for (name, hash, phase) in [
            (&item.local, &item.local_hash, "retired-local"),
            (&item.remote, &item.remote_hash, "retired-remote"),
        ] {
            if !store.marker(id, phase).map_err(provider_error)? {
                converge.preflight(&[name])?;
                for (name, expected) in &outputs {
                    converge.verify(name, Some(expected))?;
                }
                converge.verify_compatible(name, Some(hash), true)?;
                disk::target(&exchange.pair.directory, name, false)
                    .map_err(provider_error)?
                    .retire(hash, cancel)
                    .map_err(provider_error)?;
                converge.run()?;
                converge.verify(name, None)?;
                store.advance(id, phase).map_err(provider_error)?;
            }
        }
        for (name, expected) in &outputs {
            converge.verify(name, Some(expected))?;
        }
        converge.verify(&item.local, None)?;
        converge.verify(&item.remote, None)?;
        store.advance(id, "done").map_err(provider_error)?;
        // The selected versions are now durably indexed and synced. A partially cleaned journal
        // is still safely hidden by its completion marker; cleanup never deletes live media.
        let _ = local.retire(&item.local_hash, &CancelToken::new());
        let _ = remote.retire(&item.remote_hash, &CancelToken::new());
        Ok(root.root_id.clone())
    }
}
