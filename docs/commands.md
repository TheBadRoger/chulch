# chulch 命令参考

示例使用 PowerShell，实例名为 `survival`，存档名为 `New World`。`<…>` 表示必填值，`[…]` 表示可省略的值。含空格的名称或路径请加引号。

## 配置启动器与实例

| 命令 | 作用范围 | 行为 |
| --- | --- | --- |
| `chulch config` | 当前用户的全部工作区 | 打开启动器配置。可在安装第一个实例之前设置默认启动参数、下载源和角色。 |
| `chulch instance config [实例名]` | 一个实例 | 编辑该实例的启动参数和 Java 路径。省略实例名时编辑当前选中的实例。 |
| `chulch args clear [实例名]` | 一个实例 | 清空该实例的 JVM 和游戏参数，恢复继承全局默认值。保留实例指定的 Java 路径。 |

保存并退出编辑器后生效。启动器偏好写在全局 TOML 的**文件开头**，位于第一个 `[区段]` 之前。例如：

```toml
editor = "vim"
workspace = 'E:\minecraftgames'
```

| 全局关键字 | 作用 |
| --- | --- |
| `workspace` | 默认工作区的绝对路径。`chulch workspace use` 也会更新这个值，单次的 `--workspace` 优先。 |
| `editor` | 编辑两种配置时使用的程序，如 `"nano"`、`"code --wait"` 或编辑器的完整路径。未设置时依次尝试 Vim、Nano 和系统编辑器。 |
| `source` | 安装整合包时可复用的 Minecraft 安装根目录，填写绝对路径。单次的 `--source` 优先。 |
| `java_homes` | 自动查找 Java 时额外检查的安装根目录列表，如 `['D:\Java\jdk-17', 'D:\Java\jdk-21']`。要固定某个实例的 Java，使用实例配置中的 `jvm.java`。 |
| `trace_downloads` | 设为 `true` 时显示下载成功时使用的来源。 |
| `curseforge_api_key` | 需要自动查询 CurseForge 文件时填写个人 API 密钥。分享配置时应移除此项。 |

| 启动器配置区 | 可以填写 | 效果 |
| --- | --- | --- |
| `[jvm-default]` | `min_memory`、`max_memory`、`extra` | 设置各实例默认使用的初始内存、最大内存和附加 JVM 参数，例如 `max_memory = "4G"`。 |
| `[game-default]` | `width`、`height`、`fullscreen`、`extra` | 设置默认窗口宽高、全屏和附加游戏参数。宽高填正整数，全屏填 `true` 或 `false`。 |
| `[mirrors]` | `game`、`mods`、`java` | 分别设置游戏及加载器文件、模组、Java 的下载顺序。每项都是列表，按从左到右的顺序尝试适用的来源。 |
| `[account]` | `active`、`offline_name`、`offline_uuid` | 选择默认角色模式；离线模式填 `active = "offline"`。离线角色名限 1–16 个英文字母、数字或下划线，UUID 使用带连字符的完整格式。 |

下载源默认包括国内镜像和 `"official"`（发行方原始地址）。例如 `game = ["official"]` 让游戏文件直接从发行方下载。自定义地址使用 HTTPS，并与对应资源的镜像目录格式兼容。省略 `"official"` 会将其作为最后一个来源；只支持原始地址的文件会直接从原始地址下载。

**给一个整合包单独分配内存和 Java**，运行 `chulch instance config survival`，在已有的对应区段填写：

```toml
[jvm]
java = 'D:\Java\jdk-17\bin\java.exe'
max_memory = "6G"

[game]
width = 1600
```

| 合并规则 | 启动时的效果 |
| --- | --- |
| 实例未填写某项 | 继承对应的全局设置。只改实例宽度时，高度仍可继承。 |
| 同一常用键同时出现在全局和实例配置中 | 使用实例值。内存、宽高和全屏等常用键优先于冲突的附加参数。 |
| 多处填写 `extra` | 按全局、实例、本次命令的顺序追加。例如 `extra = '--label "My World" --fullscreen'` 会传入三个参数，`My World` 会作为一个值传入。 |
| 多处指定 Java | 优先使用本次 `--java`，其次是实例的 `jvm.java`，均未指定时自动匹配。实例路径必须是绝对路径。 |

