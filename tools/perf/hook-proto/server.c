// Fake engine for the measurement prototype: accepts, reads a line, replies, closes. Exits by itself after 120 s.
#include <stdio.h>
#include <string.h>
#include <unistd.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <sys/stat.h>
int main(int argc,char**argv){
  const char*path=argv[1]; unlink(path);
  int s=socket(AF_UNIX,SOCK_STREAM,0); struct sockaddr_un a; memset(&a,0,sizeof a); a.sun_family=AF_UNIX; strncpy(a.sun_path,path,sizeof a.sun_path-1);
  bind(s,(struct sockaddr*)&a,sizeof a); chmod(path,0600); listen(s,64);
  alarm(120);
  for(;;){int c=accept(s,NULL,NULL); if(c<0)continue; char b[70000]; ssize_t n=read(c,b,sizeof b); (void)n; write(c,"{\"ok\":true}\n",12); close(c);}
}
