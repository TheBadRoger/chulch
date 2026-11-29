# 安装与升级

在 **Windows x64** 上打开普通 PowerShell，运行以下命令即可为当前用户安装最新版 chulch。

```powershell
& ([scriptblock]::Create((irm 'https://raw.githubusercontent.com/TheBadRoger/chulch/main/install.ps1')))
chulch --version
```

- **升级**：退出正在运行的 chulch，再运行同一条安装命令。已有实例和存档可以继续使用。
- **指定安装位置**：在安装命令末尾加上 `-InstallDir 'D:\Tools\chulch'`。加上 `-NoPath` 可自行管理命令路径。
- **确认安装位置**：运行 `(Get-Command chulch).Source`。默认位置是 `%LOCALAPPDATA%\Programs\chulch\bin`。
- **手动安装**：从最新版发布页下载 `chulch-windows-x64.zip`，解压后在该目录运行 `.\chulch.exe --version`。[下载 Windows 版](https://github.com/TheBadRoger/chulch/releases/latest)

## 从源码构建

准备 Rust 1.89 或更高版本的 Windows x64 工具链、Python 3.9 或更高版本和 JDK 21。在源码根目录运行：

```powershell
python build.py
```

| 命令 | 结果 |
| --- | --- |
| `python build.py` | 编译三个 Java 桥接组件及启动器，默认生成 `target/release/chulch.exe`。 |
| `python build.py --test` | 编译并运行测试。 |
| `python build.py --test --package` | 测试通过后将 Windows x64 ZIP 和 SHA-256 校验文件写入 `dist/`。打包需要 Rust 工具链的 `rust-docs` 组件。 |

首次构建会下载编译依赖。已有 Maven 布局的库目录可通过 `CHULCH_MAVEN_REPO` 指定；多个 JDK 共存时可用 `JAVA_HOME` 选择 JDK 21。

[返回快速启动](../README.md#快速启动) · [命令参考](commands.md)
