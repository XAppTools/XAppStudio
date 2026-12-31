#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#include <stdio.h>

int main(void) {
    @autoreleasepool {
        id<MTLDevice> device = MTLCreateSystemDefaultDevice();
        if (!device) return 1;
        NSError *error = nil;
        id<MTLLibrary> library = [device newDefaultLibraryWithBundle:NSBundle.mainBundle error:&error];
        if (!library) { NSLog(@"%@", error); return 2; }
        id<MTLFunction> function = [library newFunctionWithName:@"increment"];
        if (!function) return 3;
        id<MTLComputePipelineState> pipeline = [device newComputePipelineStateWithFunction:function error:&error];
        if (!pipeline) { NSLog(@"%@", error); return 4; }
        id<MTLBuffer> buffer = [device newBufferWithLength:sizeof(uint32_t) options:MTLResourceStorageModeShared];
        id<MTLCommandQueue> queue = [device newCommandQueue];
        if (!buffer || !queue) return 5;
        *(uint32_t *)buffer.contents = 41;
        id<MTLCommandBuffer> command = [queue commandBuffer];
        id<MTLComputeCommandEncoder> encoder = [command computeCommandEncoder];
        [encoder setComputePipelineState:pipeline];
        [encoder setBuffer:buffer offset:0 atIndex:0];
        [encoder dispatchThreads:MTLSizeMake(1,1,1) threadsPerThreadgroup:MTLSizeMake(1,1,1)];
        [encoder endEncoding];
        [command commit];
        [command waitUntilCompleted];
        if (command.status != MTLCommandBufferStatusCompleted || *(uint32_t *)buffer.contents != 42) return 6;
        puts("XAPP_FIXTURE MetalResourceApp OK");
    }
    return 0;
}
