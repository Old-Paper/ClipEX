// 职责：顺序驱动公开 MCP 的双轨全矩阵。
// 输入：隔离数据库、合成素材和临时回环请求。
// 输出：动态工具清单与已运行用例的严格相等断言。
#![cfg(windows)]

#[allow(dead_code, unused_imports)]
#[path = "support/stage5c_mcp_fixture.rs"]
mod fixture;
#[path = "support/mcp_matrix/mod.rs"]
mod matrix;

#[test]
fn public_mcp_dual_track_matrix() {
    let mut registry = matrix::Registry::default();
    matrix::track_a(&mut registry);
    matrix::track_b(&mut registry);
    registry.finish();
}
