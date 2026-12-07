#!/usr/bin/env bash
# 负责：诊断并终止占用 cargo 文件锁的进程，解决
#       “Blocking waiting for file lock on package cache / build directory”。
#       检查 $CARGO_HOME/.package-cache 与 <target>/<profile>/.cargo-lock。
# 不负责：清理构建产物（用 cargo clean），也不删除锁文件——flock 随进程退出自动释放，
#         残留的锁文件本身不会阻塞；删文件反而可能让两个 cargo 各锁一个 inode。
# 安全默认：不终止挂在终端（TTY）上的进程，也不终止非 cargo/rustc 进程。
#
# 用法：scripts/cargo-unlock.sh --help

set -euo pipefail

usage() {
  cat <<'EOF'
用法: scripts/cargo-unlock.sh [选项]

不带选项：列出占用 cargo 锁的进程。stdin 是终端时，询问后终止可安全终止的进程。

  -k, --kill            直接终止可安全终止的进程（无 TTY 的 cargo/rustc 后台进程）
      --include-tty     与 --kill 同用：连挂在终端上的 cargo/rustc 一起终止
  -n, --dry-run         只打印将要终止的进程，不实际终止
  -t, --target-dir DIR  指定构建目录（默认 $CARGO_TARGET_DIR，否则 ./target；
                        不在 workspace 根目录运行时请显式指定）
  -h, --help            显示本帮助

退出码：0 目标进程已处理；1 仍有目标/被跳过的进程占锁；2 参数或环境错误。
EOF
}

die() {
  printf '错误: %s\n' "$*" >&2
  exit 2
}

pretty_path() {
  case "$1" in
    "$HOME"/*) printf '~%s' "${1#"$HOME"}" ;;
    *) printf '%s' "$1" ;;
  esac
}

# 只认 cargo/rustc：锁文件偶尔会被备份、索引之类的进程只读打开，误杀的代价远大于收益。
is_cargo_process() {
  local exe=${1%% *}
  case "${exe##*/}" in
    cargo|rustc) return 0 ;;
  esac
  return 1
}

# rust-analyzer 会定期跑 cargo metadata（带 --lockfile-path）和 cargo test -- --list。
# 它们没有 TTY，杀掉后编辑器会自动重启，是“幽灵占锁”最常见的来源。
is_editor_helper() {
  case "$1" in
    *--lockfile-path*|*" -- --list"*) return 0 ;;
  esac
  return 1
}

# 汇总所有锁文件上仍被打开的 PID，输出逗号分隔串（带首尾逗号），便于去重判断。
# 调用前 locks 保证非空（脚本前面已提前退出），因此可以直接展开。
holders_csv() {
  local lock pid out=""
  for lock in "${locks[@]}"; do
    while IFS= read -r pid; do
      [[ -n "$pid" ]] || continue
      case ",$out," in
        *",$pid,"*) ;;
        *) out="$out$pid," ;;
      esac
    done < <(lsof -t "$lock" 2>/dev/null || true)
  done
  printf '%s' "$out"
}

# SIGTERM 后最多等 3 秒；进程仍是活体（zombie 不算，fd 已关闭）就交给调用方 SIGKILL。
# 调用前 pids 保证非空。
wait_gone() {
  local pids i alive p
  pids=("$@")
  for i in 1 2 3 4 5 6 7 8 9 10; do
    alive=0
    for p in "${pids[@]}"; do
      if kill -0 "$p" 2>/dev/null; then
        alive=1
      fi
    done
    if [[ $alive -eq 0 ]]; then
      return 0
    fi
    sleep 0.3
  done
  return 1
}

mark_killable() {
  case ",$killable_seen," in
    *",$1,"*) ;;
    *) killable_seen="$killable_seen$1,"; killable_pids+=("$1") ;;
  esac
}

mark_skipped() {
  case ",$skipped_seen," in
    *",$1,"*) ;;
    *) skipped_seen="$skipped_seen$1,"; skipped_pids+=("$1") ;;
  esac
}

mark_other() {
  case ",$other_seen," in
    *",$1,"*) ;;
    *) other_seen="$other_seen$1,"; other_pids+=("$1") ;;
  esac
}

kill_mode=0
include_tty=0
dry_run=0
target_explicit=0
target_dir=${CARGO_TARGET_DIR:-$PWD/target}

while [[ $# -gt 0 ]]; do
  case "$1" in
    -k|--kill) kill_mode=1 ;;
    --include-tty) include_tty=1 ;;
    -n|--dry-run) dry_run=1 ;;
    -t|--target-dir)
      [[ $# -ge 2 ]] || die "--target-dir 需要一个目录参数"
      target_dir=$2
      target_explicit=1
      shift
      ;;
    -h|--help) usage; exit 0 ;;
    *) die "未知参数: $1（--help 查看用法）" ;;
  esac
  shift
