// local.33 及更早的独立版没有跨进程锁。
#import <AppKit/AppKit.h>
int ccd_legacy_running(void) {
    @autoreleasepool {
        for (NSRunningApplication *app in [NSRunningApplication runningApplicationsWithBundleIdentifier:@"ai.local.requirement-french"]) {
            NSBundle *bundle = app.bundleURL ? [NSBundle bundleWithURL:app.bundleURL] : nil;
            if (![[bundle objectForInfoDictionaryKey:@"CCDSharedVaultLock"] boolValue]) return 1;
        }
        return 0;
    }
}

// 仅向用户确认时的桌面应用发送正常退出请求，保留独立的 Claude Code 会话。
int ccd_quit_desktop(int pid) {
    @autoreleasepool {
        NSRunningApplication *app = [NSRunningApplication runningApplicationWithProcessIdentifier:pid];
        if (![app.bundleIdentifier isEqualToString:@"com.anthropic.claudefordesktop"]) return 0;
        return [app terminate] ? 1 : 0;
    }
}
