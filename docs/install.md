# 安装与升级

在 **Windows x64** 上打开普通 PowerShell，运行以下命令即可为当前用户安装最新版 chulch。

```powershell
& ([scriptblock]::Create((irm 'https://raw.githubusercontent.com/TheBadRoger/chulch/main/install.ps1')))
chulch --version
```

- **升级**：退出正在运行的 chulch，再运行同一条安装命令。已有实例和存档可以继续使用。
- 安装器会显示选中的版本，并使用该版本的校验文件核对下载包。
- **指定安装位置**：在安装命令末尾加上 `-InstallDir 'D:\Tools\chulch'`。加上 `-NoPath` 可自行管理命令路径。
- **确认安装位置**：运行 `(Get-Command chulch).Source`。默认位置是 `%LOCALAPPDATA%\Programs\chulch\bin`。
- **手动安装**：从最新版发布页下载 `chulch-windows-x64.zip`，解压后在该目录运行 `.\chulch.exe --version`。[下载 Windows 版](https://github.com/TheBadRoger/chulch/releases/latest)

## 核实来源与举报冒用

chulch 的官方 Windows 安装包发布在 [TheBadRoger/chulch 的 GitHub Releases](https://github.com/TheBadRoger/chulch/releases)。

如果遇到冒充 chulch 的下载页、安装包或登录邀请，请将对方的公开网址和版本号提交给维护者。截图请遮住邮箱、设备码和令牌。[向 chulch 维护者报告](https://github.com/TheBadRoger/chulch/issues/new)

发现假冒启动器诱导玩家授权时，也可以通过 Minecraft 官方渠道报告。[Minecraft 可疑应用举报说明](https://help.minecraft.net/hc/en-us/articles/16254801392141)

## 从源码构建

准备 Rust 1.89 或更高版本的 Windows x64 工具链、PowerShell 5.1 或更高版本和 JDK 21。在源码根目录运行：

```powershell
.\build.ps1
```

| 命令 | 结果 |
| --- | --- |
| `.\build.ps1` | 编译三个 Java 桥接组件及启动器，默认生成 `target/release/chulch.exe`。 |
| `.\build.ps1 -Test` | 编译并运行测试。 |
| `.\build.ps1 -Test -Package` | 测试通过后将 Windows x64 ZIP 和 SHA-256 校验文件写入 `dist/`。打包需要 Rust 工具链的 `rust-docs` 组件。 |

首次构建会下载编译依赖。已有 Maven 布局的库目录可通过 `CHULCH_MAVEN_REPO` 指定；多个 JDK 共存时可用 `JAVA_HOME` 选择 JDK 21。

[返回快速启动](README.zh-CN.md#快速启动) · [命令参考](commands.md)