在 TOML 中，`extra` 写成一条字符串。空白分隔参数，单引号和双引号可保留空格；空引号表示空参数。单引号内的反斜杠按原样传入。双引号支持 `\"` 表示字面双引号；用双引号包住以反斜杠结尾的路径时，将末尾反斜杠写成两个。引号内连续两个同类引号也可表示一个字面引号。带 Windows 路径时可用 TOML 单引号包住整条字符串，例如 `extra = '-Ddata="D:\Game Files"'`。空字符串 `""` 表示不追加参数。

## 工作区与实例

| 命令或选项 | 行为 |
| --- | --- |
| `chulch workspace [show]` | 显示本次命令使用的工作区。 |
| `chulch workspace use <目录>` | 设置以后使用的默认工作区；目录不存在时创建。 |
| `chulch workspace migrate` | 在游戏关闭时，将已有实例的资源索引和共享模组清单转换为内容哈希。可重复执行，也可在中断后重试。 |
| `chulch --workspace <目录> …` | 仅本次使用指定工作区，也可写为 `--root`。常用路径可写入全局配置的 `workspace`。 |
| `chulch list`、`chulch ls` | 列出工作区中的实例名。`-l`、`--long` 或 `--details` 显示游戏版本、加载器、Java 要求、模组数、存档数和大小。`chulch instance list` 同样可用。 |
| `chulch use <实例名>` | 记住当前工作区选中的实例。此后支持可选实例名的命令都可以省略它。 |
| `chulch info [实例名]` | 查看版本、游戏目录和可用于快速读档的存档名；`--json` 输出结构化结果。 |
| `chulch instance share-mods [实例名] --dry-run` | 预览已有实例中可以转为共享的 JAR 数量和字节数。 |
| `chulch instance share-mods [实例名]` | 把与安装时内容一致的可共享模组改为从仓库加载。保留手动添加、替换、禁用或删除模组的状态。 |
| `chulch instance private-mods [实例名]` | 把当前启用的共享模组恢复到该实例的 `game/mods`。遇到同名不同内容的私有文件时，保留原文件，并用哈希名称恢复共享文件。 |

| 详细列表的列 | 统计口径 |
| --- | --- |
| `LOADER` | 加载器名称和版本，如 `Forge-47.4.12`。原版实例显示 `Vanilla-游戏版本`。 |
| `MODS` | 启用的共享 JAR 数加上 `game/mods/` 顶层的私有 JAR 数。与私有 JAR 内容相同的共享项只计一次。跳过 `.jar.disabled`、子目录、链接和启动器的发现插件。 |
| `LAYER SIZE` | 该实例引用的全部层文件大小。同一个文件内容在该实例内只算一次；被多个实例引用时，会在各自的行中体现。 |
| `CONTENT SIZE` | 当前实例 `game` 目录的文件大小，包含模组、配置、存档和日志；跳过符号链接和目录联接。 |

**整个工作区占了多少空间？** 运行 `chulch usage`。例如，两个实例都引用同一个 100 MiB 的层文件，两行的 `LAYER SIZE` 各包含 100 MiB，共享对象库里只存一份。如果其中一个实例另存了一份可修改的模组副本，这份副本计入该实例的 `CONTENT SIZE`。

| 要计算的范围 | 计算方式 |
| --- | --- |
| 整个工作区 | 看 `Workspace total`。它汇总共享对象、各实例私有游戏文件、手动补件、其余整合包文件、运行副本、卸载备份和其他工作区文件。按普通文件的逻辑大小计数，跳过链接。 |
| 手动补件与原始整合包 | `Manual CurseForge files` 统计工作区内的 `packs/curseforge-files/`，`Other pack files` 统计 `packs/` 的其余内容。工作区外的补件目录不计入。 |
| 共享带来的节省 | `Objects referenced by installed instances` 和 `Saved by sharing across instances` 用于观察实例引用和复用情况。两项都不参与总占用的加减。 |

## 安装与导入

**新安装的 Forge、NeoForge 和 Fabric 实例会自动共享符合条件的模组。** 已有实例可运行 `chulch instance share-mods <实例名>` 转换。

| 游戏与加载器 | 启动时如何提供共享模组 |
| --- | --- |
| Minecraft 1.20.1 + Forge 47.3.12、47.4.0、47.4.12，或 Fabric 0.16.0、0.16.9 | 常规模组直接从共享仓库读取。 |
| Minecraft 1.21.1 + NeoForge 21.1.248 | 常规模组直接从共享仓库读取。 |
| 其他可启动的版本组合，以及需要提前扫描的插件 | 启动时按原名临时复制到实例的 `mods`，供加载器扫描。退出后回收内容未变的副本，意外中断后在下次启动时恢复清理。运行期间需预留这些 JAR 的空间。 |

