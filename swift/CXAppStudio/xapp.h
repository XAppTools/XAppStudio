#pragma once
#include <stdint.h>
#include <stddef.h>
#include <stdbool.h>

// Input and context live through the call. Copy the borrowed response inside
// the callback. Success returns JSON and failure returns a UTF-8 diagnostic.
typedef void (*XAppReply)(void *, bool, const uint8_t *, size_t);
void xapp_call_v1(const uint8_t *, size_t, void *, XAppReply);
