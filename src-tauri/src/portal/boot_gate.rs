// 职责：约束单槽原生浏览器的异步启动代次与截止时间。
// 输入：主线程启动、休眠、回调、看门狗时钟。
// 输出：仅允许当代回调接管控制器，过期时立即开放下一次启动。
use std::time::{Duration, Instant};

pub(super) const BOOT_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Default)]
pub(super) struct BootGate {
    pub generation: u64,
    deadline: Option<Instant>,
}

impl BootGate {
    pub fn begin(&mut self, now: Instant) -> Option<u64> {
        if self.deadline.is_some() {
            return None;
        }
        self.invalidate();
        self.deadline = Some(now + BOOT_TIMEOUT);
        Some(self.generation)
    }

    pub fn invalidate(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.deadline = None;
    }

    pub fn accepts(&self, generation: u64) -> bool {
        self.generation == generation && self.deadline.is_some()
    }

    pub fn finish(&mut self, generation: u64) -> bool {
        if !self.accepts(generation) {
            return false;
        }
        self.deadline = None;
        true
    }

    pub fn expire(&mut self, now: Instant) -> bool {
        if self.deadline.is_some_and(|deadline| now >= deadline) {
            self.invalidate();
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boot_timeout_sleep_and_late_callbacks_do_not_hold_the_new_slot() {
        let mut gate = BootGate::default();
        let now = Instant::now();
        let first = gate.begin(now).unwrap();
        assert!(gate.begin(now).is_none());
        assert!(!gate.expire(now + Duration::from_secs(14)));
        assert!(gate.expire(now + BOOT_TIMEOUT));
        let second = gate.begin(now + BOOT_TIMEOUT).unwrap();
        assert!(!gate.finish(first));
        assert!(gate.accepts(second));
        gate.invalidate(); // sleep/reset
        assert!(!gate.accepts(second));
        let third = gate.begin(now + BOOT_TIMEOUT).unwrap();
        assert!(!gate.finish(second));
        assert!(gate.finish(third));
        assert!(!gate.expire(now + BOOT_TIMEOUT * 2));
    }
}
