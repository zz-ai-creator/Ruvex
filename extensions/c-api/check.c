#include "ruvex.h"
#include <assert.h>
#include <stdio.h>
#include <string.h>

static int32_t cancel(void *context) {
    return ++*(int *)context == 3;
}

static void check(void *context, const ruvex_output *value) {
    int *calls = (int *)context;
    static const uint32_t expected[] = {
        RUVEX_NUMBER, RUVEX_STRING, RUVEX_BIGINT, RUVEX_NUMBER
    };
    assert(*calls < 4 && value->kind == expected[*calls]);
    ++*calls;
    switch (value->kind) {
        case RUVEX_NUMBER: assert(value->number == 42); break;
        case RUVEX_STRING: {
            const uint16_t *units = (const uint16_t *)value->data;
            assert(value->length == 3 && units[0] == 65 && units[1] == 0 && units[2] == 0xd800);
            break;
        }
        case RUVEX_BIGINT: {
            const uint32_t *words = (const uint32_t *)value->data;
            assert(value->negative && value->length == 2 && words[0] == 2 && words[1] == 1);
            break;
        }
        default: assert(0);
    }
}

struct session_check {
    ruvex_task id;
    int received;
};

static void receive_once(void *context, const ruvex_output *value) {
    struct session_check *state = (struct session_check *)context;
    assert(value->kind == RUVEX_NUMBER && value->number == 42);
    assert(ruvex_task_drop(state->id) == RUVEX_BUSY);
    assert(ruvex_task_resume(state->id, 1, NULL, NULL, NULL) == RUVEX_BUSY);
    state->received++;
}

static void sessions(const uint8_t *image, size_t n) {
    struct session_check a = {0}, b = {0};
    uint8_t script[] = "let n=0;const f=()=>++n;while(n<42)f();n";
    assert(ruvex_task_create(0, script, sizeof(script)-1, &a.id) == RUVEX_OK);
    memset(script, 0, sizeof(script));
    assert(ruvex_task_create(1, image, n, &b.id) == RUVEX_OK);
    assert(a.id && b.id && a.id != b.id);
    assert(ruvex_task_resume(a.id, 0, &a, NULL, receive_once) == RUVEX_EXHAUSTED);
    assert(ruvex_task_resume(a.id, 1, &a, NULL, receive_once) == RUVEX_EXHAUSTED);
    assert(ruvex_task_resume(b.id, 1000, &b, NULL, receive_once) == RUVEX_OK);
    assert(a.received == 0 && b.received == 1);
    int32_t status = RUVEX_EXHAUSTED;
    for (int i = 0; i < 10000 && status == RUVEX_EXHAUSTED; ++i)
        status = ruvex_task_resume(a.id, 1, &a, NULL, receive_once);
    assert(status == RUVEX_OK && a.received == 1);
    assert(ruvex_task_resume(a.id, 42, &a, NULL, receive_once) == RUVEX_FINISHED);
    assert(a.received == 1 && ruvex_task_drop(a.id) == RUVEX_OK);
    assert(ruvex_task_drop(a.id) == RUVEX_INVALID);
    assert(ruvex_task_drop(b.id) == RUVEX_OK);
    ruvex_task id = 99;
    assert(ruvex_task_create(1, image, n-1, &id) == RUVEX_IMAGE && id == 0);
    const uint8_t loop[] = "for(;;){}";
    assert(ruvex_task_create(0, loop, sizeof(loop)-1, &id) == RUVEX_OK);
    assert(ruvex_task_resume(a.id, 1, NULL, NULL, NULL) == RUVEX_INVALID);
    int polls = 0;
    assert(ruvex_task_resume(id, 5000, &polls, cancel, NULL) == RUVEX_CANCELLED);
    assert(polls == 3 && ruvex_task_resume(id, 1, NULL, NULL, NULL) == RUVEX_FINISHED);
    assert(ruvex_task_drop(id) == RUVEX_OK);
}

static void inspect_value(void *context, const ruvex_output *value) {
    uint32_t *kind = (uint32_t *)context;
    assert(*kind == value->kind);
    if (*kind == RUVEX_NUMBER) assert(value->number == 42);
    if (*kind == RUVEX_BIGINT)
        assert(value->length == 1 && *(const uint32_t *)value->data == 42);
    *kind = UINT32_MAX;
}

