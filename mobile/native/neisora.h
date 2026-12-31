#pragma once
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

// Only the trusted native UI may supply commands. Use UTF-8 JSON, <= 64 KiB.
typedef void (*NeisoraDispatch)(const char *json, size_t length);
// Called on the backend thread. Keep it alive until shutdown, then stop
// dispatching before returning. Send {"action":"initialize"} when ready.
typedef int32_t (*NeisoraServe)(NeisoraDispatch dispatch);
// Concurrent worker callbacks. Copy bytes before returning, marshal to the UI
// thread and never retain the pointer. Callbacks must live for the process.
typedef void (*NeisoraPublish)(const uint8_t *json, size_t length);

// Call once on a dedicated thread with the app-private files directory.
// Returns 0 on shutdown, 1 for invalid arguments, 2 on reuse, 3 on failure.
int32_t neisora_mobile_run(const uint8_t *root, size_t length,
                           NeisoraServe serve, NeisoraPublish publish);

#ifdef __cplusplus
}
#endif
