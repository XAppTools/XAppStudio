#import <Foundation/Foundation.h>

@protocol FixtureGreeting
- (void)greetingWithReply:(void (^)(NSString *))reply;
@end

@interface GreetingService : NSObject <NSXPCListenerDelegate, FixtureGreeting>
@end

@implementation GreetingService
- (BOOL)listener:(NSXPCListener *)listener shouldAcceptNewConnection:(NSXPCConnection *)connection {
    connection.exportedInterface = [NSXPCInterface interfaceWithProtocol:@protocol(FixtureGreeting)];
    connection.exportedObject = self;
    [connection resume];
    return YES;
}
- (void)greetingWithReply:(void (^)(NSString *))reply {
    reply(@"Hello from XApp XPC");
}
@end

int main(void) {
    @autoreleasepool {
        GreetingService *service = [[GreetingService alloc] init];
        NSXPCListener *listener = [NSXPCListener serviceListener];
        listener.delegate = service;
        [listener resume];
    }
    return 0;
}