static void objects(void) {
    const uint8_t script[] =
        "let r={a:[{b:42}],u:undefined,'':42n,get g(){this.a=0},"
        "p:new Proxy({b:7},{get(){r.a=0}})};r";
    ruvex_task id = 0;
    assert(ruvex_task_create(0, script, sizeof(script)-1, &id) == RUVEX_OK);
    assert(ruvex_task_read(id, NULL, 0, NULL, NULL) == RUVEX_INVALID);
    uint32_t kind = RUVEX_OBJECT;
    assert(ruvex_task_resume(id, 10000, &kind, NULL, inspect_value) == RUVEX_OK);
    assert(kind == UINT32_MAX);
    const uint16_t names[] = {'a','0','b','g','p','u'};
    ruvex_key keys[] = {{names,1},{names+1,1},{names+2,1}};
    ruvex_key nested[] = {{names+4,1},{names+2,1}};
    ruvex_key getter = {names+3,1}, undef = {names+5,1}, empty = {NULL,0};
    assert(ruvex_task_read(id, &getter, 1, NULL, NULL) == RUVEX_UNSUPPORTED);
    assert(ruvex_task_read(id, nested, 2, NULL, NULL) == RUVEX_UNSUPPORTED);
    assert(ruvex_task_read(id, keys+2, 1, NULL, NULL) == RUVEX_MISSING);
    kind = RUVEX_UNDEFINED;
    assert(ruvex_task_read(id, &undef, 1, &kind, inspect_value) == RUVEX_OK);
    assert(kind == UINT32_MAX);
    kind = RUVEX_BIGINT;
    assert(ruvex_task_read(id, &empty, 1, &kind, inspect_value) == RUVEX_OK);
    assert(kind == UINT32_MAX);
    kind = RUVEX_NUMBER;
    assert(ruvex_task_read(id, keys, 3, &kind, inspect_value) == RUVEX_OK);
    assert(kind == UINT32_MAX);
    assert(ruvex_task_read(id, NULL, 65, NULL, NULL) == RUVEX_TOO_LARGE);
    assert(ruvex_task_read(id, NULL, 1, NULL, NULL) == RUVEX_INVALID);
    ruvex_task array = 0, child = 0, rejected = 77;
    assert(ruvex_object_retain(id, keys, 3, &rejected) == RUVEX_UNSUPPORTED && !rejected);
    assert(ruvex_object_retain(id, &getter, 1, &rejected) == RUVEX_UNSUPPORTED);
    assert(ruvex_object_retain(id, keys+2, 1, &rejected) == RUVEX_MISSING);
    assert(ruvex_object_retain(id, keys, 1, &array) == RUVEX_OK);
    assert(array && array != id);
    assert(ruvex_task_drop(id) == RUVEX_OK);
    assert(ruvex_task_read(id, NULL, 0, NULL, NULL) == RUVEX_INVALID);
    assert(ruvex_task_resume(array, 1, NULL, NULL, NULL) == RUVEX_INVALID);
    assert(ruvex_object_retain(array, keys+1, 1, &child) == RUVEX_OK);
    assert(child && child != array);
    assert(ruvex_task_drop(array) == RUVEX_OK);
    kind = RUVEX_NUMBER;
    assert(ruvex_task_read(child, keys+2, 1, &kind, inspect_value) == RUVEX_OK);
    assert(kind == UINT32_MAX);
    assert(ruvex_task_drop(child) == RUVEX_OK);
    assert(ruvex_task_drop(child) == RUVEX_INVALID);
    assert(ruvex_task_read(child, NULL, 0, NULL, NULL) == RUVEX_INVALID);
}

static ruvex_task active;
static int host_calls;

