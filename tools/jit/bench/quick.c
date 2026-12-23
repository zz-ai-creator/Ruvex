#include "quickjs.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

static long long ns(clockid_t id) {
    struct timespec t;
    clock_gettime(id, &t);
    return t.tv_sec*1000000000LL+t.tv_nsec;
}
static long mem(const char *key) {
    FILE *f=fopen("/proc/self/smaps_rollup","r");
    char line[256]; long k=0;
    while(fgets(line,sizeof line,f)) if(!strncmp(line,key,strlen(key))) {
        k=atol(line+strlen(key));break;
    }
    fclose(f);
    return k;
}
static void check(JSContext *c,JSValue v) {
    if(JS_IsException(v)) {
        JSValue e=JS_GetException(c);
        fprintf(stderr,"%s\n",JS_ToCString(c,e));
        exit(1);
    }
}
int main(int argc,char **argv) {
    if(argc!=2) return 1;
    FILE *f=fopen(argv[1],"rb");
    if(!f)return 1;
    fseek(f,0,SEEK_END);
    long len=ftell(f);
    rewind(f);
    char *src=calloc(len+1,1);
    if(fread(src,1,len,f)!=(size_t)len)return 1;
    fclose(f);
    JSRuntime *rt=JS_NewRuntime();
    JS_SetMaxStackSize(rt,4<<20);
    JSContext *c=JS_NewContext(rt);
    const char *init="var console={log:function(){}};";
    JSValue v=JS_Eval(c,init,strlen(init),"init",JS_EVAL_TYPE_GLOBAL);
    check(c,v); JS_FreeValue(c,v);
    v=JS_Eval(c,src,len,argv[1],JS_EVAL_TYPE_GLOBAL);
    check(c,v); JS_FreeValue(c,v);
    JSValue g=JS_GetGlobalObject(c), fn=JS_GetPropertyStr(c,g,"main");
    for(int i=-5;i<15+(strstr(argv[1],"kernels")!=NULL);i++) {
        long long cpu=ns(CLOCK_PROCESS_CPUTIME_ID),t=ns(CLOCK_MONOTONIC);
        v=JS_Call(c,fn,JS_UNDEFINED,0,NULL);
        t=ns(CLOCK_MONOTONIC)-t; cpu=ns(CLOCK_PROCESS_CPUTIME_ID)-cpu;
        check(c,v);
        if(i>=0 && i<15) {
            printf("%lld %lld %ld %ld ",t,cpu,mem("Rss:"),mem("Private_Dirty:"));
            if(JS_IsUndefined(v))puts("u");
            else if(JS_IsString(v)){
                int64_t n; if(JS_GetLength(c,v,&n))return 1;
                printf("s%lld\n",(long long)n);
            }else if(JS_IsNumber(v)){
                const char *s=JS_ToCString(c,v);puts(s);JS_FreeCString(c,s);
            }else return 1;
        }
        JS_FreeValue(c,v);
        if(i==-1){printf("base %ld %ld\n",mem("Rss:"),mem("Private_Dirty:"));fflush(stdout);}
    }
    JS_FreeValue(c,fn);JS_FreeValue(c,g);JS_FreeContext(c);JS_FreeRuntime(rt);free(src);
}
