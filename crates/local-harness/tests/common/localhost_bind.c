/* Process-local behavior adapter for the pinned, trusted Agave fixture.
 * This is not an OS sandbox against arbitrary code or direct syscalls.
 * Only the owned fixture child receives the platform preload. */
#if defined(__linux__)
#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#elif !defined(__APPLE__)
#error FP052_UNSUPPORTED_PLATFORM
#endif
#include <arpa/inet.h>
#include <errno.h>
#include <pthread.h>
#include <stdbool.h>
#include <string.h>
#include <sys/socket.h>
#include <unistd.h>

#if defined(__linux__)
#include <dlfcn.h>
typedef int (*bind_fn)(int, const struct sockaddr *, socklen_t);
typedef int (*listen_fn)(int, int);
typedef ssize_t (*sendto_fn)(int, const void *, size_t, int, const struct sockaddr *, socklen_t);
typedef ssize_t (*sendmsg_fn)(int, const struct msghdr *, int);
typedef int (*sendmmsg_fn)(int, struct mmsghdr *, unsigned int, int);
static bind_fn original_bind, original_connect;
static listen_fn original_listen;
static sendto_fn original_sendto;
static sendmsg_fn original_sendmsg;
static sendmmsg_fn original_sendmmsg;
static pthread_once_t originals_once = PTHREAD_ONCE_INIT;
static bool originals_ready;
static void resolve_originals(void) {
    bool ok=true;
#define RESOLVE(name, type) do { \
    (void)dlerror(); \
    original_##name=(type)dlsym(RTLD_NEXT, #name); \
    const char *error=dlerror(); \
    if(error || !original_##name) ok=false; \
} while(0)
    RESOLVE(bind,bind_fn); RESOLVE(listen,listen_fn); RESOLVE(connect,bind_fn);
    RESOLVE(sendto,sendto_fn); RESOLVE(sendmsg,sendmsg_fn); RESOLVE(sendmmsg,sendmmsg_fn);
#undef RESOLVE
    originals_ready=ok;
}
static int ensure_originals(void) {
    if(pthread_once(&originals_once,resolve_originals) || !originals_ready) {
        errno=ENOSYS; return -1;
    }
    return 0;
}
#else
#define original_bind bind
#define original_listen listen
#define original_connect connect
#define original_sendto sendto
#define original_sendmsg sendmsg
static int ensure_originals(void) { return 0; }
#endif

static pthread_mutex_t binding = PTHREAD_MUTEX_INITIALIZER;
#if defined(__APPLE__)
#define INTERPOSE(replacement, original) \
    __attribute__((used)) static struct { const void *newfn; const void *oldfn; } \
    replace_##original __attribute__((section("__DATA,__interpose"))) = \
    { (const void *)(unsigned long)&replacement, (const void *)(unsigned long)&original }
#endif

