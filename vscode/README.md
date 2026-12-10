# GitUI for VS Code

在本地项目中按 **Cmd+Shift+G**（macOS）或 **Ctrl+Shift+G**（Windows），或在命令面板运行 **GitUI: Open Project**，即可用 GitUI 打开当前项目。多根工作区优先打开活动文件所在的根目录；无法判断时会提示选择。快捷键在本地工作区内替代 VS Code 的默认源代码管理快捷键，可在键盘快捷方式中修改。

## 安装

先安装 GitUI 桌面应用。macOS 需安装 `GitUI.app`；Windows 需将 `gitui-launcher.exe` 和 `gitui.exe` 放在同一目录，并加入 `PATH` 后重启 VS Code。

从 [GitHub Actions](https://github.com/kongdd/GitUI.rs/actions/workflows/ci.yml) 下载 `GitUI-VSCode` 构建产物，解压后在 VS Code 扩展面板选择 **Install from VSIX…**。也可在仓库根目录打包并安装：

```sh
cd vscode
npm ci
npx --yes @vscode/vsce@4.1.1 package --no-dependencies --out ../gitui.vsix
code --install-extension ../gitui.vsix
```

暂不支持 Remote SSH、WSL、容器或虚拟工作区。
