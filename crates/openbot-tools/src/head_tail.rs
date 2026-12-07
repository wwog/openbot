//! 有界输出缓冲：保留稳定头部与最新尾部，中间溢出用 omission marker 标记。
//! 算法对齐 codex-rs/utils/head-tail-buffer；改为运行时容量并按 UTF-8 边界裁剪。
//! 只处理内存字符串；不负责进程读取或模型侧预算。

/// 头尾各占一半；留给 omission marker 的空间从总预算里扣。
const MARKER_RESERVE: usize = 48;

pub(crate) struct HeadTailBuffer {
    head: String,
    tail: String,
    head_budget: usize,
    tail_budget: usize,
    omitted_bytes: usize,
}

impl HeadTailBuffer {
    pub(crate) fn new(max_bytes: usize) -> Self {
        // 预算很小时不预留 marker，否则头尾都会拿不到空间。
        let reserve = if max_bytes > MARKER_RESERVE * 2 {
            MARKER_RESERVE
        } else {
            0
        };
        let budget = max_bytes.saturating_sub(reserve);
        let head_budget = budget / 2;
        let tail_budget = budget.saturating_sub(head_budget);
        Self {
            head: String::new(),
            tail: String::new(),
            head_budget,
            tail_budget,
            omitted_bytes: 0,
        }
    }

    pub(crate) fn push_str(&mut self, chunk: &str) {
        let mut rest = chunk;
        if self.head.len() < self.head_budget {
            let room = self.head_budget - self.head.len();
            let end = floor_char_boundary(rest, room.min(rest.len()));
            self.head.push_str(&rest[..end]);
            rest = &rest[end..];
        }
        if rest.is_empty() {
            return;
        }
        self.tail.push_str(rest);
        while self.tail.len() > self.tail_budget {
            let excess = self.tail.len() - self.tail_budget;
            let cut = ceil_char_boundary(&self.tail, excess);
            self.tail.drain(..cut);
            self.omitted_bytes += cut;
        }
    }

    pub(crate) fn omitted_bytes(&self) -> usize {
        self.omitted_bytes
    }

    /// 取走当前内容并清空；保留容量与预算，供下一个 yield 周期继续使用。
    pub(crate) fn take(&mut self) -> String {
        if self.omitted_bytes == 0 {
            let mut text = std::mem::take(&mut self.head);
            text.push_str(&self.tail);
            self.tail.clear();
            return text;
        }
        let marker = format!("[... {} bytes omitted ...]", self.omitted_bytes);
        let mut text = std::mem::take(&mut self.head);
        text.push('\n');
        text.push_str(&marker);
        text.push('\n');
        text.push_str(&self.tail);
        self.tail.clear();
        self.omitted_bytes = 0;
        text
    }
}

fn floor_char_boundary(text: &str, mut index: usize) -> usize {
    while index > 0 && !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

fn ceil_char_boundary(text: &str, mut index: usize) -> usize {
    while index < text.len() && !text.is_char_boundary(index) {
        index += 1;
    }
    index.min(text.len())
}

#[cfg(test)]
#[path = "head_tail_test.rs"]
mod tests;
