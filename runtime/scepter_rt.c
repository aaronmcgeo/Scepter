/* scepter_rt.c: the cold half of the Scepter runtime: errors, the allocator, text formatting. */
#if defined(SCT_PROFILE) && !defined(_GNU_SOURCE)
#define _GNU_SOURCE /* clock_gettime and sched_getcpu */
#endif
#if defined(__APPLE__)
#define _DARWIN_C_SOURCE /* sysctlbyname */
#endif
#if defined(__linux__) && !defined(_GNU_SOURCE)
#define _GNU_SOURCE /* sched_getaffinity */
#elif !defined(_WIN32) && !defined(__APPLE__)
#define _XOPEN_SOURCE 700 /* sigaltstack and sigaction, which -std=c11 would otherwise hide */
#endif

#if defined(_WIN32) && (!defined(_WIN32_WINNT) || _WIN32_WINNT < 0x0602)
#undef _WIN32_WINNT
#define _WIN32_WINNT 0x0602 /* GetCurrentThreadStackLimits */
#endif
#include "scepter_rt.h"

#include <errno.h>
#include <inttypes.h>
#include <signal.h>
#include <string.h>
#include <sys/stat.h>
#include <time.h>

#ifdef _WIN32
#include <fcntl.h>
#include <io.h>
#include <windows.h>
#include <psapi.h>
#include <tlhelp32.h>
#else
#include <pthread.h>
#include <sched.h>
#include <sys/resource.h>
#include <unistd.h>
#endif
#ifdef __linux__
#include <stdio_ext.h>
#endif
#if defined(__x86_64__)
#include <cpuid.h>
#elif defined(__linux__)
#include <sys/auxv.h>
#endif
#ifdef __APPLE__
#include <mach/mach.h>
#include <sys/sysctl.h>
#endif

/* ---- start-up ---- */

int64_t sct_depth = 0;
int sct_par_active = 0;

/* One lock for the shared state of the runtime (the free lists, the leak list, the statistics,
 * the cycle collector's roots, error output), taken only while a `par for` runs. */
#ifdef _WIN32
static SRWLOCK rt_lock_ = SRWLOCK_INIT;
static void rt_lock(void) { AcquireSRWLockExclusive(&rt_lock_); }
static void rt_unlock(void) { ReleaseSRWLockExclusive(&rt_lock_); }
#else
static pthread_mutex_t rt_lock_ = PTHREAD_MUTEX_INITIALIZER;
static void rt_lock(void) { pthread_mutex_lock(&rt_lock_); }
static void rt_unlock(void) { pthread_mutex_unlock(&rt_lock_); }
#endif

/* ---- the console, and how a program ends ---- */

/* What is printed waits in here. To a terminal it goes line by line, otherwise 64 KB at a time. */
static char out_buffer[1 << 16];
static bool to_terminal = false;
static bool waiting = false; /* is there something in it? */

/* AddressSanitizer has handlers of its own, which say more. */
#if defined(__SANITIZE_ADDRESS__) || defined(__SANITIZE_THREAD__)
#define SCT_SANITIZED
#elif defined(__has_feature)
#if __has_feature(address_sanitizer) || __has_feature(thread_sanitizer)
#define SCT_SANITIZED
#endif
#endif

#ifndef SCT_SANITIZED
static const char overflow_message[] = "error[E0504]: stack overflow\n  = recursion is too deep\n";
#ifdef SCT_UNCHECKED
#define CRASH_HELP "  = help: it was built with `--unchecked`. Without that it says what is wrong and where\n"
#else
#define CRASH_HELP                                                                         \
    "  = this is a mistake in Scepter, not in your program. Please report it, with the program:\n" \
    "    https://github.com/aaronmcgeo/Scepter/issues\n"
#endif
#define CRASH(what) "error[E0513]: the program has crashed: " what "\n" CRASH_HELP
#endif

#ifdef _WIN32
static UINT page_before = 0; /* the code page that the console had */
static bool wait_at_end = false;

static bool is_console(DWORD which) {
    DWORD mode;
    return GetConsoleMode(GetStdHandle(which), &mode) != 0;
}

static void say(const char *text) {
    DWORD written;
    WriteFile(GetStdHandle(STD_ERROR_HANDLE), text, (DWORD)strlen(text), &written, NULL);
}

/* The terminal of Git for Windows is a pipe with a name like \msys-1234-pty0-to-master. */
static bool is_git_terminal(HANDLE h) {
    union {
        FILE_NAME_INFO name;
        char room[sizeof(FILE_NAME_INFO) + 260 * sizeof(WCHAR)];
    } u;
    memset(&u, 0, sizeof u);
    if (GetFileType(h) != FILE_TYPE_PIPE || !GetFileInformationByHandleEx(h, FileNameInfo, &u, sizeof u - sizeof(WCHAR))) return false;
    return (wcsstr(u.name.FileName, L"\\msys-") != NULL || wcsstr(u.name.FileName, L"\\cygwin-") != NULL) &&
           wcsstr(u.name.FileName, L"-pty") != NULL;
}

static bool started_by_explorer(void) {
    HANDLE all = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
    if (all == INVALID_HANDLE_VALUE) return false;
    PROCESSENTRY32W p = {.dwSize = sizeof p};
    DWORD parent = 0;
    for (BOOL ok = Process32FirstW(all, &p); ok; ok = Process32NextW(all, &p))
        if (p.th32ProcessID == GetCurrentProcessId()) parent = p.th32ParentProcessID;
    bool found = false;
    for (BOOL ok = Process32FirstW(all, &p); ok && !found; ok = Process32NextW(all, &p))
        found = p.th32ProcessID == parent && _wcsicmp(p.szExeFile, L"explorer.exe") == 0;
    CloseHandle(all);
    return found;
}

/* After a double click the window closes with the program, and nobody could read anything. SCEPTER_PAUSE: 0 is never, 1 is whenever
 * the program is alone in its window. */
static bool window_is_ours(void) {
    const char *wish = getenv("SCEPTER_PAUSE");
    DWORD ids[2];
    if (wish != NULL && strcmp(wish, "0") == 0) return false;
    if (GetConsoleProcessList(ids, 2) != 1 || !is_console(STD_INPUT_HANDLE) || !is_console(STD_OUTPUT_HANDLE)) return false;
    return (wish != NULL && strcmp(wish, "1") == 0) || started_by_explorer();
}

/* The last thing of a program, however it ends. */
static void leave_console(void) {
    if (wait_at_end) {
        HANDLE in = GetStdHandle(STD_INPUT_HANDLE);
        INPUT_RECORD r;
        DWORD n;
        wait_at_end = false;
        say("\nPress Enter to close this window.");
        FlushConsoleInputBuffer(in);
        while (ReadConsoleInputW(in, &r, 1, &n) && n == 1)
            if (r.EventType == KEY_EVENT && r.Event.KeyEvent.bKeyDown && r.Event.KeyEvent.wVirtualKeyCode == VK_RETURN) break;
    }
    if (page_before != 0) SetConsoleOutputCP(page_before);
    page_before = 0;
}

static DWORD WINAPI flush_output(LPVOID none) {
    (void)none;
    fflush(stdout);
    return 0;
}

/* From a thread or a handler that must not wait for ever: another thread may be in the middle of printing. */
static void flush_for_a_second(void) {
    HANDLE t = CreateThread(NULL, 0, flush_output, NULL, 0, NULL);
    if (t != NULL) WaitForSingleObject(t, 1000);
}

/* Ctrl+C, and the cross of the window. */
static BOOL WINAPI on_ctrl(DWORD kind) {
    wait_at_end = false;
    flush_for_a_second();
    /* Services hear of every user who logs off, and go on. Windows itself knows whom it has to end. */
    if (kind == CTRL_LOGOFF_EVENT || kind == CTRL_SHUTDOWN_EVENT) return FALSE;
    leave_console();
    TerminateProcess(GetCurrentProcess(), 0xC000013Au); /* what Windows itself says for Ctrl+C */
    return TRUE;
}

#ifndef SCT_SANITIZED
static LONG WINAPI on_crash(EXCEPTION_POINTERS *info) {
    flush_for_a_second();
    switch (info->ExceptionRecord->ExceptionCode) {
        case EXCEPTION_ACCESS_VIOLATION: say(CRASH("it used memory that is not its own")); break;
        case EXCEPTION_ILLEGAL_INSTRUCTION: say(CRASH("an instruction that this processor does not have")); break;
        default: say(CRASH("an error of the processor or of Windows")); break;
    }
    leave_console();
    TerminateProcess(GetCurrentProcess(), 70);
    return EXCEPTION_EXECUTE_HANDLER;
}

/* Windows looks for whoever handles an error by going up the stack, and programs of the LLVM back end have no notes for that. This is
 * asked before. Errors in the code of others, for example of a graphics driver, may be handled there. */
static LONG WINAPI on_first_look(EXCEPTION_POINTERS *info) {
    const DWORD code = info->ExceptionRecord->ExceptionCode;
    if (code == EXCEPTION_STACK_OVERFLOW) {
        flush_for_a_second();
        say(overflow_message);
        leave_console();
        TerminateProcess(GetCurrentProcess(), 70);
    }
    const char *me = (const char *)GetModuleHandleW(NULL), *at = (const char *)info->ExceptionRecord->ExceptionAddress;
    const IMAGE_NT_HEADERS *about = (const IMAGE_NT_HEADERS *)(const void *)(me + ((const IMAGE_DOS_HEADER *)(const void *)me)->e_lfanew);
    if ((code == EXCEPTION_ACCESS_VIOLATION || code == EXCEPTION_ILLEGAL_INSTRUCTION) && at >= me && at < me + about->OptionalHeader.SizeOfImage)
        return on_crash(info);
    return EXCEPTION_CONTINUE_SEARCH;
}

/* In the first thread, the C library is asked before `on_crash`, and it asks these. */
static void on_signal(int sig) {
    flush_for_a_second();
    say(sig == SIGSEGV  ? CRASH("it used memory that is not its own")
        : sig == SIGILL ? CRASH("an instruction that this processor does not have")
                        : CRASH("it has stopped itself"));
    leave_console();
    TerminateProcess(GetCurrentProcess(), 70);
}
#endif

static void start_console(void) {
    const HANDLE out = GetStdHandle(STD_OUTPUT_HANDLE);
    to_terminal = is_console(STD_OUTPUT_HANDLE) || is_git_terminal(out);
    if (is_console(STD_OUTPUT_HANDLE)) {
        const UINT now = GetConsoleOutputCP();
        /* Texts are UTF-8. The console keeps the setting after the program, so it is given back. */
        if (now != CP_UTF8 && now != 0 && SetConsoleOutputCP(CP_UTF8)) page_before = now;
    }
    wait_at_end = window_is_ours();
    if (page_before != 0 || wait_at_end) atexit(leave_console);
    SetConsoleCtrlHandler(on_ctrl, TRUE);
#ifndef SCT_SANITIZED
    ULONG guarantee = 32768; /* stack kept free for the handler itself */
    SetThreadStackGuarantee(&guarantee);
    AddVectoredExceptionHandler(1, on_first_look);
    SetUnhandledExceptionFilter(on_crash);
    signal(SIGABRT, on_signal);
    signal(SIGSEGV, on_signal);
    signal(SIGILL, on_signal);
#endif
}

/* In `a | b`, only `b` writes to the console, and `a` must not change it for longer than an error takes. */
static UINT errors_begin(void) {
    const UINT now = is_console(STD_ERROR_HANDLE) ? GetConsoleOutputCP() : CP_UTF8;
    return now != CP_UTF8 && now != 0 && SetConsoleOutputCP(CP_UTF8) ? now : 0;
}

static void errors_end(UINT before) {
    fflush(stderr);
    if (before != 0) SetConsoleOutputCP(before);
}

static void start_thread_guard(size_t stack) {
    (void)stack; /* Windows says itself that a stack is full */
#ifndef SCT_SANITIZED
    ULONG guarantee = 32768;
    SetThreadStackGuarantee(&guarantee);
#endif
}
#else
/* While stdout is being written to, a signal only leaves its number, because the buffer is not in order then. */
static volatile sig_atomic_t writing = 0, stopping = 0;

/* What is still in the buffer of stdout. fflush must not be called in a handler. */
static void write_the_rest(void) {
    const char *from = out_buffer;
#if defined(__APPLE__)
    size_t n = stdout->_bf._base == (unsigned char *)out_buffer ? (size_t)(stdout->_p - stdout->_bf._base) : 0;
#elif defined(__linux__)
    size_t n = __fpending(stdout);
#ifndef __GLIBC__
    from += 8; /* musl keeps room for ungetc in front */
#endif
#else
    size_t n = 0;
#endif
    while (n > 0 && n <= sizeof out_buffer) {
        ssize_t k = write(1, from, n);
        if (k <= 0) break;
        from += k;
        n -= (size_t)k;
    }
}

#ifndef SCT_SANITIZED
/* The end of the stack of this thread, for telling "too deep" from other mistakes. */
static _Thread_local const char *stack_low = NULL;

static void say(const char *text) {
    ssize_t n = write(2, text, strlen(text));
    (void)n;
}

static void on_crash(int sig, siginfo_t *info, void *context) {
    (void)context;
    const char *at = (const char *)info->si_addr;
    const bool memory = sig == SIGSEGV || sig == SIGBUS;
    if (!writing) write_the_rest();
    /* The variables of the environment are on the first stack too, up to 2 MB, so its end is not known exactly. */
    if (memory && stack_low != NULL && at < stack_low + (2 << 20) && at > stack_low - (1 << 20)) say(overflow_message);
    else if (memory) say(CRASH("it used memory that is not its own"));
    else if (sig == SIGILL) say(CRASH("an instruction that this processor does not have"));
    else if (sig == SIGFPE) say(CRASH("a division by zero, or a result that is too large"));
    else say(CRASH("it has stopped itself"));
    _exit(70);
}
#endif

/* For a thread: a stack for the handler, because its own may be full, and where its own ends. */
static void start_thread_guard(size_t stack) {
#ifndef SCT_SANITIZED
    const char here = 0;
    if (stack > 0) stack_low = (const char *)((uintptr_t)&here - stack); /* a number: gcc knows that `here` is not that large */
    stack_t ss;
    memset(&ss, 0, sizeof ss);
    ss.ss_size = 1 << 16;
    ss.ss_sp = malloc(ss.ss_size); /* as long as the thread lives, which is as long as the program */
    if (ss.ss_sp != NULL) sigaltstack(&ss, NULL);
#else
    (void)stack;
#endif
}

/* Ctrl+C and the like. The program ends by the signal itself, so that whoever has started it knows. */
static void on_stop(int sig) {
    if (writing && !stopping) {
        stopping = sig;
        return;
    }
    if (!writing) write_the_rest();
    signal(sig, SIG_DFL);
    raise(sig);
}

static void start_console(void) {
    to_terminal = isatty(1) != 0;
    struct sigaction sa, old;
    memset(&sa, 0, sizeof sa);
    sigemptyset(&sa.sa_mask);
    sa.sa_handler = on_stop;
    sa.sa_flags = SA_RESTART; /* the C library throws the buffer away when writing it is interrupted */
    const int stops[] = {SIGINT, SIGTERM, SIGHUP};
    for (int i = 0; i < 3; i++) {
        /* `nohup` and shells tell a program with this to ignore it. */
        if (sigaction(stops[i], NULL, &old) == 0 && old.sa_handler != SIG_IGN) sigaction(stops[i], &sa, NULL);
    }
    struct rlimit most;
    const bool known = getrlimit(RLIMIT_STACK, &most) == 0 && most.rlim_cur != RLIM_INFINITY;
    start_thread_guard(known ? (size_t)most.rlim_cur : 0);
#ifndef SCT_SANITIZED
    sa.sa_handler = NULL;
    sa.sa_sigaction = on_crash;
    sa.sa_flags = SA_ONSTACK | SA_SIGINFO;
    const int crashes[] = {SIGSEGV, SIGBUS, SIGILL, SIGFPE, SIGABRT};
    for (int i = 0; i < 5; i++) sigaction(crashes[i], &sa, NULL);
#endif
}
#endif

/* Nobody takes the output any more (`program | head`), or the disk is full. */
static SCT_COLD void output_failed(void) {
    const int why = errno;
    clearerr(stdout);
    /* There never was one: a program without a window, a service, `program >&-`. Its work goes on. */
    if (why == EBADF) return;
    if (why != EPIPE && why != EINVAL && why != 0) {
        fprintf(stderr, "error: cannot write the output: %s\n", strerror(why));
    }
    fflush(stderr);
#ifdef _WIN32
    leave_console();
#endif
    _exit(74);
}

/* Everything that writes to stdout goes through here, or through `put_out`. */
void sct_flush(void) {
#ifndef _WIN32
    writing = 1;
#endif
    waiting = false;
    const int failed = fflush(stdout);
    const int why = errno;
#ifndef _WIN32
    writing = 0;
    if (stopping) on_stop(stopping);
#endif
    errno = why;
    if (failed != 0) output_failed();
}

void sct_flush_waiting(void) {
    if (waiting) sct_flush();
}

/* What a program prints. */
static void put_out(const char *text, size_t n, bool now) {
#ifdef SCT_RECOVER
    (void)now;
    if (sct_on_output != NULL) {
        sct_on_output(text, n, false);
        return;
    }
#endif
#ifndef _WIN32
    writing = 1;
#endif
    const int why = fwrite(text, 1, n, stdout) == n ? 0 : errno;
#ifndef _WIN32
    writing = 0;
    if (stopping) on_stop(stopping);
#endif
    if (why != 0) {
        errno = why;
        output_failed();
    }
    waiting = true;
    if (now || to_terminal) sct_flush();
}

/* ---- the processor ---- */

const char *sct_cpu_kernels = "";
sct_str (*sct_tune_run)(bool again) = NULL;
double (*sct_tune_get)(sct_str name) = NULL;

#if defined(__x86_64__)
SCT_BASELINE static uint64_t enabled_by_system(void) {
    uint32_t a, d;
    __asm__ volatile("xgetbv" : "=a"(a), "=d"(d) : "c"(0));
    return (uint64_t)d << 32 | a;
}

