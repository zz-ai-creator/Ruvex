/* Native BigInt kernels from QuickJS-NG 0.18.0.
   Input: operation, two signed hex magnitudes, repetitions, live results.
   Output: signed hex result, total nanoseconds, zero (no caller cache). */
#include "quickjs.c"
#include <intrin.h>
#include <stdio.h>
#include <windows.h>

enum { MAX_LIVE = 256 };
typedef struct {
    OPCodeEnum op;
    JSBigInt *x, *y;
    unsigned shift;
} Operation;

static void fail(const char *message)
{
    fprintf(stderr, "integer probe: %s\n", message);
    exit(EXIT_FAILURE);
}

static unsigned count_arg(const char *s)
{
    char *end;
    unsigned long long n = strtoull(s, &end, 10);
    if (*s == '-' || *end || !n || n > UINT32_MAX)
        fail("expected a positive 32-bit count");
    return (unsigned)n;
}

static JSBigInt *read_integer(JSContext *ctx, char *s)
{
    bool negative = *s == '-';
    s += negative;
    size_t len = strlen(s);
    if (!len || len % 8 || strspn(s, "0123456789abcdefABCDEF") != len)
        fail("expected eight hex digits per limb");
    int n = (int)(len / 8);
    JSBigInt *x = js_bigint_new(ctx, n + 1);
    if (!x)
        fail("cannot allocate operand");
    x->tab[n] = 0;
    for (int i = 0; i < n; i++) {
        len -= 8;
        x->tab[i] = (uint32_t)strtoul(s + len, NULL, 16);
        s[len] = 0;
    }
    if (negative)
        js_mp_neg(x->tab, x->tab, n + 1);
    return js_bigint_normalize(ctx, x);
}

static inline int32_t signed_shift(OPCodeEnum op, const JSBigInt *y)
{
    /* Mirror the signed BigInt shift dispatch, including INT32_MIN. */
    int32_t shift = js_bigint_get_si_sat(y);
    if (shift == INT32_MIN)
        shift = -INT32_MAX;
    if (op == OP_sar)
        shift = -shift;
    return shift;
}

static Operation operation(JSContext *ctx, const char *name, char *a, char *b)
{
    static const struct {
        const char *name;
        OPCodeEnum op;
    } entries[] = {
        {"add", OP_add}, {"sub", OP_sub}, {"mul", OP_mul}, {"div", OP_div},
        {"rem", OP_mod}, {"and", OP_and}, {"or", OP_or}, {"xor", OP_xor},
        {"not", OP_not}, {"neg", OP_neg}, {"shl", OP_shl}, {"shr", OP_sar},
    };
    size_t i = 0;
    while (i < countof(entries) && strcmp(name, entries[i].name))
        i++;
    if (i == countof(entries))
        fail("unknown operation");
    Operation o = {entries[i].op, read_integer(ctx, a), read_integer(ctx, b), 0};
    if (o.op == OP_shl || o.op == OP_sar) {
        if (o.y->len != 1)
            fail("shift count must fit in a signed 32-bit integer");
#ifndef MEASURE_SHIFT_COUNT
        int32_t shift = signed_shift(o.op, o.y);
        o.op = shift < 0 ? OP_sar : OP_shl;
        o.shift = (unsigned)(shift < 0 ? -shift : shift);
#endif
    }
    return o;
}

static inline JSBigInt *evaluate(JSContext *ctx, const Operation *o)
{
    _ReadWriteBarrier();
    const JSBigInt *x = o->x, *y = o->y;
    JSBigInt *r;
    switch (o->op) {
    case OP_add:
    case OP_sub: r = js_bigint_add(ctx, x, y, o->op == OP_sub); break;
    case OP_mul: r = js_bigint_mul(ctx, x, y); break;
    case OP_div:
    case OP_mod: r = js_bigint_divrem(ctx, x, y, o->op == OP_mod); break;
    case OP_and:
    case OP_or:
    case OP_xor: r = js_bigint_logic(ctx, x, y, o->op); break;
    case OP_not: r = js_bigint_not(ctx, x); break;
    case OP_neg: r = js_bigint_neg(ctx, x); break;
#ifdef MEASURE_SHIFT_COUNT
    case OP_shl:
    case OP_sar: {
        int32_t shift = signed_shift(o->op, y);
        r = shift < 0 ? js_bigint_shr(ctx, x, (unsigned)-shift)
                      : js_bigint_shl(ctx, x, (unsigned)shift);
        break;
    }
#else
    case OP_shl: r = js_bigint_shl(ctx, x, o->shift); break;
    case OP_sar: r = js_bigint_shr(ctx, x, o->shift); break;
#endif
    default: abort();
    }
    if (!r)
        fail("native BigInt operation failed");
    _ReadWriteBarrier();
    return r;
}

