//! Windows AppContainer 后端测试；只在 Windows 编译。
//! 真实 ACL/token 行为需要 Windows runner；这里锁定纯辅助函数的契约。

use super::*;

#[test]
fn wide_strings_are_nul_terminated() {
    let value = wide("abc");
    assert_eq!(value, vec![b'a' as u16, b'b' as u16, b'c' as u16, 0]);
}

#[test]
fn monotonic_tick_is_non_zero() {
    assert!(monotonic_tick() > 0);
}
