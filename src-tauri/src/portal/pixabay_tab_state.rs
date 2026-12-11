// 职责：按控制器代次隔离证书意图及其原生视图引用。
// 输入：当前 STA 标签代次及证书尝试 token。
// 输出：定向读写和失效时的引用释放。
use super::*;
use std::{cell::RefCell, collections::BTreeMap};

#[derive(Default)]
pub(super) struct State {
    pub(super) seen: Option<(u64, Url)>,
    pub(super) pending: Option<Attempt>,
}

#[derive(Clone)]
pub(super) struct Attempt {
    pub(super) token: Uuid,
    pub(super) generation: u64,
    pub(super) source: Url,
    pub(super) media: Arc<PixabayDownload>,
    pub(super) deadline: Instant,
    pub(super) intent: Option<Intent>,
    pub(super) clicked_at: Option<Instant>,
}

#[derive(Clone)]
pub(super) enum Intent {
    Link(Url, bool),
    Button(bool),
    Done,
}

thread_local! {
    static STATE: RefCell<BTreeMap<u64, State>> = const { RefCell::new(BTreeMap::new()) };
    static VIEW: RefCell<BTreeMap<Uuid, ICoreWebView2>> = const { RefCell::new(BTreeMap::new()) };
}
pub(super) fn get<T>(generation: u64, read: impl FnOnce(&State) -> T) -> T {
    STATE.with_borrow(|all| read(all.get(&generation).unwrap_or(&State::default())))
}
pub(super) fn edit<T>(generation: u64, edit: impl FnOnce(&mut State) -> T) -> T {
    STATE.with_borrow_mut(|all| edit(all.entry(generation).or_default()))
}
pub(super) fn keep(token: Uuid, view: ICoreWebView2) {
    VIEW.with_borrow_mut(|views| views.insert(token, view));
}
pub(super) fn view(token: Uuid) -> Option<ICoreWebView2> {
    VIEW.with_borrow(|views| views.get(&token).cloned())
}
pub(super) fn clear(token: Uuid) {
    STATE.with_borrow_mut(|all| {
        all.retain(|_, state| !state.pending.as_ref().is_some_and(|a| a.token == token))
    });
    VIEW.with_borrow_mut(|views| views.remove(&token));
}
pub(super) fn mark_done(token: Uuid) {
    STATE.with_borrow_mut(|all| {
        if let Some(a) = all
            .values_mut()
            .filter_map(|s| s.pending.as_mut())
            .find(|a| a.token == token)
        {
            a.intent = Some(Intent::Done);
        }
    });
}
pub(super) fn reset_certificate(generation: u64) {
    if let Some(token) = STATE.with_borrow_mut(|all| {
        all.remove(&generation)
            .and_then(|s| s.pending.map(|a| a.token))
    }) {
        VIEW.with_borrow_mut(|views| views.remove(&token));
    }
}

use std::collections::VecDeque;
pub(super) struct Document {
    pub(super) ctx: Context,
    pub(super) seq: u64,
    pub(super) source: Url,
    pub(super) view: ICoreWebView2,
    pub(super) downloads: VecDeque<Arc<PixabayDownload>>,
    pub(super) requested: std::collections::HashSet<String>,
}

thread_local! {
    pub(super) static DOCUMENT: RefCell<BTreeMap<u64, Document>> = const { RefCell::new(BTreeMap::new()) };
}

pub(super) fn active_view(
    ctx: &Context,
    page: &Url,
    media: &Arc<PixabayDownload>,
) -> Option<ICoreWebView2> {
    DOCUMENT.with_borrow(|slot| {
        let doc = slot.get(&ctx.generation).filter(|doc| {
            doc.ctx.generation == ctx.generation
                && doc.source == *page
                && doc.downloads.iter().any(|item| Arc::ptr_eq(item, media))
                && live(doc)
        })?;
        Some(doc.view.clone())
    })
}

pub(super) fn live(doc: &Document) -> bool {
    lifecycle::document_seq(doc.ctx.generation) == Some(doc.seq)
        && lifecycle::sniffer_document(&doc.ctx)
            .is_some_and(|url| url.split('#').next() == doc.source.as_str().split('#').next())
        && read_text(|raw| unsafe { doc.view.Source(raw) })
            .is_ok_and(|url| url.split('#').next() == doc.source.as_str().split('#').next())
}