SCT_BASELINE unsigned sct_cpu_has(void) {
    static unsigned known = 0;
    static int asked = 0;
    if (asked) return known;
    unsigned a, b, c, d, r = 0;
    if (__get_cpuid(1, &a, &b, &c, &d)) {
        const unsigned v2 = bit_SSE3 | bit_SSSE3 | bit_SSE4_1 | bit_SSE4_2 | bit_POPCNT | bit_CMPXCHG16B;
        const unsigned v3 = bit_AVX | bit_FMA | bit_F16C | bit_MOVBE | bit_OSXSAVE;
        unsigned extended = 0, most = 0, e, b7 = 0, c7 = 0;
        const bool is_v2 = (c & v2) == v2, first = is_v2 && (c & v3) == v3;
        /* The system has to save the wide registers when it changes threads: bits 1 and 2 for AVX, 5 to 7 for AVX-512. */
        const uint64_t saved = c & bit_OSXSAVE ? enabled_by_system() : 0;
        if (__get_cpuid(0x80000001, &a, &b, &e, &d)) extended = e;
        if (__get_cpuid_count(7, 0, &most, &b7, &c7, &d) == 0) most = 0, b7 = 0, c7 = 0;
        if (is_v2) r |= SCT_CPU_V2;
        const unsigned b3 = bit_AVX2 | bit_BMI | bit_BMI2, b4 = bit_AVX512F | bit_AVX512BW | bit_AVX512CD | bit_AVX512DQ | bit_AVX512VL;
        if (first && (saved & 6) == 6 && (b7 & b3) == b3 && (extended & bit_LZCNT)) {
            r |= SCT_CPU_V3;
            if (most >= 1 && __get_cpuid_count(7, 1, &a, &b, &c, &d) && (a & (1u << 4))) r |= SCT_CPU_VNNI;
            if ((saved & 0xe6) == 0xe6 && (b7 & b4) == b4) {
                r |= SCT_CPU_V4;
                if (c7 & bit_AVX512VNNI) r |= SCT_CPU_VNNI512;
            }
        }
    }
    known = r;
    asked = 1;
    return r;
}

SCT_BASELINE const char *sct_cpu_name(void) {
    static char name[49];
    if (name[0] != 0) return name;
    unsigned r[12] = {0};
    for (unsigned i = 0; i < 3; i++) __get_cpuid(0x80000002 + i, &r[4 * i], &r[4 * i + 1], &r[4 * i + 2], &r[4 * i + 3]);
    char text[49], *p = text;
    __builtin_memcpy(text, r, 48);
    text[48] = 0;
    while (*p == ' ') p++;
    size_t n = strlen(p);
    while (n > 0 && p[n - 1] == ' ') n--;
    if (n == 0) return "x86-64";
    __builtin_memcpy(name, p, n);
    name[n] = 0;
    return name;
}
#elif defined(__aarch64__)
unsigned sct_cpu_has(void) {
#if defined(_WIN32)
    return IsProcessorFeaturePresent(43 /* PF_ARM_V82_DP_INSTRUCTIONS_AVAILABLE */) ? SCT_CPU_DOT : 0;
#elif defined(__APPLE__)
    int yes = 0;
    size_t size = sizeof yes;
    return sysctlbyname("hw.optional.arm.FEAT_DotProd", &yes, &size, NULL, 0) == 0 && yes ? SCT_CPU_DOT : 0;
#elif defined(__linux__)
    return getauxval(AT_HWCAP) & (1UL << 20) /* HWCAP_ASIMDDP */ ? SCT_CPU_DOT : 0;
#else
    return SCT_CPU_BUILT;
#endif
}

const char *sct_cpu_name(void) {
    static char name[128];
    if (name[0] != 0) return name;
    strcpy(name, "ARM");
#if defined(__APPLE__)
    size_t size = sizeof name - 1;
    sysctlbyname("machdep.cpu.brand_string", name, &size, NULL, 0);
#elif defined(__linux__)
    /* No name anywhere, only the numbers of who made it and of the model. */
    FILE *f = fopen("/proc/cpuinfo", "r");
    unsigned maker = 0, part = 0;
    char line[256];
    while (f != NULL && fgets(line, sizeof line, f) != NULL) {
        const char *at = strchr(line, ':');
        if (at != NULL && strncmp(line, "CPU implementer", 15) == 0) maker = (unsigned)strtoul(at + 1, NULL, 0);
        if (at != NULL && strncmp(line, "CPU part", 8) == 0) part = (unsigned)strtoul(at + 1, NULL, 0);
    }
    if (f != NULL) fclose(f);
    snprintf(name, sizeof name, "ARM %02x-%03x", maker, part);
#endif
    return name;
}
#else
unsigned sct_cpu_has(void) { return SCT_CPU_BUILT; }
const char *sct_cpu_name(void) { return "unknown"; }
#endif

static int64_t smaller(int64_t a, int64_t b) { return a == 0 || (b > 0 && b < a) ? b : a; }

#if defined(_WIN32)
sct_caches sct_cpu_caches(void) {
    sct_caches r = {0, 0, 0, 0};
    DWORD bytes = 0;
    GetLogicalProcessorInformation(NULL, &bytes);
    SYSTEM_LOGICAL_PROCESSOR_INFORMATION *all = (SYSTEM_LOGICAL_PROCESSOR_INFORMATION *)malloc(bytes + 1);
    if (all != NULL && GetLogicalProcessorInformation(all, &bytes)) {
        for (size_t i = 0; i < bytes / sizeof *all; i++) {
            if (all[i].Relationship != RelationCache || all[i].Cache.Type == CacheInstruction) continue;
            const int64_t size = (int64_t)all[i].Cache.Size;
            const int threads = __builtin_popcountll((unsigned long long)all[i].ProcessorMask);
            if (all[i].Cache.Level == 1) r.l1 = smaller(r.l1, size);
            if (all[i].Cache.Level == 2) {
                int cores = 0;
                for (size_t k = 0; k < bytes / sizeof *all; k++)
                    cores += all[k].Relationship == RelationProcessorCore && (all[k].ProcessorMask & all[i].ProcessorMask) != 0;
                r.l2 = smaller(r.l2, size / (threads > 0 ? threads : 1));
                r.l2_core = smaller(r.l2_core, size / (cores > 0 ? cores : 1));
            }
            if (all[i].Cache.Level == 3 && size > r.l3) r.l3 = size;
        }
    }
    free(all);
    return r;
}
#elif defined(__APPLE__)
static int64_t ask_system(const char *name) {
    int64_t v = 0;
    size_t size = sizeof v;
    return sysctlbyname(name, &v, &size, NULL, 0) == 0 ? v : 0;
}
sct_caches sct_cpu_caches(void) {
    /* perflevel1: the slow cores; their second-level cache belongs to a group of them. */
    const int64_t share = ask_system("hw.perflevel1.cpusperl2");
    const int64_t l1 = smaller(ask_system("hw.perflevel0.l1dcachesize"), ask_system("hw.perflevel1.l1dcachesize"));
    const int64_t l2 = ask_system("hw.perflevel1.l2cachesize") / (share > 0 ? share : 1);
    const int64_t core = l2 > 0 ? l2 : ask_system("hw.l2cachesize"); /* no core of Apple runs two threads, and on Intel it is the size for a core */
    return (sct_caches){l1 > 0 ? l1 : ask_system("hw.l1dcachesize"), core, 0, core};
}
#else
/* The first number in a small file of the system, and what stands behind it; -1: no such file. */
static int64_t number_in(int cpu, int index, const char *what, char *after) {
    char path[128], text[256];
    snprintf(path, sizeof path, "/sys/devices/system/cpu/cpu%d/cache/index%d/%s", cpu, index, what);
    FILE *f = fopen(path, "r");
    if (f == NULL) return -1;
    char *end = text;
    long long v = -1;
    if (fgets(text, sizeof text, f) != NULL) v = strtoll(text, &end, 10);
    fclose(f);
    *after = *end;
    return end == text ? 0 : v;
}

/* How many threads share a cache, or (index -1) a core: the size of a list like "0-1" or "0,8". */
static int64_t sharing(int cpu, int index) {
    char path[128], text[512];
    if (index < 0) snprintf(path, sizeof path, "/sys/devices/system/cpu/cpu%d/topology/thread_siblings_list", cpu);
    else snprintf(path, sizeof path, "/sys/devices/system/cpu/cpu%d/cache/index%d/shared_cpu_list", cpu, index);
    FILE *f = fopen(path, "r");
    if (f == NULL) return 1;
    int64_t n = 0;
    if (fgets(text, sizeof text, f) != NULL) {
        for (char *p = text; *p >= '0' && *p <= '9';) {
            const long a = strtol(p, &p, 10), b = *p == '-' ? strtol(p + 1, &p, 10) : a;
            n += b - a + 1;
            if (*p == ',') p++;
        }
    }
    fclose(f);
    return n > 0 ? n : 1;
}

sct_caches sct_cpu_caches(void) {
    sct_caches r = {0, 0, 0, 0};
    const long last = sysconf(_SC_NPROCESSORS_CONF) - 1;
    /* Fast cores have the first numbers, slow ones the last. */
    for (int k = 0; k < 2; k++) {
        const int cpu = k == 0 || last < 0 ? 0 : (int)last;
        for (int i = 0; i < 8; i++) {
            char kind = 0, unit = 0, none;
            const int64_t level = number_in(cpu, i, "level", &none);
            if (level < 0) break;
            number_in(cpu, i, "type", &kind); /* Data, Instruction or Unified */
            int64_t size = number_in(cpu, i, "size", &unit);
            if (kind == 'I' || size <= 0) continue;
            size *= unit == 'K' ? 1024 : unit == 'M' ? 1048576 : 1;
            if (level == 1) r.l1 = smaller(r.l1, size);
            if (level == 2) {
                const int64_t threads = sharing(cpu, i), core = sharing(cpu, -1);
                r.l2 = smaller(r.l2, size / threads);
                r.l2_core = smaller(r.l2_core, threads > core ? size / (threads / core) : size);
            }
            if (level == 3 && size > r.l3) r.l3 = size;
        }
    }
    return r;
}
#endif

/* A program built for the processor of another computer would stop with nothing but "illegal instruction". */
SCT_BASELINE void sct_cpu_require(unsigned needed) {
    if ((needed & ~sct_cpu_has()) == 0) return;
    fputs("error[E0512]: this program was built for another kind of processor\n  = this one is: ", stderr);
    fputs(sct_cpu_name(), stderr);
    fputs("\n  = help: `scepter build --release --portable` makes a program that runs on both\n", stderr);
    exit(70);
}
SCT_BASELINE __attribute__((constructor)) static void check_processor(void) { sct_cpu_require(SCT_CPU_BUILT); }

static int sct_argc_ = 0;
static char **sct_argv_ = NULL; /* UTF-8; argv[0] is the program */
static void load_args(int argc, char **argv);

SCT_COLD void sct_rt_init(int argc, char **argv) { /* not a part of `main`: its loops get other places in memory then */
    load_args(argc, argv);
#ifdef _WIN32
    /* Write "\n", not "\r\n", so a program prints the same bytes on every platform. */
    _setmode(_fileno(stdout), _O_BINARY);
    _setmode(_fileno(stderr), _O_BINARY);
#endif
    setvbuf(stdout, out_buffer, _IOFBF, sizeof out_buffer);
    start_console();
}

/* ---- the allocator: size classes with free lists (Atom Economy reuses memory in place) ---- */

/* Objects up to SCT_MAX_SMALL bytes are rounded up to a multiple of 16 and kept on a free list
 * per size, so the next object of that size reuses the memory at once. Bigger objects use malloc.
 * SCT_NO_POOL (sanitizer builds) turns the free lists off, so AddressSanitizer sees every free. */
#define SCT_MAX_SMALL 512
#define SCT_CLASSES (SCT_MAX_SMALL / 16 + 1)

static void *free_lists[SCT_CLASSES];

uint64_t sct_stat_allocs = 0, sct_stat_frees = 0, sct_stat_reuses = 0, sct_stat_live = 0,
         sct_stat_peak = 0, sct_stat_stack = 0, sct_stat_system = 0;
#ifdef SCT_COUNT_RC
uint64_t sct_stat_rc_ops = 0;
#endif

#ifndef SCT_RELEASE
static sct_obj *live_objects = NULL; /* debug builds: every object that is alive, for leaks */
#endif

#ifdef SCT_RECOVER
void (*sct_on_error)(const char *code, const char *title, const sct_loc *loc, const char *label) = NULL;
#ifdef SCT_TEST
void (*sct_on_exit)(int code) = sct_test_early;
#else
void (*sct_on_exit)(int code) = NULL;
#endif
void (*sct_after_error)(void) = NULL;
void (*sct_on_output)(const char *text, size_t n, bool error) = NULL;
static void error_in_module(const char *code, const char *title, const sct_loc *loc, const char *label);
static void exit_in_module(int code);
#endif

SCT_NORETURN void sct_out_of_memory(void) {
#ifdef SCT_RECOVER
    error_in_module("memory", "out of memory", NULL, NULL);
#endif
    sct_flush();
    fputs("error: out of memory\n", stderr);
    exit(70);
}

void *sct_xrealloc(void *p, size_t n) {
    __atomic_fetch_add(&sct_stat_system, 1, __ATOMIC_RELAXED);
    void *q = realloc(p, n == 0 ? 1 : n);
    if (q == NULL) sct_out_of_memory();
    return q;
}

static int collect_pending;
void sct_collect_cycles(void);

#ifdef SCT_RECOVER
static sct_made old_ones = {&old_ones, &old_ones};
static sct_made *made_now = &old_ones;
static uint16_t call_now = 0;
static uint64_t blocks = 0; /* in all lists, also free ones */
#define IN_FRONT sizeof(sct_made)
#define MADE(o) ((sct_made *)(void *)(o) - 1)
#define OBJECT(m) ((sct_obj *)(void *)((m) + 1))

static inline void made_link(sct_made *list, sct_made *m) {
    m->before = list;
    m->next = list->next;
    list->next->before = m;
    list->next = m;
    blocks++;
}
static inline void made_unlink(sct_made *m) {
    m->before->next = m->next;
    m->next->before = m->before;
    blocks--;
}
/* Is it free? Then `type` is the next one on the free list. */
#define FREE(o) ((o)->rc == 0)
#else
#define IN_FRONT 0
#endif

void *sct_new(size_t size, const sct_type *type, const char *site) {
    int par = sct_par_active;
    if (!par && collect_pending) sct_collect_cycles(); /* a safe point: see SCT_ROOTS_LIMIT */
    if (par) rt_lock(); /* shortcut: one lock for all threads; per-thread free lists if it shows up in profiles */
    sct_obj *o;
    size_t cls = (size + 15) / 16;
#ifdef SCT_NO_POOL
    cls = 0;
#endif
    if (cls > 0 && cls < SCT_CLASSES) {
        if (free_lists[cls] != NULL) {
            o = (sct_obj *)free_lists[cls];
#ifdef SCT_RECOVER
            free_lists[cls] = (void *)(uintptr_t)o->type;
            if (__builtin_expect(o->call != call_now, 0)) {
                made_unlink(MADE(o));
                made_link(made_now, MADE(o));
                o->call = call_now;
            }
#else
            free_lists[cls] = *(void **)o;
#endif
            sct_stat_reuses++;
        } else {
            __atomic_fetch_add(&sct_stat_system, 1, __ATOMIC_RELAXED);
            o = (sct_obj *)malloc(cls * 16 + IN_FRONT);
            if (o == NULL) {
                if (par) rt_unlock();
                sct_out_of_memory();
            }
            o = (sct_obj *)(void *)((char *)o + IN_FRONT);
#ifdef SCT_RECOVER
            made_link(made_now, MADE(o));
            o->call = call_now;
#endif
        }
    } else {
        cls = 0;
        __atomic_fetch_add(&sct_stat_system, 1, __ATOMIC_RELAXED);
        o = (sct_obj *)malloc(size + IN_FRONT);
        if (o == NULL) {
            if (par) rt_unlock();
            sct_out_of_memory();
        }
        o = (sct_obj *)(void *)((char *)o + IN_FRONT);
#ifdef SCT_RECOVER
        made_link(made_now, MADE(o));
        o->call = call_now;
#endif
    }
    o->rc = 1;
    o->flags = 0;
    o->cls = (uint8_t)cls;
    o->type = type;
    sct_stat_allocs++;
    if (++sct_stat_live > sct_stat_peak) sct_stat_peak = sct_stat_live;
#ifndef SCT_RELEASE
    o->dbg_site = site;
    o->dbg_prev = NULL;
    o->dbg_next = live_objects;
    if (live_objects != NULL) live_objects->dbg_prev = o;
    live_objects = o;
#else
    (void)site;
#endif
    if (par) rt_unlock();
    return o;
}

static void release(sct_obj *o);

typedef struct objvec {
    sct_obj **v;
    size_t n, cap;
} objvec;

static void vec_push(objvec *s, sct_obj *o) {
    if (s->n == s->cap) {
        s->cap = s->cap ? s->cap * 2 : 256;
        s->v = (sct_obj **)sct_xrealloc(s->v, s->cap * sizeof *s->v);
    }
    s->v[s->n++] = o;
}

static void free_one(sct_obj *o) {
    if (o->type->drop_children != NULL) o->type->drop_children(o);
    if (__builtin_expect((o->flags & (SCT_FLAG_STACK | SCT_FLAG_BUFFERED)) != 0, 0)) {
        /* On the stack: the memory belongs to a C local. Buffered: the cycle collector's root list still points here. */
        if (!(o->flags & SCT_FLAG_STACK)) o->flags |= SCT_FLAG_ZOMBIE;
        return;
    }
    release(o);
}

/* A list of a million nodes must not need a million calls inside of each other: when they have used so much of the stack, objects wait
 * until the outer ones are done. `freeing` is their list, on the stack of the outermost call; NULL: nothing is being freed.
 * In a `par for` every thread has a list of its own (`list_of_thread`). It is not the only one, because to ask for it costs a call, and
 * most objects are freed outside of such loops. */
#define SCT_FREE_STACK 65536
static objvec *freeing = NULL;

#ifdef _WIN32
/* Not `_Thread_local`: clang 16 with the linker of MinGW 13 makes programs that crash at the first use of such a variable. */
static DWORD list_slot = TLS_OUT_OF_INDEXES;
/* Before the first loop on several threads */
static void prepare_lists(void) {
    if (list_slot == TLS_OUT_OF_INDEXES) list_slot = TlsAlloc();
}
static bool have_lists(void) { return list_slot != TLS_OUT_OF_INDEXES; }
static objvec *list_of_thread(void) { return (objvec *)TlsGetValue(list_slot); }
static void set_list_of_thread(objvec *list) { TlsSetValue(list_slot, list); }
#else
static _Thread_local objvec *thread_list = NULL;
static void prepare_lists(void) {}
static bool have_lists(void) { return true; }
static objvec *list_of_thread(void) { return thread_list; }
static void set_list_of_thread(objvec *list) { thread_list = list; }
#endif

