/* Payload-copy control using the runtime allocator in QuickJS-NG 0.18.0. */
#include "quickjs.c"
#include <windows.h>
#include <intrin.h>
#include <stdio.h>
static unsigned width(unsigned n, unsigned i) {
    static const unsigned sizes[] = {5,17,8,13,32,63,96,128};
    return n ? n : sizes[i & 7];
}
static unsigned group(JSRuntime *rt, unsigned n, unsigned live, unsigned rolling,
                      unsigned **held, unsigned *data) {
    unsigned sum=0;
    for(unsigned i=0;i<live;i++){
        unsigned size=width(n,i)*4;
#ifdef STREAM
        unsigned *v=NULL, capacity=0;
        unsigned words=size/sizeof(unsigned);
        for(unsigned j=0;j<words;j++){
            if(j==capacity){
                capacity=capacity ? 2*capacity : 4;
                v=js_realloc_rt(rt,v,capacity*sizeof(unsigned));
                if(!v)abort();
            }
            v[j]=data[j];
        }
        _ReadWriteBarrier();
#else
        unsigned *v=js_malloc_rt(rt,size);
        if(!v)abort();
        _ReadWriteBarrier();
        memcpy(v,data,size);
        _ReadWriteBarrier();
#endif
        if(rolling && held[i]){
            sum+=held[i][width(n,i)-1];
            js_free_rt(rt,held[i]);
        }
        held[i]=v;
    }
    if(!rolling) {
        for(unsigned i=0;i<live;i++)sum+=held[i][width(n,i)-1];
        for(unsigned i=0;i<live;i++)js_free_rt(rt,held[i]);
    }
    return sum;
}
int main(void){
    unsigned sizes[]={8,16,32,64,96,128,0},counts[]={1,8,64,128},data[128];
    LARGE_INTEGER start,end,freq;
    if(!QueryPerformanceFrequency(&freq))abort();
    JSRuntime *rt=JS_NewRuntime();
    if(!rt)abort();
    for(unsigned i=0;i<128;i++)data[i]=i+1;
    for(unsigned rolling=0;rolling<2;rolling++)
    for(unsigned j=0;j<7;j++)
    for(unsigned k=0;k<4;k++){
        unsigned *held[128]={0};
        unsigned n=sizes[j],live=counts[k],count=65536/live,sum=0;
        for(unsigned i=0;i<3;i++)group(rt,n,live,rolling,held,data);
        QueryPerformanceCounter(&start);
        for(unsigned i=0;i<count;i++)sum+=group(rt,n,live,rolling,held,data);
        QueryPerformanceCounter(&end);
        if(rolling)for(unsigned i=0;i<live;i++)js_free_rt(rt,held[i]);
        printf("%u %u %u %u %llu\n",n,live,rolling,sum,(unsigned long long)(end.QuadPart-start.QuadPart)*1000000000ULL/freq.QuadPart);
    }
    JS_FreeRuntime(rt);
    return 0;
}
