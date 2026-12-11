# 计划：Worktrees 与本地 Actions

先把现有 CI 的测试跑法搬到本机，再接入 `Locations → Local Actions`；用它验收 `Locations → Worktrees`。日常验证不消耗 GitHub Actions 时数，不用 Docker、`act` 或 GitHub 自托管 runner。

## 1. Worktrees

参考 [Sublime Merge](https://www.sublimemerge.com/download) 的 Locations 分组，以及本机 Sublime Merge 的 `Add / Open / Lock / Unlock / Remove Worktree` 菜单。首版只管理本地仓库，不改 SSH 行为。

| 位置 | 操作与规则 |
| --- | --- |
| `WORKTREES` 分组 | 列出主工作树与 linked worktrees，显示路径、分支或 detached HEAD；标明当前、已锁定、路径不可用。分组菜单提供 `Add Worktree…`。 |
| 新建对话框 | 选择目标目录，检出未被其他工作树占用的本地分支，或从指定分支/提交创建新分支；也可选 detached HEAD。成功后打开新标签。 |
| 可用工作树 | 点击打开或聚焦已有标签。linked worktree 可 `Lock` / `Unlock`，两者互斥。仅非当前、未锁定的 linked worktree 提供 `Remove…`；确认时显示完整路径。 |
| 主、不可用或 stale 工作树 | 主工作树不显示锁定或移除；不可用条目不显示打开或修改操作。首版不提供强制移除、移动、修复或 prune。 |

- Git 层用 `git worktree list --porcelain -z` 和 `add/remove/lock/unlock`。移除绝不传 `--force`；由 Git 最终拒绝有改动或未跟踪文件的工作树，失败保留条目并展示 stderr。菜单资格由独立函数计算。
- Locations 负责渲染，复用现有打开标签、会话恢复和 watcher。共享 Git 目录用于关联工作树，不用于标签去重；每个标签仍按工作树路径区分，保留自己的 HEAD、暂存区与预览。成功后刷新同仓库已打开的列表；外部变化在 watcher、切回标签或手动刷新时同步。不在 Git 操作成功前关闭标签或移除条目。
- 实现前用 `codebase-memory-mcp` 复核 `Workspace.locations`、`open_project`、`Repository.same_location`、`Watch::start` 的影响范围。测试放 `tests/`：覆盖带空格/换行的路径、detached、locked/stale、分支占用、脏工作树移除失败、列表刷新、标签复用，以及各位置菜单应显示和应隐藏的操作。

## 2. Local Actions

### 工作流

`.github/workflows/ci.yml` 是迁移基线。新增 `scripts/ci.sh test|full`，终端和 UI 共用；保留云端工作流时也调用相同的步骤脚本，避免维护两套命令。首版复刻**本项目**的工作流，不做任意 Actions YAML 解释器，也不登录 GitHub、不发布提交状态。

| 模式 | 本地步骤 |
| --- | --- |
| `test`（日常） | `npm ci --prefix vscode`、构建 VS Code 扩展、`node --test tests/*.test.mjs`、`cargo fmt --all --check`、`cargo test --locked --workspace --all-targets --no-fail-fast`；macOS 另跑 OpenSSH loopback，Linux SSH Trash helper 用现有 Python 测试验证。 |
| `full`（macOS 对照云端） | 用 `cargo llvm-cov --workspace --lcov` 替代普通 Rust 测试；保留格式、编辑器与 OpenSSH 测试。额外产出 `.vsix` 和 arm64/x64 Herdr 安装器（`--release --locked --features trial`）。覆盖率、包和日志按运行保存，不上传 Codecov 或 GitHub artifacts。 |

- 直接用当前系统工具，不自动安装、提权或修改全局 Git 配置。启动时显示工具版本及缺项；必需步骤缺依赖即失败，不标绿。当前 macOS arm64 有 Node 26（云端为 24），当前 PATH 未发现 `cargo llvm-cov`；`full` 验收前需核对 Node 24、覆盖率工具及两个 macOS 构建目标。`npm ci` 等仍可能访问依赖源，不承诺离线。
- macOS 通过不等于 Linux 或 Windows 通过。Linux 原生只承诺现有 SSH Trash job；Windows 原生测试与 trial 构建仍保留按需云端验证，直到有实际 Windows 主机跑通。

### 界面与运行记录

- 在本项目的本地 checkout 中显示 `Locations → Local Actions`，提供 `Run tests`、`Run full CI`（macOS）、取消本次运行和重新运行。同一工作树同时只允许一次运行；不同仓库和 SSH checkout 不显示入口。保留现有 GitHub 状态徽标，与本地结果明确区分。
- 像 GitHub Actions 一样展示历史：每次运行记录模式、分支/HEAD、工作树路径、是否有未提交改动、开始时间、总用时和状态。点击运行可看每步状态、用时及退出码；失败直接定位首个失败步骤，保留完整 stdout/stderr，运行中实时追加。重跑创建新记录，不覆盖历史；产物从该次运行直接打开。结果注明来自本地工作区，不当作提交的远端检查。
- runner 独立于 UI，后台执行并把元数据和日志写到应用数据目录，不污染仓库。按 Git 公共目录归组，可按工作树筛选。完成记录重启后仍可查看；意外退出遗留的运行标为「中断」，保留已写日志。取消须终止子进程，后续步骤显示「未运行」。仅显式手动运行可信 checkout，不随打开、切换或保存自动执行。

## 3. 验收顺序

1. 先从终端跑 `scripts/ci.sh test`，在本机通过全部适用测试；补齐 `full` 的工具后验证覆盖率和打包产物。已跳过或未验证的平台和步骤单独列出。
2. 用可控的假命令在 `tests/` 覆盖成功、失败、缺依赖、取消、重启读历史及重跑；在 UI 实际跑一次成功和一次失败，重启后仍能查到两次的运行记录、逐步用时和总用时，以及失败运行的原始报错；确认未触发云端运行。
3. 完成 Worktrees 测试后，用 Local Actions 再跑 `test`；通过后按 `AGENTS.md` 签名部署 `--no-trial`，在应用里验证新建、切换、锁定与移除。
4. 本地验收通过后，将常规云端 CI 改为按需触发（`workflow_dispatch`），保留发布和跨平台验证入口；先确认分支保护不再要求已停用的自动检查。发布构建仍使用 `trial`。