/* Convert the untimed result in place. The caller checks every printed limb. */
static uint32_t print_result(JSBigInt *x)
{
    int n = x->len;
    if (js_bigint_sign(x)) {
        putchar('-');
        js_mp_neg(x->tab, x->tab, n);
    }
    while (n > 1 && !x->tab[n - 1])
        n--;
    for (int i = n - 1; i >= 0; i--)
        printf("%08x", x->tab[i]);
    return x->tab[0];
}

static inline uint32_t low_magnitude(const JSBigInt *r)
{
    return js_bigint_sign(r) ? 0u - r->tab[0] : r->tab[0];
}

static uint32_t run_groups(JSContext *ctx, const Operation *o, unsigned groups, unsigned live)
{
    uint32_t sum = 0;
    if (live == 1) {
        for (unsigned i = 0; i < groups; i++) {
            JSBigInt *r = evaluate(ctx, o);
            sum += low_magnitude(r);
            js_free(ctx, r);
        }
    } else {
        JSBigInt *held[MAX_LIVE];
        for (unsigned i = 0; i < groups; i++) {
            for (unsigned j = 0; j < live; j++)
                held[j] = evaluate(ctx, o);
            for (unsigned j = 0; j < live; j++)
                sum += low_magnitude(held[j]);
            for (unsigned j = 0; j < live; j++)
                js_free(ctx, held[j]);
        }
    }
    return sum;
}

int main(void)
{
    _Static_assert(sizeof(js_limb_t) == 4, "expected 32-bit limbs");
    JSRuntime *rt = JS_NewRuntime();
    JSContext *ctx = rt ? JS_NewContext(rt) : NULL;
    LARGE_INTEGER freq, start, end;
    if (!ctx || !QueryPerformanceFrequency(&freq))
        fail("initialization failed");
    static char line[2 * 8 * JS_BIGINT_MAX_SIZE + 128];
    const char *ws = " \t\r\n";
    while (fgets(line, sizeof(line), stdin)) {
        char *name = strtok(line, ws);
        char *a = strtok(NULL, ws);
        char *b = strtok(NULL, ws);
        char *reps_arg = strtok(NULL, ws);
        char *live_arg = strtok(NULL, ws);
        if (!live_arg || strtok(NULL, ws))
            fail("expected five fields");
        unsigned reps = count_arg(reps_arg), live = count_arg(live_arg);
        if (live > MAX_LIVE || reps % live)
            fail("live count must divide repetitions and be at most 256");
        Operation o = operation(ctx, name, a, b);
        JSBigInt *result = evaluate(ctx, &o);
        uint32_t expected = print_result(result) * (reps + 3u * live);
        js_free(ctx, result);

        unsigned groups = reps / live;
        uint32_t sum = run_groups(ctx, &o, 3, live);
        QueryPerformanceCounter(&start);
        sum += run_groups(ctx, &o, groups, live);
        QueryPerformanceCounter(&end);
        if (sum != expected)
            fail("result checksum mismatch");
        uint64_t ticks = (uint64_t)(end.QuadPart - start.QuadPart);
        printf(" %llu 0\n", ticks * 1000000000ULL / freq.QuadPart);
        js_free(ctx, o.x);
        js_free(ctx, o.y);
    }
    JS_FreeContext(ctx);
    JS_FreeRuntime(rt);
    return ferror(stdin) || ferror(stdout);
}
