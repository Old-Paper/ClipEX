// 职责：在无真实浏览器及数据库的条件下测试生产注册表。
// 输入：模拟标签变更、回调身份与销毁确认。
// 输出：确定性 LRU、全局名额、工作区和代次断言。
use clipex_lib::models::{PortalTabKind, PortalViewportStatus as Status};

mod models {
    pub use clipex_lib::models::{IpcError, PortalTabKind, PortalTabView, PortalViewportStatus};
}
#[path = "../src/portal/tab_registry.rs"]
mod tab_registry;
use tab_registry::{Admission, Registry, MAX_SLOTS, MAX_TABS};

fn reserve(registry: &mut Registry, id: &str) -> u64 {
    match registry.admit(id) {
        Admission::Reserved(generation) => generation,
        _ => panic!("expected an available slot"),
    }
}

#[test]
fn start_tabs_are_distinct_ordered_and_bounded() {
    let mut registry = Registry::default();
    let first = registry.active.clone().unwrap();
    for _ in 1..MAX_TABS {
        let new = registry.new_tab().unwrap();
        assert_eq!(new.kind, PortalTabKind::Start);
        assert!(!new.suspended && new.url.is_none());
    }
    assert_eq!(registry.tabs[0].tab_id, first);
    assert_eq!(registry.new_tab().unwrap_err().code, "portal_tab_limit");
    let ids: std::collections::HashSet<_> = registry.tabs.iter().map(|tab| &tab.tab_id).collect();
    assert_eq!(ids.len(), MAX_TABS);
}

#[test]
fn seventh_boot_waits_for_lru_destruction_before_reserving() {
    let mut registry = Registry::default();
    let first = registry.active.clone().unwrap();
    let oldest_generation = reserve(&mut registry, &first);
    for _ in 1..MAX_SLOTS {
        let next = registry.new_tab().unwrap().tab_id;
        reserve(&mut registry, &next);
    }
    let newest = registry.new_tab().unwrap().tab_id;
    assert!(matches!(registry.admit(&newest), Admission::Evict(ref id) if id == &first));
    let epoch = registry.epoch.clone();
    assert!(registry.matches(&epoch, &first, oldest_generation));
    registry.begin_close(&first, Status::Sleeping);
    assert!(!registry.matches(&epoch, &first, oldest_generation));
    assert!(matches!(registry.admit(&newest), Admission::Wait));
    registry.finish_close(oldest_generation);
    let new_generation = reserve(&mut registry, &newest);
    assert!(new_generation > oldest_generation);
    assert!(registry.matches(&epoch, &newest, new_generation));
}

#[test]
fn same_url_stays_independent_and_late_callbacks_cannot_revive_released_slots() {
    let mut registry = Registry::default();
    let first = registry.active.clone().unwrap();
    let second = registry.new_tab().unwrap().tab_id;
    for id in [&first, &second] {
        let tab = registry.tab_mut(id).unwrap();
        tab.kind = PortalTabKind::Web;
        tab.url = Some("https://example.com/same-page".into());
    }
    let first_generation = reserve(&mut registry, &first);
    let second_generation = reserve(&mut registry, &second);
    let epoch = registry.epoch.clone();
    assert!(!registry.matches(&epoch, &second, first_generation));
    registry.release();
    assert!(registry.active.is_none());
    assert!(registry.validate(&epoch, Some(&second)).is_err());
    assert!(!registry.matches(&epoch, &second, second_generation));
    registry.begin_close(&first, Status::Sleeping);
    registry.begin_close(&second, Status::Sleeping);
    assert!(registry.tab(&first).unwrap().suspended);
    assert!(matches!(registry.admit(&first), Admission::Wait));
    registry.finish_close(first_generation);
    registry.select(&first);
    let resumed = reserve(&mut registry, &first);
    registry.finish_close(first_generation);
    assert!(registry.matches(&registry.epoch, &first, resumed));
    assert!(resumed > second_generation);
}

#[test]
fn closing_active_picks_next_and_last_close_creates_blank_uuid() {
    let mut registry = Registry::default();
    let first = registry.active.clone().unwrap();
    let second = registry.new_tab().unwrap().tab_id;
    let third = registry.new_tab().unwrap().tab_id;
    registry.select(&second);
    registry.forget(&second);
    assert_eq!(registry.active.as_deref(), Some(third.as_str()));
    registry.forget(&first);
    registry.forget(&third);
    let fresh = registry.tabs.first().unwrap();
    assert_eq!(fresh.kind, PortalTabKind::Start);
    assert_ne!(fresh.tab_id, third);
    assert!(registry.tab(&second).is_none());
}

#[test]
fn popup_burst_is_bounded_before_admission() {
    let mut registry = Registry::default();
    assert!(registry.popup());
    assert!(!registry.popup());
}
