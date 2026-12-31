#import <AppKit/AppKit.h>
#include <stdio.h>
#include <stdlib.h>

@interface StoryboardDelegate : NSObject <NSApplicationDelegate>
@end

@implementation StoryboardDelegate
- (BOOL)applicationShouldTerminateAfterLastWindowClosed:(NSApplication *)application {
    return YES;
}
@end

@interface StoryboardViewController : NSViewController
@end

@implementation StoryboardViewController
- (void)viewDidAppear {
    [super viewDidAppear];
    if (getenv("XAPP_FIXTURE_PROBE")) {
        if (![NSApp.delegate isKindOfClass:StoryboardDelegate.class] ||
            ![self.view.window.windowController isKindOfClass:NSWindowController.class] ||
            ![self.view.window.title isEqualToString:@"Storyboard fixture"]) {
            exit(1);
        }
        puts("XAPP_FIXTURE StoryboardApp OK");
        dispatch_async(dispatch_get_main_queue(), ^{ [NSApp terminate:nil]; });
    }
}
@end

int main(int argc, const char *argv[]) {
    return NSApplicationMain(argc, argv);
}
