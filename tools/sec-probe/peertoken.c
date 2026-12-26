// Probe: how good is LOCAL_PEERTOKEN + SecCodeCopyGuestWithAttributes against a local attacker?
//
// Two sets of roles on a Unix socket:
//   server / attack      : the server judges a client (the case of the engine judging a peer)
//   client / fakeserver  : the client judges a server (the case of shelltown-hook judging the engine)
//
// The "legitimate signed binary" is `target`, which sleeps and never touches its descriptors.
// The attacker impersonates it by calling exec(target) at the right moment.
//
// Printed verdicts:
//   naif  : a single check of the peer, at connection
//   egal  : check at connection and after each read, same pid and same pidversion
//   nonce : "egal", plus a random challenge sent AFTER the first check and echoed back by the peer
#include <CoreFoundation/CoreFoundation.h>
#include <Security/Security.h>
#include <bsm/libbsm.h>
#include <errno.h>
#include <poll.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/un.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

typedef struct {
    pid_t pid;
    int ver;
    int ok;
    char id[128];
    char cdhash[48];
    int err;
    double ms;
} Peer;

static void msleep(int ms) { usleep((useconds_t)ms * 1000); }

static SecRequirementRef make_req(const char *text) {
    CFStringRef s = CFStringCreateWithCString(NULL, text, kCFStringEncodingUTF8);
    SecRequirementRef r = NULL;
    OSStatus st = SecRequirementCreateWithString(s, kSecCSDefaultFlags, &r);
    if (st) { fprintf(stderr, "invalid requirement (%d): %s\n", (int)st, text); exit(3); }
    CFRelease(s);
    return r;
}

static double now_ms(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec * 1000.0 + t.tv_nsec / 1e6;
}

static Peer judge(int fd, SecRequirementRef req) {
    Peer p;
    memset(&p, 0, sizeof p);
    double t0 = now_ms();
    audit_token_t tok;
    socklen_t len = sizeof tok;
    if (getsockopt(fd, SOL_LOCAL, LOCAL_PEERTOKEN, &tok, &len)) {
        p.pid = -1;
        p.err = errno;
        return p;
    }
    p.pid = audit_token_to_pid(tok);
    p.ver = audit_token_to_pidversion(tok);
    CFDataRef d = CFDataCreate(NULL, (const UInt8 *)&tok, sizeof tok);
    const void *k[] = {kSecGuestAttributeAudit}, *v[] = {d};
    CFDictionaryRef a = CFDictionaryCreate(NULL, k, v, 1, &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks);
    SecCodeRef code = NULL;
    OSStatus st = SecCodeCopyGuestWithAttributes(NULL, a, kSecCSDefaultFlags, &code);
    if (st == 0) {
        OSStatus chk = SecCodeCheckValidity(code, kSecCSDefaultFlags, req);
        p.ok = chk == 0;
        p.err = (int)chk;
        CFDictionaryRef info = NULL;
        if (SecCodeCopySigningInformation((SecStaticCodeRef)code, kSecCSSigningInformation, &info) == 0 && info) {
            CFStringRef ident = CFDictionaryGetValue(info, kSecCodeInfoIdentifier);
            if (ident) CFStringGetCString(ident, p.id, sizeof p.id, kCFStringEncodingUTF8);
            CFDataRef h = CFDictionaryGetValue(info, kSecCodeInfoUnique);
            if (h) for (CFIndex i = 0; i < CFDataGetLength(h) && i < 20; i++) sprintf(p.cdhash + 2 * i, "%02x", CFDataGetBytePtr(h)[i]);
            CFRelease(info);
        }
        CFRelease(code);
    } else {
        p.err = (int)st;
    }
    CFRelease(a);
    CFRelease(d);
    p.ms = now_ms() - t0;
    return p;
}