| 手动管理共享模组 | 做法 |
| --- | --- |
| 添加模组 | 把 JAR 放到实例的 `game/mods`。与已启用共享 JAR 内容相同时只加载一份。用私有版本替换共享版本前，先禁用旧的哈希，避免同时加载同一模组的两个版本。 |
| 禁用一个共享模组 | 游戏关闭时，从实例根目录的 `shared-mods.json` 删除对应条目。键是 SHA-256，值是方便辨认的文件名。恢复该条目即可重新启用。 |
| 为单个实例修改模组 | 将私有版本放到 `game/mods`，或先运行 `private-mods`。对仓库 JAR 的修改会影响引用它的所有实例。 |

```powershell
chulch install '.\adventure.mrpack' --id survival
chulch install '.\curseforge-pack.zip' --id factory --manual 'D:\补件'
chulch import 'D:\Games\.minecraft'
```

| `chulch install <文件>` 的输入 | 行为 |
| --- | --- |
| `.mrpack` 或 CurseForge 导出 ZIP | 按整合包声明的游戏和加载器版本安装一个独立实例。仅声明 Minecraft 依赖的 `.mrpack` 会安装为原版实例。 |
| `--id <实例名>` | 指定实例名。省略时根据文件名生成。使用 1–64 个小写英文字母、数字、连字符或下划线；已有同名实例时停止。 |
| `--source <目录>` | 从已有的 Minecraft 安装中获取匹配的基础文件。也可通过全局配置的 `source` 指定。使用本地 JSON 清单时需要提供源目录。 |
| `--manual <目录>` | 使用手动下载的补件。Modrinth 文件保持包内相对路径；CurseForge 文件放在 `项目ID/文件ID/文件名` 下，可提供模组 JAR、资源包 ZIP 或光影 ZIP。 |
| `--offline` | 只用本地文件安装。相同 CurseForge 项目 ID 和文件 ID 的补件可从工作区缓存复用，卸载原实例后仍可用。基础游戏和加载器可取自同版本实例或匹配的本地安装；缺件时会提示并停止。 |
| `--optional` | 同时安装整合包中可选的客户端文件。 |
| `chulch instance import <实例名> <清单> --source <目录>` | 使用本地 JSON 清单创建实例。导入启动器里已装好的游戏时，用上例的 `chulch import`。 |

**CurseForge 补件会在安装成功后自动回收。** 工作区 `packs/curseforge-files/` 中已建立缓存索引的 JAR 和 ZIP，与共享仓库对象的 SHA-256 一致时会被删除。命令会显示回收的文件数和字节数。改过的补件、尚未缓存的文件，以及外部 `--manual` 目录里的原件均保留。以后重装仍可使用离线缓存。

| `chulch import <.minecraft目录>` 的交互输入 | 行为 |
| --- | --- |
| 版本编号，如 `1,3` 或 `all` | 单个客户端自动选中；多个隔离版本可多选，每个生成一个实例。如果两处都有游戏数据，按提示选择来源。 |
| 可选内容编号 | `1` 存档、`2` 配置、`3` 资源包、`4` 光影包。可多选、输入 `all`，或直接回车跳过。 |
| 补件提示、取消 | `y` 下载当前缺件，`a` 同意本实例后续可下载的缺件。`:q` 退出导入，已成功导入的实例保留。 |

## 启动、快速读档与 Java

| 命令或选项 | 行为 |
| --- | --- |
| `chulch launch [实例名]`、`chulch run [实例名]` | 使用配置的默认角色和参数启动游戏。 |
| `chulch launch [实例名] --world 'New World'` | 启动时直接进入指定存档，要求该版本支持单人快速读档。 |
| `chulch quick 'New World'`、`chulch quick survival 'New World'` | 分别在当前实例或指定实例中直接读档。存档名使用 `info` 中显示的名称。 |
| `--account offline` | 本次启动使用离线角色。 |
| `--allow-low-memory` | 即使内存预检告警也继续启动第二个实例。适用于 `launch`、`run` 和 `quick`，仅对本次生效。 |
| `--player Alex`、`--uuid <UUID>` | 仅本次覆盖离线角色名、UUID，可单独指定。 |
| `--java 'D:\Java\bin\java.exe'` | 本次使用指定 Java，程序会检查它是否满足该实例的要求。 |
| `--jvm-arg=-Xmx4G` | 追加一个 JVM 参数，可重复。适用于 `launch`、`run` 和 `quick`。 |
| `-- --width 1280 --height 720` | 将单独的 `--` 后面的内容作为本次游戏启动参数。 |
| `chulch java [实例名]` | 查看实例将使用的 Java 版本和路径。自动选择时，加 `--install` 可在缺少匹配版本时下载安装。 |

