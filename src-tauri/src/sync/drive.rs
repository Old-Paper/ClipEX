// 职责：以 drive.file 在 Google Drive 查找或创建唯一授权备份根。
// 输入：经校验的显示名、Bearer 凭据与显式代理。
// 输出：只在授权账户下可用的稳定目录 ID，不扩大作用域。
use std::{collections::HashSet, time::Duration};

use reqwest::{redirect::Policy, Client, RequestBuilder, Response, StatusCode};
use serde::{de::DeserializeOwned, Deserialize};
use zeroize::Zeroizing;

use crate::{cancel::CancelToken, models::IpcError};

use super::proxy::ResolvedProxy;

#[path = "drive_error.rs"]
mod diagnostic;
pub(super) use diagnostic::{DriveError, DriveStep};

pub(super) const FILES: &str = "https://www.googleapis.com/drive/v3/files";
const FOLDER: &str = "application/vnd.google-apps.folder";
const MAX_RESPONSE: usize = 64 * 1024;
const MAX_LIST_PAGES: usize = 8;
const FOLDER_FIELDS: &str = "id,mimeType,trashed";
const LIST_FIELDS: &str = "kind,incompleteSearch,nextPageToken,files(id,mimeType,trashed)";

#[derive(Default, Deserialize)]
#[serde(default)]
struct Folder {
    id: String,
    #[serde(rename = "mimeType")]
    mime: String,
    trashed: Option<bool>,
}

