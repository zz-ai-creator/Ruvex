#ifndef RUVEX_H
#define RUVEX_H
#include <stdint.h>
#include <stddef.h>

#ifdef __cplusplus
extern "C" {
#endif

enum { RUVEX_SCRIPT = 0, RUVEX_RVBC = 1 };
enum { RUVEX_OK, RUVEX_INVALID, RUVEX_COMPILE, RUVEX_IMAGE,
       RUVEX_EXHAUSTED, RUVEX_CANCELLED, RUVEX_EXCEPTION,
       RUVEX_UNSUPPORTED, RUVEX_STORAGE, RUVEX_PANIC, RUVEX_TOO_LARGE,
       RUVEX_BUSY, RUVEX_FINISHED, RUVEX_MISSING, RUVEX_WAITING };
enum { RUVEX_UNDEFINED, RUVEX_NULL, RUVEX_BOOLEAN, RUVEX_NUMBER,
       RUVEX_STRING, RUVEX_BIGINT, RUVEX_OBJECT, RUVEX_OPAQUE, RUVEX_ARGUMENT };

typedef struct {
    uint32_t kind, negative;
    double number;
    const void *data;
    size_t length;
} ruvex_output;

/* Nonzero cancels execution. Neither callback may throw or longjmp.
   Output and data are read-only and valid only during the receive call.
   Booleans use number (0 or 1). Strings are UTF-16 code units, BigInts
   are unsigned uint32_t limbs, least significant first, with a separate
   negative flag. Length counts elements, not bytes. Do not dereference
   data at zero length. */
typedef int32_t (*ruvex_poll)(void *);
typedef void (*ruvex_receive)(void *, const ruvex_output *);

/* Inputs are UTF-8 bytes or a complete RVBC file. Keep the input readable
   and unchanged until return. Only zero length permits a null input.
   Both callbacks are optional. No VM state survives this call. */
int32_t ruvex_eval(uint32_t format, const uint8_t *input, size_t length,
                   uint64_t fuel, void *context, ruvex_poll poll, ruvex_receive receive);

/* Task handles are local to the creating thread. Creation borrows the
   input only during this call. Supply a writable, non-overlapping out slot.
   Resume with fresh fuel after EXHAUSTED. Cancellation is terminal.
   Calls on the active handle from callbacks return BUSY. Drop every handle,
   including completed ones, before unloading the library. */
typedef uint64_t ruvex_task;
int32_t ruvex_task_create(uint32_t format, const uint8_t *input, size_t length, ruvex_task *out);
/* Register once before the first resume. Arrays and UTF-8 names are copied.
   Callback arguments and the reply slot are borrowed until return only.
   Callbacks must remain callable while the task can run. Never unwind,
   longjmp or retain borrowed memory. Pass a host token, not a guest pointer. */
typedef struct { uint32_t kind, argument; double number; } ruvex_reply;
enum { RUVEX_RETURN = 0, RUVEX_TYPE_ERROR = 1, RUVEX_RANGE_ERROR = 2 };
typedef int32_t (*ruvex_callback)(uint64_t token, uint32_t count,
                                  const ruvex_output *args, ruvex_reply *reply);
/* Supply exactly one of callback and dispatch. Dispatch schedules work
   and returns immediately. Copy borrowed arguments before returning. */
typedef void (*ruvex_dispatch)(uint64_t token, uint64_t request, uint32_t count,
                               const ruvex_output *args);
typedef struct {
    const char *name;
    size_t length;
    uint64_t token;
    ruvex_callback callback;
    uint8_t arity;
    ruvex_dispatch dispatch;
} ruvex_function;
typedef struct {
    const char *name;
    size_t length;
    const ruvex_function *functions;
    size_t count;
} ruvex_module;
int32_t ruvex_task_register(ruvex_task task, const ruvex_module *modules, size_t count);
/* WAITING requires a completion on the owning thread after resume returns.
   rejected is 0 or 1. Values may be undefined, null, boolean, number or
   string. String data must be aligned and readable through this call.
   Reactions run only on resume. Invalid payloads do not consume requests. */
int32_t ruvex_task_complete(ruvex_task task, uint64_t request, uint32_t rejected,
                            ruvex_output value);
int32_t ruvex_task_resume(ruvex_task task, uint64_t fuel, void *context,
                          ruvex_poll poll, ruvex_receive receive);
/* Inspect a successful result relative to its root. Keep every key readable
   and unchanged for this call. Keys are UTF-16, not null-terminated.
   Maximum depth 64, maximum total 65536 code units. */
typedef struct { const uint16_t *units; size_t length; } ruvex_key;
int32_t ruvex_task_read(ruvex_task task, const ruvex_key *path, size_t depth,
                        void *context, ruvex_receive receive);
/* Retain an object relative to a task or retained object. The resulting
   ID supports task_read, object_retain and task_drop, never task_resume.
   Each ID retains the entire completed heap until individually released.
   The output slot must not overlap the path or any key storage. */
int32_t ruvex_object_retain(ruvex_task parent, const ruvex_key *path,
                            size_t depth, ruvex_task *out);
int32_t ruvex_task_drop(ruvex_task task);
#ifdef __cplusplus
}
#endif
#endif
