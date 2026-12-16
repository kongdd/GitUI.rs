# 手动测试

## 远程 GitHub Actions

选一个最近五次提交中有 GitHub 检查记录的仓库。测试通过 GitUI 的 SSH 和 `gh` 查询路径实时读取，不使用缓存。两种方式任选其一：

```sh
# 本机 → 仓库主机
GITUI_TEST_SSH_REPO=ssh://host/absolute/path cargo test --test github live_ssh_checks -- --ignored --nocapture

# 本机编译，另一台同架构的 Mac 作为客户端 → 仓库主机
sh tests/manual/ssh_checks.sh client ssh://host/absolute/path
```

第二种方式需要本机有 `jq`，客户端配置好到仓库主机的 SSH 连接。脚本只临时传送测试程序，退出后删除。`status: Failed` 表示成功读到失败的检查；查询失败或找不到检查记录时，测试才失败。授权错误请检查仓库主机 **SSH 会话** 中的 `gh auth status`，而非桌面会话。

### macOS：SSH 会话无法读取登录钥匙串

先确认仓库所在 Mac 的桌面终端 `gh auth status` 正常。SSH 查询优先使用远端 `gh`，授权不可用时，已获准的仓库由桌面代查，其他仓库尝试匿名 REST。用未获准的私有仓库测试：

1. 两端打开新版 GitUI，在客户端错误栏点击 **Request Mac Access…**。拒绝或等待 20 秒，确认没有返回私有数据。
2. 再次点击并在仓库所在 Mac 确认。客户端应自动重试，其他仓库仍未授权。退出 Mac 上的 GitUI 后该授权失效。
3. 恢复 SSH 会话的 `gh` 授权，关闭桌面端，确认仍可查询。

以下仅用于长期授权，不是必需步骤。在仓库所在 Mac 上创建仅本人可访问的目录，并将 `owner/repo` 逐行写入 `repos`：

```sh
dir="$HOME/.config/gitui/ssh-checks"
mkdir -m 700 -p "$dir"
printf '%s\n' owner/repo >> "$dir/repos"
```

桌面端仅为指定仓库和完整提交 ID 返回检查状态及计数。删除 `repos` 中的对应行即可撤销长期授权；如有临时授权，退出桌面端即可撤销。

## 仓库标签拖放延迟

仅在本机运行，不进入 Cargo 测试或 CI。需要 macOS 14+、Orca 的前台输入权限，以及命令行的屏幕录制权限。

```sh
swiftc -parse-as-library -O tests/manual/tab_drag_latency.swift -o /tmp/tab-drag-latency
orca computer list-windows --app io.github.kongdd.gitui --json
/tmp/tab-drag-latency WINDOW_ID FROM_X TO_X TAB_Y
```

保持正式版 GitUI 可见，打开两个以上仓库。参数用窗口内坐标：从一个标签的文字拖到相邻标签的远半边，避开关闭按钮。测试会切到前台、模拟鼠标操作并保存新顺序；反向拖一次可恢复。运行期间不要操作鼠标。

输出依次为按下→蓝线、按下→松手、松手→换位、按下→换位（毫秒）。按钮状态按约 1 ms 采样；画面时间取自 ScreenCaptureKit，精度受屏幕帧率限制。测试核对保存的顺序确实改变且当前仓库不变，不设固定耗时门槛。比较两版时保持同一窗口、拖动距离和电源模式，多跑几次取中位数。

## 单击到仓库标签激活

```sh
swift tests/manual/tab_open_latency.swift '目标仓库名'
```

看到 `Ready` 后，单击一个未选中的仓库标签。探针以 `Ready` 前的窗口标题为基准；标题只含仓库目录名，不能区分不同路径的同名仓库。请选择名称不同的标签。也可先退出 GitUI，再启动探针并单击 Dock 图标，测量恢复活动仓库的耗时。

两项耗时分别从按下、松开算到松手后首次读到新标题。若按住时已激活，松开到读数的间隔不是激活耗时。标题也不代表历史、CI 等后台任务已完成。探针只读，需要屏幕录制权限，无需 Orca；目标名称可省略。比较版本时保持同一仓库和缓存状态。

## Changes 展开与折叠性能

在空闲 Mac 上单独运行 release 基准，无需屏幕录制权限：

```sh
cargo test --locked --release --bin gitui changes_latency_budget -- --ignored --nocapture --test-threads=1
```

固定 100 个本地变更、1200×720 窗口和顶部 80 行 Rust diff。预热后各测 30 次：松开鼠标到 CPU 完成首个反映操作结果的布局和绘制。折叠和缓存展开的 P95 ≤ 16.7 ms，未命中 diff 缓存的展开 P95 ≤ 100 ms；超出即失败。

使用 CoreText 排版，不计 GPU 合成、显示器刷新或 SSH 耗时。它是本地回归门槛，不是所有机器上的端到端保证，也不在普通 CI 中运行。

## 原生触控板事件

```sh
swiftc -parse-as-library -O tests/manual/trackpad_release.swift -o /tmp/gitui-trackpad-probe
/tmp/gitui-trackpad-probe
```

在测试窗口内用触控板从 A 拖到 B。探针只记录该窗口内的 AppKit 触点和鼠标事件，不改任何系统设置。`touch ended` 与 `mouse up` 的间隔可以说明系统是否提前交付了离指事件；`touch cancelled` 不能视为离指。