impl Folder {
    fn checked(self) -> Result<String, DriveError> {
        if self.trashed == Some(false) && self.mime == FOLDER && valid_id(&self.id) {
            Ok(self.id)
        } else {
            Err(DriveError::InvalidResponse)
        }
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 256
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Listing {
    kind: String,
    files: Option<Vec<Folder>>,
    incomplete_search: bool,
    next_page_token: Option<String>,
}

pub(super) fn client(proxy: &ResolvedProxy) -> Result<Client, DriveError> {
    build_client(proxy, Client::builder())
}

fn build_client(
    proxy: &ResolvedProxy,
    builder: reqwest::ClientBuilder,
) -> Result<Client, DriveError> {
    proxy
        .apply_client(
            builder
                .connect_timeout(Duration::from_secs(10))
                .timeout(Duration::from_secs(25))
                .redirect(Policy::none()),
        )
        .map_err(DriveError::Proxy)?
        .build()
        .map_err(|_| DriveError::Network)
}

async fn bounded_body(mut response: Response) -> Result<Zeroizing<Vec<u8>>, DriveError> {
    if response
        .content_length()
        .is_some_and(|length| length > MAX_RESPONSE as u64)
    {
        return Err(DriveError::InvalidResponse);
    }
    let mut bytes = Zeroizing::new(Vec::new());
    while let Some(chunk) = response.chunk().await.map_err(DriveError::transport)? {
        if chunk.len() > MAX_RESPONSE - bytes.len() {
            return Err(DriveError::InvalidResponse);
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

pub(super) async fn json<T: DeserializeOwned>(
    request: RequestBuilder,
    cancel: &CancelToken,
) -> Result<T, DriveError> {
    if cancel.is_cancelled() {
        return Err(DriveError::Cancelled);
    }
    tokio::select! {
        biased;
        _ = async {
            while !cancel.is_cancelled() {
                tokio::time::sleep(Duration::from_millis(35)).await;
            }
        } => Err(DriveError::Cancelled),
        result = async {
            let response = request.send().await.map_err(DriveError::transport)?;
            let status = response.status();
            if status == StatusCode::FORBIDDEN {
                let body = bounded_body(response).await.unwrap_or_default();
                return Err(DriveError::http(status, &body));
            }
            if !status.is_success() {
                return Err(DriveError::http(status, &[]));
            }
            let body = bounded_body(response).await?;
            serde_json::from_slice(&body).map_err(|_| DriveError::InvalidResponse)
        } => result,
    }
}

fn folder_query(root: &str) -> String {
    let name = root.replace('\\', "\\\\").replace('\'', "\\'");
    format!("'root' in parents and mimeType = '{FOLDER}' and name = '{name}'")
}

async fn find_folder(
    client: &Client,
    files: &str,
    root: &str,
    token: &str,
    cancel: &CancelToken,
) -> Result<Option<String>, DriveError> {
    let q = folder_query(root);
    let mut seen = HashSet::new();
    let mut next = None;
    let mut found = None;
    let mut trashed_match = false;
    for _ in 0..MAX_LIST_PAGES {
        let mut request = client.get(files).bearer_auth(token).query(&[
            ("q", q.as_str()),
            ("pageSize", "2"),
            ("fields", LIST_FIELDS),
        ]);
        if let Some(page) = next.as_deref() {
            request = request.query(&[("pageToken", page)]);
        }
        let listing: Listing = json(request, cancel).await?;
        if (listing.kind.is_empty() && listing.files.is_none())
            || (!listing.kind.is_empty() && listing.kind != "drive#fileList")
        {
            return Err(DriveError::InvalidResponse);
        }
        if listing.incomplete_search {
            return Err(DriveError::IncompleteSearch);
        }
        for folder in listing.files.unwrap_or_default() {
            if folder.trashed == Some(true) {
                if folder.mime != FOLDER || !valid_id(&folder.id) {
                    return Err(DriveError::InvalidResponse);
                }
                trashed_match = true;
                continue;
            }
            if found.is_some() {
                return Err(DriveError::Ambiguous);
            }
            found = Some(folder.checked()?);
        }
        let Some(page) = listing.next_page_token.filter(|page| !page.is_empty()) else {
            return if found.is_none() && trashed_match {
                Err(DriveError::RootTrashed)
            } else {
                Ok(found)
            };
        };
        if !seen.insert(page.clone()) {
            return Err(DriveError::IncompleteSearch);
        }
        next = Some(page);
    }
    Err(DriveError::IncompleteSearch)
}

async fn resolve_with(
    client: &Client,
    files: &str,
    root: &str,
    token: &str,
    cancel: &CancelToken,
) -> Result<String, IpcError> {
    if let Some(folder) = find_folder(client, files, root, token, cancel)
        .await
        .map_err(|error| error.ipc(DriveStep::List))?
    {
        return Ok(folder);
    }
    let folder: Folder = json(
        client
            .post(files)
            .bearer_auth(token)
            .query(&[("fields", FOLDER_FIELDS)])
            .json(&serde_json::json!({ "name": root, "mimeType": FOLDER })),
        cancel,
    )
    .await
    .map_err(|error| error.ipc(DriveStep::Create))?;
    folder
        .checked()
        .map_err(|error| error.ipc(DriveStep::Create))
}

pub(super) async fn resolve_folder(
    client: &Client,
    root: &str,
    token: &str,
    cancel: &CancelToken,
) -> Result<String, IpcError> {
    resolve_with(client, FILES, root, token, cancel).await
}

pub(super) async fn inspect_folder(
    client: &Client,
    files: &str,
    id: &str,
    token: &str,
    cancel: &CancelToken,
) -> Result<(), DriveError> {
    if !valid_id(id) {
        return Err(DriveError::InvalidResponse);
    }
    let folder: Folder = json(
        client
            .get(format!("{files}/{id}"))
            .bearer_auth(token)
            .query(&[("fields", FOLDER_FIELDS), ("supportsAllDrives", "true")]),
        cancel,
    )
    .await?;
    if folder.id != id || folder.mime != FOLDER {
        return Err(DriveError::InvalidResponse);
    }
    // Drive v3's `trashed` already includes trash inherited from ancestors.
    // drive.file can grant access to the target without granting access to its parents.
    match folder.trashed {
        Some(false) => Ok(()),
        Some(true) => Err(DriveError::RootTrashed),
        None => Err(DriveError::InvalidResponse),
    }
}

#[cfg(test)]
#[path = "drive_tests.rs"]
pub(super) mod tests;
