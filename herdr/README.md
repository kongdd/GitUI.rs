# herdr-gitui

**Herdr App** 插件，既可随 GitUI 安装，也可单独更新。支持 macOS 和 Windows，无需安装 Python、Node 或 Rust。

- **顶部标签栏或底部状态栏 → GitUI**，也可通过 **Changes → Open in GitUI**：打开当前工作树。本地仓库传路径，远端仓库传 SSH 地址，不克隆。
- **Agents → 右键会话 → Copy Address**：复制该会话的 HC 终端地址，如 `t7` 或 `build/t1b`。支持折叠侧栏和子会话，不切换当前焦点。

## 独立安装或更新

先安装 GitUI，打开 Herdr App。只更新插件时，无需重新下载或替换 GitUI 主程序。

- **Windows x64**：下载 `herdr-gitui-Windows-x64`，解压后双击 `herdr-gitui.exe`。若未找到 GitUI，按提示选择原安装目录中的 `gitui-launcher.exe`。完成后可删除安装器。
- **macOS**：打开 `herdr-gitui-macOS-arm64.dmg`，双击 **GitUI for Herdr.app**。也可解压同名 ZIP 后双击应用。安装结果会在弹窗中显示，无需拖入「应用程序」。

也可在 GitUI 中选择 **Settings → Herdr → Install Herdr Plugin**，安装主程序随附的版本。

安装器复制当前布局并切换到 `<原布局>-gitui`，保留原布局。重复点击可更新插件，不会覆盖手改文件。标签栏和状态栏右侧均可直接打开 GitUI，无需展开 Changes 面板。安装器只为布局中已有的栏和面板添加入口。

若无法读取当前布局，安装器优先使用 `main-graph`，其次使用 `main`。若无法自动切换，请在 Herdr 中选择安装结果提示的布局。

## 命令行安装

- macOS：`herdr-gitui --install`。若手动复制了应用，运行 `/Applications/GitUI.app/Contents/MacOS/herdr-gitui --install`。
- Windows：完整解压 GitUI 发布包，在解压目录打开 PowerShell，运行 `.\herdr-gitui.exe --install`。

指定布局但不自动切换：`herdr-gitui main-graph`，再在 Herdr 中选用 `main-graph-gitui`。不传参数时自动安装并尝试切换布局。安装器依次查找同目录、已安装插件布局和 `PATH` 中的 `gitui-launcher`，也可通过 `--gitui <启动器路径>` 指定。

通过 macOS 安装脚本升级 GitUI 时，会同步更新已安装且未手改的插件文件，不改布局，也不会给未安装插件的用户自动安装。手动替换 `.app` 或解压 Windows 新版后，可运行 `herdr-gitui --update` 同步。若旧布局显式指定了原启动器路径（如 Windows 的 `gitui.exe`），请将布局中的 `props.gitui` 改为新的 `gitui-launcher` 路径。

远端需要可用的 OpenSSH 配置、密钥和已确认的主机指纹。支持 SSH 别名、端口与 Unix 工作树，不支持 `hc --via` 自定义传输。

安装器在 Herdr App 用户配置目录生成 `mods/gitui/` 和 `layouts/<原布局>-gitui.json`。若布局使用内置 `agents` 或 `sheet-side` 会话列表，还会生成 `mods/gitui-agents/` 或 `mods/gitui-sheet-side/`，不修改内置模块。自定义列表不注入菜单。

自定义配置目录使用 `HERDR_APP_HOME`。卸载时先切回原布局，再删除布局副本及不再使用的上述插件目录。

## 开发

安装器是独立的 Cargo 包 [`herdr-gitui`](../crates/herdr-installer)，单独构建不编译 GitUI 图形界面。CI 单独提供 Windows x64 安装器；手动运行 CI 或推送标签时，另行打包 macOS arm64 和 x64 命令行程序。若 Finder 尝试用文本编辑器打开裸程序，请在解压目录运行 `chmod +x herdr-gitui && ./herdr-gitui`。

在仓库根目录运行：

```sh
cargo test -p herdr-gitui
node --test tests/herdr*.test.mjs
herdr-app check herdr
cargo build --release --locked -p herdr-gitui
# macOS 本机签名打包（需要 KongDD Code Signing）
./scripts/package-herdr.sh
```
