// 职责：异步读取本次媒体下载的当前页面元数据。
// 输入：本次下载的页面 URL 或 WebView2 脚本结果。
// 输出：源页一致时提交只读元数据，失败则使用默认值。
use super::{
    webpage::{metadata, READ_PAGE},
    Context, Downloads,
};
use std::rc::Rc;

use uuid::Uuid;
use webview2_com::{ExecuteScriptCompletedHandler, Microsoft::Web::WebView2::Win32::ICoreWebView2};
use windows::core::PCWSTR;

impl Downloads {
    pub(super) fn capture(&self, ctx: &Context, view: &ICoreWebView2, id: Uuid, source: String) {
        let weak = Rc::downgrade(&self.0);
        let app = ctx.app.clone();
        let callback = ExecuteScriptCompletedHandler::create(Box::new(move |result, json| {
            if let Some(pool) = weak.upgrade() {
                let downloads = Downloads(pool);
                if let Some(t) = downloads.0.borrow_mut().get_mut(&id) {
                    if result.is_ok() {
                        if let Some(mut page) = metadata(&json, &source) {
                            use crate::portal::metadata as sources;
                            if sources::is_pixabay(&t.download.site, &source, t.download.mock) {
                                page.tags.clear();
                                if sources::pixabay_page(&source, t.download.mock)
                                    .is_some_and(|url| sources::pixabay_id(&url).is_none())
                                {
                                    page.author.clear();
                                }
                            }
                            page.pixabay_download = t.download.metadata.pixabay_download.take();
                            t.download.metadata = page;
                        }
                    }
                    t.has_metadata = true;
                }
                downloads.deliver(&app, id);
            }
            Ok(())
        }));
        let script: Vec<u16> = READ_PAGE.encode_utf16().chain([0]).collect();
        if unsafe { view.ExecuteScript(PCWSTR(script.as_ptr()), &callback) }.is_err() {
            if let Some(t) = self.0.borrow_mut().get_mut(&id) {
                t.has_metadata = true;
            }
            self.deliver(&ctx.app, id);
        }
    }
}
