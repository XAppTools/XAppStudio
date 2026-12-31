#ifndef FIXTURE_C_FAMILY_H
#define FIXTURE_C_FAMILY_H

#include <stddef.h>

#ifdef __cplusplus
extern "C" {
#endif

int fixture_c_sum(const int *values, size_t count);
int fixture_cpp_check(void);
int fixture_objcxx_check(void);

#ifdef __cplusplus
}
#endif

#endif
