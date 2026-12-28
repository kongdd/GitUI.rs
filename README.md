<p align="center">
  <img src="assets/GitUI.svg" width="96" alt="GitUI" />
</p>

<h1 align="center">GitUI</h1>

<p align="center">
  <b>用 Rust 写的原生 Git 客户端</b><br/>
  万物互联：ADE、IDE、Git、Explorer 一线打通，多个应用、多台设备一处管理<br/>
  macOS · Windows · 本地仓库 · SSH 远端仓库
</p>

<p align="center">
  <a href="https://github.com/kongdd/GitUI.rs/actions/workflows/ci.yml"><img src="https://github.com/kongdd/GitUI.rs/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
  <a href="https://app.codecov.io/gh/kongdd/GitUI.rs/tree/main/src"><img src="https://codecov.io/gh/kongdd/GitUI.rs/graph/badge.svg" alt="coverage" /></a>
</p>

---

## 万物互联

查看改动、跳到代码、回到终端、开目录——一次操作，四处联动，不用来回切窗口。

- **Git ↔ IDE**：右键文件或 diff，在 **VS Code** / **Zed** 打开并跳到那一行，本地和 SSH 都支持。
- **Git ↔ ADE**：工具栏一键切到 **Herdr** 里该仓库的标签页，本地和 SSH 都认。
- **Git ↔ Explorer**：本地仓库直接在 Finder / 资源管理器打开目录。
- **Git ↔ AI**：右击 diff 复制相对地址（`src/main.rs:12-18` 或 `src/main.rs:15`），丢给 AI 就能定位。
- **Git ↔ 设备**：本地与多台远端设备同处一个列表，切标签即切设备。
- **文件列表**：⇧ 单击选择范围，右键复制相对路径，IDE 直接跳到那一行。

## 多台设备，一处管理

把 `gitui mac:projects/app` 丢进终端，或者 ⌘O 选一个 `ssh://` 地址。本地仓库和任意多台远端设备并排显示，切标签就换了设备。

远端的 Git 在远端跑，用的是远端的身份、签名、钩子和凭据——不用把项目搬到本机。macOS 按主机、用户和端口复用 SSH 连接，Windows 不复用。SSH 工作区默认每 60 秒刷新一次，可在 **Settings → SSH** 调整。网络卷也支持轮询刷新。

## 三栏，一眼看清

左边是位置，中间是提交历史，右边是详情。打开即用，滚动不卡，切换仓库不抖。

- **原生体验**：GPUI 绘制，启动快，滚动丝滑，跟随系统明暗主题。
- **顺手到几乎不用学**：⌘O 加仓库，⌘W 关标签，⌘R 刷新，重启后恢复上次的标签。

## 日常 Git

**暂存与提交**：按文件、按差异块暂存，自动高亮源码，Markdown 保留完整链接。

**对比提交**：单击查看一次提交的修改，按住 ⌘ 再点另一个提交，按时间从早到晚查看两者之间的净变化，与点击顺序无关。例如，提交顺序为 `A → B → C` 时，从 A 对比到 C，就能合看 B、C 两次提交的修改。

**历史改写**：右键 **Edit** 修改提交、合并、换序或丢弃。先不动其他分支、工作区和暂存区，也不自动推送。

**分支、标签与工作树**：删除、强制删除都带确认；标签可单独推送；工作树的 **Locations → Worktrees** 一处管理。

**丢弃整文件**：需两次确认。本地原文件移入废纸篓或回收站，SSH 远端原文件备份在远端 Git 目录的 `gitui-trash/item.*/` 下。

## 写提交信息，交给 AI

**Settings → AI** 选服务、填 Token、点 **Test Connection**，就能用。

支持 **DeepSeek、MiniMax（国际与国内）、Kimi Coding、Moonshot**，其他 OpenAI 兼容接口选 **Custom**。暂存改动后点 ✨ 或按 ⌘⇧G，生成不满意就撤销，生成中手动改的字不会被覆盖。

不用装 Pi，不用装 Node.js。

## 安装

### macOS

**Apple 芯片 Mac**：打开 `GitUI-trial-arm64.dmg`，将 `GitUI.app` 拖入「应用程序」。安装包由 KongDD 自签，无需自行签名。若首次启动被拦截，请先确认来源可信，再到「系统设置 → 隐私与安全性」选择「仍要打开」。

**从源码安装（开发者）**：运行 `security find-identity -v -p codesigning` 查看本机签名证书，再执行：

```sh
SIGN_IDENTITY="你的证书指纹" ./scripts/deploy-app.sh --no-trial
```

部署脚本会创建 `~/.local/bin/gitui`。从磁盘映像安装时，可直接运行 `/Applications/GitUI.app/Contents/MacOS/gitui`。命令示例：

```sh
gitui                       # 当前目录
gitui /path/to/repo         # 指定仓库
gitui mac:projects/app      # SSH 远端仓库
```

### Windows x64

先安装 [Git for Windows](https://gitforwindows.org/)，并确保 `git.exe` 在 PATH 中。双击 `GitUI-v<版本>-trial-windows-x64.msi`，无需管理员权限。安装后可从「开始」菜单打开 GitUI，也可在新开的终端中运行：

```bat
gitui.exe --version
gitui.exe C:\path\to\repo
gitui.exe ssh://user@host:2222/srv/repo
```

如果下载的是便携版 `gitui.exe`，可直接双击；要在任意目录使用该命令，请把它所在的目录加入 PATH。

用 **Ctrl** 代替 ⌘。

**发布流程**：更新 `Cargo.toml` 和 `Cargo.lock` 的版本后，在 `main` 的发布提交上推送对应的 `vX.Y.Z` 标签。Release CI 会构建 Windows x64 试用版，验证 MSI 安装、PATH 和卸载，再将 MSI 和便携版 EXE 发布到 GitHub Releases。macOS 试用版 DMG 仍在本机用 KongDD 证书签名并上传到同一 Release。

### VS Code 扩展

在 VS Code 里按 **Cmd+Shift+G**（Windows：**Ctrl+Shift+G**）直接打开当前项目，状态栏还有资源监控。另见 [GitUI 扩展及安装说明](vscode/README.md)。

## 说明

- **发布版试用 28 天**，到期拒绝启动；记录按系统用户保存，升级重装不重置。本地开发构建（`cargo run`）不受限。
- **macOS**：AI Token 存钥匙串；支持在 VS Code / Zed 中打开文件并跳转行。
- **Windows**：AI 密钥走环境变量（如 `GITUI_AI_DEEPSEEK_API_KEY`），名称见 **Settings → AI**；设置与会话存 `%LOCALAPPDATA%\GitUI`。
- **SSH**：需系统 OpenSSH，首次连接请先在终端确认主机指纹。删除或丢弃整个文件需远端 Python 3，发布到 GitHub 需远端 `gh`。
- **远端 CI**：优先使用远端 `gh`。若 SSH 无法读取 Mac 钥匙串，在远端登录桌面，完成 `gh auth login` 并打开一次 `/Applications/GitUI.app`。此后即使退出 GitUI，`launchd` 也可按需代查，空闲 60 秒后退出。仅限同一系统账号，按桌面 `gh` 的仓库权限返回检查状态和计数，不传令牌，不执行 Git 写操作。没有代理时，公开仓库可通过匿名 API 查询。
- **停用 Mac 代查**：在远端桌面执行 `launchctl disable gui/$(id -u)/io.github.kongdd.gitui.checks` 和 `launchctl bootout gui/$(id -u)/io.github.kongdd.gitui.checks`。
