/* Behavioral controls for the pinned validator's imported socket entrypoints.
 * No external destination, wallet, provider or agent credential is used. */
#if defined(__linux__)
#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#elif !defined(__APPLE__)
#error FP052_UNSUPPORTED_PLATFORM
#endif
#include <arpa/inet.h>
#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/uio.h>
#include <unistd.h>
static int cases, failures;
static void check(int ok) { ++cases; if (!ok) ++failures; }
static int literal(int fd, int family) {
    struct sockaddr_storage s = {0}; socklen_t n=sizeof(s);
    if (getsockname(fd,(struct sockaddr *)&s,&n)) return 0;
    if (family==AF_INET) return ((struct sockaddr_in *)&s)->sin_addr.s_addr==htonl(INADDR_LOOPBACK);
    return IN6_IS_ADDR_LOOPBACK(&((struct sockaddr_in6 *)&s)->sin6_addr);
}
static socklen_t address(int family, struct sockaddr_storage *s, int loop, unsigned short port) {
    memset(s,0,sizeof(*s));
    if (family==AF_INET) {
        struct sockaddr_in *a=(void *)s;
#if defined(__APPLE__)
        a->sin_len=sizeof(*a);
#endif
        a->sin_family=family;
        a->sin_addr.s_addr=htonl(loop ? INADDR_LOOPBACK : INADDR_ANY);a->sin_port=htons(port);return sizeof(*a);
    }
    struct sockaddr_in6 *a=(void *)s;
#if defined(__APPLE__)
    a->sin6_len=sizeof(*a);
#endif
    a->sin6_family=family;
    a->sin6_addr=loop ? in6addr_loopback : in6addr_any;a->sin6_port=htons(port);return sizeof(*a);
}
static void family_controls(int family) {
    struct sockaddr_storage addr; socklen_t n=address(family,&addr,0,0);
    for(int type=SOCK_STREAM;type<=SOCK_DGRAM;++type) {
        int fd=socket(family,type,0);check(fd>=0);
        if(fd<0) continue;
        check(bind(fd,(void *)&addr,n)==0);check(literal(fd,family));close(fd);
    }
    int zero=socket(family,SOCK_DGRAM,0);n=address(family,&addr,1,0);
#if defined(__APPLE__)
    if(family==AF_INET) ((struct sockaddr_in *)&addr)->sin_len=0;
    else ((struct sockaddr_in6 *)&addr)->sin6_len=0;
#endif
    check(zero>=0);check(bind(zero,(void *)&addr,n)==0);check(literal(zero,family));close(zero);
    int malformed=socket(family,SOCK_DGRAM,0);
#if defined(__APPLE__)
    if(family==AF_INET) ((struct sockaddr_in *)&addr)->sin_len=1;
    else ((struct sockaddr_in6 *)&addr)->sin6_len=1;
#else
    --n; // Linux has no sin_len: reject a truncated explicit socklen instead.
#endif
    errno=0;check(bind(malformed,(void *)&addr,n)==-1 && errno==EINVAL);close(malformed);
    int fd=socket(family,SOCK_STREAM,0);check(fd>=0);
    if(fd>=0) {check(listen(fd,1)==0);check(literal(fd,family));close(fd);}
    int receiver=socket(family,SOCK_DGRAM,0);n=address(family,&addr,1,0);
    check(receiver>=0 && bind(receiver,(void *)&addr,n)==0);
    if(receiver>=0) {
        n=sizeof(addr);check(getsockname(receiver,(void *)&addr,&n)==0);
        for(int mode=0;mode<2;++mode) {
            fd=socket(family,SOCK_DGRAM,0);check(fd>=0);if(fd<0) continue;
            if(mode==0) check(sendto(fd,"x",1,0,(void *)&addr,n)==1);
            else {struct iovec iov={(void *)"x",1};struct msghdr msg={0};
                msg.msg_name=&addr;msg.msg_namelen=n;msg.msg_iov=&iov;msg.msg_iovlen=1;
                check(sendmsg(fd,&msg,0)==1);}
            check(literal(fd,family));close(fd);
        }
        fd=socket(family,SOCK_DGRAM,0);check(fd>=0);
        if(fd>=0) {
            check(connect(fd,(void *)&addr,n)==0);check(literal(fd,family));
            check(send(fd,"x",1,0)==1);check(write(fd,"x",1)==1);
            struct iovec iov={(void *)"x",1};check(writev(fd,&iov,1)==1);check(literal(fd,family));close(fd);
        }
#if defined(__linux__)
        // Earlier sendto/sendmsg/send/write/writev controls leave five rows.
        char byte;
        while(recv(receiver,&byte,1,MSG_DONTWAIT)==1) {}
        struct iovec batch_iov[2]={{(void *)"a",1},{(void *)"b",1}};
        struct mmsghdr batch[2]={0};
        for(int i=0;i<2;++i) {
            batch[i].msg_hdr.msg_name=&addr;batch[i].msg_hdr.msg_namelen=n;
            batch[i].msg_hdr.msg_iov=&batch_iov[i];batch[i].msg_hdr.msg_iovlen=1;
        }
        fd=socket(family,SOCK_DGRAM,0);check(fd>=0);
        check(sendmmsg(fd,batch,2,0)==2);
        check(batch[0].msg_len==1);check(batch[1].msg_len==1);
        check(literal(fd,family));
        int first=recv(receiver,&byte,1,MSG_DONTWAIT),second=recv(receiver,&byte,1,MSG_DONTWAIT);
        check(first==1 && second==1);close(fd);
        struct sockaddr_storage other=addr;
        if(family==AF_INET) ((struct sockaddr_in *)&other)->sin_addr.s_addr=htonl(0x7f000002u);
        else { // IPv4-mapped loopback stays host-local even without the adapter.
            struct in6_addr *a=&((struct sockaddr_in6 *)&other)->sin6_addr;
            memset(a,0,sizeof(*a));a->s6_addr[10]=255;a->s6_addr[11]=255;
            a->s6_addr[12]=127;a->s6_addr[15]=1;
        }
        batch[1].msg_hdr.msg_name=&other;
        batch[0].msg_len=71;batch[1].msg_len=73;
        fd=socket(family,SOCK_DGRAM,0);check(fd>=0);
        errno=0;check(sendmmsg(fd,batch,2,0)==-1 && errno==EPERM);
        struct sockaddr_storage source={0};socklen_t source_len=sizeof(source);
        int named=getsockname(fd,(void *)&source,&source_len);
        unsigned short source_port=family==AF_INET ? ((struct sockaddr_in *)&source)->sin_port : ((struct sockaddr_in6 *)&source)->sin6_port;
        check(named==0 && source_port==0 && !literal(fd,family));
        errno=0;check(recv(receiver,&byte,1,MSG_DONTWAIT)==-1 && (errno==EAGAIN || errno==EWOULDBLOCK));
        check(batch[0].msg_len==71 && batch[1].msg_len==73);close(fd);
        fd=socket(family,SOCK_DGRAM,0);check(fd>=0);
        check(connect(fd,(void *)&addr,n)==0);
        for(int i=0;i<2;++i) {batch[i].msg_hdr.msg_name=NULL;batch[i].msg_hdr.msg_namelen=0;}
        check(sendmmsg(fd,batch,2,0)==2);
        first=recv(receiver,&byte,1,MSG_DONTWAIT);second=recv(receiver,&byte,1,MSG_DONTWAIT);
        check(first==1 && second==1);check(literal(fd,family));close(fd);
#endif
        close(receiver);
    }
    fd=socket(family,SOCK_DGRAM,0);n=address(family,&addr,1,0);
    if(family==AF_INET) ((struct sockaddr_in *)&addr)->sin_addr.s_addr=htonl(0x7f000002u);
    else ((struct sockaddr_in6 *)&addr)->sin6_addr.s6_addr[15]=2;
    errno=0;check(bind(fd,(void *)&addr,n)==-1 && errno==EPERM);close(fd);
}
int main(void) {
    family_controls(AF_INET);family_controls(AF_INET6);
    printf("{\"cases\":%d,\"failures\":%d}\n",cases,failures);
    return failures ? 1 : 0;
}
