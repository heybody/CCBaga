# CCD 身份静态库

macOS arm64 的 MBP Agent 通过 C ABI 调用此库。独立版继续从 `src-tauri` 构建，Windows 不需要 Agent。两种构建共用 `src-tauri/src/identities`、进程识别、白名单与原生桥。静态库的编译入口为 `embedded.rs`，通过 `ccd_embedded` 排除 Tauri 命令、导入导出和窗口事件。该目录依赖同一提交的共享源码，不能单独复制后编译。

## 构建与验证

优先取 cares-build 的 `ccd-core-macos-arm64` 附件，在解压目录执行 `shasum -a 256 -c checksums.txt`。交付时保留 MIT 许可。源码构建需要 macOS SDK，在仓库根执行：

```sh
MACOSX_DEPLOYMENT_TARGET=12.0 cargo build --locked --release --manifest-path ccd-core/Cargo.toml --target aarch64-apple-darwin
cargo test --locked --manifest-path src-tauri/Cargo.toml --features custom-protocol identities::bridge
```

独立版测试沿用 cares-build 的前端资源和 TAURI_CONFIG 设置。升级归档或数据库依赖时同步检查两份 Cargo.lock。混合版本需保持数据库、归档向后兼容，旧版无锁客户端退出后才能使用集成版。

## ABI v1

`ccd_call_v1(const char *)` 接收 UTF-8 JSON 字符串数组，返回以零结尾的 UTF-8 JSON 对象。调用方须将结果交给 `ccd_free_v1(char *)` 释放一次。失败包含 error，成功写入返回 ok。version 仅查询 ABI。list 读取界面摘要与 revision，首次使用会按独立版规则初始化目录和 SQLite。当前账号和备份记录的可选 account_key 为完整邮箱去除首尾空白、转小写后的 SHA-256 小写十六进制摘要，只用于本地额度匹配。界面不接收归档路径、密钥或凭据。

写命令依次传入 --confirm、列表 revision、动作和参数。动作包括 save 名称、switch 目标编号或 empty 及当前名称、rename 编号及名称、delete 非当前备份编号、option 开关名及布尔字符串、recover、open、quit-desktop PID、stop。open 可以在 Claude Code 单独运行时打开桌面应用。静态库的 quit-desktop 只请求指定 PID 的 Claude Desktop 正常退出，stop 则结束所有识别到的 Claude 进程。调用方须确认操作范围，切换时可在同一张确认卡明确告知结束进程和切换两个步骤。禁止用固定超时杀掉写入进程。

macOS 两端用保险库目录句柄互斥，独立版 Info.plist 的 CCDSharedVaultLock 标记表明采用此协议。发现旧版正在运行时静态库拒绝访问。旧程序自身不会检查锁，事务期间不要启动旧版。跨进程锁、互换备份、旧确认拒绝和恢复由 bridge 测试覆盖。
