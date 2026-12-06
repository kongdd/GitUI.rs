# GitUI

[![CI](https://github.com/kongdd/GitUI.rs/actions/workflows/ci.yml/badge.svg)](https://github.com/kongdd/GitUI.rs/actions/workflows/ci.yml)
[![codecov](https://codecov.io/gh/kongdd/GitUI.rs/graph/badge.svg)](https://app.codecov.io/gh/kongdd/GitUI.rs/tree/main/src)

用 Rust + GPUI 构建的 macOS Git 客户端。三栏显示位置、提交历史和详情。支持查看文件 Diff、按文件暂存／取消暂存和提交。冲突仅提示，不在应用内解决。

```sh
cargo run -- /path/to/repository
cargo test
```

**⌘O** 添加仓库标签，**⌘W** 关闭当前标签，**⌘R** 刷新。重新打开时恢复上次的仓库标签。用 **← / →** 在详情摘要和文件 Diff 之间切换。Git 操作在后台调用系统 `git`。当前标签会自动刷新外部变化：本地用 macOS 文件通知，网络卷用约 5 秒一次的轮询。

Diff 按文件名、扩展名或首行识别语言并自动高亮。Markdown 默认显示源码；文件标题上的 **Preview** / **Source** 可切换渲染预览和源码。

拖动 Locations 和 Commits 的右侧分隔线可调整宽度。侧栏宽度和 Locations 的显示状态保存在 `~/.config/gitui/settings.json`，重启后恢复。

工具栏的 Pull 仅允许快进，Push 仅推送当前分支到上游，不强推。下拉菜单可抓取远端或预检推送；未配置上游时仍可 Fetch。

在 **Settings → AI** 填写 OpenAI 兼容的 `/v1/chat/completions` 完整 URL、模型名、可选 API Key 和提交提示词。提示词留空使用默认规则。暂存后，点击提交框内的 ✨，发送提示词及暂存 diff（最多 64 KiB），生成草稿，不自动提交。API Key 按服务地址保存在 macOS 钥匙串；无需安装 Pi 或 Node.js。

用 `security find-identity -v -p codesigning` 选择长期签名证书，再运行：

```sh
SIGN_IDENTITY=<证书指纹> ./scripts/deploy-app.sh
```

安装后用 `gitui /path/to/repository` 打开仓库；传入多个路径时分别打开标签。支持相对路径。命令安装在 `~/.local/bin`。
