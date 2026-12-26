// Measurement prototype, never shipped: see bench.py. Does neither the challenge, nor the cdhash, nor the post-read check of the real hook.
// Test: cost of a minimal native hook. Reads standard input, connects to a Unix socket,
// (optionally) verifies the server's signature via the audit token, sends a line, reads a line, exits.
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <sys/ucred.h>
#include <bsm/libbsm.h>
#include <CoreFoundation/CoreFoundation.h>
#include <Security/Security.h>
int main(int argc,char**argv){
  const char*path=argv[1]; int verify=argc>2 && strcmp(argv[2],"verify")==0;
  const char*req=argc>3?argv[3]:NULL;
  char buf[65536]; ssize_t n=read(0,buf,sizeof buf-1); if(n<0)n=0;
  int s=socket(AF_UNIX,SOCK_STREAM,0); struct sockaddr_un a; memset(&a,0,sizeof a); a.sun_family=AF_UNIX; strncpy(a.sun_path,path,sizeof a.sun_path-1);
  if(connect(s,(struct sockaddr*)&a,sizeof a)!=0){return 0;}
  if(verify){
    audit_token_t tok; socklen_t l=sizeof tok;
    if(getsockopt(s,SOL_LOCAL,LOCAL_PEERTOKEN,&tok,&l)!=0){return 0;}
    CFDataRef d=CFDataCreate(NULL,(const UInt8*)&tok,sizeof tok);
    const void*k[]={kSecGuestAttributeAudit}; const void*v[]={d};
    CFDictionaryRef at=CFDictionaryCreate(NULL,k,v,1,&kCFTypeDictionaryKeyCallBacks,&kCFTypeDictionaryValueCallBacks);
    SecCodeRef code=NULL; OSStatus st=SecCodeCopyGuestWithAttributes(NULL,at,kSecCSDefaultFlags,&code);
    if(st!=errSecSuccess){fprintf(stderr,"guest %d\n",(int)st);return 0;}
    SecRequirementRef r=NULL;
    if(req){CFStringRef rs=CFStringCreateWithCString(NULL,req,kCFStringEncodingUTF8); st=SecRequirementCreateWithString(rs,kSecCSDefaultFlags,&r); if(st!=errSecSuccess){fprintf(stderr,"req %d\n",(int)st);return 0;}}
    st=SecCodeCheckValidity(code,kSecCSDefaultFlags,r);
    if(st!=errSecSuccess){fprintf(stderr,"valid %d\n",(int)st);return 0;}
  }
  write(s,buf,n); write(s,"\n",1);
  char rd[4096]; (void)read(s,rd,sizeof rd);
  return 0;
}
