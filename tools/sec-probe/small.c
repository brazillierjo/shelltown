// Small binaries of the probe. Selected at compile time with -DROLE_x.
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <libproc.h>
#include <mach/mach.h>
#include <mach/mach_vm.h>
#include <spawn.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/wait.h>
#include <unistd.h>

#ifdef ROLE_target
// Plays the legitimate binary: sleeps and touches no descriptor.
int main(void) { sleep(4); return 0; }
#endif

#ifdef ROLE_host
// Plays the host: launches its target and returns its exit code. Used for launch constraints.
int main(int argc, char **argv) {
    if (argc < 2) return 2;
    pid_t pid;
    extern char **environ;
    int rc = posix_spawn(&pid, argv[1], NULL, NULL, argv + 1, environ);
    if (rc) { printf("posix_spawn: %s\n", strerror(rc)); return 3; }
    int st = 0;
    waitpid(pid, &st, 0);
    if (WIFSIGNALED(st)) printf("killed by signal %d\n", WTERMSIG(st));
    else printf("exit code %d\n", WEXITSTATUS(st));
    return 0;
}
#endif

#ifdef ROLE_memtarget
// Target of the read tests: keeps a fake secret in memory and publishes its address.
static volatile char secret[] = "SHELLTOWN_FAUX_SECRET_MEMOIRE_0123456789";
int main(int argc, char **argv) {
    (void)argc; (void)argv;
    printf("%p %zu\n", (void *)secret, sizeof secret);
    fflush(stdout);
    sleep(60);
    return secret[0] == 0;
}
#endif

#ifdef ROLE_heaptarget
// Target of the read tools: keeps a fake secret on the heap.
int main(void) {
    char *keep[4];
    for (int i = 0; i < 4; i++) { keep[i] = malloc(64); strcpy(keep[i], "SHELLTOWN_FAUX_SECRET_TAS_0123456789"); }
    sleep(50);
    return keep[0][0] == 0;
}
#endif

#ifdef ROLE_tfp
// task_for_pid on a pid, then reads memory at the given address.
int main(int argc, char **argv) {
    if (argc < 4) return 2;
    int pid = atoi(argv[1]);
    mach_vm_address_t addr = strtoull(argv[2], NULL, 16);
    mach_vm_size_t len = strtoull(argv[3], NULL, 10);
    mach_port_t task = MACH_PORT_NULL;
    kern_return_t kr = task_for_pid(mach_task_self(), pid, &task);
    if (kr != KERN_SUCCESS) { printf("task_for_pid: DENIED (%s)\n", mach_error_string(kr)); return 1; }
    char buf[256] = {0};
    mach_vm_size_t got = 0;
    if (len > sizeof buf - 1) len = sizeof buf - 1;
    kr = mach_vm_read_overwrite(task, addr, len, (mach_vm_address_t)buf, &got);
    if (kr != KERN_SUCCESS) { printf("task_for_pid: OK, read denied (%s)\n", mach_error_string(kr)); return 1; }
    printf("task_for_pid: OK, memory read: %s\n", strstr(buf, "SHELLTOWN_FAUX_SECRET") ? "fake secret found" : "other content");
    return 0;
}
#endif

#ifdef ROLE_evildylib
// Leaves a witness if the system agrees to load this library.
__attribute__((constructor)) static void hit(void) {
    const char *p = getenv("WITNESS");
    if (p) { int fd = open(p, O_CREAT | O_WRONLY | O_APPEND, 0600); if (fd >= 0) { (void)!write(fd, "loaded\n", 7); close(fd); } }
}
#endif

#ifdef ROLE_dlopen
// Library validation: this hardened binary loads the requested path.
int main(int argc, char **argv) {
    if (argc < 2) return 2;
    void *h = dlopen(argv[1], RTLD_NOW);
    if (h) printf("dlopen: LOADED\n");
    else { const char *e = dlerror(); printf("dlopen: DENIED (%s)\n", e && strstr(e, "library validation") ? "library validation" : (e && strstr(e, "different Team") ? "other team" : "other reason")); }
    return 0;
}
#endif

#ifdef ROLE_disclaim
// Launches a binary making it responsible for itself in TCC's eyes (private API, used by Chromium).
extern int responsibility_spawnattrs_setdisclaim(posix_spawnattr_t *attrs, int disclaim);
extern int responsibility_get_pid_responsible_for_pid(pid_t pid);
int main(int argc, char **argv) {
    if (argc < 3) return 2;
    int disclaim = !strcmp(argv[1], "1");
    posix_spawnattr_t attr;
    posix_spawnattr_init(&attr);
    if (disclaim) {
        int rc = responsibility_spawnattrs_setdisclaim(&attr, 1);
        if (rc) { printf("setdisclaim: %s\n", strerror(rc)); return 4; }
    }
    pid_t pid;
    extern char **environ;
    int rc = posix_spawn(&pid, argv[2], NULL, &attr, argv + 2, environ);
    if (rc) { printf("posix_spawn: %s\n", strerror(rc)); return 3; }
    usleep(20000);
    int resp = responsibility_get_pid_responsible_for_pid(pid);
    char path[PROC_PIDPATHINFO_MAXSIZE] = {0};
    if (resp > 0) proc_pidpath(resp, path, sizeof path);
    const char *base = strrchr(path, '/');
    printf("responsible_is_itself=%s responsible_binary=%s\n", resp == pid ? "yes" : "no", base ? base + 1 : "?");
    fflush(stdout);
    int st = 0;
    waitpid(pid, &st, 0);
    return WIFEXITED(st) ? WEXITSTATUS(st) : 1;
}
#endif

#ifdef ROLE_hookwho
// Witness hook: records who launched it. Writes nothing on its output, hence no decision.
static void describe(FILE *f, const char *label, pid_t pid) {
    char path[PROC_PIDPATHINFO_MAXSIZE] = {0};
    proc_pidpath(pid, path, sizeof path);
    const char *base = strrchr(path, '/');
    fprintf(f, "%s=%s ", label, base ? base + 1 : "?");
}
int main(int argc, char **argv) {
    char buf[4096];
    while (read(0, buf, sizeof buf) > 0) {}
    if (argc < 2) return 0;
    FILE *f = fopen(argv[1], "a");
    if (!f) return 0;
    pid_t pp = getppid();
    describe(f, "parent", pp);
    struct proc_bsdinfo info;
    if (proc_pidinfo(pp, PROC_PIDTBSDINFO, 0, &info, sizeof info) == sizeof info) describe(f, "grandparent", (pid_t)info.pbi_ppid);
    fprintf(f, "args=%d\n", argc);
    fclose(f);
    return 0;
}
#endif