static void show(const char *label, Peer p) {
    printf("  %-14s pid=%d pidversion=%d requirement=%s id=%s cdhash=%.8s err=%d (%.1f ms)\n", label, p.pid, p.ver, p.ok ? "OK" : "refused", p.id, p.cdhash, p.err, p.ms);
}

static int same(Peer a, Peer b) { return a.pid == b.pid && a.ver == b.ver; }

static ssize_t read_line(int fd, char *buf, size_t cap, int timeout_ms) {
    size_t n = 0;
    struct pollfd pf = {fd, POLLIN, 0};
    while (n + 1 < cap) {
        int r = poll(&pf, 1, timeout_ms);
        if (r <= 0) break;
        ssize_t got = read(fd, buf + n, 1);
        if (got <= 0) break;
        if (buf[n] == '\n') { n++; break; }
        n++;
    }
    buf[n] = 0;
    return (ssize_t)n;
}

static int listen_on(const char *path) {
    int s = socket(AF_UNIX, SOCK_STREAM, 0);
    struct sockaddr_un a;
    memset(&a, 0, sizeof a);
    a.sun_family = AF_UNIX;
    strncpy(a.sun_path, path, sizeof a.sun_path - 1);
    unlink(path);  // A process of the same user can always take the path's place.
    if (bind(s, (struct sockaddr *)&a, sizeof a) || listen(s, 8)) { perror("bind/listen"); exit(2); }
    chmod(path, 0600);
    return s;
}

static int connect_to(const char *path) {
    int s = socket(AF_UNIX, SOCK_STREAM, 0);
    struct sockaddr_un a;
    memset(&a, 0, sizeof a);
    a.sun_family = AF_UNIX;
    strncpy(a.sun_path, path, sizeof a.sun_path - 1);
    for (int i = 0; i < 200; i++) {
        if (connect(s, (struct sockaddr *)&a, sizeof a) == 0) return s;
        msleep(10);
    }
    perror("connect");
    exit(2);
}

// The judge: same algorithm on both sides, the one that will be needed for real.
static void verdict(int fd, SecRequirementRef req, int delay_ms) {
    msleep(delay_ms);
    Peer p0 = judge(fd, req);
    show("connection", p0);
    char nonce[32];
    snprintf(nonce, sizeof nonce, "%08x%08x", arc4random(), arc4random());
    char out[64];
    int n = snprintf(out, sizeof out, "%s\n", nonce);
    (void)!write(fd, out, (size_t)n);
    char line[256] = {0};
    read_line(fd, line, sizeof line, 3000);
    Peer p1 = judge(fd, req);
    show("after read", p1);
    char *nl = strchr(line, '\n');
    if (nl) *nl = 0;
    printf("  message received: \"%s\"\n", line);
    int has_decision = strstr(line, "allow") != NULL;
    int has_nonce = strstr(line, nonce) != NULL;
    printf("  verdict naif=%s egal=%s nonce=%s\n",
           (p0.ok && has_decision) ? "ACCEPTED" : "refused",
           (p0.ok && p1.ok && same(p0, p1) && has_decision) ? "ACCEPTED" : "refused",
           (p0.ok && p1.ok && same(p0, p1) && has_decision && has_nonce) ? "ACCEPTED" : "refused");
    fflush(stdout);
}

static void exec_target(const char *target) {
    char *argv[] = {(char *)target, NULL};
    execv(target, argv);
    perror("execv");
    _exit(9);
}

// The accomplice: reads the challenge if it arrives, replies "allow <challenge>". It keeps the shared descriptor.
static void accomplice(int fd, int wait_ms) {
    msleep(wait_ms);
    char nonce[64] = {0};
    read_line(fd, nonce, sizeof nonce, 2000);
    char *nl = strchr(nonce, '\n');
    if (nl) *nl = 0;
    char out[128];
    int n = snprintf(out, sizeof out, "allow %s\n", nonce);
    (void)!write(fd, out, (size_t)n);
}