static __attribute__((noinline)) void free_in_thread(sct_obj *o) {
    const uintptr_t here = (uintptr_t)__builtin_frame_address(0);
    /* What is on the stack is gone when its function returns, so it cannot wait. */
    if (o->type->drop_children == NULL || (o->flags & SCT_FLAG_STACK) || !have_lists()) {
        free_one(o);
        return;
    }
    objvec *const list = list_of_thread();
    if (list == NULL) {
        objvec later = {NULL, 0, 0};
        set_list_of_thread(&later);
        free_one(o);
        while (later.n > 0) free_one(later.v[--later.n]);
        set_list_of_thread(NULL);
        free(later.v);
    } else if ((uintptr_t)list - here <= SCT_FREE_STACK) {
        free_one(o);
    } else {
        vec_push(list, o);
    }
}

static __attribute__((noinline)) void free_first(sct_obj *o) {
    if (sct_par_active) {
        free_in_thread(o);
        return;
    }
    if (o->type->drop_children == NULL) {
        free_one(o);
        return;
    }
    objvec later = {NULL, 0, 0};
    freeing = &later;
    free_one(o);
    while (later.n > 0) free_one(later.v[--later.n]);
    freeing = NULL;
    free(later.v);
}

static SCT_COLD void free_deep(sct_obj *o) {
    /* What is on the stack is gone when its function returns, so it cannot wait. */
    if (o->flags & SCT_FLAG_STACK) free_one(o);
    else vec_push(freeing, o);
}

void sct_free_obj(sct_obj *o) {
    const uintptr_t here = (uintptr_t)__builtin_frame_address(0);
    /* Most objects are freed inside of others. Without a list the difference is large. */
    if (__builtin_expect((uintptr_t)freeing - here <= SCT_FREE_STACK, 1)) free_one(o);
    else if (freeing == NULL) free_first(o);
    else free_deep(o);
}

/* Python can call the program while something is being freed (`__del__`), also in another thread. What is freed there has a list of its
 * own: `sct_other_frees(NULL)` before it, and with the result afterwards. */
void *sct_other_frees(void *list) {
    void *const before = freeing;
    freeing = (objvec *)list;
    return before;
}

/* Give the memory of a dead object back (its children are already dropped). */
static void release(sct_obj *o) {
    int par = sct_par_active;
    if (par) rt_lock();
#ifndef SCT_RELEASE
    if (o->dbg_prev != NULL) o->dbg_prev->dbg_next = o->dbg_next;
    else live_objects = o->dbg_next;
    if (o->dbg_next != NULL) o->dbg_next->dbg_prev = o->dbg_prev;
#endif
    sct_stat_frees++;
    sct_stat_live--;
    const uint8_t cls = o->cls; /* read it first: the link below overwrites the header */
    if (cls != 0) {
#ifdef SCT_RECOVER
        o->rc = 0;
        o->type = (const sct_type *)free_lists[cls];
#else
        *(void **)o = free_lists[cls];
#endif
        free_lists[cls] = o;
    } else {
#ifdef SCT_RECOVER
        made_unlink(MADE(o));
#endif
        free((char *)o - IN_FRONT);
    }
    if (par) rt_unlock();
}

/* ---- the cycle collector (see scepter_rt.h) ---- */

enum { BLACK = 0, GRAY = 1, WHITE = 2, PURPLE = 3 };
#define SCT_FLAG_GARBAGE 32u /* found to be garbage by the running collection */
#define COLOR(o) (((unsigned)(o)->flags >> SCT_COLOR_SHIFT) & 3u)
#define SET_COLOR(o, c)                                                                            \
    ((o)->flags = (uint8_t)(((o)->flags & ~(3u << SCT_COLOR_SHIFT)) | ((unsigned)(c) << SCT_COLOR_SHIFT)))

/* Collect when this many possible roots are waiting (at the next allocation, a safe point: a drop
 * can happen in the middle of freeing an object, an allocation cannot). */
#define SCT_ROOTS_LIMIT 10000

uint64_t sct_stat_cycles_freed = 0, sct_stat_collections = 0;

static objvec roots, work, work2, garbage;

void sct_possible_root(sct_obj *o) {
    int par = sct_par_active;
    if (par) rt_lock();
    if (!(o->flags & (SCT_FLAG_STACK | SCT_FLAG_GARBAGE))) {
        SET_COLOR(o, PURPLE);
        if (!(o->flags & SCT_FLAG_BUFFERED)) {
            o->flags |= SCT_FLAG_BUFFERED;
            vec_push(&roots, o);
            if (roots.n >= SCT_ROOTS_LIMIT) collect_pending = 1;
        }
    }
    if (par) rt_unlock();
}

/* The three walks use explicit stacks: a long linked list must not overflow the C stack. */
static void gray_child(sct_obj *t) {
    t->rc--;
    if (COLOR(t) != GRAY) {
        SET_COLOR(t, GRAY);
        vec_push(&work, t);
    }
}

static void mark_gray(sct_obj *s) {
    if (COLOR(s) == GRAY) return;
    SET_COLOR(s, GRAY);
    vec_push(&work, s);
    while (work.n > 0) {
        sct_obj *x = work.v[--work.n];
        x->type->each_child(x, gray_child);
    }
}

static void black_child(sct_obj *t) {
    t->rc++;
    if (COLOR(t) != BLACK) {
        SET_COLOR(t, BLACK);
        vec_push(&work2, t);
    }
}

static void scan_black(sct_obj *s) {
    SET_COLOR(s, BLACK);
    vec_push(&work2, s);
    while (work2.n > 0) {
        sct_obj *x = work2.v[--work2.n];
        x->type->each_child(x, black_child);
    }
}

static void push_child(sct_obj *t) { vec_push(&work, t); }

static void scan(sct_obj *s) {
    vec_push(&work, s);
    while (work.n > 0) {
        sct_obj *x = work.v[--work.n];
        if (COLOR(x) != GRAY) continue;
        if (x->rc > 0) {
            scan_black(x); /* referenced from outside the group: in use, with all it reaches */
        } else {
            SET_COLOR(x, WHITE);
            x->type->each_child(x, push_child);
        }
    }
}

static void gather_white(sct_obj *s) {
    vec_push(&work, s);
    while (work.n > 0) {
        sct_obj *x = work.v[--work.n];
        if (COLOR(x) != WHITE || (x->flags & SCT_FLAG_GARBAGE)) continue;
        x->flags |= SCT_FLAG_GARBAGE;
        vec_push(&garbage, x);
        x->type->each_child(x, push_child);
    }
}

static void inc_child(sct_obj *t) { t->rc++; }

void sct_collect_cycles(void) {
    collect_pending = 0;
    sct_stat_collections++;
    /* 1. Dead roots go; trial-delete the references inside the group of the live ones. */
    size_t live = 0;
    for (size_t i = 0; i < roots.n; i++) {
        sct_obj *r = roots.v[i];
        r->flags &= (uint8_t)~SCT_FLAG_BUFFERED;
        if (r->flags & SCT_FLAG_ZOMBIE) {
            r->flags &= (uint8_t)~SCT_FLAG_ZOMBIE;
            release(r);
        } else if (r->rc > 0) { /* otherwise it is being freed right now, further up, or waits for that */
            roots.v[live++] = r;
        }
    }
    roots.n = live;
    for (size_t i = 0; i < roots.n; i++) mark_gray(roots.v[i]);
    /* 2. What still has references is in use (restore its counts); the rest is white. */
    for (size_t i = 0; i < roots.n; i++) scan(roots.v[i]);
    for (size_t i = 0; i < roots.n; i++) gather_white(roots.v[i]);
    roots.n = 0; /* drops below may queue new roots */
    /* 3. Free the garbage: give back the counts along its own edges, hold each object so none is
     * freed early, drop everything they hold (untracked children are freed normally), then
     * release the memory. A `__del__` of Python can run in there, and with it the program and this
     * function: that one gets a list of its own. */
    objvec found = garbage;
    garbage = (objvec){NULL, 0, 0};
    for (size_t i = 0; i < found.n; i++) found.v[i]->type->each_child(found.v[i], inc_child);
    for (size_t i = 0; i < found.n; i++) found.v[i]->rc++;
    for (size_t i = 0; i < found.n; i++) found.v[i]->type->drop_children(found.v[i]);
    for (size_t i = 0; i < found.n; i++) {
        sct_obj *g = found.v[i];
        if (g->rc != 1) sct_internal("the cycle collector found a wrong reference count");
        SET_COLOR(g, BLACK);
        g->flags &= (uint8_t)~SCT_FLAG_GARBAGE;
        release(g);
    }
    sct_stat_cycles_freed += found.n;
    found.n = 0;
    if (garbage.v == NULL) garbage = found; /* its room is used again */
    else free(found.v);
}

#ifdef SCT_RECOVER
/* ---- after an error ---- */

void (*sct_each_kept)(sct_visit fn) = NULL;
static sct_made suspects = {&suspects, &suspects}; /* made by calls that have failed, and nobody has looked at them yet */
static uint64_t suspects_n = 0;
static int calls = 0; /* that have begun and are not over, in all threads */

#define SCT_FLAG_SUSPECT 64u
#define SCT_FLAG_REACHED 128u

static uint16_t new_number(void) {
    static uint16_t last = 0;
    if (++last == 0) last = 1;
    return last;
}

/* Most calls are alone, and nothing that they have made is there afterwards. Then the next one goes on with this list: what is free in it
 * has the right number already. */
static sct_made usual = {&usual, &usual};
static uint16_t usual_number = 0;

/* The heads of the lists of all others. They are used again, and never given back: after a fork those of the threads that are gone still
 * have to be there, and their stacks are not. */
typedef struct head {
    sct_made made;
    struct head *next, *next_of_all;
} head;
static head *heads = NULL, *all_heads = NULL;

#ifdef _WIN32
#define COUNT_CALLS(by) (calls += (by))
#else
static _Thread_local int calls_here = 0;
#define COUNT_CALLS(by) (calls += (by), calls_here += (by))
#endif

void sct_call_begin(sct_call *c) {
    COUNT_CALLS(1);
    if (calls == 1) {
        if (usual_number == 0) usual_number = new_number();
        c->made = &usual;
        c->number = usual_number;
    } else {
        head *h = heads;
        if (h != NULL) {
            heads = h->next;
        } else {
            h = (head *)sct_xrealloc(NULL, sizeof *h);
            h->next_of_all = all_heads;
            all_heads = h;
        }
        h->made.before = h->made.next = &h->made;
        c->made = &h->made;
        c->number = new_number();
    }
    c->live = sct_stat_live;
}

void sct_call_enter(sct_call *c) {
    made_now = c != NULL ? c->made : &old_ones;
    call_now = c != NULL ? c->number : 0;
}

/* All of `from` goes to `to`. */
static void made_move(sct_made *to, sct_made *from) {
    if (from->next == from) return;
    from->next->before = to;
    from->before->next = to->next;
    to->next->before = from->before;
    to->next = from->next;
    from->before = from->next = from;
}

#ifndef _WIN32
/* Only the thread that has called fork() goes on in the new process. What the calls of the others have made is old now: nobody ends them. */
static void calls_after_fork(void) {
    calls = calls_here;
    for (head *h = all_heads; h != NULL; h = h->next_of_all) made_move(&old_ones, &h->made);
    made_move(&old_ones, &usual);
}
#endif

static objvec reached;

static void reach(sct_obj *o) {
    if (o == NULL || (o->flags & (SCT_FLAG_SUSPECT | SCT_FLAG_REACHED)) != SCT_FLAG_SUSPECT) return;
    o->flags |= SCT_FLAG_REACHED;
    vec_push(&reached, o);
}

/* The children of a zombie are dropped already; its count is 0 too. */
static void reach_from(sct_obj *o) {
    if (!FREE(o) && o->type->each != NULL) o->type->each(o, reach);
}

static void free_suspects(void) {
    for (sct_made *m = suspects.next; m != &suspects; m = m->next)
        if (!FREE(OBJECT(m))) OBJECT(m)->flags |= SCT_FLAG_SUSPECT;
    for (sct_made *m = old_ones.next; m != &old_ones; m = m->next) reach_from(OBJECT(m));
    for (sct_made *m = usual.next; m != &usual; m = m->next) reach_from(OBJECT(m));
    if (sct_each_kept != NULL) sct_each_kept(reach);
    while (reached.n > 0) reach_from(reached.v[--reached.n]);
    objvec lost = {NULL, 0, 0};
    for (sct_made *m = suspects.next; m != &suspects; m = m->next) {
        sct_obj *const o = OBJECT(m);
        if (FREE(o)) continue;
        if (!(o->flags & SCT_FLAG_REACHED)) {
            o->flags |= SCT_FLAG_GARBAGE; /* so it cannot become a root of the cycle collector */
            o->rc = 1u << 30;             /* and what the others drop does not free it */
            vec_push(&lost, o);
        }
        o->flags &= (uint8_t)~(SCT_FLAG_REACHED | SCT_FLAG_SUSPECT);
    }
    suspects_n = 0;
    made_move(&old_ones, &suspects);
    size_t live = 0;
    for (size_t i = 0; i < roots.n; i++) {
        if (roots.v[i]->flags & SCT_FLAG_GARBAGE) roots.v[i]->flags &= (uint8_t)~SCT_FLAG_BUFFERED;
        else roots.v[live++] = roots.v[i];
    }
    roots.n = live;
    /* This can call Python (`__del__`), and that the program. Nobody can reach these objects, but a second round would find them, half
     * taken apart: so what fails meanwhile waits. */
    COUNT_CALLS(1);
    for (size_t i = 0; i < lost.n; i++)
        if (lost.v[i]->type->drop_children != NULL) lost.v[i]->type->drop_children(lost.v[i]);
    for (size_t i = 0; i < lost.n; i++) release(lost.v[i]);
    COUNT_CALLS(-1);
    free(lost.v);
}

void sct_call_end(sct_call *c, bool failed) {
    COUNT_CALLS(-1);
    if (failed || c->made != &usual || sct_stat_live > c->live) {
        if (c->made == &usual) usual_number = 0;
        if (failed)
            for (sct_made *m = c->made->next; m != c->made; m = m->next) suspects_n += !FREE(OBJECT(m));
        made_move(failed ? &suspects : &old_ones, c->made);
    }
    /* A call that is still running, in another thread or further out, may have something that nobody else has: then later. And every
     * object is looked at, and all memory that is free again, so with very much of it this waits until it is worth it. */
    if (suspects_n > 0 && calls == 0 && (blocks < 200000 || suspects_n > blocks / 8)) free_suspects();
    /* What Python has made in there, while something was freed */
    if (c->made != &usual) {
        made_move(&old_ones, c->made);
        head *const h = (head *)(void *)c->made;
        h->next = heads;
        heads = h;
    }
}
#endif

bool sct_leaving = false;
void (*sct_before_end)(void) = NULL;

void sct_leave(int code) {
#ifdef SCT_RECOVER
    exit_in_module(code);
#endif
    if (!sct_leaving) exit(code);
    sct_flush();
    fflush(stderr);
#ifdef _WIN32
    leave_console();
#endif
    _Exit(code);
}

SCT_COLD void sct_rt_exit(void) {
    if (roots.n > 0) sct_collect_cycles();
    if (sct_before_end != NULL) {
        sct_before_end();
        if (roots.n > 0) sct_collect_cycles();
    }
    sct_flush();
    if (getenv("SCEPTER_STATS") != NULL) {
        fprintf(stderr,
                "scepter stats: %llu allocations, %llu frees, %llu reused from a free list, "
                "peak %llu objects alive, %llu on the stack\n",
                (unsigned long long)sct_stat_allocs, (unsigned long long)sct_stat_frees,
                (unsigned long long)sct_stat_reuses, (unsigned long long)sct_stat_peak,
                (unsigned long long)sct_stat_stack);
#ifdef SCT_COUNT_RC
        fprintf(stderr, "scepter stats: %llu reference count operations\n",
                (unsigned long long)sct_stat_rc_ops);
#endif
        fprintf(stderr, "scepter stats: %llu cycle collections, %llu objects freed in cycles\n",
                (unsigned long long)sct_stat_collections,
                (unsigned long long)sct_stat_cycles_freed);
    }
#ifndef SCT_RELEASE
    if (live_objects == NULL) return;
    size_t count = 0;
    for (sct_obj *o = live_objects; o != NULL; o = o->dbg_next) count++;
    fprintf(stderr, "error: memory leak: %llu object%s never freed\n", (unsigned long long)count,
            count == 1 ? " was" : "s were");
    /* one line per (type, site), at most 10 */
    int shown = 0;
    for (sct_obj *o = live_objects; o != NULL && shown < 10; o = o->dbg_next) {
        int seen = 0;
        for (sct_obj *p = live_objects; p != o; p = p->dbg_next) {
            if (p->type == o->type && p->dbg_site == o->dbg_site) seen = 1;
        }
        if (seen) continue;
        size_t n = 0;
        for (sct_obj *p = o; p != NULL; p = p->dbg_next) {
            if (p->type == o->type && p->dbg_site == o->dbg_site) n++;
        }
        fprintf(stderr, "  %llu x %s, allocated in %s\n", (unsigned long long)n, o->type->name,
                o->dbg_site);
        shown++;
    }
    exit(71);
#endif
}

const sct_type sct_type_str = {"str", NULL, NULL SCT_EACH(NULL)};


/* A new string of `n` bytes copied from `bytes` (left for the caller to fill if NULL), in a buffer of
 * `cap` >= n bytes. */
static sct_str new_str_cap(const char *bytes, size_t n, size_t cap) {
    sct_strobj *o = (sct_strobj *)sct_new(sizeof(sct_strobj) + cap, &sct_type_str, "str");
    o->cap = (int64_t)cap;
    o->used = (int64_t)n;
    char *p = (char *)(o + 1);
    if (n > 0 && bytes != NULL) memcpy(p, bytes, n);
    return (sct_str){p, (int64_t)n, &o->hdr};
}

static sct_str new_str(const char *bytes, size_t n) { return new_str_cap(bytes, n, n); }

/* ---- errors ---- */