static int32_t host_call(uint64_t token, uint32_t count,
                         const ruvex_output *args, ruvex_reply *reply) {
    assert(ruvex_task_drop(active) == RUVEX_BUSY);
    assert(ruvex_task_register(active, NULL, 0) == RUVEX_BUSY);
    ++host_calls;
    switch (token) {
        case 1: {
            assert(count == 3 && args[0].kind == RUVEX_OPAQUE);
            assert(args[1].kind == RUVEX_STRING && args[1].length == 3);
            const uint16_t *units = (const uint16_t *)args[1].data;
            assert(units[0] == 65 && units[1] == 0 && units[2] == 0xd800);
            assert(args[2].kind == RUVEX_BOOLEAN && args[2].number == 1);
            reply->kind = RUVEX_ARGUMENT;
            reply->argument = 0;
            return RUVEX_RETURN;
        }
        case 2: return RUVEX_RANGE_ERROR;
        case 3:
            assert(count == 9 && args[8].kind == RUVEX_NUMBER);
            reply->kind = RUVEX_NUMBER;
            reply->number = args[8].number * 2;
            return RUVEX_RETURN;
        case 4:
            assert(count == 1 && args[0].kind == RUVEX_BOOLEAN && args[0].number == 1);
            host_calls += 100;
            return RUVEX_RETURN;
        default: return RUVEX_TYPE_ERROR;
    }
}

static void host_functions(void) {
    const uint8_t source[] =
        "import('math').then(({echo,fail,twice,record})=>{"
        "let obj={};let same=echo(obj,'A\\0\\ud800',true)===obj;"
        "try{fail()}catch(e){record(same&&e instanceof RangeError&&"
        "twice(0,1,2,3,4,5,6,7,21)===42&&echo.length===3)}});42";
    char module[] = "math", name[] = "echo";
    ruvex_function functions[] = {
        {name, 4, 1, host_call, 3, NULL}, {"fail", 4, 2, host_call, 0, NULL},
        {"twice", 5, 3, host_call, 9, NULL}, {"record", 6, 4, host_call, 1, NULL}
    };
    ruvex_module modules[] = {{module, 4, functions, 4}, {module, 4, functions, 4}};
    assert(ruvex_task_create(0, source, sizeof(source)-1, &active) == RUVEX_OK);
    assert(ruvex_task_register(active, NULL, 1) == RUVEX_INVALID);
    assert(ruvex_task_register(active, NULL, 257) == RUVEX_TOO_LARGE);
    assert(ruvex_task_register(active, modules, 2) == RUVEX_INVALID);
    assert(ruvex_task_register(active, modules, 1) == RUVEX_OK);
    assert(ruvex_task_register(active, modules, 1) == RUVEX_INVALID);
    module[0] = 'X';
    name[0] = 'X';
    functions[0].callback = NULL;
    int32_t status = RUVEX_EXHAUSTED;
    for (int i=0; i<10000 && status==RUVEX_EXHAUSTED; ++i)
        status = ruvex_task_resume(active, 1, NULL, NULL, NULL);
    assert(status == RUVEX_OK && host_calls == 104);
    assert(ruvex_task_drop(active) == RUVEX_OK);
    assert(ruvex_task_create(0, source, sizeof(source)-1, &active) == RUVEX_OK);
    assert(ruvex_task_resume(active, 10000, NULL, NULL, NULL) == RUVEX_OK);
    assert(host_calls == 104);
    assert(ruvex_task_drop(active) == RUVEX_OK);
}

static uint64_t tickets[5];
static unsigned dispatched;
static void schedule_call(uint64_t token, uint64_t request, uint32_t count,
                          const ruvex_output *args) {
    ruvex_output empty = {0};
    assert(token == 5 && count == 1 && args[0].kind == RUVEX_NUMBER);
    assert(dispatched < 5 && args[0].number == (double)(dispatched % 2));
    assert(ruvex_task_complete(active, request, 0, empty) == RUVEX_BUSY);
    tickets[dispatched++] = request;
}

