# GitUI for VS Code

在本地或 Remote - SSH 项目中按 **Cmd+Shift+G**（macOS）或 **Ctrl+Shift+G**（Windows），或在命令面板运行 **GitUI: Open Project**，即可用 GitUI 打开当前项目。多根工作区优先打开活动文件所在的根目录；无法判断时会提示选择。可在 VS Code 的键盘快捷方式中修改绑定。

## 安装

先安装 GitUI 桌面应用。macOS 需安装 `GitUI.app`；Windows 需将 `gitui-launcher.exe` 和 `gitui.exe` 放在同一目录，并加入 `PATH` 后重启 VS Code。

从 [GitHub Actions](https://github.com/kongdd/GitUI.rs/actions/workflows/ci.yml) 下载 `GitUI-VSCode` 构建产物，解压后在 VS Code 扩展面板选择 **Install from VSIX…**。也可在仓库根目录打包并安装：

```sh
cd vscode
npm ci
npx --yes @vscode/vsce@4.1.1 package --no-dependencies --out ../gitui.vsix
code --install-extension ../gitui.vsix
```

Remote - SSH 使用 GitUI 的 SSH 连接，依赖本机默认 SSH 配置、可免交互使用的密钥，以及远端的 POSIX shell。macOS 的 SSH 启动器需位于 `/Applications/GitUI.app` 中。暂不支持 WSL、容器或虚拟工作区。
