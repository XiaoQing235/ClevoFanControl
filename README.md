# ClevoFanControl

适用于蓝天（Clevo）笔记本的 Windows x64 风扇控制工具。可以同时查看 CPU 和 GPU 的温度与转速，分别编辑两条风扇曲线，并按运行中的程序和供电状态自动切换预设。

[下载发行版](https://github.com/XiaoQing235/ClevoFanControl/releases) · [快速开始](#快速开始) · [预设与自动匹配](#预设与自动匹配) · [常见问题](#常见问题) · [构建与测试](#构建与测试)

> [!WARNING]
> 首次启动默认由固件调速。**初始曲线在所有温度下均为 40% 占空比**，启用软件接管前请先按本机散热需求调整并保存两条曲线。程序无法保证兼容所有机型，也无法保证崩溃、强制结束进程或驱动挂起后能恢复固件自动控制。

## 快速开始

1. 确认已安装适配本机的官方 Control Center 或 FnKey 组件、ACPI Bridge 驱动和 Microsoft Visual C++ x64 运行库。发行包不含厂商 DLL 或驱动。
2. 从 Releases 下载 `ClevoFanControl-<版本>-x64.zip`，解压到可写目录，运行 `clevo-fan-control.exe`。发行版会请求管理员权限。
3. 保持「软件接管」关闭，先看左侧 CPU 和 GPU 的温度、转速和实际占空比。连接失败时，先按[常见问题](#常见问题)排查。
4. 点击左侧的 CPU 或 GPU，分别调整曲线，再点「保存并应用」。切换通道会保留各自的草稿和选中节点。
5. 勾选「软件接管」，观察标题栏的运行状态和下方采样历史。确认效果后，再点一次「保存并应用」以记住接管状态。

**只想监控时，保持「软件接管」关闭即可。** 若已开启强制冷却，先点「取消强制冷却」，再关闭软件接管以交还固件控制。

## 曲线与监控

### 编辑风扇曲线

横轴是温度（30–100°C），纵轴是目标占空比（0–100%）。每条曲线支持 1–16 个节点，节点温度必须严格递增。只保留一个节点时，整个温区使用该节点的目标占空比，温度升高时不会自动提高目标值。相同占空比在不同风扇上可能对应不同的 RPM。

| 操作 | 方法 |
| --- | --- |
| 新增或删除节点 | 双击曲线图空白处插入，或用「添加」「删除」按钮。选中节点后也可按 `Delete` |
| 精确调整 | 拖动节点，或在图下方输入节点编号、温度和占空比。方向键微调，按住 `Shift` 每次调整 5 个单位 |
| 调整响应方式 | 默认使用阶梯曲线。勾选「线性插值」可在相邻节点间插值，「温度滞回」减少降温时的反复切换，「平滑调速」缓和输出变化 |
| 调整图表高度 | 上下拖动「采样历史」旁的分隔条，双击恢复默认高度 |

### 读懂采样历史

左侧始终显示两路实时读数。实际占空比与目标值不同时，按「实际 → 目标」显示。右侧历史图跟随选中的通道，悬停可查看采样值，悬停在顶部三角标记上可查看控制事件。采样失败会留下断点。

三条曲线各用自己的纵轴范围，当前范围显示在图例中。比较变化时请看各自的刻度和读数。

| 指标 | 历史图范围 |
| --- | --- |
| 温度 | 无样本时为 65–80°C。有样本时，上下限各距可见极值 5–10°C |
| 转速 | 上下限各距可见极值 500–1000 RPM。停转时下限可能小于零，实际转速仍为 0 RPM |
| 实际占空比 | 固定为 0–100% |

在「设置 → 采样与冷却」中可调整历史点数和采样间隔。历史点数全局共用，默认 60 点，可设为 10–300 点。采样间隔随预设保存，默认 2000 ms，可设为 200–10000 ms。实际周期受硬件调用耗时影响。

### 强制冷却

点「强制冷却」后，程序临时以 **95% 占空比**运行，优先于普通曲线。所有通道温度都低于「设置 → 采样与冷却 → 冷却至低于」中的阈值时，程序返回原来的调速方式。默认阈值为 50°C，可随预设保存。也可以随时手动取消，强制冷却状态不会保存到下次启动。

## 预设与自动匹配

**标题栏显示正在运行的预设，「编辑预设」显示当前草稿所属的预设。** 自动匹配可能改变运行预设，但会保留正在编辑的草稿。

| 操作 | 生效方式 |
| --- | --- |
| 切换「软件接管」 | 立即作用于当前运行策略。尚未保存的曲线仍是草稿 |
| 点击「保存并应用」 | 一并保存当前曲线和设置，并请求应用所选预设。设置窗口的「返回」保留草稿 |
| 切换「编辑预设」 | 同时请求切换运行预设。有未保存的曲线修改时会提示确认，后续自动匹配仍可能切换预设 |
| 托盘 → 运行预设 | 手动固定某个预设或全局配置。已开启自动匹配时，选择托盘中的「自动匹配」可解除固定 |
| 更多 → 恢复全局 / 重新加载 | 前者使用内存中已保存的全局配置，后者从磁盘重新读取配置 |

在「管理预设」中最多可配置 32 个预设。勾选「自动匹配」后，程序按列表顺序选用第一个同时满足进程和供电条件的预设，没有匹配项时回到 `Global`。

进程规则填写文件名，支持 `*` 和 `?`。例如，想让某个游戏仅在接电时使用专用曲线，可以将进程规则填为 `game.exe`，供电条件选「插电」。只按供电状态切换时，进程规则填 `*`。把具体规则放在通配规则前面。

## 常见问题

### 连接失败或提示 DLL 版本尚未验证

程序会尝试从 FnKey 和 Control Center 目录加载 x64 `InsydeDCHU.dll`，并检查 SHA-256、导出函数和实际遥测。相同文件版本也可能对应不同的哈希。

1. 在「设置 → DLL 连接」中选择本机官方组件提供的 DLL。
2. 点击「测试连接」进行只读检查。通过后点「确定」，再点「保存并应用」。
3. 在主界面选择「更多 → 重试连接」。

### 关闭窗口后为什么仍在调速？

启用「关闭时隐藏到托盘」后，关闭窗口会让程序留在后台。要结束程序，请从托盘或「更多」菜单选择「退出」。正常退出、进入睡眠或发生采样及写入故障时，程序会尝试恢复固件自动控制。发生故障后会停止曲线写入。

「设置 → 窗口与外观」还可以配置登录时启动、启动后进入托盘、浅色或深色主题、字体和字号（8–16 pt）。登录启动使用 Windows 任务计划程序。

### 为什么实际占空比和目标值不同？

FnKey 或 Control Center 可能在启动、唤醒或切换配置时改写风扇设置。程序会在后续采样中检查并纠正输出偏差，但无法独占 EC。硬件调用和采样之间也存在时间差。

### 如何备份、升级或迁移配置？

配置保存在可执行文件所在目录。升级前请退出程序并备份下列文件，解压新版时保留它们。

| 文件 | 内容 |
| --- | --- |
| `ClevoFanControl.x64.json` | 全局设置、风扇曲线及预设。`schemaVersion` 为 1，大小上限 64 KiB，保存时原子替换 |
| `ClevoFanControl.window.json` | 主窗口位置、大小和最大化状态 |

手动修改配置后，可用「更多 → 重新加载」读取文件。未知字段、重复字段、类型错误或数值越界都会导致校验失败。

从旧版迁移时，选择「更多 → 导入旧配置」，打开 `ClevoFanControl.json`。程序也会读取同目录下的 `ClevoFanControl.presets.json`（如有）。原文件保持不变，导入内容先作为草稿，关闭接管、自启动和自动匹配，并忽略旧强冷状态。检查后点「保存并应用」。

## 兼容性与工作原理

已有实机记录覆盖双风扇占空比写入、读回和恢复自动控制，测试时 FnKey 与 Control Center 后台保持运行。第三风扇跟随 GPU 目标值的行为仅通过模拟测试验证。其他机型、固件版本和长期稳定性仍需实机验证。

<details>
<summary>查看已验证的硬件和软件版本</summary>

| 项目 | 版本 / 型号 | 说明 |
| --- | --- | --- |
| 操作系统 | Windows 11 专业工作站版，24H2，26100.7462，x64 | 本机系统查询 |
| 主板 / 机型 | Notebook `NP5x_6x_7x_SNx` | 本机 SMBIOS；未提供有效的主板修订版本 |
| BIOS | `1.07.27RTR6` | 本机 SMBIOS |
| EC | `1.07.07TR3` | 本机 EC |
| Control Center | Control Center Package / ControlCenter 3.0 Package `v6.021` | 本机安装记录 |
| FnKey / 热键与 OSD 包 | `CLEVOCO.FnhotkeysandOSD` `7.88.1.0` | 应用包与 `FnKey.exe` 文件版本一致 |
| ACPI Bridge 驱动 | `AcpiBridge.sys` `1.0.0.9` | 设备 `ACPI\CLV0001\1` |
| 实际验证的通信 DLL | FnKey 目录中的 x64 `InsydeDCHU.dll` `1.0.0.1` | 二进制由 SHA-256 白名单识别 |
| 物理风扇 | CPU / GPU 双风扇 | 第三风扇仅经过模拟测试 |

实测的 FnKey 版 `InsydeDCHU.dll` 的 SHA-256 如下。

```text
75a47020d3a9d052e94dcb4e3ad61fb69f20177dd46e20c9a20883d92b83981b
```

真实睡眠与恢复、注销关机、登录启动、Explorer 重启和跨屏 DPI 切换仍需在对应环境验证。

</details>

<details>
<summary>查看控制流程和厂商接口</summary>

FLTK 界面通过 Rust 消息通道与独立控制线程通信。控制线程负责采样、匹配预设、计算目标值、写入和读回检查。

```text
InsydeDCHU.dll → AcpiBridge.sys → ACPI DCHU._DSM → PK04 / EC.ECMD → 风扇
```

程序通过完整路径和受限的 DLL 搜索范围加载已校验的厂商库。通过 `0x0C` 和 `0x0D` 读取风扇数量、温度、实际占空比和转速计数器，按官方 FanSpeedSetting 界面的公式换算 RPM。

程序通过 `PK04(1)` 逐通道发送 EC `C1` 命令，避免使用会同时影响四个通道的 `0x68` 批量写入。归还固件控制使用 `0x69` 位掩码。程序不直接操作底层 I/O 端口，也不安装自写内核驱动。详见[硬件研究记录](CONTROL_OWNERSHIP_RESEARCH.md)。

</details>

## 构建与测试

项目使用 Rust 2024 和 FLTK。构建需要 Windows x64、rustup、MSVC C++ 工具链及 Windows SDK。工具链版本见 [rust-toolchain.toml](rust-toolchain.toml)，依赖版本见 [Cargo.lock](Cargo.lock)。首次构建需要下载依赖和 `fltk-bundled` 预编译库。

在项目根目录用 PowerShell 运行以下命令。

```powershell
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked --release --target x86_64-pc-windows-msvc
```

产物位于 `target/x86_64-pc-windows-msvc/release/clevo-fan-control.exe`。[持续集成](.github/workflows/check.yml)执行相同检查。[发布工作流](.github/workflows/release.yml)要求标签与 `Cargo.toml` 的版本一致，发布包包含程序、README、项目许可证、第三方声明和许可证目录。

### 诊断命令

自动化测试使用模拟硬件。运行以下命令前请先退出已有实例。Debug 使用 `asInvoker`，真实硬件诊断可能需要管理员终端。

| PowerShell 命令 | 行为 |
| --- | --- |
| `cargo run -- --demo` | 使用模拟数据打开界面 |
| `cargo run -- --smoke` | 模拟启动，将截图写入系统临时目录并尝试退出。既有记录中曾出现退出超时 |
| `cargo run -- --probe` | 只读访问真实硬件，输出 DLL 路径、哈希和遥测 |

> [!CAUTION]
> `cargo run -- --hardware-check` **会向真实风扇写入 40% 占空比**，等待 2 秒后读回并尝试恢复自动控制。常规测试无需运行此命令。

## 引用与感谢

感谢以下项目及其维护者。

- [Rust / Cargo](https://www.rust-lang.org/)
- [FLTK](https://www.fltk.org/) 与 [fltk-rs](https://github.com/fltk-rs/fltk-rs)
- [Serde](https://serde.rs/) 与 [serde_json](https://github.com/serde-rs/json)
- [windows-rs / windows-sys](https://github.com/microsoft/windows-rs)
- [libloading](https://github.com/nagisa/rust_libloading)
- [RustCrypto / sha2](https://github.com/RustCrypto/hashes)
- [winresource](https://github.com/BenjaminRi/winresource)

项目灵感来自 myfancontrol。原项目的参考资料和致谢如下。

1. [zuyan9 / RLECViewer](https://github.com/zuyan9/RLECViewer/tree/master)
2. [wangsihan158 / myfancontrol](https://github.com/wangsihan158/myfancontrol)
3. [xl-Synapse / MyFanControl](https://github.com/xl-Synapse/MyFanControl)
4. [百度贴吧原帖](https://tieba.baidu.com/p/5971634018)

旧版 MFC 源码及二进制保留在 `codex/backup-before-rewrite` 分支。当前版重新实现了界面、控制逻辑和硬件通信，已移除 GPU 限频功能，也不再使用或分发 `NTPortDrvSetup.exe`、`ClevoEcInfo.dll` 和 `NVGPU_DLL.dll`。

## 许可证

当前项目源码及 `assets/` 中的原创图标采用 [Apache License 2.0](LICENSE)。第三方组件沿用各自的许可证，详见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) 和 [licenses/](licenses/)。

本项目由 AI 协助开发。