static void digits_of(char *out, size_t cap, sct_i128 v) {
    char tmp[48];
    size_t n = 0;
    int neg = v < 0;
    unsigned __int128 u = neg ? (unsigned __int128)0 - (unsigned __int128)v : (unsigned __int128)v;
    do {
        /* Divided by hand, 32 bits at a time: a division of 128 bits is a function that the libraries of Microsoft do not have. */
        uint64_t rest = 0;
        unsigned __int128 q = 0;
        for (int shift = 96; shift >= 0; shift -= 32) {
            const uint64_t part = rest << 32 | (uint32_t)(u >> shift);
            q |= (unsigned __int128)(part / 10) << shift;
            rest = part % 10;
        }
        tmp[n++] = (char)('0' + (int)rest);
        u = q;
    } while (u != 0 && n < sizeof tmp);
    size_t k = 0;
    if (neg && k + 1 < cap) out[k++] = '-';
    while (n > 0 && k + 1 < cap) out[k++] = tmp[--n];
    out[k] = '\0';
}

static struct {
    sct_par_body close;
    void *it;
} *open_blocks = NULL;
static int open_count = 0, open_room = 0;

void sct_with_push(sct_par_body body, void *const *env, int64_t lo, int64_t hi) {
    (void)lo, (void)hi;
    if (sct_par_active) return; /* the list belongs to the main thread: see sct_with_close */
    if (open_count == open_room) {
        open_room = open_room > 0 ? 2 * open_room : 16;
        open_blocks = sct_xrealloc(open_blocks, (size_t)open_room * sizeof *open_blocks);
    }
    open_blocks[open_count].close = body;
    open_blocks[open_count++].it = env[0];
}

void sct_i_with_pop(void) {
    if (!sct_par_active && open_count > 0) open_count--;
}

int sct_with_open(void) { return open_count; }
void (*sct_before_close)(void) = NULL;

void sct_with_close(int except) {
    /* In a loop on several threads the others are still working with what would be closed here. */
    if (sct_par_active) return;
    if (open_count > except && sct_before_close != NULL) sct_before_close();
    while (open_count > except) {
        /* First off the list: an error in `__exit__` goes on with the next one. */
        const sct_par_body close = open_blocks[--open_count].close;
        void *const env[1] = {open_blocks[open_count].it};
        /* After "recursion is too deep", `__exit__` needs some room. */
        if (sct_depth > SCT_MAX_DEPTH - 500) sct_depth = SCT_MAX_DEPTH - 500;
        close(env, 0, 1);
    }
}

/* The error that ends the program. Another one in `__exit__`, on the way out, does not hide it. */
static struct {
    const char *code, *title, *label;
    const sct_loc *loc;
} first;

void sct_panic(const char *code, const char *title, const sct_loc *loc, const char *label) {
#ifdef SCT_RECOVER
    error_in_module(code, title, loc, label);
#endif
    if (first.code != NULL) {
        code = first.code, title = first.title, label = first.label, loc = first.loc;
    } else if (!sct_par_active) {
        first.title = title, first.label = label, first.loc = loc, first.code = code;
    }
    sct_with_close(0);
    if (sct_par_active) rt_lock(); /* one error report; the other threads wait here until exit */
    sct_flush();
#ifdef _WIN32
    const UINT page = errors_begin();
#endif
    char number[16];
    snprintf(number, sizeof number, "%d", (int)loc->line);
    int pad = (int)strlen(number);
    fprintf(stderr, "error[%s]: %s\n", code, title);
    fprintf(stderr, "%*s--> %s:%d:%d\n", pad, "", loc->file, (int)loc->line, (int)loc->col);
    fprintf(stderr, "%*s |\n", pad, "");
    fprintf(stderr, "%s | %s\n", number, loc->text);
    fprintf(stderr, "%*s | %*s", pad, "", (int)(loc->col - 1), "");
    for (int i = 0; i < loc->width; i++) fputc('^', stderr);
    if (label != NULL && label[0] != '\0') fprintf(stderr, " %s", label);
    fputc('\n', stderr);
    fflush(stderr);
#ifdef _WIN32
    errors_end(page);
#endif
    sct_leave(70);
}

void sct_overflow(const sct_loc *loc, const char *type_name) {
    char label[64];
    snprintf(label, sizeof label, "does not fit in %s", type_name);
    sct_panic("E0503", "integer overflow", loc, label);
}

void sct_div_zero(const sct_loc *loc) {
    sct_panic("E0501", "division by zero", loc, "the divisor is zero");
}

void sct_index_error(const sct_loc *loc, sct_i128 index, int64_t len) {
    char num[48];
    char label[128];
    digits_of(num, sizeof num, index);
    snprintf(label, sizeof label, "the index is %s, but the list has %" PRId64 " items", num, len);
    sct_panic("E0502", "index out of range", loc, label);
}

#ifdef SCT_RECOVER
uintptr_t sct_stack_low = UINTPTR_MAX;

uintptr_t sct_stack_end(void) {
#ifdef _WIN32
    ULONG_PTR low = 0, high = 0;
    GetCurrentThreadStackLimits(&low, &high);
    return (uintptr_t)low;
#else
    /* To ask is slow on Linux: for the first thread it reads a file. */
    static _Thread_local uintptr_t known = 0;
    if (known != 0) return known;
#ifdef __APPLE__
    known = (uintptr_t)pthread_get_stackaddr_np(pthread_self()) - pthread_get_stacksize_np(pthread_self());
#elif defined(__linux__)
    pthread_attr_t a;
    void *low = NULL;
    size_t size = 0;
    if (pthread_getattr_np(pthread_self(), &a) == 0) {
        if (pthread_attr_getstack(&a, &low, &size) == 0) known = (uintptr_t)low;
        pthread_attr_destroy(&a);
    }
#endif
    return known;
#endif
}

/* So much has to be left: for functions that are no part of the recursion, for the runtime, and for Python, which gets the error. */
#define SCT_STACK_LEFT 131072

void sct_stack_check(uintptr_t here, const sct_loc *loc) {
    if (sct_par_active) return; /* maybe another thread, with a stack somewhere else */
    if (sct_stack_low == UINTPTR_MAX) {
        const uintptr_t end = sct_stack_end();
        /* Of a small stack a quarter */
        const uintptr_t left = here > end && (here - end) / 4 < SCT_STACK_LEFT ? (here - end) / 4 : SCT_STACK_LEFT;
        sct_stack_low = end == 0 ? 0 : end + left;
        if (here >= sct_stack_low) return;
    }
    sct_stack_overflow(loc);
}
#endif

void sct_stack_overflow(const sct_loc *loc) {
    sct_panic("E0504", "stack overflow", loc, "recursion is too deep");
}

void sct_bad_shift(const sct_loc *loc, sct_i128 amount) {
    char num[48];
    char label[80];
    digits_of(num, sizeof num, amount);
    snprintf(label, sizeof label, "shift by %s", num);
    sct_panic("E0505", "invalid shift amount", loc, label);
}

void sct_neg_exponent(const sct_loc *loc) {
    sct_panic("E0505", "negative exponent for an integer", loc, "");
}

void sct_convert_overflow(const sct_loc *loc, const char *type_name, sct_i128 value) {
    char num[48];
    char label[128];
    digits_of(num, sizeof num, value);
    snprintf(label, sizeof label, "%s does not fit in %s", num, type_name);
    sct_panic("E0503", "integer overflow", loc, label);
}

void sct_convert_nonfinite(const sct_loc *loc, const char *type_name, double value) {
    char title[96];
    const char *shown = isnan(value) ? "nan" : (value < 0 ? "-inf" : "inf");
    snprintf(title, sizeof title, "cannot convert %s to %s", shown, type_name);
    sct_panic("E0503", title, loc, "");
}

void sct_convert_toobig(const sct_loc *loc, const char *type_name, double value) {
    char num[400];
    if (fabs(value) < 1.0e38) {
        /* A whole number of 53 bits and a power of two: see sct_float_to_int. */
        int power = 0;
        sct_i128 whole = (int64_t)ldexp(frexp(fabs(value), &power), 53);
        whole = power >= 53 ? whole << (power - 53) : whole >> (53 - power);
        digits_of(num, sizeof num, value < 0 ? -whole : whole);
    } else {
        snprintf(num, sizeof num, "%.0f", value);
    }
    char label[512];
    snprintf(label, sizeof label, "%s does not fit in %s", num, type_name);
    sct_panic("E0503", "integer overflow", loc, label);
}

void sct_float_pow_error(const sct_loc *loc, int kind) {
    if (kind == 0) sct_panic("E0501", "division by zero", loc, "zero to a negative power");
    if (kind == 1) sct_panic("E0505", "result is not a real number", loc, "");
    sct_panic("E0503", "result is too large", loc, "");
}

void sct_internal(const char *what) {
    sct_flush();
    fprintf(stderr, "internal error: %s\n", what);
    exit(70);
}

/* ---- floating point with Python's rules ---- */

double sct_fdiv_f64(double vx, double wx, const sct_loc *l) {
    if (SCT_CHECK_BOUNDS && wx == 0.0) sct_div_zero(l);
    double mod = fmod(vx, wx);
    double div = (vx - mod) / wx;
    if (mod != 0.0) {
        /* make the remainder have the same sign as the divisor */
        if ((wx < 0.0) != (mod < 0.0)) {
            mod += wx;
            div -= 1.0;
        }
    }
    double floordiv;
    if (div != 0.0) {
        /* snap the quotient to the nearest integral value */
        floordiv = floor(div);
        if (div - floordiv > 0.5) floordiv += 1.0;
    } else {
        floordiv = copysign(0.0, vx / wx);
    }
    return floordiv;
}

double sct_mod_f64(double vx, double wx, const sct_loc *l) {
    if (SCT_CHECK_BOUNDS && wx == 0.0) sct_div_zero(l);
    double mod = fmod(vx, wx);
    if (mod != 0.0) {
        if ((wx < 0.0) != (mod < 0.0)) mod += wx;
    } else {
        mod = copysign(0.0, wx);
    }
    return mod;
}

#ifdef _WIN32
/* On Windows, MinGW's own pow() is not correctly rounded (10.0 ** 300.0 comes out one digit off),
 * while CPython uses the Universal C Runtime's pow(). Use the same one, so a compiled program prints
 * what the interpreter prints. If ucrtbase.dll cannot be found, fall back to the linked pow(). */
typedef double (*sct_pow_fn)(double, double);
static double libm_pow(double a, double b) {
    static sct_pow_fn fn = NULL;
    if (fn == NULL) {
        HMODULE h = LoadLibraryA("ucrtbase.dll");
        void *p = h ? (void *)GetProcAddress(h, "pow") : NULL;
        fn = p ? (sct_pow_fn)p : pow;
    }
    return fn(a, b);
}
#else
#define libm_pow pow
#endif

double sct_pow_f64(double v, double w, const sct_loc *l) {
    if (v == 0.0 && w < 0.0) sct_float_pow_error(l, 0);
    if (v < 0.0 && isfinite(v) && isfinite(w) && w != floor(w)) sct_float_pow_error(l, 1);
    double r = libm_pow(v, w);
    if (isinf(r) && isfinite(v) && isfinite(w)) sct_float_pow_error(l, 2);
    return r;
}

/* ---- strings ---- */

/* The result always carries one reference of its own (the caller drops it). */
sct_str sct_str_concat(sct_str a, sct_str b) {
    if (a.len == 0) {
        sct_str_dup(b);
        return b;
    }
    if (b.len == 0) {
        sct_str_dup(a);
        return a;
    }
    sct_str r = new_str(NULL, (size_t)(a.len + b.len));
    memcpy((char *)r.ptr, a.ptr, (size_t)a.len);
    memcpy((char *)r.ptr + a.len, b.ptr, (size_t)b.len);
    return r;
}

#if defined(SCT_RECOVER) && defined(SCT_RELEASE) && !defined(SCT_NO_POOL)
/* It may be somewhere else afterwards, and in a `par for` other threads change the links of the objects next to it. So it leaves the
 * list for that time. */
static sct_strobj *grow_in_list(sct_strobj *o, size_t size) {
    const int par = sct_par_active;
    if (par) rt_lock();
    sct_made *const list = MADE(o)->before;
    made_unlink(MADE(o));
    __atomic_fetch_add(&sct_stat_system, 1, __ATOMIC_RELAXED);
    char *const p = (char *)realloc(MADE(o), size + IN_FRONT);
    if (p != NULL) o = (sct_strobj *)(void *)(p + IN_FRONT);
    made_link(list, MADE(o));
    if (par) rt_unlock();
    if (p == NULL) sct_out_of_memory();
    return o;
}
#endif

sct_str sct_str_append_slow(sct_str a, sct_str b) {
    if (b.len == 0) return a;
    int64_t n = a.len + b.len;
    /* A new buffer with room to grow (x1.5), so repeated appends are amortized O(1) per byte. */
    size_t cap = (size_t)n + (size_t)n / 2;
    if (cap < 16) cap = 16;
#if defined(SCT_RELEASE) && !defined(SCT_NO_POOL)
    /* A big buffer that only we hold grows where it is (debug builds keep objects on a list). */
    sct_strobj *o = (sct_strobj *)a.owner;
    if (o != NULL && o->hdr.rc == 1 && o->hdr.cls == 0 && a.ptr == (const char *)(o + 1) &&
        a.len == o->used && b.owner != &o->hdr) {
#ifdef SCT_RECOVER
        o = grow_in_list(o, sizeof(sct_strobj) + cap);
#else
        o = (sct_strobj *)sct_xrealloc(o, sizeof(sct_strobj) + cap);
#endif
        o->cap = (int64_t)cap;
        o->used = n;
        memcpy((char *)(o + 1) + a.len, b.ptr, (size_t)b.len);
        if (!sct_par_active) sct_stat_reuses++;
        return (sct_str){(const char *)(o + 1), n, &o->hdr};
    }
#endif
    sct_str r = new_str_cap(NULL, (size_t)n, cap);
    sct_copy((char *)r.ptr, a.ptr, (size_t)a.len);
    sct_copy((char *)r.ptr + a.len, b.ptr, (size_t)b.len);
    sct_str_drop(a);
    return r;
}

int64_t sct_str_len(sct_str s) {
    int64_t n = 0;
    for (int64_t i = 0; i < s.len; i++) {
        if (((unsigned char)s.ptr[i] & 0xC0u) != 0x80u) n++;
    }
    return n;
}

/* ---- text buffers ---- */

sct_buf sct_print_buf = {NULL, 0, 0};

void sct_buf_grow(sct_buf *b, size_t extra) {
    size_t need = b->len + extra;
    size_t cap = b->cap ? b->cap : 256;
    while (cap < need) cap *= 2;
    __atomic_fetch_add(&sct_stat_system, 1, __ATOMIC_RELAXED);
    char *p = (char *)realloc(b->data, cap);
    if (p == NULL) sct_out_of_memory();
    b->data = p;
    b->cap = cap;
}

void sct_print_end(void) {
    sct_buf_putc(&sct_print_buf, '\n');
#ifdef SCT_RECOVER
    /* Python writes it, and may print something else meanwhile, also in another thread. */
    const sct_buf text = sct_print_buf;
    sct_print_buf = (sct_buf){NULL, 0, 0};
    put_out(text.data, text.len, false);
    free(text.data);
#else
    put_out(sct_print_buf.data, sct_print_buf.len, false);
    sct_print_buf.len = 0;
#endif
}

int sct_fmt_depth = 0;

sct_str sct_buf_take(sct_buf *b) {
    sct_str s = new_str(b->data, b->len);
    b->len = 0;
    return s;
}

void sct_buf_i64(sct_buf *b, int64_t v) {
    char tmp[32];
    int n = snprintf(tmp, sizeof tmp, "%" PRId64, v);
    sct_buf_putn(b, tmp, (size_t)n);
}

void sct_buf_u64(sct_buf *b, uint64_t v) {
    char tmp[32];
    int n = snprintf(tmp, sizeof tmp, "%" PRIu64, v);
    sct_buf_putn(b, tmp, (size_t)n);
}

void sct_buf_i128(sct_buf *b, sct_i128 v) {
    char tmp[64];
    digits_of(tmp, sizeof tmp, v);
    sct_buf_puts(b, tmp);
}

void sct_buf_bool(sct_buf *b, bool v) { sct_buf_puts(b, v ? "True" : "False"); }

void sct_buf_str(sct_buf *b, sct_str s, int top) {
    if (top) {
        sct_buf_putn(b, s.ptr, (size_t)s.len);
        return;
    }
    sct_buf_putc(b, '"');
    for (int64_t i = 0; i < s.len; i++) {
        char c = s.ptr[i];
        switch (c) {
        case '\\': sct_buf_puts(b, "\\\\"); break;
        case '"': sct_buf_puts(b, "\\\""); break;
        case '\n': sct_buf_puts(b, "\\n"); break;
        case '\t': sct_buf_puts(b, "\\t"); break;
        case '\0': sct_buf_puts(b, "\\0"); break;
        default: sct_buf_putc(b, c);
        }
    }
    sct_buf_putc(b, '"');
}

/* Lay out the shortest digits `D` (no point) and decimal exponent `e` of a positive number the way
 * Python's repr() does: fixed notation for exponents -4 to 15, scientific outside. */
static void put_float_layout(sct_buf *b, const char *digits, int e) {
    int n = (int)strlen(digits);
    int decpt = e + 1; /* the value is 0.DIGITS * 10^decpt */
    char tmp[32];
    if (decpt <= -4 || decpt > 16) {
        sct_buf_putc(b, digits[0]);
        if (n > 1) {
            sct_buf_putc(b, '.');
            sct_buf_putn(b, digits + 1, (size_t)(n - 1));
        }
        int x = decpt - 1;
        int len = snprintf(tmp, sizeof tmp, "e%c%02d", x < 0 ? '-' : '+', x < 0 ? -x : x);
        sct_buf_putn(b, tmp, (size_t)len);
    } else if (decpt <= 0) {
        sct_buf_puts(b, "0.");
        for (int i = 0; i < -decpt; i++) sct_buf_putc(b, '0');
        sct_buf_putn(b, digits, (size_t)n);
    } else if (decpt >= n) {
        sct_buf_putn(b, digits, (size_t)n);
        for (int i = 0; i < decpt - n; i++) sct_buf_putc(b, '0');
        sct_buf_puts(b, ".0");
    } else {
        sct_buf_putn(b, digits, (size_t)decpt);
        sct_buf_putc(b, '.');
        sct_buf_putn(b, digits + decpt, (size_t)(n - decpt));
    }
}

static int exact_digits(double x, char *out, int *exp10);
static double read_double(const char *text);

