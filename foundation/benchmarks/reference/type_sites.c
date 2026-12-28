// All containers are immutable for both passes. A cached address is valid
// only until the end of one pass. Last-tag counters never bypass the operation.
#include "quickjs.c"
#include <windows.h>
typedef struct { size_t key; bool clear; } Input;
typedef struct {
    JSContext *ctx;
    JSObject *array;
    JSMapState *map;
    JSString *texts[2];
    JSValue values[128];
    JSBigIntBuf buf[129];
    JSBigInt *nums[129];
} Data;
static __forceinline uint64_t pass(Data *d,Input *trace,unsigned n,unsigned kind,
                                   unsigned on,uint64_t *hits) {
    uint64_t h=0, total=0;
    JSMapRecord *record=NULL;
    JSProperty *prop=NULL;
    unsigned last=UINT32_MAX;
    for (unsigned i=0;i<n;i++) {
        unsigned k=(unsigned)trace[i].key;
        unsigned v=0, tag=0;
        if(on && trace[i].clear) { last=UINT32_MAX; record=NULL; prop=NULL; }
        if(kind<=2) {
            JSObject *p=d->array;
            if (p->fast_array) {
                if(k<p->u.array.count) v=JS_VALUE_GET_INT(p->u.array.u.values[k]);
            } else {
                unsigned index=kind==2?100000+k*31:k;
                JSProperty *pr;
                if(on && kind==2 && prop && k==last) { total++; pr=prop; }
                else if (!find_own_property(&pr,p,__JS_AtomFromUInt32(index))) pr=NULL;
                if(pr) v=JS_VALUE_GET_INT(pr->u.value);
                if(on && kind==2) {last=k;prop=pr;}
            }
        } else if(kind==3) {
            JSMapRecord *mr;
            if(on && record && JS_VALUE_GET_INT(record->key)==(int)k) {total++;mr=record;}
            else mr=map_find_record(d->ctx,d->map,JS_NewInt32(d->ctx,k));
            v=JS_VALUE_GET_INT(mr->value);
            if(on) record=mr;
        } else if(kind==4) {
            JSString *s=d->texts[k&1];
            v=string_get(s,k);
            tag=s->is_wide_char;
        } else if(kind==5) {
            JSValue x=d->values[k];
            v=JS_ToBool(d->ctx,x);
            tag=JS_VALUE_GET_TAG(x);
        } else {
            v=js_bigint_cmp(d->ctx,d->nums[k],d->nums[128])>0;
            tag=js_bigint_sign(d->nums[k]);
        }
        if(on && kind>=4) {total+=last==tag;last=tag;}
        h=h*31+v;
    }
    *hits=total;
    return h;
}
#define PAIR(K) (on?pass(&d,trace,n,K,1,&hits):pass(&d,trace,n,K,0,&hits))
#define EXEC(K) case K: digest=PAIR(K); break
static void test(JSContext *c,unsigned seed,unsigned kind,unsigned run,unsigned reset,unsigned n,unsigned on){
    Data d={.ctx=c};
    JSValue obj=JS_UNDEFINED,strings[2]={JS_UNDEFINED,JS_UNDEFINED};
    size_t bytes=0,site=0;
    if(kind<=2) {
        obj=JS_NewArray(c);
        for(unsigned k=0;k<128;k++) if(kind!=1 || !(k&1)) {
            if(JS_SetPropertyUint32(c,obj,kind==2?100000+k*31:k,JS_NewInt32(c,k+1))<0) abort();
        }
        d.array=JS_VALUE_GET_OBJ(obj);
        JSShape *s=d.array->shape;
        bytes=sizeof(JSObject)+sizeof(*s)+(s->prop_hash_mask+1)*4+s->prop_size*(sizeof(JSProperty)+sizeof(JSShapeProperty));
        if(d.array->fast_array) bytes+=d.array->u.array.u1.size*sizeof(JSValue);
        if(kind==2) site=sizeof(void*)+sizeof(size_t);
    } else if(kind==3) {
        obj=js_map_constructor(c,JS_UNDEFINED,0,NULL,0);
        for(unsigned k=0;k<128;k++){
            JSValue pair[2]={JS_NewInt32(c,k),JS_NewInt32(c,k+1)};
            JS_FreeValue(c,js_map_set(c,obj,2,vc(pair),0));
        }
        d.map=JS_GetOpaque(obj,JS_CLASS_MAP);
        bytes=sizeof(JSObject)+sizeof(JSMapState)+128*sizeof(JSMapRecord)+d.map->hash_size*sizeof(void*);
        site=sizeof(void*);
    } else if(kind==4) {
        uint16_t words[128];
        for(int t=0;t<2;t++){
            for(unsigned k=0;k<128;k++) words[k]=t?0xd800:65;
            char ascii[128];
            memset(ascii,'A',sizeof ascii);
            strings[t]=t?JS_NewStringUTF16(c,words,128):JS_NewStringLen(c,ascii,128);
            d.texts[t]=JS_VALUE_GET_STRING(strings[t]);
        }
        bytes=384;site=sizeof(unsigned);
    } else if(kind==5) {
        for(unsigned k=0;k<128;k++) d.values[k]=k&1?JS_TRUE:JS_NewInt32(c,k);
        bytes=sizeof d.values;site=sizeof(unsigned);
    } else {
        for(int k=0;k<129;k++) d.nums[k]=js_bigint_set_si64(d.buf+k,k==128?31:k&1?-k:k);
        bytes=sizeof d.buf+sizeof d.nums;site=sizeof(unsigned);
    }
    Input *trace=malloc(n*sizeof(Input));
    if(!trace) abort();
    unsigned k=0;
    for(unsigned i=0;i<n;i++){
        if(run && i%run==0){seed=seed*1664525u+1013904223u;k=(seed>>16)&127;}
        trace[i]=(Input){k,reset && i%reset==0};
    }
    LARGE_INTEGER freq,start,end;
    QueryPerformanceFrequency(&freq);
    uint64_t check=0,check_hits=0;
    for(int round=0;round<2;round++){
        uint64_t digest,hits;
        QueryPerformanceCounter(&start);
        switch(kind){ EXEC(0);EXEC(1);EXEC(2);EXEC(3);EXEC(4);EXEC(5);EXEC(6);default:abort(); }
        QueryPerformanceCounter(&end);
        if(round) {
            if(check!=digest || check_hits!=hits) abort();
            printf("%llu %llu %zu %zu %llu\n",(end.QuadPart-start.QuadPart)*1000000000ULL/freq.QuadPart,
                   hits,bytes,on?site:0,digest);
        }
        check=digest;check_hits=hits;
    }
    free(trace);
    JS_FreeValue(c,obj);
    JS_FreeValue(c,strings[0]); JS_FreeValue(c,strings[1]);
}
int main(int argc,char **argv) {
    if(argc!=3) return 1;
    JSRuntime *rt=JS_NewRuntime();
    JSContext *c=JS_NewContext(rt);
    unsigned kind,run,reset,n;
    while(scanf("%u%u%u%u",&kind,&run,&reset,&n)==4) {
        if(n>(1u<<22)) return 1;
        test(c,strtoul(argv[2],NULL,10),kind,run,reset,n,atoi(argv[1]));
    }
    JS_FreeContext(c);JS_FreeRuntime(rt);
    return 0;
}
