// 职责：在共用回环连接上选择静帧或原有视频播放分支。
// 输入：有界 HTTP 请求及已授权媒体会话。
// 输出：仅代理载荷，或固定 HTTP 错误。
use std::io;
use tokio::net::TcpStream;
use uuid::Uuid;

use super::PreviewEngine;
use crate::media::{still_contract::{StillPreview, StillTier}, stream_body, stream_http::{self, error}};

impl PreviewEngine {
    pub(crate) fn still_url(&self, tier: StillTier, asset: Uuid) -> StillPreview {
        crate::media::still_http::url(self.address, &self.secret, tier, asset)
    }

    pub(super) async fn serve(&self, mut socket: TcpStream) -> io::Result<()> {
        let header = match stream_http::bounded_header(&mut socket).await {
            Ok(header) => header,
            Err(status) => return error(&mut socket, status).await,
        };
        let host = self.address.to_string();
        if header.split(' ').nth(1).is_some_and(|s| s.starts_with("/still-")) {
            if let Some(still) = self.still.get() {
                return still.serve(socket, &header, &host, &self.secret).await;
            }
            return error(&mut socket, "404 Not Found").await;
        }
        let request = match stream_http::parse(&header, &host, &self.secret) {
            Ok(request) => request,
            Err(status) => return error(&mut socket, status).await,
        };
        let Some((generation, Some(session))) = self.generation(request.epoch) else {
            return error(&mut socket, "410 Gone").await;
        };
        if (request.asset, request.mode, request.start)
            != (session.asset, session.mode, session.start)
        {
            return error(&mut socket, "403 Forbidden").await;
        }
        let valid = tokio::select! {
            result = tokio::time::timeout(std::time::Duration::from_secs(3), self.validate(session.asset, session.source.clone(), session.stamp)) => matches!(result, Ok(Ok(()))),
            () = stream_body::cancellation(&generation) => false,
        };
        if !valid || generation.is_cancelled() {
            return error(&mut socket, "410 Gone").await;
        }
        session.send(socket, request, self.ffmpeg.clone(), generation).await
    }
}
