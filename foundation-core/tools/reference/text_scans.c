#include "quickjs.c"
#include <windows.h>
#include <intrin.h>
#include <stdio.h>
int main(int argc,char **argv){
 if(argc!=2)return 1;
 uint32_t seed=(uint32_t)strtoul(argv[1],NULL,10);
 JSRuntime *rt=JS_NewRuntime(); if(!rt)return 1;
 JSContext *ctx=JS_NewContext(rt); if(!ctx)return 1;
 unsigned widths[]={8,17,64,1024,8192};
 uint16_t w[8192]; char b[8192]; JSValue owners[128];
 LARGE_INTEGER a,t,f; QueryPerformanceFrequency(&f);
 for(unsigned mode=0;mode<3;mode++)for(unsigned j=0;j<5;j++){
  unsigned n=widths[j];
  for(unsigned k=0;k<128;k++){
   unsigned len=n-k%3;
   int wide=mode==1||(mode==2&&(k&1));
   if(wide)for(unsigned i=0;i<len;i++)w[i]=(uint16_t)(seed+k);
   else memset(b,(unsigned char)(seed+k),len);
   owners[k]=wide?JS_NewStringUTF16(ctx,w,len):js_new_string8_len(ctx,b,len);
   if(JS_IsException(owners[k]))return 2;
   JSString *s=JS_VALUE_GET_STRING(owners[k]);
   if(s->len!=len || !!s->is_wide_char!=wide)return 3;
  }
  for(unsigned scans=1;scans<=256;scans*=4){
   size_t pos[256];
   for(unsigned i=0;i<scans;i++)pos[i]=(seed+i*2654435761u)%n;
   uint64_t hash=0;
   QueryPerformanceCounter(&a);
   for(unsigned r=0;r<4096/scans;r++){
    _ReadWriteBarrier();
    for(unsigned i=0;i<scans;i++){
     size_t idx=pos[i];
     for(unsigned k=0;k<128;k++){
      JSString *s=JS_VALUE_GET_STRING(owners[k]);
      hash=31*hash+(idx<s->len?string_get(s,(int)idx):65536);
     }
    }
   }
   QueryPerformanceCounter(&t);
   printf("%u %u %u %llu %llu\n",mode,n,scans,(unsigned long long)((t.QuadPart-a.QuadPart)*1000000000/f.QuadPart),(unsigned long long)hash);
  }
  for(unsigned k=0;k<128;k++)JS_FreeValue(ctx,owners[k]);
 }
 JS_FreeContext(ctx); JS_FreeRuntime(rt);return 0;
}
