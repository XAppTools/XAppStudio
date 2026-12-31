#include "PlatformCheck.h"
#include <TargetConditionals.h>
#include <sys/utsname.h>
#include <string.h>

#if !TARGET_OS_OSX
#error The target C library requires macOS SDK headers
#endif

int fixture_platform_is_macos(void) {
    struct utsname system;
    return uname(&system) == 0 && strcmp(system.sysname, "Darwin") == 0;
}