/* The shortest digits that read back as the same number (as a double, or as a float), rounded
 * correctly: for p = 1, 2, ... round the exact decimal expansion to p digits (half to even) until
 * one reads back. That is Python's repr. (printf's "%.*e" is not correctly rounded on MinGW, which
 * made 1962311374373454.2 print as ...454.3; found by a differential test in P3-M5.) */
static void shortest_digits(double x, int is_f32, char *digits, int *exp10) {
    if (x == 0.0) {
        digits[0] = '0';
        digits[1] = '\0';
        *exp10 = 0;
        return;
    }
    char all[800];
    int e0;
    int n = exact_digits(x, all, &e0);
    int max_p = is_f32 ? 9 : 17;
    for (int p = 1; p <= max_p; p++) {
        int e = e0;
        int k = p < n ? p : n;
        memcpy(digits, all, (size_t)k);
        if (p < n) {
            int up = all[p] > '5';
            if (all[p] == '5') {
                int rest = 0;
                for (int i = p + 1; i < n && !rest; i++) rest = all[i] != '0';
                up = rest || ((digits[k - 1] - '0') & 1);
            }
            for (int i = k - 1; up && i >= 0; i--) {
                if (digits[i] == '9') {
                    digits[i] = '0';
                } else {
                    digits[i]++;
                    up = 0;
                }
            }
            if (up) { /* 99..9 rounded up to 100..0 */
                memmove(digits + 1, digits, (size_t)k - 1);
                digits[0] = '1';
                e++;
            }
        }
        while (k > 1 && digits[k - 1] == '0') k--;
        digits[k] = '\0';
        *exp10 = e;
        char text[64];
        snprintf(text, sizeof text, "%c.%se%d", digits[0], k > 1 ? digits + 1 : "0", e);
        double back = read_double(text);
        int same = is_f32 ? ((float)back == (float)x) : (back == x);
        if (same) return;
    }
}

static void buf_float(sct_buf *b, double v, int is_f32) {
    if (isnan(v)) {
        sct_buf_puts(b, "nan");
        return;
    }
    if (isinf(v)) {
        sct_buf_puts(b, v < 0 ? "-inf" : "inf");
        return;
    }
    if (signbit(v)) sct_buf_putc(b, '-');
    double x = fabs(v);
    char digits[40];
    int e = 0;
    shortest_digits(x, is_f32, digits, &e);
    put_float_layout(b, digits, e);
}

void sct_buf_f64(sct_buf *b, double v) { buf_float(b, v, 0); }

void sct_buf_f32(sct_buf *b, float v) { buf_float(b, (double)v, 1); }

/* ---- standard library intrinsics (stdlib/intrinsics.txt) ----
 * Each must behave exactly like its prototype twin in prototype/scepter_proto/intrinsics.py. */

static const sct_str EMPTY_STR = {"", 0, NULL};

/* A NUL-terminated copy of `s` (the caller frees it). */
static char *c_string_of(sct_str s) {
    char *c = (char *)sct_xrealloc(NULL, (size_t)s.len + 1);
    if (s.len > 0) memcpy(c, s.ptr, (size_t)s.len);
    c[s.len] = '\0';
    return c;
}

static sct_str str_of_c(const char *c) { return new_str(c, strlen(c)); }

#ifdef _WIN32
/* Windows passes arguments, environment variables and paths in UTF-16; Python sees them as text,
 * so convert to and from UTF-8 (the ANSI versions would mangle anything outside the code page). */
static char *wide_to_utf8(const wchar_t *w) {
    int n = WideCharToMultiByte(CP_UTF8, 0, w, -1, NULL, 0, NULL, NULL);
    char *s = (char *)sct_xrealloc(NULL, (size_t)(n > 0 ? n : 1));
    if (n <= 0) s[0] = '\0';
    else WideCharToMultiByte(CP_UTF8, 0, w, -1, s, n, NULL, NULL);
    return s;
}

/* With `\\?\` in front, Windows takes paths of more than 260 characters, but only whole ones, without `/` and `..`. */
static wchar_t *long_path(wchar_t *w) {
    if (wcsncmp(w, L"\\\\?\\", 4) == 0 || wcsncmp(w, L"\\\\.\\", 4) == 0) return w;
    const DWORD n = GetFullPathNameW(w, 0, NULL, NULL); /* with the zero at the end */
    if (n < 248) return w;                              /* folders may only have 248 */
    wchar_t *full = (wchar_t *)sct_xrealloc(NULL, n * sizeof(wchar_t));
    const DWORD got = GetFullPathNameW(w, n, full, NULL);
    if (got == 0 || got >= n) {
        free(full);
        return w;
    }
    /* \\server\share is \\?\UNC\server\share */
    const bool share = full[0] == L'\\' && full[1] == L'\\';
    const wchar_t *front = share ? L"\\\\?\\UNC\\" : L"\\\\?\\";
    const size_t k = wcslen(front), skip = share ? 2 : 0;
    wchar_t *r = (wchar_t *)sct_xrealloc(NULL, (k + n) * sizeof(wchar_t));
    memcpy(r, front, k * sizeof(wchar_t));
    memcpy(r + k, full + skip, (got + 1 - skip) * sizeof(wchar_t));
    free(full);
    free(w);
    return r;
}

static wchar_t *utf8_to_wide(sct_str s) {
    int n = s.len > 0 ? MultiByteToWideChar(CP_UTF8, 0, s.ptr, (int)s.len, NULL, 0) : 0;
    wchar_t *w = (wchar_t *)sct_xrealloc(NULL, ((size_t)n + 1) * sizeof(wchar_t));
    if (n > 0) MultiByteToWideChar(CP_UTF8, 0, s.ptr, (int)s.len, w, n);
    w[n] = 0;
    return w;
}

typedef LPWSTR *(WINAPI *sct_argv_fn)(LPCWSTR, int *);
static void load_args(int argc, char **argv) {
    sct_argc_ = argc;
    sct_argv_ = argv;
    HMODULE h = LoadLibraryA("shell32.dll");
    void *p = h ? (void *)GetProcAddress(h, "CommandLineToArgvW") : NULL;
    if (p == NULL) return; /* keep the ANSI arguments */
    int n = 0;
    LPWSTR *w = ((sct_argv_fn)p)(GetCommandLineW(), &n);
    if (w == NULL) return;
    char **v = (char **)sct_xrealloc(NULL, (size_t)(n > 0 ? n : 1) * sizeof(char *));
    for (int i = 0; i < n; i++) v[i] = wide_to_utf8(w[i]); /* kept for the whole run */
    sct_argc_ = n;
    sct_argv_ = v;
}

/* libm from ucrtbase.dll, the one CPython uses (see libm_pow). */
typedef double (*sct_f1)(double);
typedef double (*sct_f2)(double, double);
static void *ucrt(const char *name) {
    static HMODULE h = NULL;
    if (h == NULL) h = LoadLibraryA("ucrtbase.dll");
    return h ? (void *)GetProcAddress(h, name) : NULL;
}
#define SCT_LIBM1(NAME)                                                                            \
    double sct_i_##NAME(double x) {                                                                \
        static sct_f1 fn = NULL;                                                                   \
        if (fn == NULL) {                                                                          \
            void *p = ucrt(#NAME);                                                                 \
            fn = p ? (sct_f1)p : NAME;                                                             \
        }                                                                                          \
        return fn(x);                                                                              \
    }
double sct_i_atan2(double y, double x) {
    static sct_f2 fn = NULL;
    if (fn == NULL) {
        void *p = ucrt("atan2");
        fn = p ? (sct_f2)p : atan2;
    }
    return fn(y, x);
}
#else
static void load_args(int argc, char **argv) {
    sct_argc_ = argc;
    sct_argv_ = argv;
}
#define SCT_LIBM1(NAME)                                                                            \
    double sct_i_##NAME(double x) { return NAME(x); }
double sct_i_atan2(double y, double x) { return atan2(y, x); }
#endif

SCT_LIBM1(sin)
SCT_LIBM1(cos)
SCT_LIBM1(tan)
SCT_LIBM1(asin)
SCT_LIBM1(acos)
SCT_LIBM1(atan)
SCT_LIBM1(exp)
SCT_LIBM1(log)
SCT_LIBM1(log10)

double sct_i_floor(double x) { return floor(x); }
double sct_i_ceil(double x) { return ceil(x); }

int64_t sct_i_clock_ns(void) {
#ifdef _WIN32
    static LARGE_INTEGER freq = {0};
    if (freq.QuadPart == 0) QueryPerformanceFrequency(&freq);
    LARGE_INTEGER c;
    QueryPerformanceCounter(&c);
    int64_t f = freq.QuadPart;
    return (c.QuadPart / f) * 1000000000 + (c.QuadPart % f) * 1000000000 / f;
#else
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (int64_t)ts.tv_sec * 1000000000 + ts.tv_nsec;
#endif
}

void sct_i_sleep_ms(int64_t ms) {
    if (ms <= 0) return;
    sct_flush();
#ifdef _WIN32
    Sleep((DWORD)ms);
#else
    struct timespec ts = {(time_t)(ms / 1000), (long)(ms % 1000) * 1000000L};
    nanosleep(&ts, NULL);
#endif
}

int64_t sct_i_today(void) {
    time_t now = time(NULL);
#ifdef _WIN32
    struct tm t = *localtime(&now); /* one buffer per thread */
#else
    struct tm t;
    localtime_r(&now, &t);
#endif
    return (t.tm_year + 1900) * (int64_t)10000 + (t.tm_mon + 1) * 100 + t.tm_mday;
}

#ifdef __linux__
/* Containers are groups of programs with limits: files below /sys/fs/cgroup. The limits of every group above count too. */
#define CGROUP_ROOM 4200

static bool cgroup_first(char *path) {
    char line[4096];
    path[0] = '\0';
    FILE *f = fopen("/proc/self/cgroup", "r");
    if (f == NULL) return false;
    while (fgets(line, sizeof line, f) != NULL) {
        if (strncmp(line, "0::", 3) != 0) continue;
        line[strcspn(line, "\n")] = '\0';
        if (strcmp(line + 3, "/") != 0) snprintf(path, CGROUP_ROOM, "%s", line + 3);
    }
    fclose(f);
    return true;
}

static bool cgroup_above(char *path) {
    char *end = strrchr(path, '/');
    if (end != NULL) *end = '\0';
    return end != NULL;
}

/* The first line of a file of a group. */
static bool cgroup_read(const char *path, const char *file, char *to, size_t size) {
    char name[CGROUP_ROOM + 100];
    snprintf(name, sizeof name, "/sys/fs/cgroup%s/%s", path, file);
    FILE *f = fopen(name, "r");
    const bool there = f != NULL && fgets(to, (int)size, f) != NULL;
    if (f != NULL) fclose(f);
    return there;
}

/* What is left of the limit of a group. Its files that nobody has read for a while count as used, and are given back at once. */
static void cgroup_memory(const char *path, const char *limit, const char *used, const char *idle, int64_t *least) {
    char most[64], now[64], line[256], name[CGROUP_ROOM + 100];
    if (!cgroup_read(path, limit, most, sizeof most) || strncmp(most, "max", 3) == 0) return;
    if (!cgroup_read(path, used, now, sizeof now)) return;
    int64_t left = strtoll(most, NULL, 10) - strtoll(now, NULL, 10);
    snprintf(name, sizeof name, "/sys/fs/cgroup%s/memory.stat", path);
    FILE *f = fopen(name, "r");
    while (f != NULL && fgets(line, sizeof line, f) != NULL)
        if (strncmp(line, idle, strlen(idle)) == 0) left += strtoll(line + strlen(idle), NULL, 10);
    if (f != NULL) fclose(f);
    if (left > 0 && (*least == 0 || left < *least)) *least = left;
}
#endif

/* How much memory a program could still get without others having to give theirs away. 0: not known. */
int64_t sct_i_free_memory(void) {
#ifdef _WIN32
    MEMORYSTATUSEX m = {.dwLength = sizeof m};
    return GlobalMemoryStatusEx(&m) ? (int64_t)m.ullAvailPhys : 0;
#elif defined(__APPLE__)
    vm_statistics64_data_t v;
    mach_msg_type_number_t n = HOST_VM_INFO64_COUNT;
    if (host_statistics64(mach_host_self(), HOST_VM_INFO64, (host_info64_t)&v, &n) != KERN_SUCCESS) return 0;
    return ((int64_t)v.free_count + v.inactive_count + v.purgeable_count) * (int64_t)sysconf(_SC_PAGESIZE);
#elif defined(__linux__)
    long long kb = 0;
    char line[256], path[CGROUP_ROOM];
    FILE *f = fopen("/proc/meminfo", "r");
    while (f != NULL && kb == 0 && fgets(line, sizeof line, f) != NULL)
        if (strncmp(line, "MemAvailable:", 13) == 0) kb = strtoll(line + 13, NULL, 10);
    if (f != NULL) fclose(f);
    int64_t least = (int64_t)kb * 1024;
    for (bool more = cgroup_first(path); more; more = cgroup_above(path))
        cgroup_memory(path, "memory.max", "memory.current", "inactive_file ", &least);
    /* The older kind */
    cgroup_memory("/memory", "memory.limit_in_bytes", "memory.usage_in_bytes", "total_inactive_file ", &least);
    return least;
#else
    return 0;
#endif
}

int64_t sct_i_peak_memory(void) {
#ifdef _WIN32
    PROCESS_MEMORY_COUNTERS m = {.cb = sizeof m};
    return K32GetProcessMemoryInfo(GetCurrentProcess(), &m, sizeof m) ? (int64_t)m.PeakWorkingSetSize : 0;
#else
#ifdef __linux__
    /* getrusage counts what the program that started this one had in memory, too. */
    FILE *f = fopen("/proc/self/status", "r");
    if (f != NULL) {
        char line[256];
        long long kb = 0;
        while (kb == 0 && fgets(line, sizeof line, f) != NULL)
            if (strncmp(line, "VmHWM:", 6) == 0) kb = strtoll(line + 6, NULL, 10);
        fclose(f);
        if (kb > 0) return (int64_t)kb * 1024;
    }
#endif
    struct rusage u;
    if (getrusage(RUSAGE_SELF, &u) != 0) return 0;
#ifdef __APPLE__
    return (int64_t)u.ru_maxrss; /* bytes there, kilobytes elsewhere */
#else
    return (int64_t)u.ru_maxrss * 1024;
#endif
#endif
}

int64_t sct_i_arg_count(void) { return sct_argc_ > 1 ? sct_argc_ - 1 : 0; }

sct_str sct_i_program(void) { return sct_argc_ > 0 ? str_of_c(sct_argv_[0]) : EMPTY_STR; }

sct_str sct_i_arg(int64_t i) {
    if (i < 0 || i >= sct_i_arg_count()) return EMPTY_STR;
    return str_of_c(sct_argv_[i + 1]);
}

bool sct_i_env_has(sct_str name) {
#ifdef _WIN32
    wchar_t *w = utf8_to_wide(name);
    bool found = _wgetenv(w) != NULL;
    free(w);
#else
    char *c = c_string_of(name);
    bool found = getenv(c) != NULL;
    free(c);
#endif
    return found;
}

sct_str sct_i_env_get(sct_str name) {
#ifdef _WIN32
    wchar_t *w = utf8_to_wide(name);
    const wchar_t *v = _wgetenv(w);
    free(w);
    if (v == NULL) return EMPTY_STR;
    char *u = wide_to_utf8(v);
    sct_str r = str_of_c(u);
    free(u);
    return r;
#else
    char *c = c_string_of(name);
    const char *v = getenv(c);
    free(c);
    return v ? str_of_c(v) : EMPTY_STR;
#endif
}

static bool stdin_at_eof = false;

#ifdef _WIN32
/* A console gives umlauts only as UTF-16; its bytes are in the code page of the country. */
static int read_console(void) {
    static char bytes[1600];
    static int from = 0, to = 0;
    static WCHAR half = 0; /* the first half of a pair that was cut */
    if (from == to) {
        WCHAR w[513];
        DWORD n = 0, extra = half != 0;
        w[0] = half;
        if (!ReadConsoleW(GetStdHandle(STD_INPUT_HANDLE), w + extra, 512, &n, NULL)) return EOF;
        /* After Ctrl+C the program is about to end; it must not go on as if this were the end of the input. */
        if (n == 0 && GetLastError() == ERROR_OPERATION_ABORTED) Sleep(5000);
        if (n == 0 || w[0] == 26) return EOF; /* Ctrl+Z */
        n += extra;
        half = w[n - 1] >= 0xd800 && w[n - 1] < 0xdc00 ? w[n - 1] : 0;
        if (half != 0 && --n == 0) return read_console();
        from = 0;
        to = WideCharToMultiByte(CP_UTF8, 0, w, (int)n, bytes, sizeof bytes, NULL, NULL);
        if (to <= 0) return EOF;
    }
    return (unsigned char)bytes[from++];
}
#endif

static int read_byte(void) {
#ifdef _WIN32
    static int console = -1;
    if (console < 0) console = is_console(STD_INPUT_HANDLE);
    if (console) return read_console();
#endif
    return getchar();
}

sct_str sct_i_read_line(void) {
    sct_flush(); /* a prompt printed before reading must be visible */
    size_t n = 0, cap = 128;
    char *buf = (char *)sct_xrealloc(NULL, cap);
    int c;
    while ((c = read_byte()) != EOF && c != '\n') {
        if (n == cap) buf = (char *)sct_xrealloc(buf, cap *= 2);
        buf[n++] = (char)c;
    }
    if (c == EOF && n == 0) {
        stdin_at_eof = true;
        free(buf);
        return EMPTY_STR;
    }
    if (n > 0 && buf[n - 1] == '\r') n--;
    sct_str r = new_str(buf, n);
    free(buf);
    return r;
}

bool sct_i_stdin_eof(void) { return stdin_at_eof; }

void sct_i_eprint(sct_str text) {
#ifdef SCT_RECOVER
    if (sct_on_output != NULL) {
        sct_on_output(text.ptr, (size_t)text.len, true);
        sct_on_output("\n", 1, true);
        return;
    }
#endif
    sct_flush();
#ifdef _WIN32
    const UINT page = errors_begin();
#endif
    fwrite(text.ptr, 1, (size_t)text.len, stderr);
    fputc('\n', stderr);
    fflush(stderr);
#ifdef _WIN32
    errors_end(page);
#endif
}

void sct_i_write(sct_str text) {
    put_out(text.ptr, (size_t)text.len, true);
}

static char io_error[256] = "";