static void async_exports(void) {
    const uint8_t src[] =
        "import('service').then(async ({start,record})=>{"
        "let a=start(0),b=start(1);let text=await a;"
        "try{await b}catch(e){let c=await start(0);record(c===42&&e===42&&text==='A\\0\\ud800')}});42";
    ruvex_function functions[] = {
        {"start",5,5,NULL,1,schedule_call}, {"record",6,4,host_call,1,NULL}
    };
    ruvex_module module = {"service",7,functions,2};
    ruvex_task ids[2];
    for (unsigned i=0; i<2; ++i) {
        assert(ruvex_task_create(0,src,sizeof(src)-1,&ids[i]) == RUVEX_OK);
        active = ids[i];
        functions[0].callback = host_call;
        assert(ruvex_task_register(active,&module,1) == RUVEX_INVALID);
        functions[0].callback = NULL;
        assert(ruvex_task_register(active,&module,1) == RUVEX_OK);
        assert(ruvex_task_resume(active,10000,NULL,NULL,NULL) == RUVEX_WAITING);
        assert(ruvex_task_resume(active,10000,NULL,NULL,NULL) == RUVEX_WAITING);
    }
    assert(dispatched == 4);
    active = ids[0];
    ruvex_output num = {RUVEX_NUMBER,0,42,NULL,0};
    ruvex_output text = {RUVEX_STRING,0,0,NULL,3};
    uint16_t units[] = {65,0,0xd800};
    assert(ruvex_task_complete(active,tickets[2],0,num) == RUVEX_MISSING);
    assert(ruvex_task_complete(active,tickets[1],1,num) == RUVEX_OK);
    assert(ruvex_task_complete(active,tickets[1],1,num) == RUVEX_MISSING);
    assert(ruvex_task_complete(active,tickets[0],0,text) == RUVEX_INVALID);
    text.data = units;
    assert(ruvex_task_complete(active,tickets[0],0,text) == RUVEX_OK);
    units[0] = 66;
    assert(host_calls == 104);
    assert(ruvex_task_resume(active,10000,NULL,NULL,NULL) == RUVEX_WAITING);
    assert(dispatched == 5 && tickets[4] != tickets[0]);
    assert(ruvex_task_complete(active,tickets[0],0,num) == RUVEX_MISSING);
    assert(ruvex_task_complete(active,tickets[4],0,num) == RUVEX_OK);
    assert(ruvex_task_resume(active,10000,NULL,NULL,NULL) == RUVEX_OK);
    assert(host_calls == 205);
    assert(ruvex_task_complete(active,tickets[0],0,num) == RUVEX_FINISHED);
    assert(ruvex_task_drop(active) == RUVEX_OK);
    assert(ruvex_task_drop(ids[1]) == RUVEX_OK);
    assert(ruvex_task_complete(ids[1],tickets[2],0,num) == RUVEX_INVALID);
}

#define EVAL(s) ruvex_eval(RUVEX_SCRIPT, (const uint8_t *)(s), sizeof(s)-1, 10000, &calls, NULL, check)
int main(int argc, char **argv) {
    int calls = 0, polls = 0;
    assert(EVAL("6*7") == RUVEX_OK);
    assert(EVAL("'A\\0\\uD800'") == RUVEX_OK);
    assert(EVAL("-4294967298n") == RUVEX_OK);
    assert(EVAL("throw 1") == RUVEX_EXCEPTION);
    assert(EVAL("({})") == RUVEX_UNSUPPORTED);
    assert(EVAL("let =") == RUVEX_COMPILE);
    assert(EVAL("\xff") == RUVEX_INVALID);
    assert(EVAL("while(true){}") == RUVEX_EXHAUSTED);
    const uint8_t loop[] = "while(true){}";
    assert(ruvex_eval(0, loop, sizeof(loop)-1, 10000, &polls, cancel, NULL) == RUVEX_CANCELLED);
    assert(polls == 3 && calls == 3);
    assert(ruvex_eval(0, NULL, 1, 1, NULL, NULL, NULL) == RUVEX_INVALID);
    assert(ruvex_eval(0, NULL, SIZE_MAX, 1, NULL, NULL, NULL) == RUVEX_TOO_LARGE);
    assert(ruvex_eval(0, NULL, 0, 100, NULL, NULL, NULL) == RUVEX_OK);
    assert(argc == 2);
    FILE *file = fopen(argv[1], "rb");
    assert(file);
    uint8_t image[8192];
    size_t n = fread(image, 1, sizeof(image), file);
    assert(feof(file) && n > 1);
    fclose(file);
    assert(ruvex_eval(1, image, n, 10000, &calls, NULL, check) == RUVEX_OK);
    assert(ruvex_eval(1, image, n-1, 10000, &calls, NULL, check) == RUVEX_IMAGE);
    sessions(image, n);
    objects();
    host_functions();
    async_exports();
    image[n-1] ^= 1;
    assert(ruvex_eval(1, image, n, 10000, &calls, NULL, check) == RUVEX_IMAGE);
    assert(calls == 4);
    puts("C embedding checks passed");
    return 0;
}
