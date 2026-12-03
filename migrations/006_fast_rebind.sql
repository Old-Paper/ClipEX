-- 职责：区分快扫已确认的候选与按规则隐藏的旧位置。
-- 输入：v5 位置表；既有记录没有快扫配对证据。
-- 输出：本机状态列；0 无证据，1 可参与严格配对，2 隐藏且不借出身份。
ALTER TABLE locations ADD COLUMN fast_rebind_state INTEGER NOT NULL DEFAULT 0
  CHECK(fast_rebind_state IN (0, 1, 2));
