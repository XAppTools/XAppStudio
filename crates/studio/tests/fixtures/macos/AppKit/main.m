#import <AppKit/AppKit.h>
#include <stdio.h>
#include <stdlib.h>
#include "CFamily.h"

@interface FixtureDelegate : NSObject <NSApplicationDelegate>
@property(nonatomic, strong) NSWindow *window;
@end

@implementation FixtureDelegate
- (void)applicationDidFinishLaunching:(NSNotification *)notification {
    self.window = [[NSWindow alloc]
        initWithContentRect:NSMakeRect(0, 0, 320, 180)
        styleMask:(NSWindowStyleMaskTitled | NSWindowStyleMaskClosable)
        backing:NSBackingStoreBuffered
        defer:NO];
    self.window.title = @"Programmatic AppKit fixture";
    [self.window center];
    [self.window makeKeyAndOrderFront:nil];
    if (getenv("XAPP_FIXTURE_PROBE")) {
        if (!self.window.visible || !fixture_cpp_check() || !fixture_objcxx_check()) exit(1);
        puts("XAPP_FIXTURE AppKit OK");
        dispatch_async(dispatch_get_main_queue(), ^{ [NSApp terminate:nil]; });
    }
}
- (BOOL)applicationShouldTerminateAfterLastWindowClosed:(NSApplication *)application {
    return YES;
}
@end

int main(void) {
    @autoreleasepool {
        NSApplication *app = [NSApplication sharedApplication];
        [app setActivationPolicy:NSApplicationActivationPolicyRegular];
        FixtureDelegate *delegate = [FixtureDelegate new];
        app.delegate = delegate;
        [app run];
    }
    return 0;
}
