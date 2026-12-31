#import <AppKit/AppKit.h>
#include <stdio.h>
#include <stdlib.h>

@interface DemoDelegate : NSObject <NSApplicationDelegate>
@property(nonatomic, strong) NSWindow *window;
@end

@implementation DemoDelegate
- (void)applicationDidFinishLaunching:(NSNotification *)notification {
    self.window = [[NSWindow alloc]
        initWithContentRect:NSMakeRect(0, 0, 320, 180)
        styleMask:(NSWindowStyleMaskTitled | NSWindowStyleMaskClosable)
        backing:NSBackingStoreBuffered
        defer:NO];
    self.window.title = @"MainMenu XIB fixture";
    [self.window center];
    [self.window makeKeyAndOrderFront:nil];
    if (getenv("XAPP_FIXTURE_PROBE")) {
        NSMenu *menu = NSApp.mainMenu;
        NSMenu *submenu = menu.numberOfItems > 0 ? [menu itemAtIndex:0].submenu : nil;
        BOOL quitConnected = NO;
        for (NSMenuItem *item in submenu.itemArray) {
            if (item.action == @selector(terminate:) && item.target == NSApp &&
                [item.keyEquivalent isEqualToString:@"q"]) {
                quitConnected = YES;
            }
        }
        if (!quitConnected) exit(1);
        puts("XAPP_FIXTURE MainMenu OK");
        dispatch_async(dispatch_get_main_queue(), ^{ [NSApp terminate:nil]; });
    }
}
- (BOOL)applicationShouldTerminateAfterLastWindowClosed:(NSApplication *)application {
    return YES;
}
@end

int main(int argc, const char *argv[]) {
    return NSApplicationMain(argc, argv);
}
