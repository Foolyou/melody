#include <stdint.h>
#include <stdbool.h>
#include <stddef.h>

_Noreturn void melody_start(const char *path);
void melody_resume(uint64_t ticket, bool expired);
void melody_protected_data(bool available);
void melody_network(bool available);
void melody_scanned(uint64_t ticket, const uint8_t *bytes, size_t count);
