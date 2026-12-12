# herdr-gitui

随 GitUI 分发的 **Herdr App** 插件，支持 macOS 和 Windows，无需安装 Python、Node 或 Rust。

- **Changes → Open in GitUI**：打开当前工作树。本地仓库传路径，远端仓库传 SSH 地址，不克隆。
- **Agents → 右键会话 → Copy Address**：复制该会话的 HC 终端地址，如 `t7` 或 `build/t1b`。支持折叠侧栏和子会话，不切换当前焦点。

## 一键安装

打开 Herdr App，在 GitUI 中选择 **Settings → Herdr → Install Herdr Plugin**。两个功能一起安装，无需另装侧栏插件。已安装旧版的用户再次点击即可升级。

安装器复制当前布局并切换到 `<原布局>-gitui`，保留原布局。重复点击可更新插件，不会覆盖手改文件。若当前布局没有 Changes 面板，请先切换到带该面板的布局。

若无法读取当前布局，安装器优先使用 `main-graph`，其次使用 `main`。若无法自动切换，请在 Herdr 中选择安装结果提示的布局。

## 命令行安装

- macOS：`herdr-gitui --install`。若手动复制了应用，运行 `/Applications/GitUI.app/Contents/MacOS/herdr-gitui --install`。
- Windows：完整解压 GitUI 发布包，在解压目录打开 PowerShell，运行 `.\herdr-gitui.exe --install`。

指定布局但不自动切换：`herdr-gitui main-graph`，再在 Herdr 中选用 `main-graph-gitui`。不传参数时默认使用 `main`。安装器优先使用同目录的 `gitui-launcher`，也可通过 `--gitui <启动器路径>` 指定。

通过 macOS 安装脚本升级 GitUI 时，会同步更新已安装且未手改的插件文件，不改布局，也不会给未安装插件的用户自动安装。手动替换 `.app` 或解压 Windows 新版后，可运行 `herdr-gitui --update` 同步。若旧布局显式指定了原启动器路径（如 Windows 的 `gitui.exe`），请将布局中的 `props.gitui` 改为新的 `gitui-launcher` 路径。

远端需要可用的 OpenSSH 配置、密钥和已确认的主机指纹。支持 SSH 别名、端口与 Unix 工作树，不支持 `hc --via` 自定义传输。

安装器在 Herdr App 用户配置目录生成 `mods/gitui/` 和 `layouts/<原布局>-gitui.json`。若布局使用内置 `agents` 或 `sheet-side` 会话列表，还会生成 `mods/gitui-agents/` 或 `mods/gitui-sheet-side/`，不修改内置模块。自定义列表不注入菜单。

自定义配置目录使用 `HERDR_APP_HOME`。卸载时先切回原布局，再删除布局副本及不再使用的上述插件目录。

## 开发

安装器是独立的 Cargo 包 [`herdr-gitui`](../crates/herdr-installer)，单独构建不编译 GitUI 图形界面。普通推送和 PR 运行安装器测试；手动运行 CI 或推送标签时，另行打包 macOS arm64 和 x64 安装器。

在仓库根目录运行：

```sh
cargo test -p herdr-gitui
node --test tests/herdr*.test.mjs
herdr-app check herdr
cargo build --release --locked -p herdr-gitui
```
