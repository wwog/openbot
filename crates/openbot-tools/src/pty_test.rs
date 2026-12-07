use std::io::{Read, Write};

use super::*;

#[test]
fn pty_roundtrips_a_line() {
    let (mut master, mut slave) = open().expect("pty");
    slave.write_all(b"hello\n").expect("slave write");
    // 终端会做 ONLCR，把 \n 变成 \r\n；这里只验证 PTY 能双向传输。
    let mut buffer = [0_u8; 7];
    master.read_exact(&mut buffer).expect("master read");
    assert_eq!(&buffer, b"hello\r\n");
    assert!(raw_fd(&master) >= 0);
}
