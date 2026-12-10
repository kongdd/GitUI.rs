# herdr-gitui

独立的 **Herdr App** 插件。在 Changes 面板点击 **Open in GitUI**，即可打开当前工作树。本地仓库传路径，远端仓库传 SSH 地址，不克隆。适用于 macOS 和 Windows；安装、使用均不需要 Python、Node 或 Rust。

## 一行安装

**macOS**（通过安装脚本安装，且 `~/.local/bin` 已加入 `PATH`）：

```sh
herdr-gitui main-graph
```

若手动复制了 `GitUI.app`，请运行 `/Applications/GitUI.app/Contents/MacOS/herdr-gitui main-graph`。

**Windows**（在 GitUI 发布包解压目录打开 PowerShell）：

```powershell
.\herdr-gitui.exe main-graph
```

安装后，在 Herdr 中选用 `main-graph-gitui` 布局。安装器自动使用同目录的 `gitui-launcher`；单独下载安装器时，可用 `--gitui <启动器路径>` 指定，或从 `PATH` 查找 `gitui-launcher`。使用其他布局时，替换 `main-graph`；不传布局名则默认 `main`。

通过 macOS 安装脚本升级 GitUI 时，会同步更新已安装且未手改的插件文件，不改布局，也不会给未安装插件的用户自动安装。手动替换 `.app` 或解压 Windows 新版后，可运行 `herdr-gitui --update` 同步。若旧布局显式指定了原启动器路径（如 Windows 的 `gitui.exe`），请将布局中的 `props.gitui` 改为新的 `gitui-launcher` 路径。

远端需要可用的 OpenSSH 配置、密钥和已确认的主机指纹。支持 SSH 别名、端口与 Unix 工作树，不支持 `hc --via` 自定义传输。

安装器内嵌插件，仅向 Herdr App 用户配置目录新增 `mods/gitui/` 和 `layouts/<原布局>-gitui.json`，不会覆盖现有文件；自定义配置目录使用 `HERDR_APP_HOME`。卸载时先切回原布局，再删除这两项。

## 开发

在仓库根目录运行：

```sh
cargo test --test herdr_install
node --test tests/herdr_repository.test.mjs
herdr-app check herdr
cargo build --release --locked --bin herdr-gitui
```
