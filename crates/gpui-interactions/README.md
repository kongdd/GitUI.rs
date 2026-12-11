# gpui-interactions

可独立引用的 GPUI 交互组件，不依赖 GitUI。

```toml
[dependencies]
gpui-interactions = { path = "../GitUI.rs/crates/gpui-interactions" }
```

- `TextNavigation` + `SelectableLine`：只读文本支持点击定位、方向键、Home / End 和 Shift 扩选，兼容折行和分栏；macOS 上 ⌘⇧↑/↓ 选至当前文本区域的首尾。渲染时按显示顺序构建行，用稳定文档 ID 保留光标。`TextNavigation::bind` 处理键盘导航和复制，宿主可用 `on_motion` 转发自定义动作，并在菜单打开时保留光标。根视图注册 `copy_selection` 即可复制鼠标选区；空行、纯空白行均保留。`SelectableLine::highlighted` 接收原文的字节范围，自动适配制表符展开。
- `RangeSelection`：计算 Shift 选区和追加范围，支持列表刷新后重定位锚点。宿主决定如何展示或应用选区。
- `compact_menu_item`：带可访问标签和可选图标的紧凑菜单项。

运行 `cargo test -p gpui-interactions`，无需启动 GitUI。
