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
