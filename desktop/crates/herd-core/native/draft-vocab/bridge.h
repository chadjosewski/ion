#pragma once
#include <stdint.h>
// Windows x64 MSVC diagnostic-child only. UTF16 arguments are NUL-terminated.
// Caller establishes resource containment before entering and retains output.
// 0 compatible, 1 incompatible, 2 server/library identity unavailable,
// 3 model identity/load unavailable, 4 runtime unavailable.
extern "C" uint32_t herd_draft_vocab_check(const uint16_t *server, const uint16_t *target,
                                           const uint16_t *draft) noexcept;