static void set_io_error(int err) {
    if (err == 0) io_error[0] = '\0';
    else snprintf(io_error, sizeof io_error, "%s", strerror(err));
}

void sct_set_io_error(const char *what) { snprintf(io_error, sizeof io_error, "%s", what ? what : ""); }

/* How many bytes the character at `p` has, of the `n` that are left; 0: not UTF-8. */
static int utf8_length(const unsigned char *p, int64_t n) {
    if (p[0] < 0x80) return 1;
    int size = p[0] >= 0xc2 && p[0] < 0xe0 ? 2 : (p[0] & 0xf0) == 0xe0 ? 3 : p[0] >= 0xf0 && p[0] < 0xf5 ? 4 : 0;
    if (size == 0 || size > n) return 0;
    for (int i = 1; i < size; i++)
        if ((p[i] & 0xc0) != 0x80) return 0;
    /* Longer than needed, half of a surrogate pair, or above U+10FFFF. */
    bool wrong = (p[0] == 0xe0 && p[1] < 0xa0) || (p[0] == 0xed && p[1] >= 0xa0) || (p[0] == 0xf0 && p[1] < 0x90) ||
                 (p[0] == 0xf4 && p[1] >= 0x90);
    return wrong ? 0 : size;
}

sct_str sct_str_repair(const char *text, int64_t n) {
    const unsigned char *p = (const unsigned char *)text;
    int64_t bad = 0;
    for (int64_t i = 0; i < n;) {
        int size = utf8_length(p + i, n - i);
        bad += size == 0;
        i += size ? size : 1;
    }
    if (n == 0) return EMPTY_STR;
    if (bad == 0) return new_str(text, (size_t)n);
    sct_str r = new_str_cap(NULL, 0, (size_t)(n + 2 * bad));
    char *out = (char *)r.ptr;
    for (int64_t i = 0; i < n;) {
        int size = utf8_length(p + i, n - i);
        memcpy(out, size ? text + i : "\xef\xbf\xbd", (size_t)(size ? size : 3));
        out += size ? size : 3;
        i += size ? size : 1;
    }
    r.len = ((sct_strobj *)r.owner)->used = out - r.ptr;
    return r;
}

#ifdef _WIN32
wchar_t *sct_wide_path(sct_str path) { return long_path(utf8_to_wide(path)); }
#endif

FILE *sct_open(sct_str path, const char *mode) {
#ifdef _WIN32
    wchar_t *w = sct_wide_path(path);
    wchar_t wmode[4] = {0};
    for (int i = 0; mode[i] != '\0' && i < 3; i++) wmode[i] = (wchar_t)mode[i];
    FILE *f = _wfopen(w, wmode);
    free(w);
#else
    char *c = c_string_of(path);
    FILE *f = fopen(c, mode);
    free(c);
#endif
    return f;
}

sct_str sct_i_file_read(sct_str path) {
    errno = 0;
    FILE *f = sct_open(path, "rb");
    if (f == NULL) {
        set_io_error(errno ? errno : ENOENT);
        return EMPTY_STR;
    }
    /* Read straight into a string's buffer: one step when the size is known, growing otherwise. */
    size_t n = 0, cap = 4096, got;
    if (fseek(f, 0, SEEK_END) == 0) {
        long size = ftell(f);
        if (size > 0) cap = (size_t)size + 1; /* + 1: the read that finds the end */
    }
    rewind(f);
    sct_str r = new_str_cap(NULL, 0, cap);
    while ((got = fread((char *)r.ptr + n, 1, cap - n, f)) > 0) {
        n += got;
        r.len = ((sct_strobj *)r.owner)->used = (int64_t)n;
        if (n == cap) {
            sct_str bigger = new_str_cap(r.ptr, n, cap *= 2);
            sct_str_drop(r);
            r = bigger;
        }
    }
    int failed = ferror(f);
    fclose(f);
    if (failed) {
        sct_str_drop(r);
        set_io_error(EIO);
        return EMPTY_STR;
    }
    set_io_error(0);
    return r;
}

bool sct_i_file_write(sct_str path, sct_str text, bool append) {
    errno = 0;
    FILE *f = sct_open(path, append ? "ab" : "wb");
    if (f == NULL) {
        set_io_error(errno ? errno : EACCES);
        return false;
    }
    size_t put = text.len > 0 ? fwrite(text.ptr, 1, (size_t)text.len, f) : 0;
    int closed = fclose(f);
    if (put != (size_t)text.len || closed != 0) {
        set_io_error(errno ? errno : EIO);
        return false;
    }
    set_io_error(0);
    return true;
}

bool sct_i_file_exists(sct_str path) {
#ifdef _WIN32
    wchar_t *w = sct_wide_path(path);
    DWORD a = GetFileAttributesW(w);
    free(w);
    return a != INVALID_FILE_ATTRIBUTES && !(a & FILE_ATTRIBUTE_DIRECTORY);
#else
    char *c = c_string_of(path);
    struct stat st;
    bool ok = stat(c, &st) == 0 && S_ISREG(st.st_mode);
    free(c);
    return ok;
#endif
}

bool sct_i_file_remove(sct_str path) {
    errno = 0;
#ifdef _WIN32
    wchar_t *w = sct_wide_path(path);
    int rc = _wremove(w);
    free(w);
#else
    char *c = c_string_of(path);
    int rc = remove(c);
    free(c);
#endif
    set_io_error(rc == 0 ? 0 : (errno ? errno : ENOENT));
    return rc == 0;
}

#ifndef SCT_TEST
/* std.testing outside of `scepter test` */
int64_t sct_i_draw_int(int64_t low, int64_t high) { return low > 0 ? low : high < 0 ? high : 0; }
double sct_i_draw_float(void) { return 0; }
double sct_i_draw_single(void) { return 0; }
bool sct_i_draw_more(int64_t count) { return (void)count, false; }
int64_t sct_i_draw_case(int64_t n) { return (void)n, 0; }
void sct_i_draw_level(int64_t change) { (void)change; }
sct_str sct_i_draw_str(void) { return EMPTY_STR; }
#endif

/* Files that stay open. The number of one is its place in the table and how often that was used before, so that the number of a
 * closed file never means another one. */
static struct {
    FILE *f;
    int64_t times;
    bool reads;
} *files = NULL;
static int64_t file_room = 0;

static FILE *file_of(int64_t handle) {
    const int64_t at = (handle & 0xffff) - 1;
    if (at >= 0 && at < file_room && files[at].f != NULL && files[at].times == handle >> 16) return files[at].f;
    snprintf(io_error, sizeof io_error, "the file is closed");
    return NULL;
}

int64_t sct_i_handle_open(sct_str path, sct_str mode) {
    const char m = mode.len == 1 ? mode.ptr[0] : 0;
    if (m != 'r' && m != 'w' && m != 'a') {
        snprintf(io_error, sizeof io_error, "a file is opened with \"r\", \"w\" or \"a\"");
        return 0;
    }
    int64_t at = 0;
    while (at < file_room && files[at].f != NULL) at++;
    if (at >= 0xffff) {
        set_io_error(EMFILE);
        return 0;
    }
    errno = 0;
    FILE *f = sct_open(path, m == 'r' ? "rb" : m == 'w' ? "wb" : "ab");
    if (f == NULL) {
        set_io_error(errno ? errno : ENOENT);
        return 0;
    }
    if (at == file_room) {
        const int64_t room = file_room > 0 ? 2 * file_room : 16;
        files = sct_xrealloc(files, (size_t)room * sizeof *files);
        memset(files + file_room, 0, (size_t)(room - file_room) * sizeof *files);
        file_room = room;
    }
    files[at].f = f;
    files[at].reads = m == 'r';
    files[at].times++;
    set_io_error(0);
    return files[at].times << 16 | (at + 1);
}

sct_str sct_i_handle_line(int64_t handle) {
    FILE *f = file_of(handle);
    /* Reading from a file that is being written would damage it on Windows. */
    if (f == NULL || !files[(handle & 0xffff) - 1].reads) return EMPTY_STR;
    char part[1024];
    char *line = NULL;
    size_t n = 0;
    /* A line may have a NUL in it, so fgets does not say how long it is. */
    int c = 0;
    size_t k = 0;
    while (c != '\n' && (c = getc(f)) != EOF) {
        part[k++] = (char)c;
        if (k == sizeof part) {
            line = sct_xrealloc(line, n + k);
            memcpy(line + n, part, k);
            n += k;
            k = 0;
        }
    }
    if (n == 0) return sct_str_repair(part, (int64_t)k);
    line = sct_xrealloc(line, n + k + 1);
    memcpy(line + n, part, k);
    sct_str r = sct_str_repair(line, (int64_t)(n + k));
    free(line);
    return r;
}

bool sct_i_handle_put(int64_t handle, sct_str text) {
    FILE *f = file_of(handle);
    if (f == NULL) return false;
    errno = 0;
    const bool good = fwrite(text.ptr, 1, (size_t)text.len, f) == (size_t)text.len;
    set_io_error(good ? 0 : errno ? errno : EIO);
    return good;
}

bool sct_i_handle_close(int64_t handle) {
    if (handle == 0) return true;
    FILE *f = file_of(handle);
    if (f == NULL) return false;
    files[(handle & 0xffff) - 1].f = NULL;
    errno = 0;
    const bool good = fclose(f) == 0;
    set_io_error(good ? 0 : errno ? errno : EIO);
    return good;
}

sct_str sct_i_io_error(void) { return io_error[0] ? str_of_c(io_error) : EMPTY_STR; }

int64_t sct_i_str_byte_len(sct_str s) { return s.len; }

int64_t sct_i_str_find(sct_str s, sct_str sub, int64_t start) {
    if (start < 0 || start > s.len) return -1;
    if (sub.len == 0) return start;
    for (int64_t i = start; i + sub.len <= s.len; i++) {
        if (s.ptr[i] == sub.ptr[0] && memcmp(s.ptr + i, sub.ptr, (size_t)sub.len) == 0) return i;
    }
    return -1;
}

/* A slice shares the bytes of `s` (one more reference to its owner): no copy. */
sct_str sct_i_str_slice(sct_str s, int64_t a, int64_t b) {
    if (a < 0) a = 0;
    if (b > s.len) b = s.len;
    if (a >= b) return EMPTY_STR;
    sct_dup(s.owner);
    return (sct_str){s.ptr + a, b - a, s.owner};
}

static sct_str ascii_case(sct_str s, bool upper) {
    if (s.len == 0) return EMPTY_STR;
    sct_str r = new_str(s.ptr, (size_t)s.len);
    char *p = (char *)r.ptr;
    for (int64_t i = 0; i < r.len; i++) {
        if (upper && p[i] >= 'a' && p[i] <= 'z') p[i] = (char)(p[i] - 32);
        if (!upper && p[i] >= 'A' && p[i] <= 'Z') p[i] = (char)(p[i] + 32);
    }
    return r;
}

sct_str sct_i_str_upper(sct_str s) { return ascii_case(s, true); }
sct_str sct_i_str_lower(sct_str s) { return ascii_case(s, false); }

void sct_i_exit(int64_t code) {
#ifndef SCT_RECOVER
    /* In `__exit__`, on the way out because of an error: that error is what counts. */
    if (first.code != NULL) sct_panic(first.code, first.title, first.loc, first.label);
    /* And of two `exit`s the first. */
    static bool leaving = false;
    static int64_t first_code;
    if (leaving) code = first_code;
    leaving = true;
    first_code = code;
    sct_with_close(0); /* in a module, whoever takes the error does it */
#endif
    sct_flush();
    sct_leave((int)code);
}

sct_str sct_i_str_char(int64_t n) {
    if (n < 0 || n > 0x10ffff || (n >= 0xd800 && n < 0xe000)) n = 0xfffd;
    char b[4];
    if (n < 0x80) {
        b[0] = (char)n;
        return new_str(b, 1);
    }
    int size = n < 0x800 ? 2 : n < 0x10000 ? 3 : 4;
    for (int i = size - 1; i > 0; i--, n >>= 6) b[i] = (char)(0x80 | (n & 63));
    b[0] = (char)((0xf00 >> size) | n); /* 110xxxxx, 1110xxxx, 11110xxx */
    return new_str(b, (size_t)size);
}

/* Exact fixed-point formatting. printf cannot be trusted with ties (MinGW rounds 0.5 to "1", Python
 * to "0"), so compute round_half_even(|x| * 10^d) exactly: a double is m * 2^e, which makes that a
 * small big-integer calculation, then write the digits. */
typedef struct big {
    uint32_t w[100]; /* little-endian 32-bit words: enough for 2^53 * 5^1074 (and 2^1024 * 10^40) */
    int n;
} big;

static void big_mul_small(big *b, uint32_t k) {
    uint64_t carry = 0;
    for (int i = 0; i < b->n; i++) {
        uint64_t t = (uint64_t)b->w[i] * k + carry;
        b->w[i] = (uint32_t)t;
        carry = t >> 32;
    }
    if (carry) b->w[b->n++] = (uint32_t)carry;
}

static int big_bit(const big *b, int i) {
    return i / 32 < b->n ? (int)((b->w[i / 32] >> (i % 32)) & 1u) : 0;
}

/* b = b / 2^k, rounded half to even. */
static void big_shr_even(big *b, int k) {
    int half = big_bit(b, k - 1), sticky = 0;
    for (int i = 0; i < k - 1 && !sticky; i++) sticky = big_bit(b, i);
    int words = k / 32, bits = k % 32;
    for (int i = 0; i < b->n; i++) {
        uint64_t lo = i + words < b->n ? b->w[i + words] : 0;
        uint64_t hi = i + words + 1 < b->n ? b->w[i + words + 1] : 0;
        b->w[i] = (uint32_t)(((hi << 32) | lo) >> bits);
    }
    b->n = b->n > words ? b->n - words : 0;
    while (b->n > 0 && b->w[b->n - 1] == 0) b->n--;
    if (half && (sticky || (b->n > 0 && (b->w[0] & 1u)))) {
        for (int i = 0;; i++) { /* add 1 */
            if (i == b->n) b->w[b->n++] = 0;
            if (++b->w[i] != 0) break;
        }
    }
}

static uint32_t big_div_small(big *b, uint32_t d) {
    uint64_t rem = 0;
    for (int i = b->n - 1; i >= 0; i--) {
        uint64_t cur = (rem << 32) | b->w[i];
        b->w[i] = (uint32_t)(cur / d);
        rem = cur % d;
    }
    while (b->n > 0 && b->w[b->n - 1] == 0) b->n--;
    return (uint32_t)rem;
}

/* Every decimal digit of x > 0, exactly (most significant first; at most ~770). x = m * 2^e, which
 * is m * 2^e for e >= 0 and m * 5^k * 10^-k for e = -k < 0: both are whole numbers times a power of
 * ten. Sets *exp10 to the decimal exponent of the first digit; returns the number of digits. */
static int exact_digits(double x, char *out, int *exp10) {
    int e;
    uint64_t m = (uint64_t)ldexp(frexp(x, &e), 53);
    e -= 53;
    while (m != 0 && (m & 1u) == 0) { /* smaller numbers: drop trailing zero bits */
        m >>= 1;
        e++;
    }
    big b = {{0}, 0};
    for (uint64_t v = m; v != 0; v >>= 32) b.w[b.n++] = (uint32_t)v;
    int k = 0;
    if (e > 0) {
        for (int i = e; i > 0; i -= 16) big_mul_small(&b, 1u << (i < 16 ? i : 16));
    } else {
        k = -e;
        for (int i = k; i > 0; i -= 13) { /* 5^13 < 2^32 */
            uint32_t f = 1;
            for (int j = 0; j < (i < 13 ? i : 13); j++) f *= 5;
            big_mul_small(&b, f);
        }
    }
    char rev[800];
    int n = 0;
    while (b.n > 0) {
        uint32_t chunk = big_div_small(&b, 1000000000u); /* nine digits at a time */
        for (int j = 0; j < 9 && (b.n > 0 || chunk != 0); j++) {
            rev[n++] = (char)('0' + chunk % 10);
            chunk /= 10;
        }
    }
    for (int i = 0; i < n; i++) out[i] = rev[n - 1 - i];
    *exp10 = n - 1 - k;
    return n;
}

sct_str sct_i_fmt_fixed(double x, int64_t digits) {
    if (isnan(x)) return SCT_STR("nan", 3);
    if (isinf(x)) return x > 0 ? SCT_STR("inf", 3) : SCT_STR("-inf", 4);
    int d = digits < 0 ? 0 : (digits > 40 ? 40 : (int)digits);
    int e;
    double frac = frexp(fabs(x), &e);
    uint64_t m = (uint64_t)ldexp(frac, 53); /* |x| = m * 2^(e - 53) exactly */
    e -= 53;
    big b = {{0}, 0};
    for (uint64_t v = m; v != 0; v >>= 32) b.w[b.n++] = (uint32_t)v;
    for (int i = 0; i < d; i++) big_mul_small(&b, 10);
    for (int k = e; k > 0; k -= 16) big_mul_small(&b, 1u << (k < 16 ? k : 16));
    if (e < 0) big_shr_even(&b, -e);
    char tmp[480];
    int n = 0;
    while (b.n > 0 || n <= d) tmp[n++] = (char)('0' + big_div_small(&b, 10));
    char out[490];
    int k = 0;
    if (signbit(x)) out[k++] = '-';
    for (int i = n - 1; i >= 0; i--) {
        out[k++] = tmp[i];
        if (i == d && d > 0) out[k++] = '.';
    }
    return new_str(out, (size_t)k);
}

/* MinGW's strtod is sometimes one unit in the last place off (found by a differential test against
 * Python's float()); the Universal C Runtime's is correctly rounded, so use that on Windows. */
typedef double (*sct_strtod_fn)(const char *, char **);
static double read_double(const char *text) {
    static sct_strtod_fn fn = NULL;
    if (fn == NULL) {
#ifdef _WIN32
        void *p = ucrt("strtod");
        fn = p ? (sct_strtod_fn)p : strtod;
#else
        fn = strtod;
#endif
    }
    return fn(text, NULL);
}

double sct_i_str_to_f64(sct_str s) {
    char *c = c_string_of(s);
    double v = read_double(c);
    free(c);
    return v;
}

/* E0507 for m[key] with a missing key; `label` holds "the key is <key as print shows it inside a
 * list>". */
void sct_key_error(sct_buf *label, const sct_loc *loc) {
    sct_buf_putc(label, '\0');
    sct_panic("E0507", "key not found", loc, label->data);
}

