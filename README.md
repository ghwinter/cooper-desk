# CooperDesk

Windows 上的非官方 [Cooper Email](https://cooperemail.com/) 桌面客户端。用一个窗口管理多个账户下的邮箱，阅读纯文本邮件，核对地址后回复。自动化工具也可以通过本机 CLI 读取邮件，写好回复交给你在桌面审核。使用 Rust、GPUI 和 GPUI Kit 构建。项目与 Cooper Email 没有隶属关系。

## 第一次使用

打开 **cooper-desk.exe**，无需命令行。初次使用可选「离线体验」，示例邮件全部为虚构内容，不会连接邮件服务。添加真实邮箱需要 Cooper 签发的 API 密钥或访问令牌，无需提供个人邮箱密码。

| 登录来源 | 使用方法 |
| --- | --- |
| 输入密钥 | 输入或粘贴密钥，默认遮蔽。按眼睛图标切换可见性。 |
| 本地文件 | 手动选择单行 UTF-8 文本，或含 `key` 或 `api_key` 字段的 JSON。也可选择当前 Windows 用户以 DPAPI 加密、没有额外熵的单密钥 `.dpapi` 文件。单次导入文件上限为 64 KiB。 |
| Windows 凭据 | 输入凭据管理器中一条已有**通用凭据**的完整目标名称，其密码字段应是 Cooper 密钥。程序不枚举凭据。 |

1. 点击「验证并查找邮箱」。若只想连接一个邮箱，可先填写「指定邮箱」的主地址。程序通过 [Cooper 官方 API](https://cooperemail.com/docs) 验证邮箱身份。密钥需要有读取邮箱身份的权限，阅读和回复还分别需要相应的消息权限。
2. 勾选邮箱。默认选中「在此 Windows 账户中加密保存登录」。取消勾选即可只在当前会话使用。重新添加同一邮箱会更新其登录，若取消保存则会移除它原来的本机记录。
3. 点击「确认添加」，再打开收件箱或已发送。搜索只筛选当前页。正文仅显示纯文本，不打开 HTML 或下载附件。
4. 点击右上角「邮箱」切换、添加或移除邮箱。移除只影响应用自己的记录，原始文件、Windows 通用凭据和服务端邮箱保持不变。

## 回复与草稿

「回复」会显示实际回复地址，它可能与发件人不同。编辑后先预览，只有「确认发送」会提交。客户端会复核原信及发件邮箱，不执行全部回复。服务端自行配置的自动抄送和审批规则仍然有效。

手动编辑的回复只保留在当前窗口。收起草稿可以检查同一邮箱的其他邮件，完成或放弃草稿后再切换账户。提交结果不明时，先核对「已发送」。服务接受请求并不保证邮件送达。

## 让助手处理邮件

桌面程序和 `cooper-desk-cli.exe` 共用账户和加密的助手草稿。命令行可独立运行，无需截图、点击窗口或启动本地服务。先在桌面端保存登录，进入「邮箱」，点击对应行的「助手 · 关闭」选择权限并保存。临时会话不会开放给 CLI。首次使用、旧版升级以及重新添加邮箱时，权限都从关闭开始。

| 级别 | 在上一级基础上增加的能力 |
| --- | --- |
| 关闭 | CLI 不列出此邮箱，也不能操作它 |
| 只读 | 查看列表、筛选、翻页、读取纯文本 |
| 可写草稿 | 创建、查看、丢弃本机助手草稿，交由人审核发送 |
| 可标记 | 将单封收件标记为已读或未读，改变服务端记录 |
| 可发送 | 直接提交一份指定的回复草稿，无需桌面确认 |

建议先选「可写草稿」。在同一邮箱打开「助手草稿」，点击刷新，选择草稿即可核对原信、发件邮箱、实际回复地址和正文。选择「审核发送」后再次确认才会提交。丢弃也需要确认。收件箱的蓝点表示未读，刷新可以查看更新。

### 离线试用

在程序目录用 PowerShell 7 执行以下示例。每条命令都指定 `--demo`，可以在桌面「离线体验 → 助手草稿」中查看生成的示例。

```powershell
$cli = '.\cooper-desk-cli.exe'
& $cli --demo accounts
& $cli --demo list --account inb_demo --unread
& $cli --demo read --account inb_demo --message msg_demo_1
'收到，谢谢。' | & $cli --demo draft --account inb_demo --message msg_demo_1 --stdin
& $cli --demo drafts --account inb_demo
```

`--demo` 必须放在命令之前，每次调用都要指定。演示草稿独立保存，模拟标记不会改变下一次查询的结果，模拟发送不会联网。去掉该选项会访问已授权的真实邮箱。

### 接入智能体

仓库提供 [AGENTS.md](AGENTS.md) 和 [cooper-desk 技能](.agents/skills/cooper-desk/SKILL.md)。支持仓库技能的工具可在本项目使用它。也可将整个 `cooper-desk` 技能目录复制到智能体的技能目录，确保能从可信安装位置找到 CLI。技能本身不含可执行文件或登录信息。

`cooper-desk-cli.exe --help` 输出全部命令。每次调用向标准输出写一个 UTF-8 JSON 对象。检查退出码及 `ok`，再读取 `data` 或 `error.code` 和 `error.message`。协议版本为 `v: 1`，`demo` 标明是否演示。错误码 2 表示参数错误，3 表示无权访问，4 表示操作失败，5 表示提交出现问题，需要核对记录。

| 命令 | 用法 |
| --- | --- |
| `accounts` | 获取可用邮箱的 `id`、`address` 和 `access`。下方命令均须带 `--account ID` |
| `list` | 可加 `--folder inbox` 或 `--folder sent`，用 `--query TEXT` 和 `--unread` 筛选当前页。将 `next_cursor` 传给 `--cursor` 继续翻页 |
| `read` | `--message ID` 读取原文及实际回复地址，列表默认省略正文 |
| `mark` | `--message ID --state read` 或 `--state unread`，仅适用于收件 |
| `draft` | `--message ID --stdin` 从标准输入读取不超过 64 KiB 的 UTF-8 纯文本，不发送 |
| `drafts`、`show` | 列出本机助手草稿，用 `show --draft UUID` 复核正文和收件人 |
| `discard` | `--draft UUID --confirm-discard` 丢弃指定草稿 |
| `send` | `--draft UUID --confirm-to ADDRESS` 核对地址并提交原信回复。该地址必须与草稿一致，无法借此改投其他人 |

收到 `check_sent`、提交超时或没有回执时，先检查「已发送」。同一草稿一旦进入提交流程便会锁定，不能自动重试。服务端可能另有自动抄送和审批规则。详见[隐私与安全说明](SECURITY.md)。

## 开发

使用 Windows x64、稳定版 Rust MSVC 工具链、Visual Studio C++ 构建工具、Windows SDK 和 PowerShell 7.2 或更高版本。以下命令在仓库根目录执行。

```powershell
git config --local core.hooksPath .githooks
./build.ps1 -Test
```

构建脚本只生成 Release，在仓库根目录创建桌面程序和命令行程序两个入口。需要支持硬链接的文件系统。再次构建会复用已有依赖及源码增量缓存，调试信息和 PDB 已关闭。依赖齐全时可加 `-Offline`。若只想使用 Cargo，可执行 `cargo build --release --locked`，程序在 Cargo 的输出目录中。

`-Test` 运行离线测试。若有 Windows 桌面会话，可另加 `-WindowTest`。它在隐藏的原生窗口中使用合成账户检查登录页面、邮箱切换、助手授权界面、草稿审核与隔离，无需真实登录。

默认在构建结束后检查 Release 目录的逻辑大小。超过 2560 MiB 时保留程序，清理可再生的 Release 缓存。用 `-MaxCacheMiB` 调整，设为 0 时下次需要冷编译。此预算不限制编译时峰值或全局 Cargo 缓存。

提交前运行 `./scripts/check-public.ps1`，检查完整暂存区。请同时阅读[隐私与安全说明](SECURITY.md)。

## 许可证

[MIT](LICENSE)
