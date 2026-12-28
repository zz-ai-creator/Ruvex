/* Native arithmetic probes. Compile alongside QuickJS-NG 0.18.0. */
#include "quickjs.c"
#include <intrin.h>
#include <stdio.h>
#include <windows.h>

static uint64_t ticks(void)
{
    LARGE_INTEGER v;
    QueryPerformanceCounter(&v);
    return v.QuadPart;
}
static JSBigInt *read_base(JSContext *ctx, char *s)
{
    bool neg = *s == '-';
    s += neg;
    if (!*s || strlen(s) % 8)
        abort();
    int n = (int)strlen(s) / 8;
    JSBigInt *a = js_bigint_new(ctx, n + 1);
    if (!a || n <= 0)
        abort();
    a->tab[n] = 0;
    for (int i = 0; i < n; i++)
    {
        char hex[9] = {0};
        memcpy(hex, s + (n - i - 1) * 8, 8);
        a->tab[i] = (uint32_t)strtoul(hex, NULL, 16);
    }
    if (neg)
        js_mp_neg(a->tab, a->tab, n + 1);
    return js_bigint_normalize(ctx, a);
}
static void print_value(JSBigInt *x)
{
    int n = x->len;
    if (js_bigint_sign(x))
    {
        putchar('-');
        js_mp_neg(x->tab, x->tab, n);
    }
    while (n > 1 && !x->tab[n - 1])
        n--;
    for (int j = n - 1; j >= 0; j--)
        printf("%08x", x->tab[j]);
}
int main(void)
{
    _Static_assert(sizeof(js_limb_t) == 4, "expected 32-bit limbs");
    JSRuntime *rt = JS_NewRuntime();
    JSContext *ctx = JS_NewContext(rt);
    LARGE_INTEGER freq;
    QueryPerformanceFrequency(&freq);
    char kind[8], xs[4098], ys[32];
    unsigned iters;
    while (scanf("%7s %4097s %31s %u", kind, xs, ys, &iters) == 4)
    {
        uint64_t elapsed;
        if (kind[0] == 'N')
        {
            union {
                uint64_t u;
                double d;
            } a, b, v;
            a.u = strtoull(xs, NULL, 16);
            b.u = strtoull(ys, NULL, 16);
            volatile double x = a.d, y = b.d, result;
            for (unsigned i = 0; i < 3; i++)
                result = js_math_pow(x, y);
            uint64_t t = ticks();
            for (unsigned i = 0; i < iters; i++)
                result = js_math_pow(x, y);
            elapsed = ticks() - t;
            v.d = result;
            printf("%016llx %llu 0\n", v.u, elapsed * 1000000000 / freq.QuadPart);
        }
        else
        {
            JSBigInt *x = read_base(ctx, xs), *y = js_bigint_new_si(ctx, (js_slimb_t)strtol(ys, NULL, 10));
            JSBigInt *v = js_bigint_pow(ctx, x, y);
            if (!v)
                abort();
            print_value(v);
            js_free(ctx, v);
            for (unsigned i = 0; i < 2; i++)
            {
                v = js_bigint_pow(ctx, x, y);
                if (!v)
                    abort();
                js_free(ctx, v);
            }
            uint64_t t = ticks();
            for (unsigned i = 0; i < iters; i++)
            {
                _ReadWriteBarrier();
                JSBigInt *r = js_bigint_pow(ctx, x, y);
                if (!r)
                    abort();
                _ReadWriteBarrier();
                js_free(ctx, r);
            }
            elapsed = ticks() - t;
            printf(" %llu 0\n", elapsed * 1000000000 / freq.QuadPart);
            js_free(ctx, x);
            js_free(ctx, y);
        }
    }
    JS_FreeContext(ctx);
    JS_FreeRuntime(rt);
    return 0;
}