/* ---- the `par for` thread pool (P3-M7, DQ-38) ----
 *
 * Workers start on the first `par for` and live until the program ends. A loop is cut into chunks (about 8 per thread)
 * and every thread, the caller included, gets a connected range of them. Who is ready first takes half of what the
 * thread with the most work has left, and so on until nothing is left: fast cores do more chunks than slow ones, and
 * iterations that take longer than others do no harm. (With one counter that all threads take the next chunk from,
 * training a small GPT was 5% slower on an i3-1215U.) The caller returns when all
 * of them are done. A loop can use fewer threads than there are (`sct_i_set_threads`); the others
 * sleep on a condition of their own and cost nothing. Win32 threads on Windows, pthreads elsewhere. */

#define SCT_PAR_STACK ((size_t)64 << 20) /* like the main thread: debug builds allow 2,500 calls */

static struct {
    sct_par_body body;
    void *const *env;
    int64_t hi, chunk;
    int64_t lo;
    int busy;         /* workers still running the current loop (atomic) */
    uint64_t round;   /* how many loops there were << 16 | threads of this one: wakes the workers (atomic) */
} job;
#define SCT_MOST_THREADS 256
#define THREADS_OF(round) ((int)((round) & 0xffff))
static int pool_size = 0; /* threads in all, the caller included; 0 until the first loop */

#ifdef _WIN32
static CONDITION_VARIABLE pool_wake = CONDITION_VARIABLE_INIT, pool_done = CONDITION_VARIABLE_INIT,
                          pool_idle = CONDITION_VARIABLE_INIT;
static SRWLOCK pool_lock_ = SRWLOCK_INIT;
static void pool_lock(void) { AcquireSRWLockExclusive(&pool_lock_); }
static void pool_unlock(void) { ReleaseSRWLockExclusive(&pool_lock_); }
static void pool_wait(CONDITION_VARIABLE *c) { SleepConditionVariableSRW(c, &pool_lock_, INFINITE, 0); }
static void pool_signal_all(CONDITION_VARIABLE *c) { WakeAllConditionVariable(c); }
#else
static pthread_cond_t pool_wake = PTHREAD_COND_INITIALIZER, pool_done = PTHREAD_COND_INITIALIZER,
                      pool_idle = PTHREAD_COND_INITIALIZER;
static pthread_mutex_t pool_lock_ = PTHREAD_MUTEX_INITIALIZER;
static void pool_lock(void) { pthread_mutex_lock(&pool_lock_); }
static void pool_unlock(void) { pthread_mutex_unlock(&pool_lock_); }
static void pool_wait(pthread_cond_t *c) { pthread_cond_wait(c, &pool_lock_); }
static void pool_signal_all(pthread_cond_t *c) { pthread_cond_broadcast(c); }
#endif

/* Loops often follow each other closely (tensor code runs thousands per second), and waking a sleeping
 * thread takes longer than a small loop: look for work a little while before going to sleep. */
#ifndef SCT_SPINS
#define SCT_SPINS 4000
#endif
#define SPINS SCT_SPINS
/* Pieces per thread that a loop is cut into. */
#ifndef SCT_SPLIT
#define SCT_SPLIT 8
#endif
/* A laptop on battery parks most of its cores, and other programs use some: then there can be more threads than cores.
 * A thread that waits must not keep the core from the one it waits for, so it offers it every SCT_OFFER turns. */
#ifndef SCT_OFFER
#define SCT_OFFER 8
#endif
static inline void spin_pause(int turn) {
    if (turn % SCT_OFFER == SCT_OFFER - 1) {
#ifdef _WIN32
        SwitchToThread();
#else
        sched_yield();
#endif
        return;
    }
#if defined(__x86_64__) || defined(__i386__)
    __builtin_ia32_pause();
#elif defined(__aarch64__)
    __asm__ volatile("yield");
#endif
}

/* With -DSCT_PROFILE the pool says where the time of its loops goes, on stderr when the program ends:
 * how long the workers take to start, how long the caller waits for the last one, and which logical
 * processors do the work (on a chip with fast and slow cores that is the interesting part). */
#ifdef SCT_PROFILE
#ifndef _WIN32
#include <sched.h>
#endif
#define PROF_CPUS 64
#define PROF_SIZES 5
static struct { int64_t first, last, busy; int cpu, chunks; } prof_thread[256];
/* The number of this thread; 0 is the caller. On Windows not `__thread`: see `list_slot`. */
#ifdef _WIN32
static DWORD prof_slot = TLS_OUT_OF_INDEXES;
static void prof_set_me(int me) { TlsSetValue(prof_slot, (void *)(intptr_t)me); }
static int prof_get_me(void) { return prof_slot != TLS_OUT_OF_INDEXES ? (int)(intptr_t)TlsGetValue(prof_slot) : 0; }
#else
static __thread int prof_me = 0;
static void prof_set_me(int me) { prof_me = me; }
static int prof_get_me(void) { return prof_me; }
#endif
static struct { int64_t ns, chunks, ended_last; } prof_cpu[PROF_CPUS];
static struct { int64_t loops, wall, wake, tail, busy, idle_workers; } prof_size[PROF_SIZES];
static int64_t prof_begin, prof_from = 0, prof_to, prof_outside;

static int64_t prof_now(void) {
#ifdef _WIN32
    static int64_t f = 0;
    LARGE_INTEGER c;
    if (f == 0) {
        QueryPerformanceFrequency(&c);
        f = c.QuadPart;
    }
    QueryPerformanceCounter(&c);
    return (int64_t)((double)c.QuadPart * 1e9 / (double)f);
#else
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (int64_t)t.tv_sec * 1000000000 + t.tv_nsec;
#endif
}

static int prof_which_cpu(void) {
#ifdef _WIN32
    return (int)GetCurrentProcessorNumber() % PROF_CPUS;
#else
    int c = sched_getcpu();
    return c < 0 ? 0 : c % PROF_CPUS;
#endif
}

static void prof_print(void) {
    static const char *const names[PROF_SIZES] = {"< 20 us", "20-100 us", "100-500 us", "0.5-2 ms", "> 2 ms"};
    fprintf(stderr, "\nparallel loops, %d threads; %.1f ms outside them since the first\n", pool_size,
            (double)prof_outside / 1e6);
    fprintf(stderr, "%-11s %7s %9s %10s %10s %8s %9s\n", "loop takes", "loops", "ms", "start, us", "tail, us",
            "busy, %", "no work");
    for (int i = 0; i < PROF_SIZES; i++) {
        double n = (double)prof_size[i].loops;
        if (n == 0) continue;
        fprintf(stderr, "%-11s %7.0f %9.1f %10.1f %10.1f %8.1f %9.2f\n", names[i], n,
                (double)prof_size[i].wall / 1e6, (double)prof_size[i].wake / n / 1e3,
                (double)prof_size[i].tail / n / 1e3,
                100.0 * (double)prof_size[i].busy / ((double)prof_size[i].wall * pool_size),
                (double)prof_size[i].idle_workers / n);
    }
    for (int i = 0; i < PROF_CPUS; i++)
        if (prof_cpu[i].chunks > 0)
            fprintf(stderr, "cpu %2d: busy %8.1f ms, %8lld chunks, last to finish %6lld times\n", i,
                    (double)prof_cpu[i].ns / 1e6, (long long)prof_cpu[i].chunks, (long long)prof_cpu[i].ended_last);
}

static void prof_loop_begins(void) {
    int64_t now = prof_now();
    if (prof_from == 0) atexit(prof_print);
    else prof_outside += now - prof_to;
    prof_from = prof_begin = now;
    for (int i = 0; i < pool_size; i++) prof_thread[i].chunks = 0, prof_thread[i].busy = 0;
}

static void prof_loop_ends(void) {
    int64_t now = prof_now(), wall = now - prof_begin, wake = 0;
    int started = 0, latest = 0;
    int k = wall < 20000 ? 0 : wall < 100000 ? 1 : wall < 500000 ? 2 : wall < 2000000 ? 3 : 4;
    for (int i = 0; i < pool_size; i++) {
        if (prof_thread[i].chunks == 0) continue;
        started++;
        if (i > 0) wake += prof_thread[i].first - prof_begin;
        prof_size[k].busy += prof_thread[i].busy;
        if (prof_thread[latest].chunks == 0 || prof_thread[i].last > prof_thread[latest].last) latest = i;
    }
    prof_size[k].loops++;
    prof_size[k].wall += wall;
    prof_size[k].wake += started > 1 ? wake / (started - 1) : 0;
    prof_size[k].tail += now - prof_thread[0].last;
    prof_size[k].idle_workers += pool_size - started;
    prof_cpu[prof_thread[latest].cpu].ended_last++;
    prof_to = prof_now();
}

static void prof_chunk(int64_t from) {
    int64_t now = prof_now();
    int me = prof_get_me(), cpu = prof_which_cpu();
    if (prof_thread[me].chunks++ == 0) prof_thread[me].first = from;
    prof_thread[me].last = now;
    prof_thread[me].busy += now - from;
    prof_thread[me].cpu = cpu;
    __atomic_fetch_add(&prof_cpu[cpu].ns, now - from, __ATOMIC_RELAXED);
    __atomic_fetch_add(&prof_cpu[cpu].chunks, 1, __ATOMIC_RELAXED);
}
#endif

#ifdef SCT_RECOVER
/* An error in a loop: the thread leaves its piece, nobody begins another one, and when all are done the caller has the error. */
static struct {
    int there;
    char code[12], title[200], label[400];
    const sct_loc *loc;
} loop_error;
static struct {
    sct_jump at;
#ifdef _WIN32
    DWORD thread;
#else
    pthread_t thread;
#endif
} runs_in[SCT_MOST_THREADS];
static int running_in = 0; /* how many of them count in this loop */

static void error_in_module(const char *code, const char *title, const sct_loc *loc, const char *label) {
    if (sct_par_active) {
        for (int i = 0; i < running_in; i++) {
#ifdef _WIN32
            if (runs_in[i].thread != GetCurrentThreadId()) continue;
#else
            if (!pthread_equal(runs_in[i].thread, pthread_self())) continue;
#endif
            if (__atomic_exchange_n(&loop_error.there, 1, __ATOMIC_ACQ_REL) == 0) {
                snprintf(loop_error.code, sizeof loop_error.code, "%s", code);
                snprintf(loop_error.title, sizeof loop_error.title, "%s", title);
                snprintf(loop_error.label, sizeof loop_error.label, "%s", label != NULL ? label : "");
                loop_error.loc = loc;
            }
            SCT_LONGJMP(runs_in[i].at);
        }
    }
    /* The end of a loop in which `exit` was called */
    if (strcmp(code, "exit") == 0 && sct_on_exit != NULL) sct_on_exit(atoi(label));
    if (sct_on_error != NULL) sct_on_error(code, title, loc, label);
}

static void exit_in_module(int code) {
    char label[16];
    snprintf(label, sizeof label, "%d", code);
    if (sct_par_active) error_in_module("exit", "", NULL, label);
    else if (sct_on_exit != NULL) sct_on_exit(code);
}

void sct_recovered(void) {
    free(sct_print_buf.data);
    sct_print_buf = (sct_buf){NULL, 0, 0};
    sct_fmt_depth = 0;
    freeing = NULL;
}

static __attribute__((noinline)) void run_chunk(int me, int64_t lo, int64_t hi) {
    if (__atomic_load_n(&loop_error.there, __ATOMIC_RELAXED)) return;
    if (SCT_SETJMP(runs_in[me].at) == 0) job.body(job.env, lo, hi);
}

#ifndef _WIN32
/* After fork() there is only the thread that called it. */
static void calls_after_fork(void);
static void after_fork(void) {
    pool_size = 0;
    sct_par_active = 0;
    job.busy = 0;
    pthread_mutex_init(&pool_lock_, NULL);
    pthread_mutex_init(&rt_lock_, NULL);
    pthread_cond_init(&pool_wake, NULL);
    pthread_cond_init(&pool_done, NULL);
    pthread_cond_init(&pool_idle, NULL);
    calls_after_fork();
}
#endif

void sct_module_init(void) {
#ifndef _WIN32
    pthread_atfork(NULL, NULL, after_fork);
#endif
}
#else
static void run_chunk(int me, int64_t lo, int64_t hi) {
    (void)me;
#ifdef SCT_PROFILE
    int64_t from = prof_now();
    job.body(job.env, lo, hi);
    prof_chunk(from);
#else
    job.body(job.env, lo, hi);
#endif
}
#endif

void sct_par_pause(int turn) { spin_pause(turn); }

/* What is left for each thread: the first chunk << 32 | the end. Only a thread itself puts chunks into its place, and
 * only when there are none; everybody can take some away. No range comes back that a chunk was taken from, so a
 * comparison of the whole number is enough. */
static struct {
    _Alignas(64) uint64_t left;
} place[SCT_MOST_THREADS];

/* From `sct_i_own_cores(1)` on, loops with at most one thread for each fast core give every thread a core of its own; after `(2)`, loops
 * with at most one for each core, the fast ones first. A language model does that while it writes and reads (docs/tuning.md). After
 * `(0)` the main thread is free again: what runs then, a library of Python for example, may look at how many cores it has.
 * Only on Windows, and only if some cores are slower than others: there it was measured. In a module for Python the caller is a
 * thread of somebody else. */
#if defined(_WIN32) && !defined(SCT_RECOVER)
#define SCT_TIES
static void prepare_ties(void);
static DWORD_PTR tie_masks[64]; /* the threads of each core */
static int tie_cores = -1;      /* 0: the system decides */
static int tie_fast = 0, tie_most = 0;
static struct {
    bool tied;
    DWORD_PTR before;
} tie_of[SCT_MOST_THREADS]; /* everybody has only their own one, and number 0 is always the main thread */

static void tie(int me, bool on) {
    if (tie_cores <= 0 || on == tie_of[me].tied) return;
    tie_of[me].tied = on;
    if (on) {
        tie_of[me].before = SetThreadAffinityMask(GetCurrentThread(), tie_masks[me]);
    } else if (tie_of[me].before != 0 && SetThreadAffinityMask(GetCurrentThread(), tie_of[me].before) == 0) {
        DWORD_PTR mine = 0, all = 0; /* somebody has changed the cores of the program meanwhile */
        if (GetProcessAffinityMask(GetCurrentProcess(), &mine, &all) && mine != 0) SetThreadAffinityMask(GetCurrentThread(), mine);
    }
}
#endif

#ifdef SCT_TIES
static int64_t tie_which = 0; /* what the program has asked for */

/* What is asked for, or the number of threads, is another one now. */
static void ties_changed(void) {
    if (sct_par_active) return;
    if (tie_cores < 0 && tie_which > 0) prepare_ties();
    /* Only one program at a time: four that share two fast cores are slower than four that the system deals out. The one that has the
     * name does it, and gives it back afterwards. */
    static HANDLE name = NULL;
    const int most = tie_which <= 0 || tie_cores <= 0 ? 0 : tie_which == 1 ? tie_fast : tie_cores;
    if (most > 0 && sct_par_threads() <= most) {
        if (name == NULL) {
            name = CreateMutexA(NULL, FALSE, "Scepter-own-cores");
            if (name != NULL && GetLastError() == ERROR_ALREADY_EXISTS) {
                CloseHandle(name);
                name = NULL;
            }
        }
        tie_most = name != NULL ? most : 0;
        return;
    }
    tie_most = 0;
    tie(0, false);
    if (name != NULL) CloseHandle(name);
    name = NULL;
}
#endif

/* How many fast cores there are, if threads can have them for themselves; otherwise 0. */
int64_t sct_fast_cores(void) {
#ifdef SCT_TIES
    if (tie_cores < 0 && !sct_par_active) prepare_ties();
    return tie_cores > 0 ? tie_fast : 0;
#else
    return 0;
#endif
}

void sct_i_own_cores(int64_t which) {
#ifdef SCT_TIES
    tie_which = which;
    ties_changed();
#else
    (void)which;
#endif
}

static void run_chunks(int me) {
#ifdef SCT_RECOVER
#ifdef _WIN32
    runs_in[me].thread = GetCurrentThreadId();
#else
    runs_in[me].thread = pthread_self();
#endif
#endif
    const int threads = THREADS_OF(__atomic_load_n(&job.round, __ATOMIC_RELAXED));
#ifdef SCT_TIES
    tie(me, threads <= tie_most);
#endif
    for (;;) {
        uint64_t mine = __atomic_load_n(&place[me].left, __ATOMIC_ACQUIRE);
        const uint32_t a = (uint32_t)(mine >> 32), b = (uint32_t)mine;
        if (a < b) {
            if (!__atomic_compare_exchange_n(&place[me].left, &mine, mine + (1ull << 32), false, __ATOMIC_ACQ_REL, __ATOMIC_RELAXED))
                continue;
            const int64_t lo = job.lo + a * job.chunk;
            run_chunk(me, lo, job.hi - lo > job.chunk ? lo + job.chunk : job.hi);
            continue;
        }
        /* The later half of what the thread with the most work has left. */
        uint64_t best = 0;
        int from = -1;
        uint32_t most = 0;
        for (int i = 0; i < threads; i++) {
            const uint64_t v = __atomic_load_n(&place[i].left, __ATOMIC_ACQUIRE);
            const uint32_t x = (uint32_t)(v >> 32), y = (uint32_t)v;
            if (i != me && x < y && y - x > most) best = v, from = i, most = y - x;
        }
        if (from < 0) return;
        const uint32_t end = (uint32_t)best, half = (most + 1) / 2;
        const uint64_t rest = (best & 0xffffffff00000000ull) | (end - half);
        if (__atomic_compare_exchange_n(&place[from].left, &best, rest, false, __ATOMIC_ACQ_REL, __ATOMIC_RELAXED))
            __atomic_store_n(&place[me].left, (uint64_t)(end - half) << 32 | end, __ATOMIC_RELEASE);
    }
}

static void deal(int threads) {
    const int64_t n = (job.hi - job.lo + job.chunk - 1) / job.chunk;
    for (int i = 0; i < threads; i++)
        __atomic_store_n(&place[i].left, (uint64_t)(n * i / threads) << 32 | (uint64_t)(n * (i + 1) / threads), __ATOMIC_RELAXED);
}

/* The loop that was the last one when worker number i was made. */
static uint64_t worker_from[SCT_MOST_THREADS];

/* Worker `me` takes part in a loop of more than `me` threads (the caller is number 0). The caller waits for all who
 * take part, so none of them ever misses a loop; one who does not take part may miss many. */
