#import <Foundation/Foundation.h>
#import <dispatch/dispatch.h>

@protocol FixtureGreeting
- (void)greetingWithReply:(void (^)(NSString *))reply;
@end

int main(void) {
    @autoreleasepool {
        NSXPCConnection *connection = [[NSXPCConnection alloc]
            initWithServiceName:@"org.example.xappfixtures.nested.service"];
        connection.remoteObjectInterface = [NSXPCInterface interfaceWithProtocol:@protocol(FixtureGreeting)];
        dispatch_semaphore_t done = dispatch_semaphore_create(0);
        __block BOOL matched = NO;
        [connection resume];
        id<FixtureGreeting> service = [connection remoteObjectProxyWithErrorHandler:^(NSError *error) {
            NSLog(@"XPC failure: %@", error);
            dispatch_semaphore_signal(done);
        }];
        [service greetingWithReply:^(NSString *greeting) {
            matched = [greeting isEqualToString:@"Hello from XApp XPC"];
            dispatch_semaphore_signal(done);
        }];
        long timedOut = dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, 5 * NSEC_PER_SEC));
        [connection invalidate];
        if (timedOut == 0 && matched) {
            NSLog(@"XAPP_NESTED_OK");
            return 0;
        }
        return 1;
    }
}