启动前会显示本次 JVM 的堆上限和 Windows 当前可用物理内存。首个实例余量不足时会提示。用新版 chulch 在同一工作区同时启动多个实例时，若可用内存低于新实例堆上限加 1 GiB，或各实例堆上限之和加 1 GiB 超过物理内存总量，默认停止本次启动。建议先退出另一个实例。堆上限用于估算，游戏实际占用还包括堆外内存。

## 公共资源、检查与卸载

公共资源包和光影包分别按内容去重。文件名不同、内容相同的包只提供一次，优先使用实例里已有的副本。同名但内容不同的包可同时使用。目录形式的资源包还会核对包内相对路径。

Minecraft **1.20.1 和 1.21.1** 可直接从公共资源区读取 ZIP 材质包，实例的资源包目录仍然可用。出现文件名冲突时，公共包以临时别名显示。目录形式的包、光影包和其他游戏版本沿用临时副本。

| 原版游戏文件 | 共享行为 |
| --- | --- |
| 客户端 JAR | 启动和快速读档时，内容与所需文件名一致的实例从同一仓库路径加载客户端。若加载器所需文件名与已保存的 JAR 名称不同，本次启动会使用兼容副本。 |
| Java 加载器和依赖库 | 启动时，多个实例可直接使用同一套 Maven 目录中的库。每个文件按 SHA-256 核对。若另一实例需要在相同路径放置不同内容，该次启动自动使用独立目录。 |
| 旧版客户端的 Windows 原生库 | 实例共用已校验的原生库 JAR。启动时将该版本需要的 DLL 解压到本次运行的临时目录，游戏退出后自动清理。 |
| 声音、语言等资源 | `assets/objects/ab/…` 中的每个文件都是一个完整的资源对象。`ab` 是该对象 SHA-1 的前两位。安装和导入时复用已校验的对象，下载时只获取缺少的对象。 |
| 资源索引 | 按内容的 SHA-256 保存。不同版本可复用相同索引；同名但内容不同的索引分别保留。启动时每个实例使用其游戏层指定的索引。 |

| 命令 | 行为与选项 |
| --- | --- |
| `chulch resources use <目录>` | 设置所有工作区共用的资源区。把资源包放入 `resourcepacks`，光影包放入 `shaderpacks`；下次启动后可在游戏中选择。光影需要对应模组支持。 |
| `chulch resources [show]`、`chulch resources clear` | 查看公共目录或解除共享。解除后，目录里的文件保留。 |
| `chulch cache index` | 从已安装的 CurseForge 实例补建离线缓存索引，并自动回收工作区里的重复补件。新安装的补件会自动记录。 |
| `chulch verify [--json]` | 检查实例引用的共享文件和离线缓存对象。发现缺失或损坏时列出详情并返回退出码 1。 |
| `chulch usage [--json]` | 查看工作区总占用、各类文件大小以及实例共享节省的空间。 |
| `chulch uninstall [实例名]` | 先退出游戏。默认移除实例并显示数据备份位置。**加 `--delete-data` 会永久删除该实例的存档、配置和其他私有文件。** |

## 帮助与补全

| 输入 | 行为 |
| --- | --- |
| `chulch help`、`chulch <命令> --help` | 查看命令列表或该命令可接受的输入；`chulch --version` 查看版本。 |
| `chulch completions <shell>` | 生成对应终端的补全注册内容。可选 `powershell`、`bash`、`zsh`、`fish`、`elvish`。 |

在 PowerShell 执行以下命令后，按 **Tab** 补全命令、选项或实例名。要在新会话中自动启用，将同一行加入 `$PROFILE`。

```powershell
chulch completions powershell | Out-String | Invoke-Expression
```

[返回快速启动](README.zh-CN.md#快速启动) · [安装与升级](install.md)