static void worker_loop(int me) {
    uint64_t seen = worker_from[me], now;
#ifdef SCT_PROFILE
    prof_set_me(me);
#endif
    for (;;) {
        int spins = 0;
        while (__atomic_load_n(&job.round, __ATOMIC_ACQUIRE) == seen && spins++ < SPINS) spin_pause(spins);
        if (__atomic_load_n(&job.round, __ATOMIC_ACQUIRE) == seen) {
            pool_lock();
            while (__atomic_load_n(&job.round, __ATOMIC_ACQUIRE) == seen) pool_wait(&pool_wake);
            pool_unlock();
        }
        now = __atomic_load_n(&job.round, __ATOMIC_ACQUIRE);
        if (me >= THREADS_OF(now)) {
            pool_lock();
            while (me >= THREADS_OF(__atomic_load_n(&job.round, __ATOMIC_ACQUIRE))) pool_wait(&pool_idle);
            pool_unlock();
            seen = now;
            continue;
        }
        seen = now;
        run_chunks(me);
        if (__atomic_sub_fetch(&job.busy, 1, __ATOMIC_ACQ_REL) == 0) {
            pool_lock(); /* the caller looks at `busy` with the lock held before it sleeps */
            pool_signal_all(&pool_done);
            pool_unlock();
        }
    }
}

#ifdef _WIN32
static DWORD WINAPI worker_main(LPVOID me) {
    start_thread_guard(SCT_PAR_STACK);
    worker_loop((int)(intptr_t)me);
    return 0;
}
#else
static void *worker_main(void *me) {
    start_thread_guard(SCT_PAR_STACK);
    worker_loop((int)(intptr_t)me);
    return NULL;
}
#endif

#ifdef __linux__
/* The share of a container: `docker run --cpus 2`. 0: none. */
static double cgroup_cores(void) {
    double most = 0;
    char path[CGROUP_ROOM], text[64];
    for (bool more = cgroup_first(path); more; more = cgroup_above(path)) {
        char quota[32];
        double period = 0;
        if (cgroup_read(path, "cpu.max", text, sizeof text) && sscanf(text, "%31s %lf", quota, &period) == 2 &&
            strcmp(quota, "max") != 0 && period > 0) {
            const double share = atof(quota) / period;
            if (share > 0 && (most == 0 || share < most)) most = share;
        }
    }
    if (most > 0) return most;
    /* The older kind */
    char quota[64], period[64];
    if (!cgroup_read("/cpu", "cpu.cfs_quota_us", quota, sizeof quota) || !cgroup_read("/cpu", "cpu.cfs_period_us", period, sizeof period)) return 0;
    return atof(quota) > 0 && atof(period) > 0 ? atof(quota) / atof(period) : 0;
}
#endif

static int logical_cores(void) {
#ifdef _WIN32
    DWORD n = GetActiveProcessorCount(ALL_PROCESSOR_GROUPS);
    DWORD_PTR mine = 0, all = 0; /* the program can be restricted to some of them */
    if (n <= 64 && GetProcessAffinityMask(GetCurrentProcess(), &mine, &all) && mine != 0) n = (DWORD)__builtin_popcountll(mine);
    /* A job may have only a part of the time of all processors (containers of Windows). */
    struct {
        DWORD flags, rate; /* rate: 10000 is all of them */
    } job_rate = {0, 0};
    const JOBOBJECTINFOCLASS cpu_rate = (JOBOBJECTINFOCLASS)15;
    if (QueryInformationJobObject(NULL, cpu_rate, &job_rate, sizeof job_rate, NULL) && (job_rate.flags & 5) == 5 &&
        job_rate.rate > 0 && job_rate.rate < 10000)
        n = (n * job_rate.rate + 9999) / 10000;
    return n > 0 ? (int)n : 1;
#else
    long n = sysconf(_SC_NPROCESSORS_ONLN);
#ifdef __linux__
    cpu_set_t mine; /* the program can be restricted to some of them */
    if (sched_getaffinity(0, sizeof mine, &mine) == 0 && CPU_COUNT(&mine) > 0) n = CPU_COUNT(&mine);
    const double share = cgroup_cores();
    if (share > 0 && share < (double)n) n = (long)share + (share > (double)(long)share); /* 1.5 are two threads */
#endif
    return n > 0 ? (int)n : 1;
#endif
}

/* ---- fast and slow cores ----
 *
 * `level` 0 are the fastest cores. The system says how many levels there are; a processor with equal cores has one. */
typedef struct {
    int cpu;     /* the number of the logical processor */
    int core;    /* the same for all threads of a core */
    int level;
    int speed;   /* what the system says about it; only for making the levels */
    int sibling; /* the how-manieth thread of its core it is */
} sct_cpu;
static sct_cpu *cpus = NULL;
static int cpus_known = -1, cpus_room = 0;

static void add_cpu(int cpu, int core, int speed, int sibling) {
    if (cpus_known == cpus_room) {
        cpus_room = cpus_room * 2 + 64;
        cpus = (sct_cpu *)sct_xrealloc(cpus, (size_t)cpus_room * sizeof *cpus);
    }
    cpus[cpus_known++] = (sct_cpu){cpu, core, 0, speed, sibling};
}

#ifdef __linux__
static int64_t first_number(const char *path) {
    char text[32];
    FILE *f = fopen(path, "r");
    if (f == NULL) return -1;
    const bool good = fgets(text, sizeof text, f) != NULL;
    fclose(f);
    return good ? atoll(text) : -1;
}

/* Is `cpu` in a list like "0-3,8"? */
static bool listed(const char *path, int cpu) {
    char text[1024];
    FILE *f = fopen(path, "r");
    if (f == NULL) return false;
    const bool good = fgets(text, sizeof text, f) != NULL;
    fclose(f);
    for (const char *p = text; good && *p >= '0' && *p <= '9';) {
        char *end;
        const long a = strtol(p, &end, 10), b = *end == '-' ? strtol(end + 1, &end, 10) : a;
        if (cpu >= a && cpu <= b) return true;
        p = *end == ',' ? end + 1 : end;
    }
    return false;
}
#endif

static void find_cores(void) {
    cpus_known = 0;
#ifdef _WIN32
    DWORD size = 0;
    GetLogicalProcessorInformationEx(RelationProcessorCore, NULL, &size);
    char *all = (char *)sct_xrealloc(NULL, size + 1);
    if (!GetLogicalProcessorInformationEx(RelationProcessorCore, (SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX *)all, &size)) size = 0;
    int core = 0, base = 0;
    WORD group = 0;
    DWORD_PTR mine = 0, every = 0;
    /* With more than 64 of them the mask is that of some group, as in `logical_cores`. */
    if (GetActiveProcessorGroupCount() > 1 || !GetProcessAffinityMask(GetCurrentProcess(), &mine, &every)) mine = 0;
    for (DWORD at = 0; at < size; core++) {
        const SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX *one = (SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX *)(all + at);
        at += one->Size;
        const GROUP_AFFINITY *a = &one->Processor.GroupMask[0];
        const int class_ = ((const BYTE *)&one->Processor)[1]; /* `EfficiencyClass`, which old headers do not have */
        if (a->Group != group) base += (int)GetActiveProcessorCount(group), group = a->Group;
        int sibling = 0;
        for (int bit = 0; bit < 64; bit++)
            if ((a->Mask >> bit & 1) != 0 && (mine == 0 || (mine >> bit & 1) != 0)) add_cpu(base + bit, core, class_, sibling++);
    }
    free(all);
#elif defined(__APPLE__)
    /* A program cannot choose a core there; how many there are of each kind is all that can be known. */
    int levels = 0;
    size_t size = sizeof levels;
    if (sysctlbyname("hw.nperflevels", &levels, &size, NULL, 0) != 0 || levels < 1) levels = 0;
    int core = 0;
    for (int l = 0; l < (levels > 0 ? levels : 1); l++) {
        char name[64];
        int cores = 0, threads = 0;
        snprintf(name, sizeof name, levels > 0 ? "hw.perflevel%d.physicalcpu" : "hw.physicalcpu", l);
        size = sizeof cores;
        if (sysctlbyname(name, &cores, &size, NULL, 0) != 0) cores = 0;
        snprintf(name, sizeof name, levels > 0 ? "hw.perflevel%d.logicalcpu" : "hw.logicalcpu", l);
        size = sizeof threads;
        if (sysctlbyname(name, &threads, &size, NULL, 0) != 0) threads = cores;
        for (int c = 0; c < cores; c++, core++)
            for (int t = 0; t < threads / cores; t++) add_cpu(cpus_known, core, levels - l, t);
    }
#elif defined(__linux__)
    cpu_set_t mine;
    const bool known = sched_getaffinity(0, sizeof mine, &mine) == 0; /* not with more than 1,024 of them */
    const long there = known ? CPU_SETSIZE : sysconf(_SC_NPROCESSORS_CONF);
    for (int i = 0; i < there; i++) {
        if (known && !CPU_ISSET(i, &mine)) continue;
        char path[128];
        const char *const cpu = "/sys/devices/system/cpu/cpu%d/%s";
        /* The first thread of its core. (`core_id` begins at 0 again in every cluster of an ARM processor.) */
        snprintf(path, sizeof path, cpu, i, "topology/thread_siblings_list");
        const int64_t first = first_number(path);
        if (first < 0 && !known) continue; /* switched off */
        /* What kind of core Intel calls it; then the kernel's own idea of its speed. */
        snprintf(path, sizeof path, cpu, i, "cpu_capacity");
        const int64_t speed = listed("/sys/devices/cpu_core/cpus", i)   ? 2
                              : listed("/sys/devices/cpu_atom/cpus", i) ? 1
                                                                        : first_number(path);
        int sibling = 0;
        for (int j = 0; j < cpus_known; j++) sibling += cpus[j].core == (first < 0 ? i : (int)first);
        add_cpu(i, first < 0 ? i : (int)first, speed < 0 ? 0 : (int)speed, sibling);
    }
#endif
    const int n = cpus_known;
    /* Cores of one kind that differ by less than a tenth are the same (the "favored" ones of a turbo). */
    int last = 1 << 30;
    for (int level = -1, done = 0; done < n;) {
        int best = -1;
        for (int i = 0; i < n; i++)
            if (cpus[i].speed < last && cpus[i].speed > best) best = cpus[i].speed;
        if (best < 0) break;
        level++;
        const int from = best > 16 ? best - best / 10 : best;
        for (int i = 0; i < n; i++)
            if (cpus[i].speed < last && cpus[i].speed >= from) cpus[i].level = level, done++;
        last = from;
    }
}

static void look_at_cores(void) {
    rt_lock();
    if (cpus_known < 0) find_cores();
    rt_unlock();
}

#ifdef SCT_TIES
/* The first time that somebody wants it, in the main thread. */
static void prepare_ties(void) {
    look_at_cores();
    tie_cores = 0;
    const char *env = getenv("SCEPTER_PIN");
    if (GetActiveProcessorGroupCount() > 1 || (env != NULL && strcmp(env, "off") == 0)) return;
    int cores = 0;
    for (int level = 0, seen = 0; seen < cpus_known; level++)
        for (int i = 0; i < cpus_known; i++) {
            if (cpus[i].level != level) continue;
            seen++;
            if (cpus[i].sibling != 0) continue;
            tie_masks[cores] = 0;
            for (int j = 0; j < cpus_known; j++)
                if (cpus[j].core == cpus[i].core) tie_masks[cores] |= (DWORD_PTR)1 << cpus[j].cpu;
            cores++;
            tie_fast += level == 0;
        }
    if (cores > tie_fast) tie_cores = cores;
}
#endif

/* One line for each level: how many cores, and how many threads they run at once. */
sct_str sct_i_topology(void) {
    look_at_cores();
    char text[512];
    size_t at = 0;
    for (int level = 0; at + 40 < sizeof text; level++) {
        int cores = 0, threads = 0;
        for (int i = 0; i < cpus_known; i++)
            if (cpus[i].level == level) threads++, cores += cpus[i].sibling == 0;
        if (threads == 0) break;
        at += (size_t)snprintf(text + at, sizeof text - at, "%d %d\n", cores, threads);
    }
    if (at == 0) at = (size_t)snprintf(text, sizeof text, "%d %d\n", logical_cores(), logical_cores());
    return sct_str_repair(text, (int64_t)at);
}

int64_t sct_i_cores(void) { return logical_cores(); }
sct_str sct_i_processor(void) { return sct_str_repair(sct_cpu_name(), (int64_t)strlen(sct_cpu_name())); }
sct_str sct_i_tune(bool again) { return sct_tune_run != NULL ? sct_tune_run(again) : SCT_STR("", 0); }
double sct_i_setting(sct_str name) { return sct_tune_get != NULL ? sct_tune_get(name) : 0; }
sct_str sct_i_kernels(void) { return SCT_STR(sct_cpu_kernels, (int64_t)strlen(sct_cpu_kernels)); }

/* 0: SCEPTER_THREADS, or one for each logical core. */
static int pool_wanted = 0;
int64_t sct_threads_wanted(void) { return pool_wanted; }
void sct_i_set_threads(int64_t n) {
    pool_wanted = n < 1 ? 0 : n > SCT_MOST_THREADS ? SCT_MOST_THREADS : (int)n;
#ifdef SCT_TIES
    ties_changed();
#endif
}

static int threads_by_default(void) {
    static int known = 0;
    if (known == 0) {
        const char *env = getenv("SCEPTER_THREADS");
        int n = env != NULL ? atoi(env) : 0;
        if (n <= 0) n = logical_cores();
        known = n > SCT_MOST_THREADS ? SCT_MOST_THREADS : n;
    }
    return known;
}

/* Make the pool as large as `n` threads; when the system gives no more, it stays smaller. */
static void grow_pool(int n) {
#if defined(SCT_PROFILE) && defined(_WIN32)
    if (prof_slot == TLS_OUT_OF_INDEXES) prof_slot = TlsAlloc();
#endif
    if (pool_size == 0) {
        pool_size = 1;
    }
    while (pool_size < n) {
        worker_from[pool_size] = job.round;
#ifdef _WIN32
        HANDLE h = CreateThread(NULL, SCT_PAR_STACK, worker_main, (void *)(intptr_t)pool_size,
                                STACK_SIZE_PARAM_IS_A_RESERVATION, NULL);
        if (h == NULL) return;
        CloseHandle(h);
#else
        pthread_t t;
        pthread_attr_t attr;
        pthread_attr_init(&attr);
        pthread_attr_setstacksize(&attr, SCT_PAR_STACK);
        pthread_attr_setdetachstate(&attr, PTHREAD_CREATE_DETACHED);
        int failed = pthread_create(&t, &attr, worker_main, (void *)(intptr_t)pool_size);
        pthread_attr_destroy(&attr);
        if (failed) return;
#endif
        pool_size++;
    }
}

int64_t sct_par_threads(void) { return sct_par_active ? 1 : pool_wanted > 0 ? pool_wanted : threads_by_default(); }

void sct_par_for(sct_par_body body, void *const *env, int64_t lo, int64_t hi) {
    if (hi <= lo) return;
    int threads = 1;
    if (!sct_par_active && hi - lo > 1) {
        threads = pool_wanted > 0 ? pool_wanted : threads_by_default();
        if (threads > pool_size) grow_pool(threads);
        if (threads > pool_size) threads = pool_size;
    }
    if (threads <= 1) {
        body(env, lo, hi); /* nested, one thread, or one iteration */
        return;
    }
    int64_t chunk = (hi - lo) / ((int64_t)threads * SCT_SPLIT);
    job.body = body;
    job.env = env;
    job.hi = hi;
    job.chunk = chunk > 0 ? chunk : 1;
    job.lo = lo;
    deal(threads);
#ifdef SCT_RECOVER
    running_in = threads;
#endif
    prepare_lists();
    sct_par_active = 1;
#ifdef SCT_PROFILE
    prof_loop_begins();
#endif
    pool_lock();
    const uint64_t last = job.round;
    __atomic_store_n(&job.busy, threads - 1, __ATOMIC_RELAXED);
    __atomic_store_n(&job.round, ((last >> 16) + 1) << 16 | (uint64_t)threads, __ATOMIC_RELEASE);
    pool_signal_all(&pool_wake);
    if (threads > THREADS_OF(last)) pool_signal_all(&pool_idle);
    pool_unlock();
    run_chunks(0);
    int spins = 0;
    while (__atomic_load_n(&job.busy, __ATOMIC_ACQUIRE) > 0 && spins++ < SPINS) spin_pause(spins);
    if (__atomic_load_n(&job.busy, __ATOMIC_ACQUIRE) > 0) {
        pool_lock();
        while (__atomic_load_n(&job.busy, __ATOMIC_ACQUIRE) > 0) pool_wait(&pool_done);
        pool_unlock();
    }
#ifdef SCT_PROFILE
    prof_loop_ends();
#endif
    sct_par_active = 0;
#ifdef SCT_RECOVER
    if (loop_error.there) {
        loop_error.there = 0;
        error_in_module(loop_error.code, loop_error.title, loop_error.loc, loop_error.label);
    }
#endif
}

/* ---- counters of a program (scepter build --profile) ---- */

static struct {
    const char *names, *file;
    const uint64_t *counts;
} profile;

/* Runs add up: each is appended, and the compiler adds them. */
static void profile_write(void) {
    const char *own = getenv("SCEPTER_PROFILE");
    const char *name = own != NULL && own[0] != 0 ? own : profile.file;
    /* A setting is in the letters of the system, the name from the compiler in UTF-8. */
    FILE *f = name == own ? fopen(name, "ab") : sct_open((sct_str){name, (int64_t)strlen(name), NULL}, "ab");
    if (f == NULL) {
        fprintf(stderr, "scepter: cannot write the profile %s\n", name);
        return;
    }
    fputs("scepter-profile 1\n", f);
    const uint64_t *c = profile.counts;
    for (const char *p = profile.names; *p != 0;) {
        const char *tab = strchr(strchr(p, '\t') + 1, '\t');
        const long blocks = strtol(tab + 1, NULL, 10);
        fwrite(p, 1, (size_t)(tab - p), f);
        for (long i = 0; i < blocks; i++) fprintf(f, "%c%llu", i == 0 ? '\t' : ' ', (unsigned long long)*c++);
        fputs("\n", f);
        p = strchr(tab, '\n') + 1;
    }
    if (fclose(f) != 0) fprintf(stderr, "scepter: cannot write the profile %s\n", name);
}

void sct_profile_start(const char *names, const char *file, const uint64_t *counts) {
    profile.names = names;
    profile.file = file;
    profile.counts = counts;
    atexit(profile_write);
}
