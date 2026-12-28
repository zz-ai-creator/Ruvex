// Native own-property control. The optional position adapter belongs to
// this probe. It is not a QuickJS-NG feature. Only ordinary f64 data slots.
#include "quickjs.c"
#include <windows.h>
#define ROWS 128
typedef struct { size_t row, key; bool clear, edit; } Step;
typedef struct { uintptr_t shape; JSAtom key; uint32_t pos; } Guard;
typedef struct { uint64_t ns, hits, bytes, digest; } Sample;
static uint64_t mix(uint64_t h, JSValue v) {
    double n = JS_VALUE_GET_FLOAT64(v);
    uint64_t bits;
    memcpy(&bits, &n, sizeof bits);
    return 31*h + (bits >> 24);
}
static JSProperty *lookup(JSObject *p, JSAtom key) {
    JSProperty *pr;
    JSShapeProperty *d = find_own_property(&pr, p, key);
    if (!d || (d->flags & JS_PROP_TMASK) || !(d->flags & JS_PROP_WRITABLE)) abort();
    return pr;
}
static void put(JSContext *c, JSValue obj, JSAtom key, double n) {
    if (JS_DefinePropertyValue(c,obj,key,JS_NewFloat64(c,n),JS_PROP_C_W_E)!=1) abort();
}
static __forceinline Sample measure(JSContext *c, JSAtom *keys, unsigned width,
        unsigned layouts, const Step *steps, unsigned count, unsigned ways, int write, int stats) {
    JSValue rows[ROWS];
    for (unsigned i=0;i<ROWS;i++) {
        rows[i]=JS_NewObject(c);
        for (unsigned j=0;j<width;j++) {
            unsigned k=(j+i%layouts)%width;
            put(c,rows[i],keys[k],i*width+k+0.5);
        }
    }
    Sample out={0};
    Guard site[4]={0};
    size_t cursor=0;
    LARGE_INTEGER begin,end,freq;
    QueryPerformanceFrequency(&freq);
    QueryPerformanceCounter(&begin);
    for (unsigned i=0;i<count;i++) {
        JSValue obj=rows[steps[i].row];
        JSAtom key=keys[steps[i].key];
        if (ways && steps[i].clear) { memset(site,0,ways*sizeof(Guard)); cursor=0; }
        if (steps[i].edit) {
            if (JS_DeleteProperty(c,obj,key,JS_PROP_THROW)!=1) abort();
            put(c,obj,key,i+0.75);
        }
        JSObject *p=JS_VALUE_GET_OBJ(obj);
        JSProperty *pr=NULL;
        for (unsigned j=0;j<ways;j++) {
            Guard g=site[j];
            if (g.shape!=(uintptr_t)p->shape || g.key!=key || g.pos>=p->shape->prop_count) continue;
            JSShapeProperty *d=&get_shape_prop(p->shape)[g.pos];
            if (d->atom!=key || (d->flags & JS_PROP_TMASK) || !(d->flags & JS_PROP_WRITABLE)) continue;
            pr=p->prop+g.pos;
            if(stats) out.hits++;
            break;
        }
        if (!pr) {
            pr=lookup(p,key);
            if (ways) {
                site[cursor]=(Guard){(uintptr_t)p->shape,key,(uint32_t)(pr-p->prop)};
                if (++cursor==ways) cursor=0;
            }
        }
        if(write) pr->u.value=JS_NewFloat64(c,i+0.25);
        else out.digest=mix(out.digest,pr->u.value);
    }
    QueryPerformanceCounter(&end);
    out.ns=(end.QuadPart-begin.QuadPart)*1000000000ULL/freq.QuadPart;
    for (unsigned i=0;i<ROWS;i++) {
        JSObject *p=JS_VALUE_GET_OBJ(rows[i]);
        JSShape *s=p->shape;
        out.bytes+=sizeof(*p)+s->prop_size*sizeof(JSProperty);
        unsigned j=0;
        while(j<i && JS_VALUE_GET_OBJ(rows[j])->shape!=s) j++;
        if(j==i) out.bytes+=sizeof(*s)+(s->prop_hash_mask+1)*sizeof(uint32_t)+s->prop_size*sizeof(JSShapeProperty);
        for(unsigned k=0;k<width;k++) out.digest=mix(out.digest,lookup(p,keys[k])->u.value);
    }
    for(unsigned i=0;i<ROWS;i++) JS_FreeValue(c,rows[i]);
    return out;
}
#define RUN(W,STATS,WRITE) measure(c,keys,width,layouts,steps,count,W,WRITE,STATS)
#define TEST(W,STATS) (write ? RUN(W,STATS,1) : RUN(W,STATS,0))
#define SITE_CASE(STATS) (ways==0 ? TEST(0,STATS) : ways==1 ? TEST(1,STATS) : TEST(4,STATS))
int main(int argc,char **argv) {
    if(argc!=3) return 1;
    unsigned ways=atoi(argv[1]);
    if(ways!=0 && ways!=1 && ways!=4) return 1;
    JSRuntime *rt=JS_NewRuntime();
    JSContext *c=JS_NewContext(rt);
    unsigned width,layouts,run,period,reset,edit,write,count;
    while(scanf("%u%u%u%u%u%u%u%u",&width,&layouts,&run,&period,&reset,&edit,&write,&count)==8) {
        if(!width || width>256 || !layouts || layouts>width || ROWS%layouts || !run || count>(1u<<22)) return 1;
        JSAtom keys[256];
        for(unsigned k=0;k<width;k++){
            char name[32];
            snprintf(name,sizeof name,"k%u",k);
            keys[k]=JS_NewAtom(c,name);
        }
        unsigned seed=strtoul(argv[2],NULL,10);
        Step *steps=malloc(count*sizeof(Step));
        if(!steps) abort();
        for(unsigned i=0;i<count;i++) {
            seed=1664525u*seed+1013904223u;
            steps[i]=(Step){((seed>>16)%(ROWS/layouts))*layouts+i/run%layouts,
                period?i/period%width:0,reset && i%reset==0,edit && i%edit==0};
        }
        Sample stats=SITE_CASE(1);
        Sample time=SITE_CASE(0);
        if (time.digest!=stats.digest) abort();
        printf("%llu %llu %llu %zu %llu\n",time.ns,stats.hits,time.bytes,
            ways?ways*sizeof(Guard)+sizeof(size_t):0,time.digest);
        free(steps);
        for(unsigned k=0;k<width;k++) JS_FreeAtom(c,keys[k]);
    }
    JS_FreeContext(c);
    JS_FreeRuntime(rt);
    return 0;
}
