# herdr-gitui

独立的 **Herdr App** 插件。在 Changes 面板点击 **Open in GitUI**，即可打开当前工作树。本地仓库传路径，远端仓库传 SSH 地址，不克隆。适用于 macOS 和 Windows；安装、使用均不需要 Python、Node 或 Rust。

## 1. 准备 GitUI

安装支持以下接口的 GitUI，将 `gitui` 加入 Herdr App 的 `PATH`，或在下一步指定启动器：

```sh
gitui "/path/to/my repo"
gitui "ssh://user@host:2222/srv/repo"
```

- macOS：启动器是 `GitUI.app/Contents/Resources/gitui`。
- Windows：将 GitUI 发布包中的 `gitui.exe` 和 `gitui-rs.exe` 放在同一目录。启动器是 `gitui.exe`，本地路径可直接用 `C:\work\my repo`。
- 远端需要可用的 OpenSSH 配置、密钥和已确认的主机指纹。支持 SSH 别名、端口与 Unix 工作树，不支持 `hc --via` 自定义传输。

## 2. 安装 Herdr App 插件

解压对应系统的 `herdr-gitui` 安装包，在解压目录运行（示例使用 `main-graph` 布局）：

**macOS**

```sh
./herdr-gitui main-graph
herdr-app do layout.switch --name main-graph-gitui
```

**Windows（PowerShell）**

```powershell
.\herdr-gitui.exe main-graph
herdr-app do layout.switch --name main-graph-gitui
```

使用其他布局时，两行都替换 `main-graph`。安装器默认使用 `main`。若 GUI 环境找不到 `gitui`，安装时追加 `--gitui "/完整路径/到/启动器"`。若 macOS 解压后没有执行权限，先运行 `chmod +x herdr-gitui`。

安装器内嵌插件，仅向 Herdr App 用户配置目录新增 `mods/gitui/` 和 `layouts/<原布局>-gitui.json`，不会覆盖现有文件；自定义配置目录使用 `HERDR_APP_HOME`。卸载时先切回原布局，再删除这两项。

## 开发

在仓库根目录运行：

```sh
cargo test --test herdr_install
node --test tests/herdr_repository.test.mjs
herdr-app check herdr
cargo build --release --locked --bin herdr-gitui
```