done

for tool in lsof ps find sed head tr; do
  command -v "$tool" >/dev/null 2>&1 || die "缺少命令: $tool"
done

[[ "$target_dir" == /* ]] || target_dir="$PWD/$target_dir"
if [[ $target_explicit -eq 1 && ! -d "$target_dir" ]]; then
  die "target 目录不存在: $target_dir"
fi

cargo_home=${CARGO_HOME:-$HOME/.cargo}
[[ "$cargo_home" == /* ]] || cargo_home="$PWD/$cargo_home"

locks=()
package_lock="$cargo_home/.package-cache"
if [[ -f "$package_lock" ]]; then
  locks+=("$package_lock")
fi
# cargo 的构建目录锁在 <target>/<profile>/.cargo-lock，maxdepth 2 足够覆盖 debug/release。
if [[ -d "$target_dir" ]]; then
  while IFS= read -r lock_file; do
    locks+=("$lock_file")
  done < <(find "$target_dir" -maxdepth 2 -type f -name '.cargo-lock' 2>/dev/null)
fi

if [[ ${#locks[@]} -eq 0 ]]; then
  printf '未发现 cargo 锁文件：%s、%s\n' "$(pretty_path "$package_lock")" "$(pretty_path "$target_dir")"
  echo "没有需要清理的锁。"
  exit 0
fi

killable_pids=()
skipped_pids=()
other_pids=()
killable_seen=","
skipped_seen=","
other_seen=","
holder_total=0
editor_helper_seen=0

for lock in "${locks[@]}"; do
  # lsof 列出所有打开锁文件的进程，既包括持锁者，也包括阻塞等待锁的 cargo。
  # 两者都是“卡住构建”的元凶，这里不做区分，一起展示。
  lock_pids=$(lsof -t "$lock" 2>/dev/null || true)
  if [[ -z "$lock_pids" ]]; then
    printf '锁文件 %s：无进程持有。\n\n' "$(pretty_path "$lock")"
    continue
  fi

  printf '锁文件 %s：\n' "$(pretty_path "$lock")"
  while IFS= read -r pid; do
    [[ -n "$pid" ]] || continue

    ppid=$(ps -o ppid= -p "$pid" 2>/dev/null | tr -d ' ') || ppid=""
    if [[ -z "$ppid" ]]; then
      continue
    fi
    holder_total=$((holder_total + 1))

    etime=$(ps -o etime= -p "$pid" 2>/dev/null | tr -d ' ') || etime=""
    tty=$(ps -o tty= -p "$pid" 2>/dev/null | tr -d ' ') || tty=""
    cmd=$(ps -ww -o command= -p "$pid" 2>/dev/null) || cmd=""
    cwd=$(lsof -a -p "$pid" -d cwd -Fn 2>/dev/null | sed -n 's/^n//p' | head -n 1) || true
    [[ -n "$cwd" ]] || cwd="(未知)"

    has_tty=0
    if [[ -n "$tty" && "$tty" != "??" && "$tty" != "?" ]]; then
      has_tty=1
    fi

    if ! is_cargo_process "$cmd"; then
      desc="非 cargo 进程（不处理）"
      mark_other "$pid"
    elif [[ $has_tty -eq 1 ]]; then
      if [[ $include_tty -eq 1 ]]; then
        desc="终端进程（--include-tty：会终止）"
        mark_killable "$pid"
      else
        desc="终端进程（默认跳过，加 --include-tty 可终止）"
        mark_skipped "$pid"
      fi
    else
      if is_editor_helper "$cmd"; then
        desc="编辑器后台任务（终止后会自动重启）"
        editor_helper_seen=1
      elif [[ "$ppid" == "1" ]]; then
        desc="孤儿进程（父进程已退出）"
      else
        desc="后台任务"
      fi
      mark_killable "$pid"
    fi

    printf '  PID %s  已运行 %s  %s\n' "$pid" "${etime:-?}" "$desc"
    printf '    命令: %s\n' "${cmd:-(无法读取)}"
    printf '    目录: %s\n' "$cwd"
  done <<< "$lock_pids"
  printf '\n'
done

if [[ $editor_helper_seen -eq 1 ]]; then
  echo "说明：标记为“编辑器后台任务”的是 rust-analyzer 调用的 cargo，杀掉后编辑器会自动重启，不会损坏项目。"
fi

if [[ $holder_total -eq 0 ]]; then
  echo "✔ 锁文件存在，但没有进程持有；锁是空闲的，cargo 可以正常使用。"
  exit 0
fi

printf '汇总：可终止 %d 个，跳过 %d 个，不处理 %d 个。\n' \
  "${#killable_pids[@]}" "${#skipped_pids[@]}" "${#other_pids[@]}"

if [[ $dry_run -eq 1 ]]; then
  if [[ ${#killable_pids[@]} -gt 0 ]]; then
    echo "（--dry-run）将终止：${killable_pids[*]}"
  else
    echo "没有可自动终止的进程。"
  fi
  exit 1
fi

# 默认模式：交互式终端下询问一次；非交互（管道/CI）只报告，绝不静默杀进程。
if [[ $kill_mode -eq 0 && ${#killable_pids[@]} -gt 0 && -t 0 ]]; then
  printf '终止以上 %d 个可安全终止的进程？[y/N] ' "${#killable_pids[@]}"
  answer=""
  read -r answer || answer=""
  case "$answer" in
    y|Y|yes|YES) kill_mode=1 ;;
    *)
      echo "已取消，未做任何修改。"
      exit 1
      ;;
  esac
fi

if [[ $kill_mode -eq 0 ]]; then
  if [[ ${#killable_pids[@]} -gt 0 ]]; then
    echo "提示：加 --kill 终止这 ${#killable_pids[@]} 个后台进程。"
  fi
  if [[ ${#skipped_pids[@]} -gt 0 ]]; then
    echo "提示：PID ${skipped_pids[*]} 挂在终端上，可能是你正在跑的构建；确认要终止时用 --kill --include-tty。"
  fi
  if [[ ${#other_pids[@]} -gt 0 ]]; then
    echo "提示：PID ${other_pids[*]} 不是 cargo/rustc，脚本不会动它们。"
  fi
  exit 1
fi

if [[ ${#killable_pids[@]} -eq 0 ]]; then
  echo "没有可自动终止的进程，未做任何修改。"
  if [[ ${#skipped_pids[@]} -gt 0 ]]; then
    echo "提示：PID ${skipped_pids[*]} 挂在终端上，需要 --kill --include-tty 才会终止。"
  fi
  if [[ ${#other_pids[@]} -gt 0 ]]; then
    echo "提示：PID ${other_pids[*]} 不是 cargo/rustc，脚本不会动它们。"
  fi
  exit 1
fi

printf '终止进程：%s\n' "${killable_pids[*]}"
for pid in "${killable_pids[@]}"; do
  kill -TERM "$pid" 2>/dev/null || true
done

if ! wait_gone "${killable_pids[@]}"; then
  echo "有进程未响应 SIGTERM，改用 SIGKILL。"
  for pid in "${killable_pids[@]}"; do
    kill -KILL "$pid" 2>/dev/null || true
  done
  sleep 0.5
fi

# 杀掉后编辑器可能立刻重启后台任务；留 1.5 秒观察窗口，避免把刚启动又退出的任务误报成残留。
remaining=$(holders_csv)
attempt=0
while [[ -n "$remaining" && $attempt -lt 3 ]]; do
  sleep 0.5
  remaining=$(holders_csv)
  attempt=$((attempt + 1))
done

# 把仍占锁的进程按来源分类：杀不掉的目标、被跳过的终端构建、非 cargo 进程，
# 以及“终止之后才出现”的新进程（通常是编辑器自动重启的后台任务，不算失败）。
still_killed=""
still_skipped=""
still_other=""
still_new=""
rest=$remaining
while [[ -n "$rest" ]]; do
  one_pid=${rest%%,*}
  if [[ "$rest" == *,* ]]; then
    rest=${rest#*,}
  else
    rest=""
  fi
  [[ -n "$one_pid" ]] || continue
  case ",$killable_seen," in
    *",$one_pid,"*) still_killed="$still_killed$one_pid,"; continue ;;
  esac
  case ",$skipped_seen," in
    *",$one_pid,"*) still_skipped="$still_skipped$one_pid,"; continue ;;
  esac
  case ",$other_seen," in
    *",$one_pid,"*) still_other="$still_other$one_pid,"; continue ;;
  esac
  still_new="$still_new$one_pid,"
done

if [[ -n "$still_killed" ]]; then
  echo "目标进程仍在占锁：PID ${still_killed%,}（可手动 kill -9 处理）。"
  exit 1
fi
if [[ -n "$still_skipped" ]]; then
  echo "仍有终端构建占锁：PID ${still_skipped%,}；确认要终止时用 --kill --include-tty。"
  exit 1
fi
if [[ -n "$still_other" ]]; then
  echo "仍有非 cargo 进程占锁：PID ${still_other%,}，脚本不会处理它们。"
  exit 1
fi
if [[ -n "$still_new" ]]; then
  echo "✔ 目标进程已清理；检测到终止后新打开的锁使用者（PID ${still_new%,}），通常是编辑器重启的后台任务。"
  echo "  若终端构建仍被长时间阻塞，再运行一次本脚本。"
  exit 0
fi

echo "✔ 锁已释放，可以重新运行 cargo。"
exit 0
