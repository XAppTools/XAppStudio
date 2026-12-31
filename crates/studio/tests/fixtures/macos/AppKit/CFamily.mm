#import <Foundation/Foundation.h>
#include <string>
#include "CFamily.h"

int fixture_objcxx_check(void) {
    @autoreleasepool {
        const int values[] = {2, 4, 6};
        const std::string label = std::string("Objective-C++: ") + std::to_string(fixture_c_sum(values, 3));
        NSString *text = [NSString stringWithUTF8String:label.c_str()];
        return [text isEqualToString:@"Objective-C++: 12"];
    }
}
