# src/
> L2 | 父级: ../CLAUDE.md
> local.15 身份专用版：不编译或启动 B 浏览器，不提供浏览器 IPC、指纹迁移或提示；旧 browser.enabled 在打开库时关闭，旧资料仅保留兼容，不参与身份事务。UI 测试使用 runner 系统 Chrome。
清理在本机执行；网络页只提供固定资源入口，SSH 由应用外 Skill 执行。生产命令提供身份压缩暂存、空身份切换、恢复、独立确认的直接删除及当前默认 Claude 文件残留维护。用户选择保留或随身份暂存，文件残留另经扫描和选择清理，系统设置独立。
identities/ - SQLite 身份目录与脱敏摘要、用户保留策略、原地加密备份、加密压缩暂存、空身份切换、恢复与选择性直接删除；见其 CLAUDE.md。
cleaner_identity.rs: macOS 固定 Cache.noindex 缓存别名兼容（保留链接、拒绝其他重定向）； 根目录 .claude.json.backup[.*] 的恢复许可独立于当前磁盘发现；Windows 普通叶节点大小写兼容（父路径仍严格匹配）、身份目标/保留策略与窄 JSON 操作、真实 Claude 进程结果和瞬态锁分类；锁仅从快照/旧归档恢复中排除，不借结束进程或备份自动删除文件；非空同名目录仍作为用户数据，复用完整快照和所有权边界，不扫描源码，共享代理遵循个人设置保留选择。
updater_tests.rs: 官方更新器本机 HTTP 公开向量验证篡改与版本冒用；发布显式传入实际清单/归档，下载核验而不安装。
main.rs: 官方更新/重启/原生文件选择插件与 Tauri 生命周期、双语托盘和文件残留扫描/选择清理、身份/密码迁移一次性文件票据/CLI/浏览器/固定网络入口命令注册；启动时带起 CCBaga-B，退出删除 start.url；发布缺少 custom-protocol 时编译失败，防止安装包依赖开发服务；Windows 正式宿主使用 GUI 子系统，CI 仅记录固定启动阶段定位实际运行阻塞，不记录参数或用户资料。
ui_language.rs: 受 zh/en 白名单限制的界面偏好，原子持久化后发布内存状态；保存后刷新托盘菜单，独立于电脑与浏览器语言。
tray_windows.rs: 按系统菜单字体的 DrawText 绘制宽度补齐 Windows 额度标签/进度条/百分比列，整段右对齐时保持列位置；处理 Unicode 字形回退和像素舍入，不修改 macOS 排版。
tray.rs: 托盘菜单（身份快捷项/打开/退出）；前端经 tray_identities_set 推送仅含 id/名称/是否当前的列表（过滤非法 id、截断名称、最多 32 项）；点身份只显示窗口并发 tray-switch 事件，由窗口内行内确认取得结束进程授权，原生层不直接切换。
windows_paths.rs: 仅认可当前 LOCALAPPDATA 下固定 Claude 包 LocalCache 到磁盘根 WpSystem/当前 SID/同包/LocalCache 的映射；父级和目标不得再含链接，实际身份源仍核验本人所有权；按真实卷编号选择快速归档。
windows.rs: Win32 剪贴板、TokenUser/TokenOwner 文件检查、绝对长路径、真实 UI 语言/区域/时区和本机代理；不以额外管理员组扩大信任，不将新偏好冒充当前显示语言；拒绝凭据管理器自动读取和 SSH 操作。
windows_tests.rs: 隔离文件所有者、长路径/命名空间及代理/语言格式回归；CI 专用时区写入后还原，不操作本机真实身份。
windows_timezones.rs: CLDR 48 固定全量 Windows/IANA 映射与目录别名，无运行时下载或猜测；原始许可证作为 Windows 资源交付。
windows_browser_arguments.rs: Windows 8.1+ NtQueryInformationProcess 经仅查询句柄读取浏览器完整 argv，校验本地 UNICODE_STRING 缓冲范围/长度/对齐并拒绝非法 UTF16/NUL，避免沙箱 VM_READ 需求；未知不冒充空参数，测试只读本测试进程。
windows_process.rs: Win32 当前用户 Toolhelp/MSIX Claude 与独立 Native Host 精确识别（官方 Native Host 根目录解析 junction，覆盖商店资料迁到其他磁盘后返回的 WpSystem 实际路径）、创建时间与句柄终止；浏览器独立扫描本人固定引擎，以唯一绝对资料参数和目录 volume/fileIndex 核验，支持 verbatim/8.3 别名，读取未知阻止修改、仅持原句柄确认退出才忽略竞态；正常 WM_CLOSE 只发给已证明目标。浏览器仅查询句柄读取完整 argv，CLI PEB 的 VM_READ 路径保留；原始 argv 不序列化，CLI 超时继续 Job Object 限树；Windows CI 复核时区写入并还原。
system.rs: macOS 地区参数在修改时区前只读预检，读回按系统规范别名核验；电脑环境查询、独立修改命令与目录限定的地区时区/语言/区域应用；后台执行原生操作，错误后重新读取系统状态。
native.rs: 剪贴板、辅助功能设置、进程编号与凭据解锁桥；旧扫描只读凭据属性，已移除旧批量单项凭据删除包装；身份快照/恢复仅原生可用，默认服务正文不送 UI。
cleaner.rs: 共享精确进程停止、文件扫描/快照保护/只读进程状态与独立残留扫描计划；Windows 外置 AppData 只允许同一目标白名单且复核规范路径/用户所有权；原生 CLI 识别当前用户官方 versions 下的精确数字版本程序；结束全部已识别的 Claude 进程时逐轮核验与收敛；CLI/身份/残留修改共用事务锁，各调用独立进度通道。
claude_cli.rs: Windows 子进程移除继承 PSModulePath 以重建 5.1 模块路径，并仅检查命令环境而不启动真实 CLI；原生重装失败回滚/阻断恢复回归；优先最后的固定恢复结论，测试脚本替身不成为生产环境入口。内嵌脚本的只读状态与 CLI 程序卸载/重装，登录终端加载 nvm 环境，固定动作与原生互斥锁限制修改；真实阶段沿用进度通道，超时结束本次子进程组或 Job Object；Windows 完成时先回收本次子进程树再读取完整协议，成功要求完整回报；临时目录测试清空继承环境并在 zsh 启动后固定样本 PATH，验证版本、卸载、资产保留和失败不报成功，不能探测或卸载真实安装。
cleaner_folder.rs: 用户所选目录内的 Claude 白名单发现；不跟随链接、不扫描目录外、不处理项目权限或凭据。
progress.rs: 有序脱敏阶段事件、有界内存记录及可选 JSONL 文件日志；身份操作记录时间、操作编号、阶段、移动路径/元数据/系统错误及回滚结果，失败与完成阶段同步落盘，不读文件正文或命令行。
cleaner_transaction.rs: 文件残留和隔离历史样本共用删除/窄 JSON 改写引擎；全体快照预检后逐项复核进程，失败停止并报告部分完成，拒绝钥匙串操作。
cleaner_residue.rs: 手动默认 Claude 文件残留扫描与按 ID 选择清理及逐目标真实进度，独立一次性计划，执行前阻断身份恢复/运行进程；五个固定锁只接受普通文件/空目录，非空或未知路径仅警告保留、不生成删除快照；动态报告/缓存名称匹配明确边界，排除同前缀其他应用；不停止进程、不访问钥匙串、不处理 Shell/共享代理、个人偏好/窗口状态、Skills/插件、保险库或浏览器资料，Code 文件凭据仅移除登录键。
cleaner_residue_tests.rs: macOS/Windows Desktop 资产保留与 Linux 排除 macOS 路径；临时根/虚构账号/隔离 SQLite/注入进程状态验证路径范围、五锁非空目录无快照且旧身份白名单保留、空目录扫描后新增内容被既有指纹拒绝、无凭据输出、MCP/插件秘密保留、过期/不完整/伪造快照拒绝、身份恢复阻断与部分失败；不修改 HOME 或真实 Claude。
cleaner_targets.rs: 官方已确认的会话计划/附件/环境/任务/终端快照/反馈和 Claude 白名单、五个固定锁的共用瞬态判定与明确保留警告、桌面登录存储子目录（不删整个应用资料目录）、无条目截断的动态目标发现与读取警告、完整目录规模和元数据指纹（读取失败不生成可删除快照）、按 Windows 实际 AppData 的旧组织会话检索；不进入链接目标或项目源码。
cleaner_config.rs: 账号缓存和代理认证配置的窄范围变换；Code 文件登录键独立白名单复用于身份和残留，保留共享 MCP/插件秘密和其他配置，仅返回键名。
cleaner_io.rs: 清理后配置原子写入；Windows 写入前保留原所有者/DACL，临时文件仅保存新内容，失败移除，不保留原配置。
cleaner_tests.rs: 临时白名单/快照/日志验证，覆盖超过 30,000 文件的完整清理与权限失败保护；官方原生版本路径、自编译并经启动握手的可丢弃进程与 Node 样本验证身份、终止与其他 Node 保留；Windows 子进程隔离的外置 AppData 验证白名单和身份目标，不复制系统平台二进制，不修改用户数据。
regions.rs: 地区编号到语言、区域格式和代表时区的唯一白名单、ICU/BCP 47 有效区域解析与独立国家/时区匹配；供前端选择与系统/浏览器快捷操作共用，包含目录与本机时区验证。
linux.rs: 浏览器独立扫描与目录 inode/启动时间复核，候选读取失败阻断，Claude 枚举保持原规则；浏览器快照保留原始 LC_TIME（含代码集后 @rg），系统预检仅去代码集并保留 modifier，防有效地区误报，无效覆盖不回退基础国家；Linux procfs 当前用户进程、zoneinfo/timedatectl、GNOME 定位偏好、GNOME/KDE 设置入口与 Wayland/X11 剪贴板；LC_MESSAGES/LC_TIME 分别读取会话语言/区域格式，不匹配时先报手动操作再改时区；未知定位为 null，Linux 钥匙串明确不可用；不将系统代理凭据序列化给 WebView。
network_links.rs: 固定四域名并发只读 HTTP 探针；下载元数据仅接受 HTTP200、流式最多64字节的三段数字版本，空/畸形/超限/截断均失败且正文不进UI；其他域名维持连通性/浏览器质询语义；重定向只认可无认证的官方HTTPS:443目标，始终不跟随。默认不继承代理认证、不跟随重定向、八秒超时；固定供应商与 Skill 导航白名单，编译消费 providers.json 组装原始 URL，WebView 不能指定 URL；无密钥访问或 SSH 执行。
[PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md

本地维护：v0.2.50基线，根目录备份许可用上游实现，本地保留Desktop未知邮箱提示与带入未归档会话/快速切换（挪动缓存与会话）开关；详情见本地维护文档。

本地身份专用版撤销系统设置、网络诊断与浏览器环境设置命令注册；保留身份关联兼容接口及数据结构，不启动macOS浏览器伴随注册。cleaner_identity.rs新增macOS Desktop身份配置字段。

Windows local.8：desktop_roots 纳入 Claude-Data/claude_pzs8sxrjxfjjc，内置 CLI 无包身份时按精确版本/构建目录识别；保留原 SID/句柄保护。生产不注册 updater，local_release_open 仅打开 heybody/CCBaga 的固定发布页。

local_update.rs: 固定 heybody/CCBaga Release 列表，比较 local 构建数字，忽略缺少 Windows 安装器/校验文件的发布；限域 HTTPS 下载、私有原生路径与两次 SHA-256 核验、事务锁和显式确认安装，不接收 URL/文件路径，不结束 Claude。

local.13：local_update.rs 以下载流实际字节数/Content-Length 发送 Channel 进度，分检查/下载/校验；复核包后以 NSIS /P /R /UPDATE 自动安装及重开本程序，不结束 Claude。原生测试用回环合成 HTTP 验证真实进度、有/无长度与超限拒绝。

local.16：ClaudeProcess.helper 区分主进程与后台项（Desktop `--type=` 子进程、Claude-Data 内置 CLI、Native Host、cowork-svc、SSH 辅助程序），只带固定显示名，路径仍不送 UI；用户自装 CLI 与读不到参数的 Claude.exe 按主进程算。windows_process.rs 经服务管理器读取并停止 LocalSystem 的 CoworkVMService（进程枚举的 SID 过滤看不到它；服务 DACL 允许已登录用户启停，不提权）。tray.rs 菜单顺序改为打开、身份（带本地 5h/7d）、退出。

local.17：tray.rs 的 usage_bar 把额度画成 5 格文字进度条，向上取整。

local.19：托盘每个身份共两行，名称与 5h 同行，7d 为下一行不可点项；menu_lines 用制表符让额度同列对齐。

local.20：托盘打开项只写“打开/Open”，避免长名称撑宽左列；窗口标题仍是 Claude Code Desktop Switch。

local.21：tray.rs 的 menu_rows 只给出行首与额度，layout 分平台排版：Windows 仍用一个制表符（菜单右侧快捷键列天然对齐）；macOS NSMenu 把制表符当默认 28pt 制表位，经 native/Tray.m 按菜单字体量出行首宽度，align_tabs 补足制表符让所有额度落在同一格。

local.26：Windows 额度不再假定快捷键列内部天然等宽；tray_windows.rs 按实际整段绘制宽度补齐空白，覆盖 0/9/10/20/99/100% 与 5h/7d 的原生字体回归。Native Host 使用官方逻辑根和其 canonical 实际根校验路径，保持用户 SID、精确版本/文件名、创建时间及原句柄核验；仅当前用户的官方连接器可被结束。

local.28：main.rs 注册 identities_open_claude，固定目标启动 Claude Desktop，不执行身份切换。

local.31：跨盘 Native Host 测试创建并规范化模拟映像文件，以实际路径比对 junction 目标，兼容临时目录短名；生产识别规则不变。
