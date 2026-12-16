# GitUI for VS Code

在本地或 Remote - SSH 项目中按 **Cmd+Shift+G**（macOS）或 **Ctrl+Shift+G**（Windows），或在命令面板运行 **GitUI: Open Project**，即可用 GitUI 打开当前项目。多根工作区优先打开活动文件所在的根目录；无法判断时会提示选择。可在 VS Code 的键盘快捷方式中修改绑定。

## 状态栏

- **GitUI**：打开当前项目，支持 macOS 和 Windows。
- **文件夹**：在 Finder 或系统文件管理器中打开项目根目录。仅本地项目显示。
- **Herdr**（macOS）：切换到对应项目的已有标签页。支持本地和 Remote - SSH，需要新版 GitUI 启动器、Herdr 和 `hc`。先区分本机和 SSH 目标，再优先选择与项目同名的 Space，按目录和活动状态定位标签页。

资源监控参考 [resmon](https://github.com/kongdd/resmon)，采用 `systeminformation` 6。即使连接 Remote - SSH，状态栏显示的也始终是**本机**数据。默认每 5 秒刷新 CPU 占用率、频率、内存和电量；无电池或传感器时自动隐藏对应项。

点击监控数据，或在设置中搜索 `gitui.resmon`，可调整显示项、单位、精度、颜色和位置。`updateFrequency` 以秒为单位，最短 0.2 秒。关闭 `gitui.resmon.enabled` 只停止监控，不影响项目按钮。

例如，显示温度和系统盘剩余空间：

```json
{
  "gitui.resmon.show.cputemp": true,
  "gitui.resmon.show.disk": true,
  "gitui.resmon.disk.drives": ["/"],
  "gitui.resmon.disk.format": "Remaining"
}
```

`disk.drives` 可用设备名或挂载点，Windows 可填 `C:`，留空显示全部。`disk.format` 支持 `PercentRemaining`、`PercentUsed`、`Remaining` 和 `UsedOutOfTotal`。

## 安装

需要 VS Code 1.98 或更高版本。资源监控和文件夹按钮可独立使用。打开 GitUI 或切换 Herdr 标签页前，先安装匹配的 GitUI 桌面应用。macOS 需安装 `GitUI.app`；Windows 需将 `gitui-launcher.exe` 和 `gitui.exe` 放在同一目录，并加入 `PATH` 后重启 VS Code。

从 [GitHub Actions](https://github.com/kongdd/GitUI.rs/actions/workflows/ci.yml) 下载 `GitUI-VSCode` 构建产物，解压后在 VS Code 扩展面板选择 **Install from VSIX…**。也可在仓库根目录打包并安装：

```sh
cd vscode
npm ci
npx --yes @vscode/vsce@4.1.1 package --out ../gitui.vsix
code --install-extension ../gitui.vsix
```

Remote - SSH 使用 GitUI 的 SSH 连接，依赖本机默认 SSH 配置、可免交互使用的密钥，以及远端的 POSIX shell。macOS 的 SSH 启动器需位于 `/Applications/GitUI.app` 中。暂不支持 WSL、容器或虚拟工作区。

状态栏图标由仓库中的 `assets/GitUI.svg` 和 [Herdr 图标](https://github.com/herdrdev/herdr-app/blob/97a21d50a1d0a2aaab85bc3d80c6612352cf8e45/assets/icons/herdr-ui-icon-clean.svg) 转为单色字形。Herdr 图标遵循 Apache-2.0，许可文件随扩展分发。