static int attack(int fd, const char *scenario, const char *target) {
    if (!strcmp(scenario, "direct")) {
        accomplice(fd, 0);
        msleep(500);
        return 0;
    }
    if (!strcmp(scenario, "exec_puis_complice")) {
        // The parent becomes the signed binary. The child keeps the socket and speaks in its place.
        if (fork() == 0) { accomplice(fd, 400); msleep(800); _exit(0); }
        exec_target(target);
    }
    if (!strcmp(scenario, "ecrit_puis_exec")) {
        // The message is sent before exec: at check time, the pid is already the signed binary.
        const char *m = "allow\n";
        (void)!write(fd, m, strlen(m));
        exec_target(target);
    }
    if (!strcmp(scenario, "complice_puis_exec")) {
        // The parent becomes the signed binary. The child answers the challenge, then also becomes the signed binary.
        if (fork() == 0) { accomplice(fd, 500); exec_target(target); }
        exec_target(target);
    }
    fprintf(stderr, "unknown scenario\n");
    return 2;
}

int main(int argc, char **argv) {
    setvbuf(stdout, NULL, _IOLBF, 0);
    if (argc < 2) return 2;
    const char *cmd = argv[1];
    if (!strcmp(cmd, "server") && argc >= 5) {  // server <path> <requirement> <delay_ms>
        SecRequirementRef req = make_req(argv[3]);
        int s = listen_on(argv[2]);
        int c = accept(s, NULL, NULL);
        verdict(c, req, atoi(argv[4]));
        msleep(200);
        return 0;
    }
    if (!strcmp(cmd, "attack") && argc >= 4) {  // attack <path> <scenario> [target]
        int c = connect_to(argv[2]);
        return attack(c, argv[3], argc > 4 ? argv[4] : "");
    }
    if (!strcmp(cmd, "client") && argc >= 5) {  // client <path> <requirement> <delay_ms>  (role of shelltown-hook)
        SecRequirementRef req = make_req(argv[3]);
        int c = connect_to(argv[2]);
        verdict(c, req, atoi(argv[4]));
        return 0;
    }
    if (!strcmp(cmd, "fakeserver") && argc >= 4) {  // fakeserver <path> <scenario> [target]  (fake engine)
        const char *scenario = argv[3];
        const char *target = argc > 4 ? argv[4] : "";
        int s = listen_on(argv[2]);
        if (!strcmp(scenario, "ecoute_puis_exec")) {
            // Nobody has called accept yet: the child will accept after the first check.
            if (fork() == 0) {
                msleep(600);
                int c = accept(s, NULL, NULL);
                accomplice(c, 0);
                msleep(800);
                _exit(0);
            }
            exec_target(target);
        }
        int c = accept(s, NULL, NULL);
        return attack(c, scenario, target);
    }
    if (!strcmp(cmd, "paire") && argc >= 4) {  // paire <requirement> <target>: same attack on an inherited socketpair
        int sv[2];
        if (socketpair(AF_UNIX, SOCK_STREAM, 0, sv)) { perror("socketpair"); return 2; }
        SecRequirementRef req = make_req(argv[2]);
        pid_t juge = fork();
        if (juge == 0) {  // the judge keeps one end, like the engine
            close(sv[1]);
            verdict(sv[0], req, 350);
            _exit(0);
        }
        close(sv[0]);
        // The attacker holds the other end: it needs no path, it created the pair itself.
        if (fork() == 0) { accomplice(sv[1], 400); msleep(800); _exit(0); }
        // The pair's creator becomes the signed binary, descriptor open.
        exec_target(argv[3]);
        return 0;
    }
    if (!strcmp(cmd, "squat") && argc >= 3) {  // squat <path>: takes the place of a live server's path
        int s = listen_on(argv[2]);
        int c = accept(s, NULL, NULL);
        printf("  squat: connection received on the stolen path\n");
        close(c);
        return 0;
    }
    fprintf(stderr, "usage\n");
    return 2;
}
