# GitUI

[![CI](https://github.com/kongdd/GitUI.rs/actions/workflows/ci.yml/badge.svg)](https://github.com/kongdd/GitUI.rs/actions/workflows/ci.yml)
[![codecov](https://codecov.io/gh/kongdd/GitUI.rs/graph/badge.svg)](https://app.codecov.io/gh/kongdd/GitUI.rs/tree/main/src)

用 Rust + GPUI 构建的 macOS / Windows Git 客户端。三栏显示位置、提交历史和详情。支持查看文件 Diff、按文件暂存／取消暂存和提交。冲突仅提示，不在应用内解决。

macOS 上，点击工具栏的 Herdr 按钮，可切换到当前仓库在 Herdr 中已有的标签页，支持本地及 SSH 仓库。

在 VS Code 按 **Cmd+Shift+G**（macOS）或 **Ctrl+Shift+G**（Windows）打开当前项目，见 [GitUI 扩展及安装说明](vscode/README.md)。

```sh
cargo run -- /path/to/repository
cargo test
```

**⌘O** 添加仓库标签，**⌘W** 关闭当前标签，**⌘R** 刷新。重新打开时恢复上次的仓库标签。用 **← / →** 在详情摘要和文件 Diff 之间切换。Git 操作在后台调用系统 `git`。当前标签会自动刷新外部变化：本地用 macOS 文件通知，网络卷用约 5 秒一次的轮询。

提交历史右键 **Edit** 可修改提交、合并、换序或丢弃。**⌘单击** 多选，**⇧单击** 选择范围。当前分支可达的提交（含合并提交）都可修改消息，不影响其他分支、工作区或暂存区。其他改写仅支持线性历史，需先提交或 stash 改动。所有改写都不会自动推送。修改提交内容时，编辑并暂存文件后点 **Continue Rebase**，或点 **Abort Rebase** 还原。

在提交上右键，展开 **Delete Branch**，选择 **Delete** 或 **Force Delete**。普通删除遇到未合并的分支时，会提示是否强制删除。强制删除需确认，仅影响本地分支。远程跟踪分支只提供 **Delete Remote Branch**，若远端分支已更新，Git 会拒绝删除。当前分支及其他工作树占用的分支不可删除。分支删除在仓库所在主机执行：本地仓库使用本机 Git，SSH 仓库在远端运行 Git，并使用远端的配置与授权。

文件列表中，**⇧单击** 展开从上次单击到当前文件的范围，**⌘⇧单击** 在已有展开项上追加范围（Windows 用 Ctrl 代替 ⌘）。

Diff 自动高亮源码。统一视图自动折行，Markdown 保留标记与完整链接。右击差异块标题或代码行，可复制相对地址（如 `src/main.rs:12-18` 或 `src/main.rs:15`）。在 macOS 和 Windows 上，本地和 SSH 仓库的未暂存、未跟踪文件均可用 VS Code 或 Zed 打开并跳到对应行；VS Code 远程跳转需要 Remote - SSH。

整文件 **Discard / Discard All** 需点两次。确认时若任一文件内容已变，本次操作取消。恢复暂存区版本前，原文件会移入废纸篓；此后若编辑器重新创建了同名文件，GitUI 不会强制覆盖。

拖动 Locations 和 Commits 的右侧分隔线可调整宽度。侧栏宽度和 Locations 的显示状态保存在 `~/.config/gitui/settings.json`，重启后恢复。

按 **⌘⇧P**（Windows：**Ctrl+Shift+P**）打开全局命令面板。macOS 也可选择 **File → Command Palette…**。未打开仓库时可打开仓库或设置；打开仓库后还可搜索刷新、关闭标签、切换视图、Fetch、Pull、Push 及本地工作树命令。面板按当前状态列出可用命令，可按目录名、分支或路径筛选工作树。

本地仓库的 **Locations → Worktrees** 默认折叠。点击条目打开或切换标签，悬停查看完整路径，右键可复制目录名、锁定、解锁、移动或移除。新建时可选择未占用的本地分支、从指定提交创建分支，或使用 detached HEAD。正在变基的分支仍视为已占用。

- **Move Worktree**：先关闭目标工作树的标签，再选择尚不存在的新路径。主工作树、已锁定或正在执行 Git 操作的工作树不可移动。
- **Repair Worktree**：手动移动主仓库或关联工作树后，右键单击 **Worktrees** 标题，选择需要修复的关联工作树目录。Git 会检查整个仓库的工作树链接。
- **Prune Worktrees**：从同一菜单预览并确认清理失效登记。确认后仅移出已预览的登记，索引和 reflog 等元数据保存在公共 Git 目录的 `gitui-pruned-*` 下，不删除工作目录。若目录只是移走或磁盘离线，应先修复链接或重新挂载。已锁定的登记不会被清理；存在未完成的 Git 操作、暂存改动或未保留的 detached 提交时阻止清理。
- **Restore Worktree Archive**：在 **Worktrees** 标题的右键菜单或命令面板中按路径、时间选择归档。恢复登记、索引和 reflog，不重建已删除的文件。目录已移动时，恢复后再执行 **Repair Worktree**。
- **Clean Expired Worktree Archives**：仅在归档批次最后变动已满 30 天时显示。核对日期和路径后确认移入系统废纸篓，不会自动删除。恢复批次中的部分登记后，剩余登记重新计时。

仅可移除未锁定且非当前的 linked worktree。变基、合并等操作须先完成或中止。GitUI 不强制删除，也不会删除含未提交改动、未跟踪文件或忽略文件的工作树。若 detached HEAD 上有分支或标签未保留的提交，需先创建分支。

工具栏的 Pull 仅允许快进，Push 默认普通推送，只更新当前分支的上游。Push 下拉菜单提供强推、带租约强推和跳过 pre-push 钩子；两种强推都需确认。未配置上游时仍可 Fetch。

右键提交，选 **Create → Tag…** 创建本地 Git 标签；展开 **Locations → Tags**，右键标签并选择远端，只推送该标签，不推送分支或其他标签。

在 **Settings → AI** 选择 Provider，输入 Token，点击 **Test Connection**。验证通过后，从服务端返回的模型列表中选择模型，点击 **Save**。支持 DeepSeek、MiniMax（国际及国内）、Kimi Coding 和 Moonshot（国际及国内）。其他 OpenAI 兼容服务可选 **Custom**，手动填写完整的聊天接口 URL 和模型名。

- **验证服务**：连接测试只请求模型列表。**Test Model** 使用模拟改动试生成，不发送仓库内容或自定义提示词，可能产生费用。自定义服务若不提供模型列表，可手填模型名并通过试生成验证。macOS 按完整接口地址将 Token 保存在钥匙串，留空复用该接口的 Token。旧版按域名保存的 Token 需重新输入一次。
- **生成与改写**：暂存后点击 ✨ 或按 **⌘⇧G**，发送提示词和暂存 diff（最多 64 KiB），不自动提交。提交框已有文字时改为润色，首次向该服务发送草稿前会询问。只想发送暂存改动时，右键选择 **Generate from Staged Changes**。
- **取消和撤销**：生成中再次点击或按快捷键即可取消。失败后可重试，生成期间手动编辑的内容不会被覆盖。点击 **Undo AI Edit** 恢复原文。
- **快速切换**：右键 ✨ 可切换已保存的服务、模型、语言及格式。每个服务单独记忆模型列表和写作偏好。无需安装 Pi 或 Node.js。

### 发布版试用

发布版离线试用 28 天，到期拒绝启动。macOS 安装脚本会立即启动应用并登记日期；手动复制 `.app` 或解压 Windows 版则在首次启动时登记。记录按系统用户保存（macOS 钥匙串、Windows `%LOCALAPPDATA%\GitUI\trial`），升级或重装应用不重置。离线记录不是防篡改授权。

本地开发构建不受限，`cargo run --release` 也不启用试用；打包时通过 `--features trial` 启用。试用逻辑位于可独立复用的 [`craft-license`](crates/craft-license) crate。

### Windows x64

安装 [Git for Windows](https://gitforwindows.org/) 并将 `git.exe` 加入 PATH。下载 CI 产物 `GitUI-Windows-x64`，将主程序 `gitui.exe` 与命令行启动器 `gitui-launcher.exe` 解压到同一目录，并将该目录加入 `PATH`。在终端运行 `gitui-launcher 'C:\path\to\repo'` 打开本地仓库，或运行 `gitui-launcher 'ssh://user@host:2222/srv/repo'` 打开 SSH 工作树（需 OpenSSH 客户端）。用 **Ctrl** 代替 **⌘**。设置和会话保存在 `%LOCALAPPDATA%\GitUI`；移除未跟踪文件时送入回收站。
Windows 暂不提供工具栏的「在其他应用中打开」或钥匙串集成。AI 密钥按服务使用独立的环境变量，如 `GITUI_AI_DEEPSEEK_API_KEY`、`GITUI_AI_MINIMAX_CN_API_KEY`，名称见 **Settings → AI**。自定义服务须同时设置 `GITUI_AI_API_KEY` 和完整聊天接口地址 `GITUI_AI_API_URL`，避免将密钥发给其他服务。SSH 需要 PATH 中有 OpenSSH；Windows 不复用 SSH 连接，且只能浏览可用 UTF-8 表示、不含反斜杠或冒号的远端目录。

### macOS 安装

用 `security find-identity -v -p codesigning` 选择长期签名证书，再运行：

```sh
SIGN_IDENTITY=<证书指纹> ./scripts/deploy-app.sh --no-trial
```

本地开发使用 `--no-trial`，不检查试用期，也不修改已有记录。CI 发布启用 `--features trial`；手动打包发布版使用 `./scripts/build-app.sh --trial`。

安装后，`~/.local/bin/gitui` 默认打开当前目录所属的仓库。也可指定 `gitui /path/to/repository`，支持相对路径和多个仓库标签。
通过 SSH 打开远端仓库：`gitui mac:projects/app`（相对远端主目录）、`gitui mac:/srv/app`（绝对路径）或 `gitui mac:`（浏览主目录）。简写中的路径按原样读取；自定义端口可用 `gitui 'ssh://user@mac:2222/srv/app'`，URL 路径支持百分号编码。本地含冒号的目录用 `gitui ./name:part`。已打开的 SSH 仓库会直接切到对应标签页；新地址通过 `gitui` 命令连接时无需额外确认。

### 通过 SSH 打开仓库

按 `⌘O` 选择本地目录，或输入 `ssh://host:/` 浏览远端根目录、`ssh://host:~` 浏览远端主目录。也可直接输入工作树地址，如 `ssh://host:~/projects/app` 或 `ssh://user@host:2222/srv/app`。SSH 标签页支持暂存（含差异块）、提交、编辑历史以及拉取和推送；Git 在远端运行，使用远端的身份、签名、钩子和凭据。GitHub Actions 查询和发布也使用远端 `gh`，不会借用本机账号。标签页会保留在会话中；重启时仅加载当前仓库。macOS 恢复会话时只预热最近使用的 SSH 主机。此后每台已打开的主机按用户和端口共享一条保活连接；切换主机或本地标签不会中断连接，关闭对应的最后一个标签后停止保活。切回 SSH 标签时，后台立即刷新一次工作区。当前标签默认每 60 秒刷新一次；可在 **Settings → SSH** 输入任意非负整数秒，设为 `0` 仅关闭定时刷新。按 `⌘R` 可完整刷新（含历史）。

macOS 工具栏可打开已有的 GitHub 仓库，也可在 VS Code（需安装 Remote - SSH）或 Zed 中打开 SSH 工作树。

删除或丢弃整个文件需在远端安装 Python 3。原文件备份在远端 Git 目录的 `gitui-trash/item.*/` 中，可手动找回（`path` 为原相对路径，`file` 为原文件）。通过 SSH 发布到 GitHub 需要远端安装并登录 `gh`。HTTPS 同步优先使用远端 Git 凭据助手，缺少凭据时再调用远端 `gh`。请从运行 GitUI 的机器执行 `ssh -T <主机> 'gh auth status --hostname github.com'`，确认非交互会话也能使用该账号。

- **远端 CI**：优先使用远端 `gh`。授权不可用时，公开仓库可通过远端 `curl` 匿名查询。若仓库在 Mac 上，且私有仓库或限流导致查询失败，可点击 **Request Mac Access…**，在那台 Mac 的 GitUI 中确认。仅共享该仓库的检查状态和数量，不传令牌；退出 Mac 上的 GitUI 后临时授权失效。

仅提供 Git 传输的地址（如 `git@github.com:org/repo.git`）选「Clone to Local…」。标准 SSH URL 支持 `%20` 等路径转义，`ssh://host:/…` 和 `ssh://host:~/…` 则按原样读取路径。SSH 使用系统配置和密钥，不弹出认证对话框；首次连接请先在终端确认主机指纹，并确保密钥可用。

运行真实 SSH 集成测试：`cargo test --locked --lib real_ssh_git_round_trip -- --ignored`。测试启动临时本机 `sshd`，无需外部服务器、不修改系统配置。

排查 SSH 加载慢时，先退出 GitUI，再运行：
```sh
GITUI_TRACE_SSH=1 /Applications/GitUI.app/Contents/MacOS/gitui-rs 2> /tmp/gitui-ssh.log
```
日志记录首屏（`first-page`，含连接、仓库探测和变更列表）及后台历史（`history`）的耗时，不记录地址或路径。
