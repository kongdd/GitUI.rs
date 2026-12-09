# 手动测试：仓库标签拖放延迟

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

## 原生触控板事件

```sh
swiftc -parse-as-library -O tests/manual/trackpad_release.swift -o /tmp/gitui-trackpad-probe
/tmp/gitui-trackpad-probe
```

在测试窗口内用触控板从 A 拖到 B。探针只记录该窗口内的 AppKit 触点和鼠标事件，不改任何系统设置。`touch ended` 与 `mouse up` 的间隔可以说明系统是否提前交付了离指事件；`touch cancelled` 不能视为离指。