static int normalized(const struct sockaddr *addr, socklen_t len, struct sockaddr_storage *out,
                      bool allow_any) {
    if (!addr || len < sizeof(struct sockaddr)) { errno=EINVAL; return -1; }
    memset(out,0,sizeof(*out));
    if (addr->sa_family==AF_INET) {
        if(len!=sizeof(struct sockaddr_in)) {errno=EINVAL;return -1;}
        struct sockaddr_in a;memcpy(&a,addr,sizeof(a));
#if defined(__APPLE__)
        if(a.sin_len && a.sin_len!=sizeof(a)) {errno=EINVAL;return -1;}
        a.sin_len=sizeof(a);
#endif
        if(allow_any && a.sin_addr.s_addr==htonl(INADDR_ANY)) a.sin_addr.s_addr=htonl(INADDR_LOOPBACK);
        if(a.sin_addr.s_addr!=htonl(INADDR_LOOPBACK)) {errno=EPERM;return -1;}
        memcpy(out,&a,sizeof(a));return AF_INET;
    }
    if(addr->sa_family==AF_INET6) {
        if(len!=sizeof(struct sockaddr_in6)) {errno=EINVAL;return -1;}
        struct sockaddr_in6 a;memcpy(&a,addr,sizeof(a));
#if defined(__APPLE__)
        if(a.sin6_len && a.sin6_len!=sizeof(a)) {errno=EINVAL;return -1;}
        a.sin6_len=sizeof(a);
#endif
        if(a.sin6_scope_id||a.sin6_flowinfo) {errno=EPERM;return -1;}
        if(allow_any && IN6_IS_ADDR_UNSPECIFIED(&a.sin6_addr)) a.sin6_addr=in6addr_loopback;
        if(!IN6_IS_ADDR_LOOPBACK(&a.sin6_addr)) {errno=EPERM;return -1;}
        memcpy(out,&a,sizeof(a));return AF_INET6;
    }
    errno=EAFNOSUPPORT;return -1;
}
static int prepare(int fd) {
    struct sockaddr_storage addr={0};socklen_t len=sizeof(addr);
    if(getsockname(fd,(struct sockaddr *)&addr,&len)) return -1;
    if(addr.ss_family==AF_UNIX) return 0;
    int type=0;socklen_t tlen=sizeof(type);
    if(getsockopt(fd,SOL_SOCKET,SO_TYPE,&type,&tlen)) return -1;
    if(type!=SOCK_STREAM && type!=SOCK_DGRAM) {errno=EPERM;return -1;}
    bool unbound=false;
    if(addr.ss_family==AF_INET) {
        struct sockaddr_in *a=(void *)&addr;
        unbound=a->sin_port==0;
        if(!unbound && a->sin_addr.s_addr!=htonl(INADDR_LOOPBACK)) {errno=EPERM;return -1;}
        a->sin_addr.s_addr=htonl(INADDR_LOOPBACK);len=sizeof(*a);
    } else if(addr.ss_family==AF_INET6) {
        struct sockaddr_in6 *a=(void *)&addr;
        unbound=a->sin6_port==0;
        if(a->sin6_scope_id||a->sin6_flowinfo||(!unbound&&!IN6_IS_ADDR_LOOPBACK(&a->sin6_addr))) {errno=EPERM;return -1;}
        a->sin6_addr=in6addr_loopback;len=sizeof(*a);
    } else {errno=EAFNOSUPPORT;return -1;}
    return unbound ? original_bind(fd,(struct sockaddr *)&addr,len) : 0;
}
static int local_destination(const struct sockaddr *addr, socklen_t len) {
    if(!addr || len<sizeof(struct sockaddr)) {errno=EINVAL;return -1;}
    if(addr->sa_family==AF_UNIX) return 0;
    struct sockaddr_storage out;return normalized(addr,len,&out,false)<0 ? -1 : 0;
}
static int fixture_bind(int fd, const struct sockaddr *addr, socklen_t len) {
    if(ensure_originals()<0) return -1;
    if(addr && len>=sizeof(struct sockaddr) && addr->sa_family==AF_UNIX) return original_bind(fd,addr,len);
    struct sockaddr_storage local;if(normalized(addr,len,&local,true)<0) return -1;
    pthread_mutex_lock(&binding);
    int result=original_bind(fd,(struct sockaddr *)&local,len),saved=errno;
    pthread_mutex_unlock(&binding);errno=saved;return result;
}
static int fixture_listen(int fd,int backlog) {
    if(ensure_originals()<0) return -1;
    pthread_mutex_lock(&binding);int result=prepare(fd),saved=errno;
    pthread_mutex_unlock(&binding);if(result<0){errno=saved;return -1;}
    return original_listen(fd,backlog);
}
static int fixture_connect(int fd,const struct sockaddr *addr,socklen_t len) {
    if(ensure_originals()<0) return -1;
    if(local_destination(addr,len)<0) return -1;
    pthread_mutex_lock(&binding);int result=prepare(fd),saved=errno;
    pthread_mutex_unlock(&binding);if(result<0){errno=saved;return -1;}
    return original_connect(fd,addr,len);
}
static ssize_t fixture_sendto(int fd,const void *data,size_t size,int flags,
                              const struct sockaddr *addr,socklen_t len) {
    if(ensure_originals()<0) return -1;
    if(addr && local_destination(addr,len)<0) return -1;
    pthread_mutex_lock(&binding);int result=prepare(fd),saved=errno;
    pthread_mutex_unlock(&binding);if(result<0){errno=saved;return -1;}
    return original_sendto(fd,data,size,flags,addr,len);
}
static ssize_t fixture_sendmsg(int fd,const struct msghdr *msg,int flags) {
    if(ensure_originals()<0) return -1;
    if(!msg) {errno=EINVAL;return -1;}
    if(msg->msg_name && local_destination(msg->msg_name,msg->msg_namelen)<0) return -1;
    pthread_mutex_lock(&binding);int result=prepare(fd),saved=errno;
    pthread_mutex_unlock(&binding);if(result<0){errno=saved;return -1;}
    return original_sendmsg(fd,msg,flags);
}
#if defined(__APPLE__)
INTERPOSE(fixture_bind,bind);
INTERPOSE(fixture_listen,listen);
INTERPOSE(fixture_connect,connect);
INTERPOSE(fixture_sendto,sendto);
INTERPOSE(fixture_sendmsg,sendmsg);
#else
int bind(int fd,const struct sockaddr *addr,socklen_t len) { return fixture_bind(fd,addr,len); }
int listen(int fd,int backlog) { return fixture_listen(fd,backlog); }
int connect(int fd,const struct sockaddr *addr,socklen_t len) { return fixture_connect(fd,addr,len); }
ssize_t sendto(int fd,const void *data,size_t size,int flags,const struct sockaddr *addr,socklen_t len) {
    return fixture_sendto(fd,data,size,flags,addr,len);
}
ssize_t sendmsg(int fd,const struct msghdr *msg,int flags) { return fixture_sendmsg(fd,msg,flags); }
int sendmmsg(int fd,struct mmsghdr *messages,unsigned int vlen,int flags) {
    if(ensure_originals()<0) return -1;
    // Linux caps vlen at UIO_MAXIOV (1024). Validate the whole effective
    // batch before prepare can bind or libc can transmit even its first row.
    if(!vlen) return original_sendmmsg(fd,messages,vlen,flags);
    if(!messages) { errno=EINVAL; return -1; }
    unsigned int count=vlen<1024 ? vlen : 1024;
    for(unsigned int i=0;i<count;++i) {
        const struct msghdr *msg=&messages[i].msg_hdr;
        if(msg->msg_name && local_destination(msg->msg_name,msg->msg_namelen)<0) return -1;
    }
    pthread_mutex_lock(&binding);int result=prepare(fd),saved=errno;
    pthread_mutex_unlock(&binding);if(result<0){errno=saved;return -1;}
    return original_sendmmsg(fd,messages,vlen,flags);
}
#endif
