<p align="center">
  <img src="assets/GitUI.svg" width="96" alt="GitUI" />
</p>

<h1 align="center">GitUI</h1>

<p align="center">
  <b>用 Rust 写的原生 Git 客户端</b><br/>
  把 ADE、IDE、Explorer 和 Git 连成一体<br/>
  macOS · Windows · 本地仓库 · SSH 远端仓库
</p>

<p align="center">
  <a href="https://github.com/kongdd/GitUI.rs/actions/workflows/ci.yml"><img src="https://github.com/kongdd/GitUI.rs/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
  <a href="https://app.codecov.io/gh/kongdd/GitUI.rs/tree/main/src"><img src="https://codecov.io/gh/kongdd/GitUI.rs/graph/badge.svg" alt="coverage" /></a>
</p>

---

## 一处操作，四处联动

查看改动、跳到代码、回到终端、开目录——都不用来回切窗口。

- **Git**：三栏布局，左看位置，中看历史，右看详情。暂存、提交、改写历史、管理分支、标签和工作树。
- **IDE**：右键文件或 diff，在 **VS Code** / **Zed** 打开并跳到那一行，本地和 SSH 都支持。
- **ADE**：工具栏一键切到 **Herdr** 里该仓库的标签页，本地和 SSH 都认。
- **Explorer**：本地仓库直接在 Finder / 资源管理器打开目录。
- **给 AI 的地址**：右击 diff 复制相对地址（`src/main.rs:12-18` 或 `src/main.rs:15`），丢给 AI 就能定位。

## 三栏，一眼看清

左边是位置，中间是提交历史，右边是详情。打开即用，滚动不卡，切换仓库不抖。

- **原生体验**：GPUI 绘制，启动快，滚动丝滑，跟随系统明暗主题。
- **顺手到几乎不用学**：⌘O 加仓库，⌘W 关标签，⌘R 刷新，重启后恢复上次的标签。
- **文件列表玩得转**：⇧ 单击选择范围，右键复制相对路径（`src/main.rs:12-18`），VS Code / Zed 直接跳到那一行。

## 本地和 SSH，一样好使

把 `gitui mac:projects/app` 丢进终端，或者 ⌘O 选一个 `ssh://` 地址。

远端的 Git 在远端跑，用的是远端的身份、签名、钩子和凭据——不用把项目搬到本机。一台主机共享一条连接，切标签不掉线；网络卷照常轮询刷新，间隔自己定，默认 60 秒。

## 该有的都有

**暂存与提交**：按文件、按差异块暂存，自动高亮源码，Markdown 保留完整链接。

**历史改写**：右键 **Edit** 修改提交、合并、换序或丢弃。先不动其他分支、工作区和暂存区，也不自动推送。

**分支与标签**：删除、强制删除都带确认；远端分支在远端删。标签可单独推送。

**工作树**：新建、锁定、移动、修复、清理归档，全都摆在 **Locations → Worktrees** 里。

**丢不了东西**：整文件丢弃点两次确认，原文件移入废纸篓，编辑器改回来的内容不会被覆盖。

## 写提交信息，交给 AI

**Settings → AI** 选服务、填 Token、点 **Test Connection**，就能用。

支持 **DeepSeek、MiniMax（国际与国内）、Kimi Coding、Moonshot**，其他 OpenAI 兼容接口选 **Custom**。暂存改动后点 ✨ 或按 ⌘⇧G，生成不满意就撤销，生成中手动改的字不会被覆盖。

不用装 Pi，不用装 Node.js。

## 安装

### macOS

```sh
SIGN_IDENTITY=889212A448F34BC42B2424035BB9485DE4942F52 ./scripts/deploy-app.sh --no-trial
```

`.app` 已自签，无需公证；其他 Mac 首次打开可能收到一次系统安全提示。

装完以后，`~/.local/bin/gitui` 默认打开当前目录所在的仓库：

```sh
gitui                       # 当前目录
gitui /path/to/repo         # 指定仓库
gitui mac:projects/app      # SSH 远端仓库
```

### Windows x64

装好 [Git for Windows](https://gitforwindows.org/) 并把 `git.exe` 加进 PATH，从 CI 产物 `GitUI-Windows-x64` 下载 `gitui.exe` 和 `gitui-launcher.exe`，放在同一目录并加入 PATH：

```bat
gitui-launcher C:\path\to\repo
gitui-launcher ssh://user@host:2222/srv/repo
```

用 **Ctrl** 代替 ⌘。

### VS Code 扩展

在 VS Code 里按 **Cmd+Shift+G**（Windows：**Ctrl+Shift+G**）直接打开当前项目，状态栏还有资源监控。另见 [GitUI 扩展及安装说明](vscode/README.md)。

## 说明

- **发布版试用 28 天**，到期拒绝启动；记录按系统用户保存，升级重装不重置。本地开发构建（`cargo run`）不受限。
- **macOS**：AI Token 存钥匙串；支持在 VS Code / Zed 中打开文件并跳转行。
- **Windows**：AI 密钥走环境变量（如 `GITUI_AI_DEEPSEEK_API_KEY`），名称见 **Settings → AI**；设置与会话存 `%LOCALAPPDATA%\GitUI`。
- **SSH**：需系统 OpenSSH，首次连接请先在终端确认主机指纹。删除或丢弃整个文件需远端 Python 3，发布到 GitHub 需远端 `gh`。
- **远端 CI**：优先使用远端 `gh`。授权不可用时，公开仓库可通过远端 `curl` 匿名查询。若仓库在 Mac 上，且私有仓库或限流导致查询失败，可点击 **Request Mac Access…**，在那台 Mac 的 GitUI 中确认。仅共享该仓库的检查状态和数量，不传令牌；退出 Mac 上的 GitUI 后临时授权失效。
