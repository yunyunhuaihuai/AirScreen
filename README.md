# AirScreen

把平板当作 Windows 11 的无线第二块屏幕。在平板上用 Moonlight 连接电脑，在电脑上拖动屏幕、调整缩放，或在扩展和复制之间切换。

**AirScreen 0.2.0 的串流服务由 [Apollo](https://github.com/ClassicOldSong/Apollo) 提供。** AirScreen 将 Apollo 和 Windows 显示设置整合到一个桌面窗口里。打包版已包含 Apollo，无需另装服务端或打开浏览器配对。AirScreen 是独立维护的第三方项目。

![AirScreen 多屏布局界面，使用模拟设备演示](docs/images/desktop.png)

## 第一次连接

主机需要 Windows 11 x64 和 Microsoft Edge WebView2 运行时。若仓库尚未提供安装包，可按下方的[构建说明](#从源码构建)生成。

1. 让电脑和平板连接到同一个可信局域网。平板安装 [Moonlight](https://moonlight-stream.org/)。如果电脑已经运行 Apollo 或 Sunshine，先停止原服务，避免端口冲突。
2. 运行 `AirScreen-Setup.exe`，或完整解压 `AirScreen-Portable.zip` 后启动 `AirScreen.exe`。便携版需保留同目录的 `core` 文件夹。
3. 在「设置 → 串流核心」检查 SudoVDA 虚拟显示驱动。若未安装，点击「安装驱动」。如果 Moonlight 找不到电脑，可在同一页面放行防火墙。
4. 在 Moonlight 中选择电脑，将显示的四位 PIN 填入 AirScreen 的「配对设备」。配对后设备可以启动串流并发送触控、键鼠等输入，请只配对信任的设备。
5. 在 Moonlight 中启动 **Virtual Display**。回到 AirScreen，选择「扩展」，把副屏拖到与平板实际摆放位置相符的一侧。现在可以把窗口拖到平板上了。

想让两块屏幕显示相同内容，切换到「复制」即可。平板上文字太小，可以单独调高副屏的 Windows 缩放比例。

## 日常使用

| 快捷键 | 功能 |
| --- | --- |
| `Ctrl + Alt + F9` | 显示或隐藏控制窗口 |
| `Ctrl + Alt + F10` | 切换复制与扩展 |
| `Ctrl + Alt + Shift + F11` | 恢复扩展，让副屏与主屏相邻 |

- **声音**　只想在电脑上播放时，在「设置 → 串流核心」关闭「将声音传到平板」，保存并重新连接。
- **暂停释放**　平板断连或暂停串流后，默认等待 10 秒自动结束虚拟屏会话，让窗口与鼠标回到主屏；可在「设置 → 串流核心」调整延迟或关闭。
- **退出**　默认关闭窗口后仍会继续串流。要停止后台核心，请在托盘菜单选择「彻底退出 AirScreen」。
- **迁移**　检测到旧版 Apollo 配置时，可在「设置 → 串流核心」导入证书、配对记录和显卡设置。自定义安装可在启动 AirScreen 前将环境变量 `APOLLO_DIR` 指向包含 `config` 的 Apollo 根目录。请先验证新连接，再清理旧配置。
- **备份**　便携版的偏好与配对记录位于 `data\` 和 `core\config\`。请勿分享已运行过的便携目录，其中可能包含私钥和设备信息。

## 谁实现了什么

| 组件 | 职责 |
| --- | --- |
| [AirScreen 界面](src/) · React / TypeScript | 屏幕布局画布、配对窗口、设备列表和设置 |
| [AirScreen 后端](src-tauri/src/) · Tauri / Rust | 启停 Apollo，通过本机 HTTPS 接口提交 PIN、管理设备与会话，处理托盘和快捷键 |
| [显示拓扑](src-tauri/src/topology.rs)与[缩放控制](src-tauri/src/dpi.rs) | 调用 Windows 显示配置接口，调整屏幕位置、方向、显示模式与缩放 |
| [Apollo](https://github.com/ClassicOldSong/Apollo) | 管理串流会话、采集画面、编码、传输音视频并处理远端输入 |
| [SudoVDA](https://github.com/SudoMaker/SudoVDA) | 为 Windows 提供虚拟显示器 |
| [Moonlight](https://moonlight-stream.org/) | 在接收设备上显示串流画面并回传输入，需另行安装 |

### Apollo 的使用与署名

感谢 ClassicOldSong 和 Apollo 的贡献者，也感谢 Apollo 的上游项目 [Sunshine](https://github.com/LizardByte/Sunshine) 及其贡献者。

AirScreen 0.2.0 **直接打包 Apollo 的预编译程序**。[打包脚本](scripts/stage-core.ps1) 将 Apollo 的 `sunshine.exe` 复制并重命名为 `core/airscreen-core.exe`，不修改该文件的内容。脚本还复制 `zlib1.dll`、`dxgi-info.exe`、应用定义、着色器、图标和 SudoVDA 驱动包，跳过 Apollo 的 `assets/web` 目录。

AirScreen 通过[独立子进程](src-tauri/src/core_engine.rs)运行 Apollo，由[本地 API 客户端](src-tauri/src/core_api.rs)调用其管理接口。当前构建流程不编译 Apollo 的 C++ 源码。

- 上游版本为 [Apollo v0.4.7-alpha.1](https://github.com/ClassicOldSong/Apollo/releases/tag/v0.4.7-alpha.1)，属于预发布版本。[查看该标签的源码](https://github.com/ClassicOldSong/Apollo/tree/v0.4.7-alpha.1)。
- Apollo 采用 [GNU GPL v3](licenses/Apollo-GPL-3.0.txt)。随包组件见[第三方声明](THIRD_PARTY_NOTICES.md)。此处的许可说明针对 Apollo。

## 已知限制

- 检测到多块 SudoVDA 虚拟屏时，AirScreen 会暂停控制，以免调整错误的屏幕。
- 从复制切回扩展后，若平板仍显示主屏，可结束当前会话并重新连接。
- 以普通用户运行时，远端输入无法操作 Windows 提权提示或部分管理员窗口。

## 从源码构建

在 Windows 上准备 Node.js 24、npm、Rust、Tauri 2 所需的 Windows 构建工具及 WebView2。界面测试使用 Microsoft Edge。

Git 仓库不包含 Apollo 二进制文件。先准备上面指定版本的 Apollo，将示例路径替换为包含 `sunshine.exe`、`assets`、`tools` 和 `drivers` 的目录。在仓库根目录运行以下命令。

```powershell
.\scripts\stage-core.ps1 -ApolloDir 'C:\Tools\Apollo'
.\scripts\build.ps1
```

只运行测试和前端构建时，第二条命令改为 `.\scripts\build.ps1 -TestOnly`。界面回放使用模拟数据，不验证真实设备串流。

完整构建会重新创建 `release\AirScreen\`，并在 `release\` 下生成便携包、NSIS 安装程序和 SHA-256 校验文件。请勿把构建输出目录当作日常使用目录，以免覆盖个人设置。

## 许可证

AirScreen 自有代码按 [GNU GPL 第 3 版](LICENSE)（`GPL-3.0-only`）发布。第三方组件保留各自的许可条件，详见[第三方声明](THIRD_PARTY_NOTICES.md)。
